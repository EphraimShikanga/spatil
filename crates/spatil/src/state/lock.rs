//! The session lock (ext-session-lock-v1): who holds it, what each output shows, where input goes.

use std::time::Instant;

use smithay::output::Output;
use smithay::reexports::wayland_protocols::ext::session_lock::v1::server::ext_session_lock_v1::ExtSessionLockV1;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::SERIAL_COUNTER;
use smithay::wayland::session_lock::{LockSurface, SessionLocker};

use crate::handlers::compositor::tree_contains;
use crate::renderer::LockView;
use crate::state::SpatilState;
use crate::state::lock_phase::{self, LockDecision, LockPhase};

struct LockOutput {
    output: Output,
    surface: Option<LockSurface>,
    presented: bool,
}

#[derive(Default)]
pub struct SessionLock {
    pub phase: LockPhase,
    /// Held while Locking; `lock()` on it sends `locked`, dropping it sends `finished`.
    locker: Option<SessionLocker>,
    lock: Option<ExtSessionLockV1>,
    /// Every other lock object a client made (refused or replaced): an unlock_and_destroy on one
    /// of them reaches `unlock()` too, and only its death tells it apart from the owner's.
    others: Vec<ExtSessionLockV1>,
    outputs: Vec<LockOutput>,
    pre_lock_focus: Option<WlSurface>,
    last_spawn: Option<Instant>,
    respawned: bool,
    /// An unlock_and_destroy is being judged; its lock object is already gone.
    unlock_pending: bool,
    /// What `logind_lock_changed` was last told: the screen is secured (Locked or no locker).
    secured: bool,
}

impl SessionLock {
    fn surfaces(&self) -> impl Iterator<Item = &LockSurface> {
        self.outputs.iter().filter_map(|o| o.surface.as_ref())
    }
}

impl SpatilState {
    pub fn session_locked(&self) -> bool {
        self.session_lock.phase.is_locked()
    }

    /// Runs `lock_command` (the "lock" action, Super+L, the Session panel, logind Lock).
    pub fn lock_session(&mut self) {
        self.spawn_locker("lock");
    }

    /// logind's authorised Unlock: unlocks from any phase, whoever holds the lock.
    pub fn unlock_session(&mut self) {
        if !self.session_locked() {
            return;
        }
        tracing::info!("session lock: unlocked by logind");
        let phase = lock_phase::on_unlock(self.session_lock.phase, lock_phase::UnlockSource::Logind);
        self.set_lock_phase(phase);
    }

    fn spawn_locker(&mut self, why: &str) {
        let now = Instant::now();
        if !lock_phase::may_spawn_locker(self.session_lock.phase, self.session_lock.last_spawn, now) {
            tracing::debug!("session lock: not running the locker ({why}): {:?}", self.session_lock.phase);
            return;
        }
        let command = self.config.session.lock_command.trim().to_string();
        if command.is_empty() {
            tracing::warn!("session lock: lock_command is empty");
            return;
        }
        self.session_lock.last_spawn = Some(now);
        let mut cmd = crate::familiar::launch::shell_command(&command);
        match crate::children::own_group(&mut cmd).spawn() {
            Ok(child) => {
                tracing::info!("session lock: running {command:?} ({why})");
                self.children.track(&child, &command);
            }
            Err(err) => tracing::warn!("session lock: failed to run {command:?}: {err}"),
        }
    }

    pub(crate) fn begin_lock(&mut self, locker: SessionLocker) {
        let lock = locker.ext_session_lock().clone();
        let blank = self.drm.as_ref().is_some_and(|drm| !drm.is_active()) || self.screen_off();
        let (phase, decision) = lock_phase::on_lock_request(self.session_lock.phase, blank);
        self.session_lock.others.retain(|l| l.is_alive());
        if decision == LockDecision::Refuse {
            tracing::info!("session lock: refusing a second locker while one holds the session");
            self.session_lock.others.push(lock);
            return;
        }
        let was_locked = self.session_locked();
        if let Some(old) = self.session_lock.lock.replace(lock) {
            self.session_lock.others.push(old);
        }
        self.session_lock.last_spawn = None;
        if !was_locked {
            self.secure_input();
            self.session_lock.outputs =
                vec![LockOutput { output: self.output.clone(), surface: None, presented: false }];
        }
        self.session_lock.outputs.retain(|o| o.surface.as_ref().is_none_or(|s| s.alive()));
        match decision {
            LockDecision::ConfirmNow => locker.lock(),
            _ => self.session_lock.locker = Some(locker),
        }
        tracing::info!("session lock: {}", phase.as_str());
        self.set_lock_phase(phase);
    }

