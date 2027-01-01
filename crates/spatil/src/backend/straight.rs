//! The screen's side of going straight: what it takes, a question first, then the flip.

use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::{Format, Modifier};
use smithay::backend::drm::gbm::{GbmFramebuffer, framebuffer_from_dmabuf};
use smithay::backend::drm::{DrmDeviceFd, DrmSurface, PlaneConfig, PlaneState};
use smithay::reexports::drm::control::atomic::AtomicModeReq;
use smithay::reexports::drm::control::{AtomicCommitFlags, Device as ControlDevice, ResourceHandle, crtc, framebuffer, plane, property};
use smithay::reexports::rustix::fd::AsFd;
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::utils::{Rectangle, Size, Transform};
use smithay::wayland::dmabuf::get_dmabuf;

use crate::backend::OutputTarget;
use crate::backend::drm::DrmTarget;
use crate::redraw::Paint;
use crate::scanout::colour_table;
use crate::state::SpatilState;

/// An app's buffer as the kernel knows it.
#[derive(Debug)]
pub enum Framed {
    Drm(GbmFramebuffer),
    MadeUp,
}

/// What a screen can do with an app's picture.
pub struct Reach<'a> {
    pub can_ask: bool,
    /// A frame of ours has been on it.
    pub drawn: bool,
    pub colour_table: bool,
    formats: Option<&'a FormatSet>,
}

impl Reach<'_> {
    const NOTHING: Self = Self { can_ask: false, drawn: false, colour_table: false, formats: None };

    pub fn takes(&self, format: Format) -> bool {
        // An unknown layout is never handed on, whatever the list says.
        format.modifier != Modifier::Invalid && self.formats.is_some_and(|formats| formats.contains(&format))
    }
}

/// The screen's colour table, and the plane beside it: Smithay can't set both in one commit.
pub(super) struct Table {
    fd: DrmDeviceFd,
    plane: plane::Handle,
    crtc: crtc::Handle,
    picture: property::Handle,
    /// Where the picture's part begins and how large it is.
    part: [property::Handle; 4],
    table: property::Handle,
    steps: usize,
    /// What is in it. None: nothing, colours pass as they are.
    light: Option<[f32; 3]>,
    /// The newest one handed to the kernel.
    made: Option<([f32; 3], u64)>,
}

fn property_named(fd: &DrmDeviceFd, of: impl ResourceHandle, name: &str) -> Option<(property::Handle, u64)> {
    let all = fd.get_properties(of).ok()?;
    let (handles, values) = all.as_props_and_values();
    let found = handles.iter().zip(values).find(|(handle, _)| fd.get_property(**handle).is_ok_and(|p| p.name().to_str() == Ok(name)));
    found.map(|(handle, value)| (*handle, *value))
}

impl Table {
    /// None: the screen has none that an atomic commit can set.
    pub(super) fn of(surface: &DrmSurface) -> Option<Self> {
        if surface.is_legacy() {
            return None;
        }
        let (fd, plane, crtc) = (surface.device_fd().clone(), surface.plane(), surface.crtc());
        let of_plane = |name| property_named(&fd, plane, name).map(|(handle, _)| handle);
        let (table, _) = property_named(&fd, crtc, "GAMMA_LUT")?;
        let (_, steps) = property_named(&fd, crtc, "GAMMA_LUT_SIZE").filter(|(_, steps)| *steps > 1)?;
        let (picture, part) = (of_plane("FB_ID")?, [of_plane("SRC_X")?, of_plane("SRC_Y")?, of_plane("SRC_W")?, of_plane("SRC_H")?]);
        Some(Self { fd, plane, crtc, picture, part, table, steps: steps as usize, light: None, made: None })
    }

    pub(super) fn in_use(&self) -> bool {
        self.light.is_some()
    }

