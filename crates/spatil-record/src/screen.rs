//! Asks Spatil for pictures of a screen or a window, through ext_image_copy_capture_v1.

use std::os::fd::AsFd;

use wayland_client::globals::{GlobalList, GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_buffer::WlBuffer, wl_output, wl_registry, wl_shm, wl_shm_pool};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, WEnum, delegate_noop, event_created_child};
use wayland_protocols::ext::foreign_toplevel_list::v1::client::{
    ext_foreign_toplevel_handle_v1::{self as window, ExtForeignToplevelHandleV1},
    ext_foreign_toplevel_list_v1::{self as windows, ExtForeignToplevelListV1},
};
use wayland_protocols::ext::image_capture_source::v1::client::{
    ext_foreign_toplevel_image_capture_source_manager_v1::ExtForeignToplevelImageCaptureSourceManagerV1,
    ext_image_capture_source_v1::ExtImageCaptureSourceV1,
    ext_output_image_capture_source_manager_v1::ExtOutputImageCaptureSourceManagerV1,
};
use wayland_protocols::ext::image_copy_capture::v1::client::{
    ext_image_copy_capture_frame_v1::{self as frame, ExtImageCopyCaptureFrameV1, FailureReason},
    ext_image_copy_capture_manager_v1::{ExtImageCopyCaptureManagerV1, Options},
    ext_image_copy_capture_session_v1::{self as session, ExtImageCopyCaptureSessionV1},
};
use wayland_protocols::wp::linux_dmabuf::zv1::client::{
    zwp_linux_buffer_params_v1::{self as params, Flags, ZwpLinuxBufferParamsV1},
    zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1,
};

use crate::pictures::{Chip, Plane, Pool};

const XRGB8888: u32 = u32::from_le_bytes(*b"XR24");

#[derive(Clone, Debug)]
pub enum Target {
    /// By its name, such as `eDP-1`; None: the first.
    Screen(Option<String>),
    /// By its `ext_foreign_toplevel_handle_v1` identifier.
    Window(String),
}

/// What Spatil takes to draw into.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Limits {
    pub size: (u32, u32),
    pub device: Option<u64>,
    pub modifiers: Vec<u64>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Drawn {
    /// In nanoseconds of the monotonic clock.
    Ready(i64),
    /// The buffer no longer fits: new `limits` are there or on their way.
    WrongBuffer,
    Failed,
}

#[derive(Default)]
struct Window {
    handle: Option<ExtForeignToplevelHandleV1>,
    id: String,
    title: String,
}

struct Output {
    object: wl_output::WlOutput,
    name: String,
    /// Its pictures a second.
    hz: f64,
}

#[derive(Default)]
pub struct State {
    outputs: Vec<Output>,
    windows: Vec<Window>,
    coming: Limits,
    pub limits: Limits,
    /// How often limits have come.
    pub told: u32,
    pub drawn: Option<Drawn>,
    pub gone: bool,
    at: i64,
    made: Option<Option<WlBuffer>>,
}

pub struct Screen {
    pub queue: EventQueue<State>,
    pub state: State,
    globals: GlobalList,
    session: Option<ExtImageCopyCaptureSessionV1>,
}

impl Screen {
    pub fn connect() -> Result<Self, String> {
        let connection = Connection::connect_to_env().map_err(|err| err.to_string())?;
        let (globals, mut queue) = registry_queue_init::<State>(&connection).map_err(|err| err.to_string())?;
        let mut state = State::default();
        let handle = queue.handle();
        for global in globals.contents().clone_list().iter().filter(|g| g.interface == "wl_output" && g.version >= 4) {
            let output = globals.registry().bind(global.name, 4, &handle, ());
            state.outputs.push(Output { object: output, name: String::new(), hz: 0.0 });
        }
        let _: Option<ExtForeignToplevelListV1> = globals.bind(&handle, 1..=1, ()).ok();
        for _ in 0..2 {
            queue.roundtrip(&mut state).map_err(|err| err.to_string())?;
        }
        Ok(Self { queue, state, globals, session: None })
    }

    /// `(kind, id or name, title)` of everything that can be recorded.
    pub fn offers(&self) -> Vec<(&'static str, &str, &str)> {
        let screens = self.state.outputs.iter().map(|output| ("screen", output.name.as_str(), ""));
        let windows = self.state.windows.iter().map(|w| ("window", w.id.as_str(), w.title.as_str()));
        screens.chain(windows).collect()
    }

