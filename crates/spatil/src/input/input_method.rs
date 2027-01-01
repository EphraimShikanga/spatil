//! Input methods: text-input v3, input-method v2 and virtual keyboards.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use smithay::reexports::wayland_protocols::wp::text_input::zv3::server::zwp_text_input_manager_v3::ZwpTextInputManagerV3;
use smithay::reexports::wayland_protocols::wp::text_input::zv3::server::zwp_text_input_v3::{Request as TextRequest, ZwpTextInputV3};
use smithay::reexports::wayland_server::backend::{ClientId, ObjectId};
use smithay::reexports::wayland_server::{Client, DataInit, Dispatch, DisplayHandle, Resource, delegate_dispatch, delegate_global_dispatch};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, Rectangle};
use smithay::wayland::input_method::{InputMethodHandler, InputMethodManagerState, InputMethodSeat, PopupSurface};
use smithay::wayland::text_input::{TextInputManagerState, TextInputSeat, TextInputUserData};
use smithay::wayland::virtual_keyboard::VirtualKeyboardManagerState;
use smithay::{delegate_input_method_manager, delegate_virtual_keyboard_manager};

use crate::handlers::compositor::tree_contains;
use crate::renderer::SurfaceQuad;
use crate::scene::components::WaylandSurface;
use crate::state::SpatilState;
use crate::state::client::trusted;

pub struct InputMethodStates {
    pub text_input: TextInputManagerState,
    pub input_method: InputMethodManagerState,
    pub virtual_keyboard: VirtualKeyboardManagerState,
    /// Set while the session is locked: no new virtual keyboard may bind.
    pub virtual_keyboards_blocked: Arc<AtomicBool>,
    /// The input method's candidate window, if it has one.
    pub popup: Option<PopupSurface>,
    /// Where an app says you type.
    pub typing: TypingPlace,
    /// The shell's HUD input has the keys, so the client's text input is left.
    pub text_input_suppressed: bool,
}

#[derive(Debug, Default)]
struct Asked {
    enable: Option<bool>,
    caret: Option<Rectangle<i32, Logical>>,
}

#[derive(Debug)]
struct Field {
    id: ObjectId,
    surface: WlSurface,
    caret: Option<Rectangle<i32, Logical>>,
}

/// Where the app you use says its caret is, never what is typed. Smithay only keeps it for an input method.
#[derive(Debug, Default)]
pub struct TypingPlace {
    /// Said, but not committed.
    asked: HashMap<ObjectId, Asked>,
    now: Option<Field>,
}

impl TypingPlace {
    pub fn place(&self) -> Option<(WlSurface, Rectangle<i32, Logical>)> {
        let field = self.now.as_ref()?;
        Some((field.surface.clone(), field.caret?))
    }

    fn hear(&mut self, from: &ObjectId, request: &TextRequest, focus: Option<WlSurface>) -> bool {
        match request {
            TextRequest::Enable => {
                self.asked.insert(from.clone(), Asked { enable: Some(true), caret: None });
            }
            TextRequest::Disable => self.asked.entry(from.clone()).or_default().enable = Some(false),
            TextRequest::SetCursorRectangle { x, y, width, height } => {
                let caret = Rectangle::new((*x, *y).into(), ((*width).max(0), (*height).max(0)).into());
                self.asked.entry(from.clone()).or_default().caret = Some(caret);
            }
            TextRequest::Commit => {
                let asked = self.asked.remove(from).unwrap_or_default();
                let mine = self.now.as_ref().is_some_and(|field| field.id == *from);
                match (asked.enable, focus) {
                    (Some(true), Some(focus)) if focus.id().same_client_as(from) => self.now = Some(Field { id: from.clone(), surface: focus, caret: asked.caret }),
                    (Some(false), _) if mine => self.now = None,
                    (None, _) if mine && asked.caret.is_some() => {
                        if let Some(field) = &mut self.now {
                            field.caret = asked.caret;
                        }
                    }
                    _ => return false,
                }
                return true;
            }
            _ => {}
        }
        false
    }