    fn blob(&mut self, light: Option<[f32; 3]>) -> Result<u64, String> {
        let Some(light) = light else { return Ok(0) };
        if let Some((_, blob)) = self.made.filter(|(made, _)| *made == light) {
            return Ok(blob);
        }
        let mut steps = colour_table(light, self.steps);
        let blob = drm_ffi::mode::create_property_blob(self.fd.as_fd(), bytemuck::cast_slice_mut(&mut steps)).map_err(|err| format!("no colour table: {err}"))?;
        // The kernel keeps one that is in use for as long as it is.
        if let Some((_, old)) = self.made.replace((light, u64::from(blob.blob_id))) {
            let _ = self.fd.destroy_property_blob(old);
        }
        Ok(u64::from(blob.blob_id))
    }

    /// Shows `part` of `picture` with `light` in the table, both at the same moment. `ask`: only
    /// whether it would.
    fn commit(&mut self, picture: framebuffer::Handle, part: [u32; 4], light: Option<[f32; 3]>, ask: bool) -> Result<(), String> {
        let blob = self.blob(light)?;
        let mut request = AtomicModeReq::new();
        request.add_property(self.plane, self.picture, property::Value::Framebuffer(Some(picture)));
        for (handle, side) in self.part.into_iter().zip(part) {
            // In 65536ths of a pixel.
            request.add_property(self.plane, handle, property::Value::UnsignedRange(u64::from(side) << 16));
        }
        request.add_property(self.crtc, self.table, property::Value::Blob(blob));
        let flags = if ask { AtomicCommitFlags::TEST_ONLY } else { AtomicCommitFlags::PAGE_FLIP_EVENT | AtomicCommitFlags::NONBLOCK };
        self.fd.atomic_commit(flags, request).map_err(|err| err.to_string())?;
        if !ask {
            self.light = light;
        }
        Ok(())
    }

    /// Empties it at once, whatever is on the screen.
    fn empty(&mut self) {
        match self.fd.set_property(self.crtc, self.table, 0) {
            Ok(()) => self.light = None,
            Err(err) => tracing::warn!("the screen's colour table can't be emptied: {err}"),
        }
    }
}

impl Drop for Table {
    fn drop(&mut self) {
        if let Some((_, blob)) = self.made {
            let _ = self.fd.destroy_property_blob(blob);
        }
    }
}

impl DrmTarget {
    pub(super) fn tints(&self) -> bool {
        self.table.as_ref().is_some_and(Table::in_use)
    }

    pub(super) fn stop_tinting(&mut self) {
        if let Some(table) = self.table.as_mut().filter(|table| table.in_use()) {
            table.empty();
        }
    }

    /// Another desktop may have left its night light in the table, and nobody says so.
    pub(super) fn start_untinted(&mut self) {
        if let Some(table) = &mut self.table {
            table.empty();
        }
    }

    fn plane_with(&self, fb: framebuffer::Handle, [x, y, w, h]: [u32; 4]) -> PlaneState<'static> {
        PlaneState {
            handle: self.surface.plane(),
            config: Some(PlaneConfig {
                src: Rectangle::new((f64::from(x), f64::from(y)).into(), (f64::from(w), f64::from(h)).into()),
                dst: Rectangle::from_size(Size::from(self.mode_size)),
                transform: Transform::Normal,
                alpha: 1.0,
                damage_clips: None,
                fb,
                fence: None,
            }),
        }
    }

    fn ask(&mut self, fb: framebuffer::Handle, part: [u32; 4], light: Option<[f32; 3]>) -> Result<(), String> {
        match &mut self.table {
            Some(table) if table.light != light => table.commit(fb, part, light, true),
            None if light.is_some() => Err("no colour table".into()),
            _ => self.surface.test_state([self.plane_with(fb, part)], false).map_err(|err| err.to_string()),
        }
    }

    /// A flip that leaves `light` in the colour table. True: another was in it.
    pub(super) fn flip_with(&mut self, fb: framebuffer::Handle, part: [u32; 4], light: Option<[f32; 3]>) -> Result<bool, String> {
        match &mut self.table {
            Some(table) if table.light != light => {
                if !self.surface.is_active() {
                    return Err("another console is in front".into());
                }
                table.commit(fb, part, light, false).map(|()| true)
            }
            None if light.is_some() => Err("no colour table".into()),
            _ => self.surface.page_flip([self.plane_with(fb, part)], true).map(|()| false).map_err(|err| err.to_string()),
        }
    }
}