    /// How many pictures a second can come. Nothing says which screen shows a window, so for one it is the fastest.
    pub fn hz(&self, target: &Target) -> f64 {
        let theirs = |output: &&Output| !matches!(target, Target::Screen(Some(name)) if output.name != *name);
        self.state.outputs.iter().filter(theirs).map(|output| output.hz).fold(0.0, f64::max)
    }

    /// Begins to ask, and waits for what Spatil takes.
    pub fn watch(&mut self, target: &Target, cursor: bool) -> Result<(), String> {
        let handle = self.queue.handle();
        let missing = |err: wayland_client::globals::BindError| format!("this compositor can't be recorded: {err}");
        let source: ExtImageCaptureSourceV1 = match target {
            Target::Screen(name) => {
                let mut screens = self.state.outputs.iter();
                let output = screens.find(|o| name.as_ref().is_none_or(|name| o.name == *name)).ok_or("there is no such screen")?;
                let sources: ExtOutputImageCaptureSourceManagerV1 = self.globals.bind(&handle, 1..=1, ()).map_err(missing)?;
                sources.create_source(&output.object, &handle, ())
            }
            Target::Window(id) => {
                let window = self.state.windows.iter().find(|w| w.id == *id).and_then(|w| w.handle.as_ref());
                let sources: ExtForeignToplevelImageCaptureSourceManagerV1 = self.globals.bind(&handle, 1..=1, ()).map_err(missing)?;
                sources.create_source(window.ok_or("there is no such window")?, &handle, ())
            }
        };
        let manager: ExtImageCopyCaptureManagerV1 = self.globals.bind(&handle, 1..=1, ()).map_err(missing)?;
        let options = if cursor { Options::PaintCursors } else { Options::empty() };
        self.session = Some(manager.create_session(&source, options, &handle, ()));
        while self.state.told == 0 && !self.state.gone {
            self.queue.blocking_dispatch(&mut self.state).map_err(|err| err.to_string())?;
        }
        if self.state.gone { Err("it closed before it could be recorded".into()) } else { Ok(()) }
    }

    pub fn on_chip(&mut self, chip: &Chip) -> Result<Pool, String> {
        let handle = self.queue.handle();
        let dmabuf: ZwpLinuxDmabufV1 = self.globals.bind(&handle, 3..=3, ()).map_err(|err| err.to_string())?;
        let Limits { size, modifiers, .. } = self.state.limits.clone();
        let (queue, state) = (&mut self.queue, &mut self.state);
        Pool::on_chip(chip, size, &modifiers, |planes: &[Plane]| {
            let about = dmabuf.create_params(&handle, ());
            for (index, plane) in planes.iter().enumerate() {
                let (high, low) = ((plane.modifier >> 32) as u32, plane.modifier as u32);
                about.add(plane.fd, index as u32, plane.offset, plane.stride, high, low);
            }
            state.made = None;
            about.create(size.0 as i32, size.1 as i32, XRGB8888, Flags::empty());
            while state.made.is_none() {
                queue.blocking_dispatch(state).ok()?;
            }
            about.destroy();
            state.made.take()?
        })
    }

    pub fn in_memory(&mut self) -> Result<Pool, String> {
        let handle = self.queue.handle();
        let shm: wl_shm::WlShm = self.globals.bind(&handle, 1..=1, ()).map_err(|err| err.to_string())?;
        let size = self.state.limits.size;
        let mut shared = None;
        let pool = Pool::in_memory(size, |fd, bytes, place, stride| {
            let pool: &wl_shm_pool::WlShmPool = shared.get_or_insert_with(|| shm.create_pool(fd.as_fd(), bytes as i32, &handle, ()));
            let (width, height) = (size.0 as i32, size.1 as i32);
            pool.create_buffer(place as i32, width, height, stride as i32, wl_shm::Format::Xrgb8888, &handle, ())
        });
        if let Some(shared) = shared {
            shared.destroy();
        }
        pool
    }

    /// Asks for the next picture that differs from the last; `state.drawn` has the answer.
    pub fn ask(&mut self, buffer: &WlBuffer) {
        let Some(session) = &self.session else { return };
        let frame = session.create_frame(&self.queue.handle(), ());
        frame.attach_buffer(buffer);
        frame.damage_buffer(0, 0, self.state.limits.size.0 as i32, self.state.limits.size.1 as i32);
        frame.capture();
        self.state.drawn = None;
    }
}

