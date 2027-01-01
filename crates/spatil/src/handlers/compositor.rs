use std::sync::Mutex;

use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_shm;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Client, DisplayHandle, Resource};
use smithay::wayland::buffer::BufferHandler;
use smithay::wayland::compositor::{
    BufferAssignment, Cacheable, CompositorClientState, CompositorHandler, CompositorState, SurfaceAttributes, SurfaceData,
    TraversalAction, add_pre_commit_hook, is_sync_subsurface, with_states, with_surface_tree_downward,
};
use smithay::backend::allocator::Buffer;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::utils::{Logical, Rectangle, Size};
use smithay::wayland::dmabuf::get_dmabuf;
use smithay::wayland::single_pixel_buffer::get_single_pixel_buffer;
use smithay::wayland::viewporter::{ViewportCachedState, ensure_viewport_valid};
use smithay::wayland::shm::{self, ShmHandler, ShmState};
use smithay::{delegate_compositor, delegate_fractional_scale, delegate_shm, delegate_single_pixel_buffer, delegate_viewporter};

use super::pieces::{Fit, Piece, changed};
use crate::scene::components::WaylandSurface;
use crate::state::SpatilState;
use crate::state::client::ClientState;
use crate::state::held_buffers::attached_buffer;
use crate::state::subsurfaces::{carrier_of, is_subsurface, note_subsurface_commit};

pub fn tree_contains(root: &WlSurface, surface: &WlSurface) -> bool {
    if root == surface {
        return true;
    }
    let mut found = false;
    with_surface_tree_downward(
        root,
        (),
        |_, _, _| TraversalAction::DoChildren(()),
        |s, _, _| {
            if s == surface {
                found = true;
            }
        },
        |_, _, _| true,
    );
    found
}

impl CompositorHandler for SpatilState {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositor_state
    }

    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        &client
            .get_data::<ClientState>()
            .expect("client has no ClientState")
            .compositor_state
    }

    fn new_surface(&mut self, surface: &WlSurface) {
        add_pre_commit_hook::<Self, _>(surface, |state, _, surface| {
            note_attached(surface);
            state.wait_for_the_drawing(surface);
        });
    }

    fn destroyed(&mut self, surface: &WlSurface) {
        self.drop_held_buffer(surface);
        self.wake("something closed");
        self.cursor_surface_destroyed(surface);
        if is_subsurface(surface) {
            self.despawn_subsurface(&surface.id());
        }
    }

    fn commit(&mut self, surface: &WlSurface) {
        self.popups.commit(surface);
        self.hold_committed_buffers(surface);
        if self.commit_cursor_surface(surface) {
            self.pointer_drew(surface);
            return;
        }
        let size = self.size_shown(surface);
        self.commit_shown(surface);
        self.picture_changed(surface);
        if self.size_shown(surface) != size {
            // Its neighbours, its dialogs and the room it has follow.
            self.wake("a window's size");
        }
        self.follow_commit(surface);
    }
}

impl SpatilState {
    fn size_shown(&self, surface: &WlSurface) -> Option<(u32, u32)> {
        let entity = self.entity_for_surface(&surface.id())?;
        self.world.get::<&WaylandSurface>(entity).ok().map(|s| s.size)
    }

    fn commit_shown(&mut self, surface: &WlSurface) {
        if is_subsurface(surface) {
            note_subsurface_commit(surface);
            // A synchronized subsurface's state waits for its parent's commit.
            if !is_sync_subsurface(surface) {
                self.apply_subsurfaces(&carrier_of(surface), surface);
            }
            return;
        }
        self.commit_root(surface);
        self.apply_subsurfaces(surface, surface);
    }

