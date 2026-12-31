//! What an app's commit asks of the screens: a frame, or only an answer.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Rectangle, Size, Transform};
use smithay::wayland::compositor::{
    SubsurfaceCachedState, SurfaceAttributes, SurfaceData, TraversalAction, with_states, with_surface_tree_downward,
};
use smithay::wayland::presentation::PresentationFeedbackCachedState;
use smithay::wayland::shell::wlr_layer::LayerSurfaceCachedState;
use smithay::wayland::shell::xdg::SurfaceCachedState;
use smithay::wayland::viewporter::ViewportCachedState;

use crate::handlers::compositor::take_attached;
use crate::scene::components::WaylandSurface;
use crate::state::SpatilState;
use crate::state::held_buffers::attached_buffer;
use crate::state::subsurfaces::carrier_of;

const LAYER_ROLE: &str = "zwlr_layer_surface_v1";

/// Everything a commit can change about how a surface looks, but its pixels.
#[derive(Debug, Clone, PartialEq, Default)]
struct Looks {
    buffer: Option<ObjectId>,
    scale: i32,
    transform: Option<Transform>,
    place: (i32, i32),
    crop: Option<Rectangle<f64, Logical>>,
    size: Option<Size<i32, Logical>>,
    geometry: Option<Rectangle<i32, Logical>>,
    /// Smithay's state of a panel can't be compared, only written out.
    panel: Option<String>,
}

#[derive(Default)]
struct Shown(Mutex<Looks>);

/// A window's parts, from the lowest up. Only their parent's commit changes it.
#[derive(Default)]
struct Stacked(Mutex<Vec<ObjectId>>);

fn looks_of(states: &SurfaceData) -> Looks {
    let (scale, transform) = {
        let mut attributes = states.cached_state.get::<SurfaceAttributes>();
        let current = attributes.current();
        (current.buffer_scale, Some(current.buffer_transform.into()))
    };
    let place = states.cached_state.get::<SubsurfaceCachedState>().current().location;
    let viewport = *states.cached_state.get::<ViewportCachedState>().current();
    Looks {
        buffer: attached_buffer(states).map(|buffer| buffer.id()),
        scale,
        transform,
        place: (place.x, place.y),
        crop: viewport.src,
        size: viewport.dst,
        geometry: states.cached_state.get::<SurfaceCachedState>().current().geometry,
        panel: (states.role == Some(LAYER_ROLE))
            .then(|| format!("{:?}", states.cached_state.get::<LayerSurfaceCachedState>().current())),
    }
}

/// What a commit brought.
#[derive(Debug, Default, Clone, Copy)]
pub struct News {
    /// Something of it looks different.
    pub looks: bool,
    /// The app waits to be told when to draw again.
    pub waits: bool,
    /// The app wants to know when this commit is on the screen.
    pub asks_when: bool,
}

/// Takes what the last commits of `surface`'s tree say. Their damage is ours to empty: Smithay
/// only ever adds to it.
pub fn take_news(surface: &WlSurface) -> News {
    let mut news = News::default();
    let mut stack = Vec::new();
    with_surface_tree_downward(
        surface,
        (),
        |_, _, _| TraversalAction::DoChildren(()),
        |part, states, _| {
            stack.push(part.id());
            {
                let mut attributes = states.cached_state.get::<SurfaceAttributes>();
                let current = attributes.current();
                news.looks |= !current.damage.is_empty();
                current.damage.clear();
                news.waits |= !current.frame_callbacks.is_empty();
            }
            news.asks_when |= !states.cached_state.get::<PresentationFeedbackCachedState>().current().callbacks.is_empty();
            states.data_map.insert_if_missing_threadsafe(Shown::default);
            let looks = looks_of(states);
            let mut shown = states.data_map.get::<Shown>().unwrap().0.lock().unwrap();
            news.looks |= take_attached(states) || *shown != looks;
            *shown = looks;
        },
        |_, _, _| true,
    );
    with_states(surface, |states| {
        states.data_map.insert_if_missing_threadsafe(Stacked::default);
        let mut stacked = states.data_map.get::<Stacked>().unwrap().0.lock().unwrap();
        news.looks |= *stacked != stack;
        *stacked = stack;
    });
    news
}

impl SpatilState {
    /// After a commit has done what it does: the screens it shows on are drawn, or the app gets its
    /// answer without a frame.
    pub(crate) fn follow_commit(&mut self, surface: &WlSurface) {
        let news = take_news(surface);
        let carrier = carrier_of(surface);
        let root = self.root_surface(&carrier);
        let window = self.entity_for_surface(&root.id());
        let on_show = window.is_none_or(|window| self.world.get::<&WaylandSurface>(window).is_ok_and(|s| s.visible));
        if news.looks && !on_show {
            // It waits to be placed, or was hidden: when it shows is for the jobs to say.
            self.wake("a window");
        }
        let screens: Vec<usize> = (0..self.outputs.len()).filter(|i| self.shows_on(&carrier, &root, *i)).collect();
        if news.looks || news.asks_when {
            for &index in &screens {
                self.wake_output(index, "an app drew");
            }
            if self.captures_surface(&root) && screens.is_empty() {
                self.wake_output(0, "a window that is captured");
            }
        }
        if news.waits {
            self.answer_later(&root, &screens);
        }
    }

    /// The frame that shows it answers too. Without one, the app is told at the time one would have.
    fn answer_later(&mut self, root: &WlSurface, screens: &[usize]) {
        let drawn = screens.iter().any(|i| self.outputs.get(*i).is_some_and(|slot| slot.painting.paint.due()));
        if drawn || !self.screens_answer() {
            return;
        }
        let at = match screens.iter().map(|i| self.next_refresh(*i)).min() {
            Some(at) => at,
            None => Instant::now() + self.throttle_of(root),
        };
        self.answer_apps_at(at);
    }

    /// Whether anybody is told anything: nothing goes out while every screen is off.
    pub(crate) fn screens_answer(&self) -> bool {
        self.backend.active() && self.outputs.iter().any(|slot| slot.power.on)
    }

    /// Tells the apps that no frame tells.
    pub(crate) fn answer_apps(&mut self) {
        if !self.screens_answer() {
            return;
        }
        for index in 0..self.outputs.len() {
            if !self.outputs.get(index).is_some_and(|slot| slot.painting.paint.due() && self.can_draw(index)) {
                // Half as long: those that wait are told together, so the computer wakes once for all.
                self.send_frame_callbacks(index, super::frame_callbacks::SLOW_FRAME_INTERVAL / 2);
            }
        }
        if self.someone_waits() {
            self.answer_apps_at(Instant::now() + Duration::from_millis(125));
        }
    }

    fn someone_waits(&self) -> bool {
        let mut waits = false;
        for toplevel in &self.toplevels {
            with_surface_tree_downward(
                toplevel.wl_surface(),
                (),
                |_, _, _| TraversalAction::DoChildren(()),
                |_, states, _| waits |= !states.cached_state.get::<SurfaceAttributes>().current().frame_callbacks.is_empty(),
                |_, _, _| true,
            );
        }
        waits
    }
}