    fn forget(&mut self, from: &ObjectId) {
        self.asked.remove(from);
        self.now.take_if(|field| field.id == *from);
    }
}

impl InputMethodStates {
    pub fn new(dh: &DisplayHandle) -> Self {
        let blocked = Arc::new(AtomicBool::new(false));
        let filter = blocked.clone();
        Self {
            text_input: TextInputManagerState::new::<SpatilState>(dh),
            input_method: InputMethodManagerState::new::<SpatilState, _>(dh, trusted),
            virtual_keyboard: VirtualKeyboardManagerState::new::<SpatilState, _>(dh, move |client| {
                trusted(client) && !filter.load(Ordering::Relaxed)
            }),
            virtual_keyboards_blocked: blocked,
            popup: None,
            typing: TypingPlace::default(),
            text_input_suppressed: false,
        }
    }
}

/// The candidate window's top-left: under the caret, or above it if there is no room below,
/// kept on screen. `caret` is the caret's screen bounding box `[x, y, w, h]`.
pub fn place_ime_popup(caret: [f32; 4], popup: (f32, f32), screen: (f32, f32)) -> (f32, f32) {
    let [x, y, _, h] = caret;
    let below = y + h;
    let top = if below + popup.1 > screen.1 && y - popup.1 >= 0.0 { y - popup.1 } else { below };
    let clamp = |v: f32, size: f32, extent: f32| v.min(extent - size).max(0.0);
    (clamp(x, popup.0, screen.0), clamp(top, popup.1, screen.1))
}

/// The screen bounding box `[x, y, w, h]` of projected points.
pub fn bounding_box(corners: &[Point<f64, Logical>]) -> Option<[f32; 4]> {
    let first = corners.first()?;
    let (mut x0, mut y0, mut x1, mut y1) = (first.x, first.y, first.x, first.y);
    for p in corners {
        (x0, y0, x1, y1) = (x0.min(p.x), y0.min(p.y), x1.max(p.x), y1.max(p.y));
    }
    Some([x0 as f32, y0 as f32, (x1 - x0) as f32, (y1 - y0) as f32])
}

impl SpatilState {
    /// The input method's candidate window, for commits, frame callbacks and the HUD.
    pub fn ime_popup_surface(&self) -> Option<WlSurface> {
        self.ime.popup.as_ref().filter(|p| p.alive()).map(|p| p.wl_surface().clone())
    }

    pub fn ime_commit_target(&self, surface: &WlSurface) -> Option<ObjectId> {
        let popup = self.ime_popup_surface()?;
        tree_contains(&popup, surface).then(|| popup.id())
    }

    // The world under the lock hides its candidates too.
    fn ime_parent_shown(&self, parent: &WlSurface) -> bool {
        if self.session_locked() {
            return self.lock_surfaces().contains(parent);
        }
        let root = self.root_surface(parent).id();
        let found = self.world.query::<&WaylandSurface>().iter().find(|(_, s)| s.id == root).map(|(_, s)| s.visible && !s.closing);
        match found {
            Some(shown) => shown,
            None => true,
        }
    }

    /// Where the candidate window goes this frame, in screen pixels `[x, y, w, h]`.
    pub fn ime_popup_rect(&self) -> Option<[f32; 4]> {
        let popup = self.ime.popup.as_ref().filter(|p| p.alive())?;
        let parent = popup.get_parent()?.surface.clone();
        let mut active = false;
        self.seat.text_input().with_active_text_input(|_, surface| active |= *surface == parent);
        if !active || !self.ime_parent_shown(&parent) {
            return None;
        }
        let id = popup.wl_surface().id();
        let (_, SurfaceQuad { quad, .. }) = self.wgpu_state.quads.iter().find(|(q, _)| *q == id)?;
        let caret = popup.text_input_rectangle();
        let (x, y) = (caret.loc.x as f64, caret.loc.y as f64);
        let (w, h) = (caret.size.w as f64, caret.size.h as f64);
        let corners: Vec<Point<f64, Logical>> = [(x, y), (x + w, y), (x, y + h), (x + w, y + h)]
            .into_iter()
            .filter_map(|corner| self.surface_to_screen_point(&parent, corner.into()))
            .collect();
        let caret = bounding_box(&corners)?;
        let size = (quad.width as f32, quad.height as f32);
        let screen = { let (w, h) = self.primary_size(); (w as f32, h as f32) };
        let (left, top) = place_ime_popup(caret, size, screen);
        Some([left, top, size.0, size.1])
    }

