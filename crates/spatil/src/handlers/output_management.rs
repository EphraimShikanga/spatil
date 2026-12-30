//! zwlr_output_management_v1: tools such as wlr-randr, kanshi and wdisplays reading and changing the outputs.

use smithay::output::Mode;
use smithay::reexports::wayland_protocols_wlr::output_management::v1::server::{
    zwlr_output_configuration_head_v1::{self, ZwlrOutputConfigurationHeadV1},
    zwlr_output_configuration_v1::{self, ZwlrOutputConfigurationV1},
    zwlr_output_head_v1::{self, AdaptiveSyncState, ZwlrOutputHeadV1},
    zwlr_output_manager_v1::{self, ZwlrOutputManagerV1},
    zwlr_output_mode_v1::{self, ZwlrOutputModeV1},
};
use smithay::reexports::wayland_server::backend::{ClientId, ObjectId};
use smithay::reexports::wayland_server::protocol::wl_output;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, WEnum,
};
use smithay::utils::Transform;

use crate::state::SpatilState;

const VERSION: u32 = 4;

/// What a tool sees of one output: a head.
#[derive(Debug, Clone, PartialEq)]
pub struct HeadState {
    pub name: String,
    pub description: String,
    pub size_mm: (i32, i32),
    pub make: String,
    pub model: String,
    pub serial: Option<String>,
    pub modes: Vec<Mode>,
    pub preferred: Option<Mode>,
    pub enabled: bool,
    pub current: Mode,
    pub position: (i32, i32),
    pub transform: Transform,
    pub scale: f64,
}

struct HeadObject {
    head: ZwlrOutputHeadV1,
    state: HeadState,
    modes: Vec<(ZwlrOutputModeV1, Mode)>,
}

struct ManagerObject {
    manager: ZwlrOutputManagerV1,
    heads: Vec<HeadObject>,
}

/// What a configuration asks of one head; `None` in `PendingConfig::heads` disables it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HeadChange {
    pub mode: Option<WantedMode>,
    pub position: Option<(i32, i32)>,
    pub transform: Option<Transform>,
    pub scale: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WantedMode {
    Listed(Mode),
    /// Width, height and refresh in mHz (0: any).
    Custom(i32, i32, i32),
}

struct PendingConfig {
    config: ZwlrOutputConfigurationV1,
    serial: u32,
    heads: Vec<(String, Option<HeadChange>)>,
    used: bool,
}

#[derive(Default)]
pub struct OutputManagementState {
    managers: Vec<ManagerObject>,
    configs: Vec<PendingConfig>,
    serial: u32,
    last: Vec<HeadState>,
}

impl OutputManagementState {
    pub fn new(display_handle: &DisplayHandle) -> Self {
        display_handle.create_global::<SpatilState, ZwlrOutputManagerV1, ()>(VERSION, ());
        Self::default()
    }

    fn head_name(&self, head: &ZwlrOutputHeadV1) -> Option<String> {
        self.managers.iter().flat_map(|m| &m.heads).find(|h| &h.head == head).map(|h| h.state.name.clone())
    }

    fn config_mut(&mut self, config: &ObjectId) -> Option<&mut PendingConfig> {
        self.configs.iter_mut().find(|c| &c.config.id() == config)
    }
}