    /// Takes keyboard and pointer from every client and closes the HUD's grabs, before the
    /// first lock frame is drawn.
    fn secure_input(&mut self) {
        let serial = SERIAL_COUNTER.next_serial();
        let time = self.start_time.elapsed().as_millis() as u32;
        if let Some(keyboard) = self.seat.get_keyboard() {
            self.session_lock.pre_lock_focus = keyboard.current_focus();
            keyboard.unset_grab(self);
            keyboard.set_focus(self, None, serial);
        }
        if let Some(pointer) = self.seat.get_pointer() {
            pointer.unset_grab(self, serial, time);
            let location = self.pointer_location;
            pointer.motion(self, None, &smithay::input::pointer::MotionEvent { location, serial, time });
            pointer.frame(self);
        }
        self.drag = None;
        self.navigate = None;
        self.familiar.close_menu();
        self.familiar.cancel_listening();
    }

    pub(crate) fn add_lock_surface(&mut self, surface: LockSurface, wl_output: WlOutput) {
        let owner = self.session_lock.lock.as_ref().and_then(|l| l.client());
        if !self.session_locked() || owner.is_none() || owner != surface.wl_surface().client() {
            tracing::debug!("session lock: ignoring a lock surface from a client that holds no lock");
            return;
        }
        let Some(output) = Output::from_resource(&wl_output) else {
            return;
        };
        let size = lock_surface_size(&output);
        surface.with_pending_state(|state| state.size = Some(size.into()));
        let slot = self.session_lock.outputs.iter_mut().find(|o| o.output == output);
        match slot {
            Some(slot) => {
                if let Some(old) = slot.surface.replace(surface) {
                    self.wgpu_state.remove_texture(&old.wl_surface().id());
                }
            }
            None => self.session_lock.outputs.push(LockOutput { output, surface: Some(surface), presented: false }),
        }
    }

    /// Re-sends each lock surface its output's size (after an output mode change).
    pub fn configure_lock_surfaces(&self) {
        for slot in &self.session_lock.outputs {
            if let Some(surface) = &slot.surface {
                let size = lock_surface_size(&slot.output);
                surface.with_pending_state(|state| state.size = Some(size.into()));
                surface.send_configure();
            }
        }
    }

    /// The root id to texture a commit under when `surface` belongs to a lock surface.
    pub fn lock_commit_target(&mut self, surface: &WlSurface) -> Option<ObjectId> {
        let root = self
            .session_lock
            .surfaces()
            .find(|s| tree_contains(s.wl_surface(), surface))?
            .wl_surface()
            .clone();
        if let Some(keyboard) = self.seat.get_keyboard()
            && keyboard.current_focus().is_none_or(|f| !self.is_lock_surface(&f))
        {
            keyboard.set_focus(self, Some(root.clone()), SERIAL_COUNTER.next_serial());
        }
        Some(root.id())
    }

    pub fn is_lock_surface(&self, surface: &WlSurface) -> bool {
        self.session_lock.surfaces().any(|s| s.wl_surface() == surface)
    }

    pub fn lock_surfaces(&self) -> Vec<WlSurface> {
        self.session_lock.surfaces().map(|s| s.wl_surface().clone()).collect()
    }

    /// The lock surface under the pointer; every lock surface covers its whole output.
    pub fn lock_surface_under_pointer(&self) -> Option<WlSurface> {
        self.session_lock.surfaces().next().map(|s| s.wl_surface().clone())
    }

    /// A backend showed a frame drawn while locked.
    pub fn lock_frame_presented(&mut self) {
        if self.wgpu_state.last_frame.locked {
            self.lock_shown();
        }
    }

    /// Every output shows the lock, or nothing at all.
    pub fn lock_shown(&mut self) {
        for slot in &mut self.session_lock.outputs {
            slot.presented = true;
        }
        let all = self.session_lock.outputs.iter().all(|o| o.presented);
        let (phase, confirm) = lock_phase::on_presented(self.session_lock.phase, all);
        if confirm && let Some(locker) = self.session_lock.locker.take() {
            locker.lock();
            tracing::info!("session lock: locked");
        }
        self.set_lock_phase(phase);
    }

    /// smithay calls `unlock()` for ANY lock's unlock_and_destroy, even a refused one (after
    /// posting InvalidUnlock); the owner is known only once the request is done.
    pub(crate) fn request_unlock(&mut self) {
        self.session_lock.unlock_pending = true;
        let held_before = self.session_lock.lock.as_ref().is_some_and(|l| l.is_alive());
        let others_before: Vec<_> = self.session_lock.others.iter().filter(|l| l.is_alive()).map(|l| l.id()).collect();
        // Idles run after the dispatch batch's cleanup, so a killed client's objects are dead by then.
        self.loop_handle.insert_idle(move |state| {
            state.session_lock.unlock_pending = false;
            let held_after = state.session_lock.lock.as_ref().is_some_and(|l| l.is_alive());
            let another_died =
                others_before.iter().any(|id| !state.session_lock.others.iter().any(|l| &l.id() == id && l.is_alive()));
            state.session_lock.others.retain(|l| l.is_alive());
            let source = lock_phase::unlock_source(held_before, held_after, another_died);
            let phase = lock_phase::on_unlock(state.session_lock.phase, source);
            if source == lock_phase::UnlockSource::OtherLock {
                tracing::warn!("session lock: ignoring an unlock from a lock that does not hold the session");
            }
            state.set_lock_phase(phase);
        });
    }