    /// An input method holds the keyboard: keys reach it before Spatil's bindings.
    pub fn ime_keyboard_grabbed(&self) -> bool {
        self.seat.get_keyboard().is_some_and(|k| k.is_grabbed()) && self.seat.input_method().keyboard_grabbed()
    }

    /// Once per tick: the lock outranks the input method, and the shell's HUD inputs keep it
    /// off the client underneath.
    pub fn sync_input_method(&mut self) {
        let locked = self.session_locked();
        self.ime.virtual_keyboards_blocked.store(locked, Ordering::Relaxed);
        if locked
            && self.ime_keyboard_grabbed()
            && let Some(keyboard) = self.seat.get_keyboard()
        {
            keyboard.unset_grab(self);
        }

        let text_input = self.seat.text_input().clone();
        if self.shell.hud_input_focused() {
            if !self.ime.text_input_suppressed || text_input.focus().is_some() {
                text_input.leave();
                text_input.set_focus(None);
                self.ime.text_input_suppressed = true;
            }
        } else if self.ime.text_input_suppressed {
            self.ime.text_input_suppressed = false;
            let focus = self.seat.get_keyboard().and_then(|k| k.current_focus());
            let has_focus = focus.is_some();
            text_input.set_focus(focus);
            if has_focus {
                text_input.enter();
            }
        }
    }
}

impl InputMethodHandler for SpatilState {
    fn new_popup(&mut self, surface: PopupSurface) {
        self.ime.popup = Some(surface);
    }

    fn dismiss_popup(&mut self, surface: PopupSurface) {
        if self.ime.popup.as_ref() == Some(&surface) {
            self.ime.popup = None;
        }
    }

    fn popup_repositioned(&mut self, _surface: PopupSurface) {}

    // Spatil places the popup from the caret itself; the parent's own rectangle is enough.
    fn parent_geometry(&self, parent: &WlSurface) -> Rectangle<i32, Logical> {
        let id = parent.id();
        self.world
            .query::<&WaylandSurface>()
            .iter()
            .find(|(_, s)| s.id == id)
            .map(|(_, s)| Rectangle::from_size((s.size.0 as i32, s.size.1 as i32).into()))
            .unwrap_or_default()
    }
}

delegate_global_dispatch!(SpatilState: [ZwpTextInputManagerV3: ()] => TextInputManagerState);
delegate_dispatch!(SpatilState: [ZwpTextInputManagerV3: ()] => TextInputManagerState);

impl Dispatch<ZwpTextInputV3, TextInputUserData> for SpatilState {
    fn request(
        state: &mut Self,
        client: &Client,
        text_input: &ZwpTextInputV3,
        request: TextRequest,
        data: &TextInputUserData,
        dh: &DisplayHandle,
        init: &mut DataInit<'_, Self>,
    ) {
        let focus = state.seat.get_keyboard().and_then(|keyboard| keyboard.current_focus());
        if state.ime.typing.hear(&text_input.id(), &request, focus) && state.outputs.iter().any(|slot| slot.lens.is_some()) {
            state.wake("the magnifier");
        }
        <TextInputManagerState as Dispatch<ZwpTextInputV3, TextInputUserData, Self>>::request(state, client, text_input, request, data, dh, init);
    }

    fn destroyed(state: &mut Self, client: ClientId, text_input: &ZwpTextInputV3, data: &TextInputUserData) {
        state.ime.typing.forget(&text_input.id());
        <TextInputManagerState as Dispatch<ZwpTextInputV3, TextInputUserData, Self>>::destroyed(state, client, text_input, data);
    }
}

delegate_input_method_manager!(SpatilState);
delegate_virtual_keyboard_manager!(SpatilState);

#[cfg(test)]
#[path = "../tests/input/input_method.rs"]
mod tests;