/// Tells one head the parts of `now` that differ from `before` (everything when `before` is
/// None); true when it sent anything.
fn send_head(dh: &DisplayHandle, client: &Client, obj: &mut HeadObject, now: &HeadState, before: Option<&HeadState>) -> bool {
    let head = &obj.head;
    let version = head.version();
    let mut sent = false;
    if before.is_none() {
        head.name(now.name.clone());
        head.description(now.description.clone());
        if now.size_mm.0 > 0 && now.size_mm.1 > 0 {
            head.physical_size(now.size_mm.0, now.size_mm.1);
        }
        if version >= 2 {
            head.make(now.make.clone());
            head.model(now.model.clone());
            if let Some(serial) = &now.serial {
                head.serial_number(serial.clone());
            }
        }
        sent = true;
    }
    if before.is_none_or(|b| b.modes != now.modes || b.preferred != now.preferred) {
        for (mode, _) in obj.modes.drain(..) {
            mode.finished();
        }
        for m in &now.modes {
            let Ok(mode) = client.create_resource::<ZwlrOutputModeV1, Mode, SpatilState>(dh, version, *m) else { continue };
            head.mode(&mode);
            mode.size(m.size.w, m.size.h);
            if m.refresh > 0 {
                mode.refresh(m.refresh);
            }
            if now.preferred == Some(*m) {
                mode.preferred();
            }
            obj.modes.push((mode, *m));
        }
        sent = true;
    }
    if before.is_none_or(|b| b.enabled != now.enabled) {
        head.enabled(now.enabled as i32);
        sent = true;
    }
    if now.enabled {
        let newly = before.is_none_or(|b| !b.enabled || b.modes != now.modes);
        if (newly || before.is_some_and(|b| b.current != now.current))
            && let Some((mode, _)) = obj.modes.iter().find(|(_, m)| *m == now.current)
        {
            head.current_mode(mode);
            sent = true;
        }
        if newly || before.is_some_and(|b| b.position != now.position) {
            head.position(now.position.0, now.position.1);
            sent = true;
        }
        if newly || before.is_some_and(|b| b.transform != now.transform) {
            head.transform(wl_output::Transform::from(now.transform));
            sent = true;
        }
        if newly || before.is_some_and(|b| b.scale != now.scale) {
            head.scale(now.scale);
            sent = true;
        }
        if version >= 4 && newly {
            head.adaptive_sync(AdaptiveSyncState::Disabled);
        }
    }
    obj.state = now.clone();
    sent
}

fn describe(info: &crate::output::OutputInfo) -> String {
    format!("{} {} ({})", info.make, info.model, info.name)
}

fn finish_head(obj: HeadObject) {
    for (mode, _) in obj.modes {
        mode.finished();
    }
    obj.head.finished();
}

impl SpatilState {
    /// Every output a tool can configure: those in the layout, the disabled ones and the
    /// parked panel.
    pub fn head_states(&self) -> Vec<HeadState> {
        let mut heads: Vec<HeadState> = self
            .outputs
            .iter()
            .map(|slot| {
                let info = &slot.info;
                let description = describe(info);
                HeadState {
                    name: info.name.clone(),
                    description,
                    size_mm: info.size_mm,
                    make: info.make.clone(),
                    model: info.model.clone(),
                    serial: info.serial.clone(),
                    modes: info.modes.clone(),
                    preferred: info.preferred,
                    enabled: true,
                    current: info.current,
                    position: (slot.position.x, slot.position.y),
                    transform: slot.transform,
                    scale: slot.requested_scale,
                }
            })
            .collect();
        let off = self.outputs.disabled.iter().chain(self.outputs.parked.as_ref());
        for parked in off {
            let info = &parked.info;
            let description = describe(info);
            let applied = self.applied(info);
            heads.push(HeadState {
                name: info.name.clone(),
                description,
                size_mm: info.size_mm,
                make: info.make.clone(),
                model: info.model.clone(),
                serial: info.serial.clone(),
                modes: info.modes.clone(),
                preferred: info.preferred,
                enabled: false,
                current: info.current,
                position: applied.position.map_or((0, 0), |p| (p.x, p.y)),
                transform: applied.transform,
                scale: applied.scale,
            });
        }
        heads
    }