    pub fn tick_session_lock(&mut self) {
        let mut dead = Vec::new();
        for slot in &mut self.session_lock.outputs {
            if slot.surface.as_ref().is_some_and(|s| !s.alive()) {
                dead.extend(slot.surface.take().map(|s| s.wl_surface().id()));
            }
        }
        for id in dead {
            self.wgpu_state.remove_texture(&id);
        }
        let phase = self.session_lock.phase;
        let lock_alive = self.session_lock.lock.as_ref().is_some_and(|l| l.is_alive());
        if matches!(phase, LockPhase::Locking | LockPhase::Locked) && !lock_alive && !self.session_lock.unlock_pending {
            tracing::warn!("session lock: the locker is gone; staying locked");
            self.session_lock.locker = None;
            self.session_lock.lock = None;
            self.set_lock_phase(lock_phase::on_locker_gone(phase));
            if lock_phase::auto_respawn(self.session_lock.respawned) {
                self.session_lock.respawned = true;
                self.spawn_locker("the locker died");
            }
        }
        if self.session_locked()
            && let Some(keyboard) = self.seat.get_keyboard()
            && keyboard.current_focus().is_some_and(|f| !f.is_alive())
        {
            keyboard.set_focus(self, None, SERIAL_COUNTER.next_serial());
        }
        self.wgpu_state.lock_view = self.session_locked().then(|| LockView {
            surface: self.session_lock.surfaces().next().map(|s| s.wl_surface().id()),
        });
    }

    fn set_lock_phase(&mut self, phase: LockPhase) {
        let previous = self.session_lock.phase;
        self.session_lock.phase = phase;
        if previous.is_locked() && phase == LockPhase::Unlocked {
            self.end_lock();
        }
        let secured = matches!(phase, LockPhase::Locked | LockPhase::LockedWithoutLocker);
        if secured != self.session_lock.secured {
            self.session_lock.secured = secured;
            self.logind_lock_changed(secured);
        }
    }

    fn end_lock(&mut self) {
        let mut lock = std::mem::take(&mut self.session_lock);
        self.session_lock.secured = lock.secured;
        // Lock objects outlive a session (a client can keep a refused one, or logind can unlock
        // past a live locker); each stays tracked until it dies, or the next session's judge
        // would miss it.
        let mut others = std::mem::take(&mut lock.others);
        others.extend(lock.lock.take());
        others.retain(|l| l.is_alive());
        self.session_lock.others = others;
        for surface in lock.surfaces() {
            self.wgpu_state.remove_texture(&surface.wl_surface().id());
        }
        self.wgpu_state.lock_view = None;
        let focus = lock
            .pre_lock_focus
            .filter(|s| s.is_alive())
            .or_else(|| self.toplevels.last().map(|t| t.wl_surface().clone()));
        if let Some(keyboard) = self.seat.get_keyboard() {
            keyboard.set_focus(self, focus, SERIAL_COUNTER.next_serial());
        }
        self.refresh_layer_focus();
        tracing::info!("session lock: unlocked");
    }

    pub fn session_lock_report(&self) -> serde_json::Value {
        let lock = &self.session_lock;
        let outputs: Vec<_> = lock
            .outputs
            .iter()
            .map(|slot| {
                let size = lock_surface_size(&slot.output);
                let buffer = slot.surface.as_ref().is_some_and(|s| {
                    let id = s.wl_surface().id();
                    self.wgpu_state.quads.iter().any(|(qid, _)| *qid == id)
                });
                serde_json::json!({
                    "name": slot.output.name(),
                    "size": [size.0, size.1],
                    "surface": slot.surface.is_some(),
                    "buffer": buffer,
                    "presented": slot.presented,
                })
            })
            .collect();
        let focus = self.seat.get_keyboard().and_then(|k| k.current_focus());
        let keyboard_focus = match focus {
            None => "none",
            Some(surface) if self.is_lock_surface(&surface) => "lock_surface",
            Some(_) => "other",
        };
        serde_json::json!({
            "phase": lock.phase.as_str(),
            "locked": lock.phase.is_locked(),
            "confirmed": lock.phase == LockPhase::Locked,
            "locker_alive": lock.lock.as_ref().is_some_and(|l| l.is_alive()),
            "lock_command": self.config.session.lock_command,
            "outputs": outputs,
            "keyboard_focus": keyboard_focus,
            "frame": self.wgpu_state.last_frame,
        })
    }
}

fn lock_surface_size(output: &Output) -> (u32, u32) {
    let mode = output.current_mode().map_or((1, 1), |m| (m.size.w, m.size.h));
    lock_phase::lock_surface_size(mode, output.current_scale().integer_scale())
}