/// For tests: a screen that says yes and no as it is told.
#[derive(Debug, Default)]
pub struct MadeUp {
    formats: FormatSet,
    refuses: Option<Refusal>,
    colour_table: bool,
    /// The pointer has a plane of its own.
    pointer: bool,
    /// What its table was set to.
    light: Option<[f32; 3]>,
    asked: u64,
    flips: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Refusal {
    Question,
    Flip,
    /// It says yes and then shows nothing.
    Arrival,
}

impl MadeUp {
    /// Pairs of words, as the IPC catalogue lists them.
    fn told(words: &str, importable: &[Format]) -> Result<Option<Self>, String> {
        let mut screen = Self::default();
        let mut words = words.split_whitespace();
        while let Some(word) = words.next() {
            match (word, words.next()) {
                ("none", None) => return Ok(None),
                ("takes", Some("any")) => screen.formats = importable.iter().copied().collect(),
                ("takes", Some("linear")) => screen.formats = importable.iter().copied().filter(|f| f.modifier == Modifier::Linear).collect(),
                ("takes", Some("nothing")) => {}
                ("table", Some("yes")) => screen.colour_table = true,
                ("pointer", Some("plane")) => screen.pointer = true,
                ("refuses", Some("question")) => screen.refuses = Some(Refusal::Question),
                ("refuses", Some("flip")) => screen.refuses = Some(Refusal::Flip),
                ("refuses", Some("arrival")) => screen.refuses = Some(Refusal::Arrival),
                (word, next) => return Err(format!("{word} {}", next.unwrap_or_default())),
            }
        }
        Ok(Some(screen))
    }

    pub(super) fn swallows(&self) -> bool {
        self.refuses == Some(Refusal::Arrival)
    }
}

impl SpatilState {
    fn made_up(&self, index: usize) -> Option<&MadeUp> {
        match &self.outputs.get(index)?.target {
            OutputTarget::Headless(target) => target.made_up.as_ref(),
            _ => None,
        }
    }

    /// The made-up screen under the pointer shows it on a plane.
    pub(super) fn made_up_pointer(&self) -> bool {
        self.outputs.index_at(self.pointer_location).and_then(|index| self.made_up(index)).is_some_and(|screen| screen.pointer)
    }

    pub(crate) fn screen_reach(&self, index: usize) -> Reach<'_> {
        let Some(slot) = self.outputs.get(index) else { return Reach::NOTHING };
        match &slot.target {
            OutputTarget::Drm(target) => Reach {
                can_ask: !target.surface.is_legacy(),
                drawn: slot.vblank.first_flip_done,
                colour_table: target.table.is_some(),
                formats: Some(&target.surface.plane_info().formats),
            },
            OutputTarget::Headless(_) => self.made_up(index).map_or(Reach::NOTHING, |screen| Reach {
                can_ask: true,
                drawn: true,
                colour_table: screen.colour_table,
                formats: Some(&screen.formats),
            }),
            OutputTarget::Nested(_) | OutputTarget::OnRequest => Reach::NOTHING,
        }
    }

    /// Makes `buffer` known to the kernel. `opaque`: its alpha isn't looked at.
    pub(crate) fn frame_buffer(&self, index: usize, buffer: &WlBuffer, opaque: bool) -> Result<Framed, String> {
        let dmabuf = get_dmabuf(buffer).map_err(|err| err.to_string())?;
        match self.outputs.get(index).map(|slot| &slot.target) {
            Some(OutputTarget::Drm(target)) => {
                let drm = self.backend.drm().ok_or("no display device")?;
                // Never without a modifier: the kernel would have to guess how the pixels lie.
                framebuffer_from_dmabuf(target.surface.device_fd(), &drm.gbm, dmabuf, opaque, false).map(Framed::Drm).map_err(|err| format!("{err:?}"))
            }
            _ => Ok(Framed::MadeUp),
        }
    }