    /// Brings every bound manager up to date and sends `done` where anything changed.
    pub fn sync_output_heads(&mut self) {
        let now = self.head_states();
        let state = &mut self.output_management_state;
        if now != state.last {
            state.serial = state.serial.wrapping_add(1);
            state.last = now.clone();
        }
        let serial = state.serial;
        let dh = self.display_handle.clone();
        for manager in &mut state.managers {
            let Some(client) = manager.manager.client() else { continue };
            let mut sent = false;
            let (kept, gone): (Vec<HeadObject>, Vec<HeadObject>) =
                manager.heads.drain(..).partition(|h| now.iter().any(|n| n.name == h.state.name));
            for obj in gone {
                finish_head(obj);
                sent = true;
            }
            manager.heads = kept;
            for head in &now {
                match manager.heads.iter_mut().find(|h| h.state.name == head.name) {
                    Some(obj) => {
                        let before = obj.state.clone();
                        sent |= send_head(&dh, &client, obj, head, Some(&before));
                    }
                    None => {
                        let version = manager.manager.version();
                        let Ok(resource) = client.create_resource::<ZwlrOutputHeadV1, (), SpatilState>(&dh, version, ()) else { continue };
                        manager.manager.head(&resource);
                        let mut obj = HeadObject { head: resource, state: head.clone(), modes: Vec::new() };
                        send_head(&dh, &client, &mut obj, head, None);
                        manager.heads.push(obj);
                        sent = true;
                    }
                }
            }
            if sent {
                manager.manager.done(serial);
            }
        }
    }

    /// Checks a configuration against the outputs as they are; `Err` says why it fails.
    pub fn check_head_config(&self, heads: &[(String, Option<HeadChange>)]) -> Result<(), String> {
        if !heads.iter().any(|(_, change)| change.is_some()) {
            return Err("every output disabled".into());
        }
        for (name, change) in heads {
            let Some(want) = change.as_ref().and_then(|c| c.mode) else { continue };
            self.resolve_head_mode(name, want).ok_or_else(|| format!("{name} cannot run that mode"))?;
        }
        Ok(())
    }

    /// The listed mode a wanted mode comes to, if the output can run it.
    fn resolve_head_mode(&self, name: &str, want: WantedMode) -> Option<Mode> {
        let head = self.output_management_state.last.iter().find(|h| h.name == name)?;
        let mode = match want {
            WantedMode::Listed(mode) => head.modes.contains(&mode).then_some(mode)?,
            WantedMode::Custom(w, h, refresh) => *head
                .modes
                .iter()
                .filter(|m| m.size.w == w && m.size.h == h)
                .min_by_key(|m| if refresh > 0 { (m.refresh - refresh).abs() } else { 0 })?,
        };
        // Nested, the window is the mode: only the one it has.
        (self.backend.native() || mode == head.current).then_some(mode)
    }

    /// Applies a configuration that `check_head_config` passed: outputs turned on first, so
    /// there is never none, then each one's mode, place, turn and scale, then those turned off.
    pub fn apply_head_config(&mut self, heads: Vec<(String, Option<HeadChange>)>) {
        for (name, change) in &heads {
            if change.is_none() || self.outputs.by_name(name).is_some() {
                continue;
            }
            if self.outputs.parked.as_ref().is_some_and(|p| &p.info.name == name) {
                self.unpark_panel();
            } else {
                self.enable_output(name);
            }
        }
        for (name, change) in &heads {
            let Some(change) = change else { continue };
            if let Some(transform) = change.transform {
                self.set_output_transform(name, transform);
            }
            let mode = change.mode.and_then(|want| self.resolve_head_mode(name, want));
            if let Some(scale) = change.scale {
                self.set_output_scale(name, scale);
            }
            if let Some(slot) = self.outputs.by_name_mut(name)
                && let Some((x, y)) = change.position
            {
                slot.wanted_position = Some((x, y).into());
            }
            if let Some(mode) = mode {
                self.request_mode_for(name, mode);
            }
        }
        for (name, change) in &heads {
            if change.is_none() && self.outputs.by_name(name).is_some() {
                self.disable_output(name);
            }
        }
        self.outputs_rearranged();
        self.broadcast_outputs();
    }
}

