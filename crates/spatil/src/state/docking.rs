//! Docking: the lid while another screen is on, and the panel parked while it is closed.

use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use spatil_config::LidCloseDocked;
use spatil_services::logind::LogindRequest;

use crate::backend::OutputTarget;
use crate::shell::output_power::PowerCause;
use crate::shell::session::SessionCommand;
use crate::shell::sleep::lid_inhibited;
use crate::outputs::{NewOutput, Parked, is_panel};
use crate::state::SpatilState;

impl SpatilState {
    pub fn lid_close_docked_mode(&self) -> LidCloseDocked {
        self.config.session.lid_close_docked_mode().0
    }

    /// Docked, the lid is Spatil's whatever `lid_close` says. So it is during a shutdown, or the computer would
    /// fall asleep halfway.
    pub fn lid_inhibitor_wanted(&self) -> bool {
        lid_inhibited(self.lid_close_mode()) || self.outputs.docked() || self.is_closing()
    }

    /// Takes or drops logind's lid inhibitor when what it should be changed.
    pub fn sync_lid_inhibitor(&mut self) {
        let wanted = self.lid_inhibitor_wanted();
        if wanted != self.lid_inhibitor {
            self.lid_inhibitor = wanted;
            tracing::info!("lid inhibitor {}", if wanted { "taken" } else { "dropped" });
            self.logind_send(LogindRequest::LidSwitch(wanted));
        }
    }

    /// The lid closed while another screen is on: `lid_close_docked`, never `lid_close`.
    pub(crate) fn lid_closed_docked(&mut self) {
        match self.lid_close_docked_mode() {
            LidCloseDocked::DisablePanel => self.park_panel(),
            LidCloseDocked::Lock => {
                self.park_panel();
                if !self.session_locked() {
                    self.lock_session();
                }
            }
            LidCloseDocked::Suspend => self.session_command(SessionCommand::Sleep),
            LidCloseDocked::Ignore => {}
        }
    }

    /// The panel leaves the layout, kept dark until the lid opens. Never the last screen.
    pub(crate) fn park_panel(&mut self) {
        if self.outputs.parked.is_some() || !self.outputs.docked() {
            return;
        }
        let Some(name) = self.outputs.iter().find(|s| is_panel(s.name())).map(|s| s.name().to_string()) else { return };
        let mut slot = match self.detach_output(&name) {
            Ok(slot) => slot,
            Err(err) => return tracing::warn!("cannot park {name}: {err}"),
        };
        let cleared = self.park_target(&mut slot.target);
        tracing::info!("output {name} parked: the lid is closed and another screen is on");
        self.outputs.parked = Some(Parked { target_size: slot.target_size(), info: slot.info, target: slot.target });
        if !cleared {
            self.retry_parked_clear(30);
        }
        self.sync_output_heads();
    }

    /// A flip was still in flight when the panel was parked: its CRTC goes off a moment later.
    fn retry_parked_clear(&mut self, tries: u32) {
        let timer = Timer::from_duration(std::time::Duration::from_millis(16));
        let inserted = self.loop_handle.insert_source(timer, move |_, _, state: &mut SpatilState| {
            let Some(mut parked) = state.outputs.parked.take() else { return TimeoutAction::Drop };
            let cleared = state.park_target(&mut parked.target);
            state.outputs.parked = Some(parked);
            if !cleared && tries > 1 {
                state.retry_parked_clear(tries - 1);
            } else if !cleared {
                tracing::warn!("the parked panel's display could not be turned off");
            }
            TimeoutAction::Drop
        });
        if let Err(err) = inserted {
            tracing::warn!("cannot retry turning the parked panel off: {err}");
        }
    }

    /// The panel comes back as the primary.
    pub(crate) fn unpark_panel(&mut self) {
        let Some(parked) = self.outputs.parked.take() else { return };
        let Parked { info, target, target_size } = parked;
        let name = self.add_output(NewOutput { info, target, target_size });
        tracing::info!("output {name} is back in the layout");
        if let Some(index) = self.outputs.index_of(&name) {
            self.rejoin_output(index);
        }
    }

    /// After a plug or unplug: docking with the lid closed parks the panel, undocking with it
    /// closed lets `lid_close` act; the lid inhibitor follows; IPC hears.
    pub fn outputs_changed(&mut self) {
        let docked = self.outputs.docked();
        let was_docked = std::mem::replace(&mut self.outputs.was_docked, docked);
        if self.lid_closed && was_docked && !docked {
            tracing::info!("undocked with the lid closed: lid_close applies");
            self.unpark_panel();
            self.lid_closed_acts();
        } else if self.lid_closed
            && !was_docked
            && docked
            && matches!(self.lid_close_docked_mode(), LidCloseDocked::DisablePanel | LidCloseDocked::Lock)
        {
            tracing::info!("docked with the lid closed: the panel parks");
            self.park_panel();
            if self.screen_off() && self.outputs.primary().is_some_and(|p| p.power.cause == PowerCause::Lid) {
                self.set_output_power(true, PowerCause::Lid);
            }
        }
        self.sync_lid_inhibitor();
        self.broadcast_outputs();
        self.wake("the screens");
    }

    /// Once the outputs Spatil starts with are all in.
    pub fn outputs_settled(&mut self) {
        self.outputs.was_docked = self.outputs.docked();
        self.sync_lid_inhibitor();
    }

    /// Whether a parked target holds nothing on screen: false when it must be tried again.
    pub(crate) fn park_target(&mut self, target: &mut OutputTarget) -> bool {
        match target {
            OutputTarget::Drm(target) => self.park_drm(target),
            OutputTarget::Nested(target) => {
                target.show_black(&self.wgpu_state.device, &self.wgpu_state.queue);
                true
            }
            OutputTarget::Headless(_) | OutputTarget::OnRequest => true,
        }
    }

    /// Output `index` joined or came back: its first frame, or none while the screen is off.
    pub(crate) fn rejoin_output(&mut self, index: usize) {
        match self.outputs.get(index).map(|s| &s.target) {
            Some(OutputTarget::Drm(_)) => self.drm_rejoin(index),
            Some(OutputTarget::Nested(_)) => self.nested_rejoin(index),
            Some(OutputTarget::Headless(_)) => self.headless_rejoin(index),
            _ => {}
        }
    }
}