    fn commit_root(&mut self, surface: &WlSurface) {
        let lock_target = self.lock_commit_target(surface);
        let mut target_toplevel = None;
        for toplevel in &self.toplevels {
            if tree_contains(toplevel.wl_surface(), surface) {
                target_toplevel = Some(toplevel.clone());
                break;
            }
        }

        let popup_root = match (&target_toplevel, &lock_target) {
            (None, None) => self.popup_render_root(surface),
            _ => None,
        };

        let layer_target = match (&target_toplevel, &popup_root, &lock_target) {
            (None, None, None) => self.layer_commit_target(surface).or_else(|| self.ime_commit_target(surface)),
            (None, None, Some(lock)) => Some(lock.clone()),
            _ => None,
        };

        let is_toplevel = target_toplevel
            .as_ref()
            .map(|t| t.wl_surface() == surface)
            .unwrap_or(false);
        tracing::trace!(surface_id = ?surface.id(), is_toplevel, "Received a buffer commit!");

        let target_surface_id = match (&target_toplevel, &popup_root, &layer_target) {
            (Some(toplevel), _, _) => toplevel.wl_surface().id(),
            (None, Some(popup), _) => popup.id(),
            (None, None, Some(layer)) => layer.clone(),
            (None, None, None) => return,
        };

        let has_buffer = with_states(surface, |states| {
            // `Removed` is no buffer: a first commit may attach nothing in so many words.
            let assigned = matches!(
                states.cached_state.get::<SurfaceAttributes>().current().buffer,
                Some(BufferAssignment::NewBuffer(_))
            );
            assigned || attached_buffer(states).is_some()
        });

        // xdg-shell handshake enforcement: a toplevel client must not attach a
        // buffer until it has acked the initial configure. If it commits pixels
        // early, `ensure_configured` posts a fatal `NotConstructed` protocol error
        // and the client is disconnected. We only check on commits that actually
        // attach a buffer — the initial bufferless commit that kicks off the
        // handshake is legal and must be allowed through.
        if has_buffer {
            if is_toplevel
                && let Some(toplevel) = &target_toplevel
                && !toplevel.ensure_configured()
            {
                return;
            }
        } else {
            // No buffer attached this commit -- nothing to import yet.
            if let Some(toplevel) = target_toplevel.filter(|t| is_toplevel && !t.is_initial_configure_sent()) {
                self.begin_toplevel(&toplevel);
            }
            return;
        }

        if let Some(popup) = &popup_root {
            let root = self.root_surface(popup);
            self.refresh_popup_offsets(&root);
        } else if layer_target.is_none()
            && let Some(window_id) = self.mark_committed(&target_surface_id)
        {
            self.list_toplevel(&target_surface_id);
            self.broadcast_event(&spatil_ipc::SpatilEvent::new("window_committed", window_id));
        }

        self.import_surface_buffer(surface, &target_surface_id);
    }

    /// Puts the surface's current buffer on `target`'s quad, then applies its size and crop.
    pub(crate) fn import_surface_buffer(&mut self, surface: &WlSurface, target_surface_id: &ObjectId) {
        let target_surface_id = target_surface_id.clone();
        let (buffer, buffer_scale) = with_states(surface, |states| {
            let buffer = attached_buffer(states);
            (buffer, states.cached_state.get::<SurfaceAttributes>().current().buffer_scale)
        });
        let Some(buffer) = buffer else {
            return;
        };
        let Some(buffer_size) = buffer_size(&buffer) else {
            return;
        };
        let logical = logical_buffer(buffer_size, buffer_scale);
        let viewport = with_states(surface, |states| {
            ensure_viewport_valid(states, (logical.0 as i32, logical.1 as i32).into())
                .then(|| *states.cached_state.get::<ViewportCachedState>().current())
        });
        let Some(viewport) = viewport else {
            return;
        };
        let (crop, size) = surface_view(viewport.src, viewport.dst, logical);

        if let Ok(pixel) = get_single_pixel_buffer(&buffer) {
            let [r, g, b, a] = pixel.rgba8888();
            with_states(surface, forget_copied);
            self.wgpu_state.upload_shm_texture(target_surface_id.clone(), 1, 1, 4, &[b, g, r, a], pixel.has_alpha());
            self.apply_surface_view(&target_surface_id, crop, size);
            return;
        }

        // Hardware path: dmabuf-backed buffers were already imported
        // (zero-copy) at buffer-creation time in `dmabuf_imported`; a commit
        // just attaches the cached texture to the committing surface's quad.
        if get_dmabuf(&buffer).is_ok() {
            with_states(surface, forget_copied);
            if !self
                .wgpu_state
                .attach_dmabuf_texture(target_surface_id.clone(), &buffer.id())
            {
                tracing::warn!(surface_id = ?surface.id(), buffer_id = ?buffer.id(), "commit with a dmabuf buffer that was never imported");
            } else {
                self.apply_surface_view(&target_surface_id, crop, size);
                self.commit_stats.record_dmabuf_commit();
                tracing::trace!(surface_id = ?surface.id(), buffer_id = ?buffer.id(), "attached imported dmabuf texture");
            }
            return;
        }

        if self.wgpu_state.has_quad(&target_surface_id) && with_states(surface, |states| already_copied(states, &buffer)) {
            self.apply_surface_view(&target_surface_id, crop, size);
            return;
        }

        let fit = with_states(surface, |states| fit_of(states, buffer_size));
        let pieces = with_states(surface, |states| pieces_to_copy(states, &fit)).filter(|_| surface.id() == target_surface_id);
        let started = std::time::Instant::now();
        let gpu = &mut self.wgpu_state;
        let id = target_surface_id.clone();
        let copied = shm::with_buffer_contents(&buffer, |ptr, len, data| {
            if !matches!(
                data.format,
                wl_shm::Format::Argb8888 | wl_shm::Format::Xrgb8888
            ) {
                return Err("its format isn't one we read");
            }
            // `ptr`/`len` describe the WHOLE mapped SHM pool, not just this
            // buffer -- clients commonly double-buffer inside one pool, so the
            // active buffer's pixels start at `data.offset`, not byte 0.
            let offset = data.offset as usize;
            let required = data.stride as usize * data.height as usize;
            if offset + required > len || data.stride < data.width * 4 {
                return Err("it is larger than its memory");
            }
            // SAFETY: `ptr` is valid for `len` bytes for the duration of this
            // closure, per `with_buffer_contents`'s contract; `offset + required`
            // was just bounds-checked against `len` above.
            let bytes = unsafe { std::slice::from_raw_parts(ptr.add(offset), required) };
            let (size, alpha) = ((data.width as u32, data.height as u32), data.format == wl_shm::Format::Argb8888);
            Ok(gpu.copy_picture(id, size, data.stride as u32, bytes, alpha, pieces.as_deref()))
        });

        match copied {
            Ok(Ok((bytes, partial))) => {
                self.commit_stats.record_shm_upload(started.elapsed(), bytes, partial);
                with_states(surface, |states| note_copied(states, &buffer, fit));
                self.apply_surface_view(&target_surface_id, crop, size);
            }
            Ok(Err(why)) => {
                with_states(surface, forget_copied);
                tracing::warn!("an app's picture was left out: {why}");
            }
            Err(err) => {
                with_states(surface, forget_copied);
                tracing::warn!("failed to access SHM buffer contents: {err}");
            }
        }
    }