impl GlobalDispatch<ZwlrOutputManagerV1, ()> for SpatilState {
    fn bind(
        state: &mut Self,
        _handle: &DisplayHandle,
        _client: &Client,
        resource: New<ZwlrOutputManagerV1>,
        _data: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        let manager = data_init.init(resource, ());
        state.output_management_state.managers.push(ManagerObject { manager: manager.clone(), heads: Vec::new() });
        state.sync_output_heads();
        // `sync_output_heads` sends `done` only where something was new, so not for no heads.
        if state.output_management_state.managers.iter().any(|m| m.manager == manager && m.heads.is_empty()) {
            manager.done(state.output_management_state.serial);
        }
    }

    fn can_view(client: Client, _data: &()) -> bool {
        crate::state::client::trusted(&client)
    }
}

impl Dispatch<ZwlrOutputManagerV1, ()> for SpatilState {
    fn request(
        state: &mut Self,
        _client: &Client,
        manager: &ZwlrOutputManagerV1,
        request: zwlr_output_manager_v1::Request,
        _data: &(),
        _handle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            zwlr_output_manager_v1::Request::CreateConfiguration { id, serial } => {
                let config = data_init.init(id, ());
                state.output_management_state.configs.push(PendingConfig { config, serial, heads: Vec::new(), used: false });
            }
            zwlr_output_manager_v1::Request::Stop => {
                let managers = &mut state.output_management_state.managers;
                if let Some(i) = managers.iter().position(|m| &m.manager == manager) {
                    let gone = managers.remove(i);
                    for head in gone.heads {
                        finish_head(head);
                    }
                }
                manager.finished();
            }
            _ => {}
        }
    }

    fn destroyed(state: &mut Self, _client: ClientId, manager: &ZwlrOutputManagerV1, _data: &()) {
        state.output_management_state.managers.retain(|m| &m.manager != manager);
    }
}

impl Dispatch<ZwlrOutputHeadV1, ()> for SpatilState {
    fn request(
        _state: &mut Self,
        _client: &Client,
        _head: &ZwlrOutputHeadV1,
        _request: zwlr_output_head_v1::Request,
        _data: &(),
        _handle: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
    }

    fn destroyed(state: &mut Self, _client: ClientId, head: &ZwlrOutputHeadV1, _data: &()) {
        for manager in &mut state.output_management_state.managers {
            manager.heads.retain(|h| &h.head != head);
        }
    }
}

impl Dispatch<ZwlrOutputModeV1, Mode> for SpatilState {
    fn request(
        _state: &mut Self,
        _client: &Client,
        _mode: &ZwlrOutputModeV1,
        _request: zwlr_output_mode_v1::Request,
        _data: &Mode,
        _handle: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
    }
}

impl Dispatch<ZwlrOutputConfigurationV1, ()> for SpatilState {
    fn request(
        state: &mut Self,
        _client: &Client,
        config: &ZwlrOutputConfigurationV1,
        request: zwlr_output_configuration_v1::Request,
        _data: &(),
        _handle: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        use zwlr_output_configuration_v1::{Error, Request};
        let head_of = |state: &Self, head: &ZwlrOutputHeadV1| state.output_management_state.head_name(head);
        match request {
            Request::EnableHead { id, head } => {
                let name = head_of(state, &head);
                data_init.init(id, (config.id(), name.clone().unwrap_or_default()));
                let Some(pending) = state.output_management_state.config_mut(&config.id()) else { return };
                if pending.used {
                    return config.post_error(Error::AlreadyUsed, "configuration already applied or tested");
                }
                let name = name.unwrap_or_default();
                if pending.heads.iter().any(|(n, _)| *n == name) {
                    return config.post_error(Error::AlreadyConfiguredHead, "head configured twice");
                }
                pending.heads.push((name, Some(HeadChange::default())));
            }
            Request::DisableHead { head } => {
                let name = head_of(state, &head).unwrap_or_default();
                let Some(pending) = state.output_management_state.config_mut(&config.id()) else { return };
                if pending.used {
                    return config.post_error(Error::AlreadyUsed, "configuration already applied or tested");
                }
                if pending.heads.iter().any(|(n, _)| *n == name) {
                    return config.post_error(Error::AlreadyConfiguredHead, "head configured twice");
                }
                pending.heads.push((name, None));
            }
            Request::Apply | Request::Test => {
                let apply = matches!(request, Request::Apply);
                let current = state.output_management_state.serial;
                let known: Vec<String> = state.output_management_state.last.iter().map(|h| h.name.clone()).collect();
                let Some(pending) = state.output_management_state.config_mut(&config.id()) else { return };
                if pending.used {
                    return config.post_error(Error::AlreadyUsed, "configuration already applied or tested");
                }
                pending.used = true;
                if pending.serial != current || pending.heads.iter().any(|(n, _)| !known.contains(n)) {
                    return config.cancelled();
                }
                if let Some(missing) = known.iter().find(|n| !pending.heads.iter().any(|(h, _)| h == *n)) {
                    return config.post_error(Error::UnconfiguredHead, format!("{missing} is not configured"));
                }
                let heads = pending.heads.clone();
                match state.check_head_config(&heads) {
                    Err(why) => {
                        tracing::info!("output management: a configuration failed: {why}");
                        config.failed();
                    }
                    Ok(()) if !apply => config.succeeded(),
                    Ok(()) => {
                        tracing::info!("output management: applying a configuration from a client");
                        state.apply_head_config(heads);
                        config.succeeded();
                    }
                }
            }
            Request::Destroy => {}
            _ => {}
        }
    }