impl Dispatch<ExtImageCopyCaptureSessionV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &ExtImageCopyCaptureSessionV1,
        event: session::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            session::Event::BufferSize { width, height } => state.coming.size = (width, height),
            session::Event::DmabufDevice { device } => {
                state.coming.device = device.try_into().ok().map(u64::from_ne_bytes);
            }
            session::Event::DmabufFormat { format: XRGB8888, modifiers } => {
                let (each, _) = modifiers.as_chunks::<8>();
                state.coming.modifiers = each.iter().map(|m| u64::from_ne_bytes(*m)).collect();
            }
            session::Event::Done => {
                state.limits = std::mem::take(&mut state.coming);
                state.told += 1;
            }
            session::Event::Stopped => state.gone = true,
            _ => {}
        }
    }
}

impl Dispatch<ExtImageCopyCaptureFrameV1, ()> for State {
    fn event(
        state: &mut Self,
        frame: &ExtImageCopyCaptureFrameV1,
        event: frame::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            frame::Event::PresentationTime { tv_sec_hi, tv_sec_lo, tv_nsec } => {
                let secs = (i64::from(tv_sec_hi) << 32) | i64::from(tv_sec_lo);
                state.at = secs * 1_000_000_000 + i64::from(tv_nsec);
            }
            frame::Event::Ready => {
                state.drawn = Some(Drawn::Ready(state.at));
                frame.destroy();
            }
            frame::Event::Failed { reason } => {
                match reason {
                    WEnum::Value(FailureReason::BufferConstraints) => state.drawn = Some(Drawn::WrongBuffer),
                    WEnum::Value(FailureReason::Stopped) => state.gone = true,
                    _ => state.drawn = Some(Drawn::Failed),
                }
                frame.destroy();
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwpLinuxBufferParamsV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &ZwpLinuxBufferParamsV1,
        event: params::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        state.made = match event {
            params::Event::Created { buffer } => Some(Some(buffer)),
            _ => Some(None),
        };
    }

    event_created_child!(State, ZwpLinuxBufferParamsV1, [params::EVT_CREATED_OPCODE => (WlBuffer, ())]);
}

impl Dispatch<ExtForeignToplevelListV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &ExtForeignToplevelListV1,
        event: windows::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let windows::Event::Toplevel { toplevel } = event {
            state.windows.push(Window { handle: Some(toplevel), ..Window::default() });
        }
    }

    event_created_child!(State, ExtForeignToplevelListV1, [windows::EVT_TOPLEVEL_OPCODE => (ExtForeignToplevelHandleV1, ())]);
}

impl Dispatch<ExtForeignToplevelHandleV1, ()> for State {
    fn event(
        state: &mut Self,
        handle: &ExtForeignToplevelHandleV1,
        event: window::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(window) = state.windows.iter_mut().find(|w| w.handle.as_ref() == Some(handle)) else { return };
        match event {
            window::Event::Identifier { identifier } => window.id = identifier,
            window::Event::Title { title } => window.title = title,
            _ => {}
        }
    }
}

impl Dispatch<wl_output::WlOutput, ()> for State {
    fn event(
        state: &mut Self,
        output: &wl_output::WlOutput,
        event: wl_output::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(known) = state.outputs.iter_mut().find(|known| known.object == *output) else { return };
        match event {
            wl_output::Event::Name { name } => known.name = name,
            wl_output::Event::Mode { refresh, flags: WEnum::Value(flags), .. } if flags.contains(wl_output::Mode::Current) => {
                known.hz = f64::from(refresh) / 1000.0;
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(State: ignore WlBuffer);
delegate_noop!(State: ignore wl_shm::WlShm);
delegate_noop!(State: ignore ZwpLinuxDmabufV1);
delegate_noop!(State: wl_shm_pool::WlShmPool);
delegate_noop!(State: ExtImageCaptureSourceV1);
delegate_noop!(State: ExtImageCopyCaptureManagerV1);
delegate_noop!(State: ExtOutputImageCaptureSourceManagerV1);
delegate_noop!(State: ExtForeignToplevelImageCaptureSourceManagerV1);