    /// The surface's crop and its size on screen, then everything that follows a new size.
    fn apply_surface_view(&mut self, id: &ObjectId, crop: [f32; 4], size: (u32, u32)) {
        self.wgpu_state.set_quad_crop(id, crop);
        self.set_window_size(id, size.0, size.1);
        self.anchor_resized_window(id);
    }
}

/// What a surface's texture has of its buffers.
#[derive(Default)]
struct Copied(Mutex<LastCopy>);

#[derive(Default)]
struct LastCopy {
    buffer: Option<ObjectId>,
    /// None: the next copy is of everything.
    fit: Option<Fit>,
    /// What the commit being handled drew is in the texture.
    took: bool,
    /// As last committed, whether or not it was ever copied.
    committed: Option<Fit>,
}

fn last_copy(states: &SurfaceData) -> std::sync::MutexGuard<'_, LastCopy> {
    states.data_map.insert_if_missing_threadsafe(Copied::default);
    states.data_map.get::<Copied>().unwrap().0.lock().unwrap()
}

/// An app attached a buffer, perhaps the one it shows already, since its last picture was copied.
/// Some say no more than that when they have drawn. Kept with the commit, which may have to wait.
#[derive(Default)]
struct Attached(bool);

impl Cacheable for Attached {
    fn commit(&mut self, _: &DisplayHandle) -> Self {
        std::mem::take(self)
    }

    fn merge_into(self, into: &mut Self, _: &DisplayHandle) {
        into.0 |= self.0;
    }
}

fn note_attached(surface: &WlSurface) {
    with_states(surface, |states| {
        let (attached, scale, transform) = {
            let mut attributes = states.cached_state.get::<SurfaceAttributes>();
            let pending = attributes.pending();
            let attached = match &pending.buffer {
                Some(BufferAssignment::NewBuffer(buffer)) => Some(buffer.clone()),
                _ => None,
            };
            (attached, pending.buffer_scale, pending.buffer_transform.into())
        };
        let Some(buffer) = attached else { return };
        states.cached_state.get::<Attached>().pending().0 = true;
        let viewport = *states.cached_state.get::<ViewportCachedState>().pending();
        let fit = buffer_size(&buffer).map(|size| Fit { buffer: size, scale, transform, crop: viewport.src, size: viewport.dst });
        let mut last = last_copy(states);
        // A part that waits for its window may change twice before it shows: its damage is then in
        // pixels of two kinds.
        if last.committed != fit {
            last.fit = None;
        }
        last.committed = fit;
    });
}

/// Whether it did since this was last asked.
pub(crate) fn take_attached(states: &SurfaceData) -> bool {
    std::mem::take(&mut states.cached_state.get::<Attached>().current().0)
}

fn note_copied(states: &SurfaceData, buffer: &WlBuffer, fit: Fit) {
    let mut last = last_copy(states);
    (last.buffer, last.fit, last.took) = (Some(buffer.id()), Some(fit), true);
}

/// The texture isn't what the next damage is against.
fn forget_copied(states: &SurfaceData) {
    let mut last = last_copy(states);
    (last.buffer, last.fit) = (None, None);
}