    fn destroyed(state: &mut Self, _client: ClientId, config: &ZwlrOutputConfigurationV1, _data: &()) {
        state.output_management_state.configs.retain(|c| &c.config != config);
    }
}

impl Dispatch<ZwlrOutputConfigurationHeadV1, (ObjectId, String)> for SpatilState {
    fn request(
        state: &mut Self,
        _client: &Client,
        resource: &ZwlrOutputConfigurationHeadV1,
        request: zwlr_output_configuration_head_v1::Request,
        (config, name): &(ObjectId, String),
        _handle: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        use zwlr_output_configuration_head_v1::{Error, Request};
        let Some(pending) = state.output_management_state.config_mut(config) else { return };
        if pending.used {
            return;
        }
        let Some(change) = pending.heads.iter_mut().find(|(n, _)| n == name).and_then(|(_, c)| c.as_mut()) else { return };
        match request {
            Request::SetMode { mode } => {
                if change.mode.is_some() {
                    return resource.post_error(Error::AlreadySet, "mode already set");
                }
                let Some(wanted) = mode.data::<Mode>().copied() else {
                    return resource.post_error(Error::InvalidMode, "mode doesn't belong to head");
                };
                change.mode = Some(WantedMode::Listed(wanted));
            }
            Request::SetCustomMode { width, height, refresh } => {
                if change.mode.is_some() {
                    return resource.post_error(Error::AlreadySet, "mode already set");
                }
                if width <= 0 || height <= 0 || refresh < 0 {
                    return resource.post_error(Error::InvalidCustomMode, "mode is invalid");
                }
                change.mode = Some(WantedMode::Custom(width, height, refresh));
            }
            Request::SetPosition { x, y } => {
                if change.position.is_some() {
                    return resource.post_error(Error::AlreadySet, "position already set");
                }
                change.position = Some((x, y));
            }
            Request::SetTransform { transform } => {
                if change.transform.is_some() {
                    return resource.post_error(Error::AlreadySet, "transform already set");
                }
                let WEnum::Value(transform) = transform else {
                    return resource.post_error(Error::InvalidTransform, "transform value outside enum");
                };
                change.transform = Some(Transform::from(transform));
            }
            Request::SetScale { scale } => {
                if change.scale.is_some() {
                    return resource.post_error(Error::AlreadySet, "scale already set");
                }
                if scale <= 0.0 || !scale.is_finite() {
                    return resource.post_error(Error::InvalidScale, "scale negative or zero");
                }
                change.scale = Some(scale);
            }
            Request::SetAdaptiveSync { state: WEnum::Unknown(_) } => {
                resource.post_error(Error::InvalidAdaptiveSyncState, "adaptive sync value outside enum");
            }
            _ => {}
        }
    }
}