    /// Whether screen `index` would show it, without showing it.
    pub(crate) fn ask_screen(&mut self, index: usize, framed: &Framed, part: [u32; 4], light: Option<[f32; 3]>) -> Result<(), String> {
        match (self.outputs.get_mut(index).map(|slot| &mut slot.target), framed) {
            (Some(OutputTarget::Drm(target)), Framed::Drm(fb)) => target.ask(*fb.as_ref(), part, light),
            (Some(OutputTarget::Headless(target)), Framed::MadeUp) => {
                let screen = target.made_up.as_mut().ok_or("no made-up screen")?;
                screen.asked += 1;
                if screen.refuses == Some(Refusal::Question) { Err("the made-up screen says no".into()) } else { Ok(()) }
            }
            _ => Err("another kind of screen".into()),
        }
    }

    pub(crate) fn flip_straight(&mut self, index: usize, framed: &Framed, part: [u32; 4], light: Option<[f32; 3]>) -> Result<(), String> {
        let changed = match (self.outputs.get_mut(index).map(|slot| &mut slot.target), framed) {
            (Some(OutputTarget::Drm(target)), Framed::Drm(fb)) => target.flip_with(*fb.as_ref(), part, light)?,
            (Some(OutputTarget::Headless(target)), Framed::MadeUp) => {
                let screen = target.made_up.as_mut().ok_or("no made-up screen")?;
                if screen.refuses == Some(Refusal::Flip) {
                    return Err("the made-up screen failed".into());
                }
                screen.flips += 1;
                std::mem::replace(&mut screen.light, light) != light
            }
            _ => return Err("another kind of screen".into()),
        };
        // The table tints the pointer on its plane too, so it is dressed without.
        self.redraw.pointer |= changed;
        Ok(())
    }

    /// Every screen's colours as they are, for whoever has the screens next.
    pub(crate) fn stop_tinting(&mut self) {
        for target in self.outputs.iter_mut().filter_map(|slot| slot.target.drm_mut()) {
            target.stop_tinting();
        }
    }

    /// Screen `index` is waited for no longer, and the next frame is a fresh one of ours.
    pub(crate) fn start_afresh(&mut self, index: usize) {
        if self.backend.native() {
            return self.restart_output(index);
        }
        if let Some(slot) = self.outputs.get_mut(index) {
            slot.painting.paint = Paint::Resting;
        }
        self.wake("the screen starts afresh");
    }

    /// `debug_screen`: puts a made-up screen behind every output without a window, or takes it away.
    pub fn debug_screen(&mut self, words: &str) {
        let importable = self.wgpu_state.dmabuf_formats();
        for index in 0..self.outputs.len() {
            match MadeUp::told(words, &importable) {
                Ok(screen) => match self.outputs.get_mut(index).map(|slot| &mut slot.target) {
                    Some(OutputTarget::Headless(target)) => target.made_up = screen,
                    _ => tracing::warn!("debug_screen is only for Spatil without a window"),
                },
                Err(err) => tracing::warn!("debug_screen doesn't know {err:?}"),
            }
            self.forget_answers(index);
        }
        self.redraw.pointer = true;
        self.wake("another made-up screen");
    }

    pub(crate) fn made_up_report(&self, index: usize) -> serde_json::Value {
        self.made_up(index).map_or(serde_json::Value::Null, |screen| {
            serde_json::json!({ "asked": screen.asked, "flips": screen.flips, "light": screen.light })
        })
    }

    /// A drawn frame is on screen `index`: its own colours are in it.
    pub(crate) fn made_up_drawn(&mut self, index: usize) {
        if let Some(OutputTarget::Headless(target)) = self.outputs.get_mut(index).map(|slot| &mut slot.target)
            && let Some(screen) = &mut target.made_up
        {
            self.redraw.pointer |= screen.light.take().is_some();
        }
    }
}