/// After a commit, before its damage is dropped: what isn't in the texture by now never will be.
pub(crate) fn settle_copy(states: &SurfaceData, drew: bool) {
    let mut last = last_copy(states);
    if !std::mem::take(&mut last.took) && drew {
        last.fit = None;
    }
}

fn fit_of(states: &SurfaceData, buffer: (u32, u32)) -> Fit {
    let (scale, transform) = {
        let mut attributes = states.cached_state.get::<SurfaceAttributes>();
        let current = attributes.current();
        (current.buffer_scale, current.buffer_transform.into())
    };
    let viewport = *states.cached_state.get::<ViewportCachedState>().current();
    Fit { buffer, scale, transform, crop: viewport.src, size: viewport.dst }
}

/// None: all of it.
fn pieces_to_copy(states: &SurfaceData, fit: &Fit) -> Option<Vec<Piece>> {
    if last_copy(states).fit.as_ref() != Some(fit) {
        return None;
    }
    changed(&states.cached_state.get::<SurfaceAttributes>().current().damage, fit)
}

/// Whether the commit brought no buffer and no damage.
fn already_copied(states: &SurfaceData, buffer: &WlBuffer) -> bool {
    let attached = states.cached_state.get::<Attached>().current().0;
    !attached
        && states.cached_state.get::<SurfaceAttributes>().current().damage.is_empty()
        && last_copy(states).buffer.as_ref() == Some(&buffer.id())
}

pub(crate) fn buffer_size(buffer: &WlBuffer) -> Option<(u32, u32)> {
    if get_single_pixel_buffer(buffer).is_ok() {
        return Some((1, 1));
    }
    if let Ok(dmabuf) = get_dmabuf(buffer) {
        return Some((dmabuf.width(), dmabuf.height()));
    }
    shm::with_buffer_contents(buffer, |_, _, data| (data.width as u32, data.height as u32)).ok()
}

/// The buffer's size in surface units: its pixels over `wl_surface.set_buffer_scale`.
pub fn logical_buffer(buffer: (u32, u32), buffer_scale: i32) -> (u32, u32) {
    let k = buffer_scale.max(1) as u32;
    ((buffer.0 / k).max(1), (buffer.1 / k).max(1))
}

/// A viewport's source crop as a fraction of the buffer, and the surface's size: the
/// destination, else the source's size, else the buffer's; all in surface units.
pub fn surface_view(
    src: Option<Rectangle<f64, Logical>>,
    dst: Option<Size<i32, Logical>>,
    buffer: (u32, u32),
) -> ([f32; 4], (u32, u32)) {
    let (bw, bh) = (buffer.0.max(1) as f64, buffer.1.max(1) as f64);
    let crop = src.map_or([0.0, 0.0, 1.0, 1.0], |src| {
        [
            (src.loc.x / bw) as f32,
            (src.loc.y / bh) as f32,
            (src.size.w / bw) as f32,
            (src.size.h / bh) as f32,
        ]
    });
    let size = match (dst, src) {
        (Some(dst), _) => (dst.w.max(1) as u32, dst.h.max(1) as u32),
        (None, Some(src)) => ((src.size.w.round() as u32).max(1), (src.size.h.round() as u32).max(1)),
        (None, None) => buffer,
    };
    (crop, size)
}

impl BufferHandler for SpatilState {
    fn buffer_destroyed(&mut self, buffer: &WlBuffer) {
        // Release any zero-copy texture imported from this buffer. A quad
        // still displaying it holds its own clone (wgpu refcounts internally),
        // so this only drops our cache entry, but without it we'd leak one
        // GPU texture per destroyed dmabuf buffer.
        self.wgpu_state.remove_dmabuf_texture(&buffer.id());
        self.capture.orders.forget_buffer(&buffer.id());
        self.forget_framed(&buffer.id());
    }
}

impl ShmHandler for SpatilState {
    fn shm_state(&self) -> &ShmState {
        &self.shm_state
    }
}

delegate_compositor!(SpatilState);
delegate_shm!(SpatilState);

use smithay::wayland::output::OutputHandler;
impl OutputHandler for SpatilState {}
smithay::delegate_output!(SpatilState);

delegate_viewporter!(SpatilState);
delegate_fractional_scale!(SpatilState);

impl smithay::wayland::fractional_scale::FractionalScaleHandler for SpatilState {
    fn new_fractional_scale(&mut self, surface: WlSurface) {
        let shown = with_states(&surface, |data| smithay::desktop::utils::surface_primary_scanout_output(&surface, data));
        if let Some(output) = shown.or_else(|| self.output_under_pointer()) {
            crate::state::frame_callbacks::prefer_output(&surface, &output);
        }
    }
}
delegate_single_pixel_buffer!(SpatilState);
smithay::delegate_presentation!(SpatilState);

#[cfg(test)]
#[path = "../tests/handlers/compositor.rs"]
mod tests;
