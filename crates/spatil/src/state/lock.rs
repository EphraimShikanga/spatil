//! The session lock (ext-session-lock-v1): who holds it, what each output shows, where input goes.

use std::time::Instant;

use smithay::output::Output;
use smithay::reexports::wayland_protocols::ext::session_lock::v1::server::ext_session_lock_v1::ExtSessionLockV1;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, SERIAL_COUNTER};
use smithay::wayland::session_lock::{LockSurface, SessionLocker};

use crate::children::ChildId;
use crate::handlers::compositor::tree_contains;
use crate::outputs::LockSlot;
use crate::state::SpatilState;
use crate::state::lock_phase::{self, LockDecision, LockPhase, Outcome, STUCK_AFTER, Starting};

/// A lock screen Spatil has run that hasn't locked yet.
struct Started {
    at: Instant,
    /// None if it was gone at once.
    child: Option<ChildId>,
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
    pre_lock_focus: Option<WlSurface>,
    starting: Option<Started>,
    /// The process behind the lock, when Spatil started it.
    holder: Option<ChildId>,
    respawned: bool,
    /// An unlock_and_destroy is being judged; its lock object is already gone.
    unlock_pending: bool,
    /// What `logind_lock_changed` was last told: the screen is secured (Locked or no locker).
    secured: bool,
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
        if !lock_phase::may_spawn_locker(self.session_lock.phase, self.starting_locker()) {
            tracing::debug!("session lock: not running the locker ({why}): {:?}", self.session_lock.phase);
            return;
        }
        let command = self.config.session.lock_command.trim().to_string();
        if command.is_empty() {
            tracing::warn!("session lock: lock_command is empty");
            return;
        }
        let mut cmd = crate::shell::launch::shell_command(&command);
        match crate::shell::launch::start(crate::children::own_group(&mut cmd)) {
            Ok(child) => {
                tracing::info!("session lock: running {command:?} ({why})");
                self.drop_drawer();
                self.drop_password();
                let child = self.children.track(&child, &command);
                self.session_lock.starting = Some(Started { at: Instant::now(), child });
            }
            Err(err) => tracing::warn!("session lock: failed to run {command:?}: {err}"),
        }
    }

    /// A lock screen was started and hasn't locked yet.
    pub(crate) fn locker_starts(&self) -> bool {
        self.session_lock.starting.is_some()
    }

    fn starting_locker(&self) -> Option<Starting> {
        let started = self.session_lock.starting.as_ref()?;
        let running = started.child.is_some_and(|id| self.children.is_running(id));
        Some(Starting { waited: started.at.elapsed(), running })
    }

    /// The lock screen Spatil ran either locks, or is replaced when it hangs, or is given up on
    /// when it exits.
    pub fn watch_starting_locker(&mut self) {
        let Some(starting) = self.starting_locker() else { return };
        let phase = self.session_lock.phase;
        if matches!(phase, LockPhase::Locking | LockPhase::Locked) {
            self.session_lock.starting = None;
            return;
        }
        let outcome = starting.outcome();
        if outcome == Outcome::Waiting {
            return;
        }
        let child = self.session_lock.starting.take().and_then(|s| s.child);
        // A lock screen that can't lock must not keep you out of a session that isn't locked.
        if phase == LockPhase::Covered {
            self.set_lock_phase(LockPhase::Unlocked);
        }
        let left = if phase.is_held() { "stays locked" } else { "is NOT locked" };
        if outcome == Outcome::Stuck {
            tracing::warn!("session lock: the lock screen has not locked after {STUCK_AFTER:?}; ending it and running another");
            if let Some(id) = child {
                self.children.kill(id);
            }
            self.spawn_locker("the last one was stuck");
        } else {
            tracing::warn!("session lock: {:?} ended without locking; the session {left}", self.config.session.lock_command);
        }
    }

    /// Before the first frame back in front: with a lock screen still starting, the desktop
    /// stays hidden until it locks or fails.
    pub(crate) fn cover_until_locked(&mut self) {
        if self.session_locked() || self.session_lock.starting.is_none() {
            return;
        }
        self.secure_input();
        for slot in self.outputs.iter_mut() {
            slot.lock = LockSlot::default();
        }
        self.set_lock_phase(LockPhase::Covered);
    }

    pub(crate) fn begin_lock(&mut self, locker: SessionLocker) {
        let lock = locker.ext_session_lock().clone();
        let blank = !self.backend.active() || self.screen_off();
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
        self.session_lock.holder = self.session_lock.starting.take().and_then(|s| s.child);
        if !was_locked {
            self.secure_input();
            for slot in self.outputs.iter_mut() {
                slot.lock = LockSlot::default();
            }
        }
        for slot in self.outputs.iter_mut() {
            if slot.lock.surface.as_ref().is_some_and(|s| !s.alive()) {
                slot.lock.surface = None;
            }
        }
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
        self.stop_travelling();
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
        self.cancel_drag();
        self.finish_renaming(false);
        self.shell.close_menu();
        self.shell.cancel_listening();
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
        let Some(slot) = self.outputs.by_output_mut(&output) else { return };
        if let Some(old) = slot.lock.surface.replace(surface) {
            self.wgpu_state.remove_texture(&old.wl_surface().id());
        }
    }

    /// Re-sends each lock surface its output's size (after an output mode change).
    pub fn configure_lock_surfaces(&self) {
        for slot in self.outputs.iter() {
            if let Some(surface) = &slot.lock.surface {
                let size = lock_surface_size(&slot.output);
                surface.with_pending_state(|state| state.size = Some(size.into()));
                surface.send_configure();
            }
        }
    }

    /// The root id to texture a commit under when `surface` belongs to a lock surface.
    pub fn lock_commit_target(&mut self, surface: &WlSurface) -> Option<ObjectId> {
        let root = self
            .lock_surface_list()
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

    fn lock_surface_list(&self) -> impl Iterator<Item = &LockSurface> {
        self.outputs.iter().filter_map(|s| s.lock.surface.as_ref())
    }

    pub fn is_lock_surface(&self, surface: &WlSurface) -> bool {
        self.lock_surface_list().any(|s| s.wl_surface() == surface)
    }

    pub fn lock_surfaces(&self) -> Vec<WlSurface> {
        self.lock_surface_list().map(|s| s.wl_surface().clone()).collect()
    }

    /// The lock surface of the output under the pointer, with that output's origin: every lock
    /// surface covers its whole output.
    pub fn lock_surface_under_pointer(&self) -> Option<(WlSurface, Point<f64, Logical>)> {
        self.lock_surface_at(self.pointer_location)
    }

    pub fn lock_surface_at(&self, point: Point<f64, Logical>) -> Option<(WlSurface, Point<f64, Logical>)> {
        let slot = self.outputs.at(point)?;
        let surface = slot.lock.surface.as_ref()?;
        Some((surface.wl_surface().clone(), slot.position.to_f64()))
    }

    /// Output `index` showed a frame; it counts if it was drawn locked.
    pub fn lock_frame_presented(&mut self, index: usize) {
        if self.outputs.get(index).is_some_and(|s| s.last_frame.locked) {
            self.lock_shown(Some(index));
        }
    }

    /// An output shows the lock (`None`: every output, as when nothing is on screen at all).
    pub fn lock_shown(&mut self, index: Option<usize>) {
        for (i, slot) in self.outputs.iter_mut().enumerate() {
            if index.is_none_or(|index| index == i) {
                slot.lock.presented = true;
            }
        }
        let all = self.outputs.iter().all(|s| s.lock.presented);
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
        for slot in self.outputs.iter_mut() {
            if slot.lock.surface.as_ref().is_some_and(|s| !s.alive()) {
                dead.extend(slot.lock.surface.take().map(|s| s.wl_surface().id()));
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
            if let Some(id) = self.session_lock.holder.take() {
                self.children.kill(id);
            }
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
    }

    fn set_lock_phase(&mut self, phase: LockPhase) {
        let previous = self.session_lock.phase;
        self.session_lock.phase = phase;
        if previous != phase {
            // Each frame that shows the lock comes by here.
            self.wake("the lock");
        }
        if previous.is_locked() && phase == LockPhase::Unlocked {
            self.end_lock();
        }
        if previous.is_locked() != phase.is_locked() {
            self.recording_locked(phase.is_locked());
            self.close_to_questions();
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
        let mut ended = Vec::new();
        for slot in self.outputs.iter_mut() {
            ended.extend(std::mem::take(&mut slot.lock).surface.map(|s| s.wl_surface().id()));
        }
        for id in ended {
            self.wgpu_state.remove_texture(&id);
        }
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
        let outputs: Vec<_> = self
            .outputs
            .iter()
            .map(|slot| {
                let size = lock_surface_size(&slot.output);
                let buffer = slot.lock.surface.as_ref().is_some_and(|s| {
                    let id = s.wl_surface().id();
                    self.wgpu_state.quads.iter().any(|(qid, _)| *qid == id)
                });
                serde_json::json!({
                    "name": slot.output.name(),
                    "size": [size.0, size.1],
                    "surface": slot.lock.surface.is_some(),
                    "buffer": buffer,
                    "presented": slot.lock.presented,
                    "frame": slot.last_frame,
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
            "starting": lock.starting.is_some(),
            "locker_alive": lock.lock.as_ref().is_some_and(|l| l.is_alive()),
            "lock_command": self.config.session.lock_command,
            "outputs": outputs,
            "keyboard_focus": keyboard_focus,
            "frame": self.outputs.primary().map(|s| s.last_frame).unwrap_or_default(),
        })
    }
}

fn lock_surface_size(output: &Output) -> (u32, u32) {
    let mode = output.current_mode().map_or((1, 1).into(), |m| output.current_transform().transform_size(m.size));
    let mode = (mode.w, mode.h);
    lock_phase::lock_surface_size(mode, output.current_scale().fractional_scale())
}
