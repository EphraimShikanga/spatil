//! The buffers Spatil draws its pictures into: on its graphics chip, or in shared memory.

use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};

use gbm::{BufferObjectFlags, Device, Format, Modifier};
use wayland_client::protocol::wl_buffer::WlBuffer;

use crate::av::ffi;
use crate::video::{Picture, Pixels};

/// One being drawn, one converted, one waiting, one kept for a still screen, and two to spare
/// for a moment in which the encoder is slow.
pub const COUNT: usize = 6;

/// The graphics chip that Spatil says draws the pictures, and no other.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chip {
    pub node: PathBuf,
    pub nvidia: bool,
}

impl Chip {
    /// `device`: a `dev_t`, of its card or of its render node.
    pub fn of(device: u64) -> Option<Self> {
        let place = format!("/sys/dev/char/{}:{}/device", libc::major(device), libc::minor(device));
        let nodes = std::fs::read_dir(format!("{place}/drm")).ok()?;
        let name = nodes.filter_map(|node| node.ok()?.file_name().into_string().ok()).find(|name| name.starts_with("renderD"))?;
        let vendor = std::fs::read_to_string(format!("{place}/vendor")).unwrap_or_default();
        Some(Self { node: Path::new("/dev/dri").join(name), nvidia: vendor.trim() == "0x10de" })
    }
}

pub struct Pool {
    pub size: (u32, u32),
    pixels: Vec<Pixels>,
    busy: Vec<AtomicBool>,
    pub buffers: Vec<WlBuffer>,
    // What `pixels` points into, so each stays where it is while the list grows.
    #[allow(clippy::vec_box)]
    _planes: Vec<Box<ffi::AVDRMFrameDescriptor>>,
    _fds: Vec<OwnedFd>,
    memory: Option<(*mut libc::c_void, usize)>,
}

// SAFETY: the pointers lead to memory the pool owns, and `busy` says whose turn a picture is.
unsafe impl Send for Pool {}
unsafe impl Sync for Pool {}

impl Drop for Pool {
    fn drop(&mut self) {
        self.buffers.iter().for_each(WlBuffer::destroy);
        if let Some((start, bytes)) = self.memory {
            // SAFETY: mapped in `in_memory`, and nobody holds a picture of a pool that is dropped.
            unsafe { libc::munmap(start, bytes) };
        }
    }
}

/// One buffer's planes, for the compositor.
pub struct Plane<'a> {
    pub fd: BorrowedFd<'a>,
    pub offset: u32,
    pub stride: u32,
    pub modifier: u64,
}

impl Pool {
    /// `modifiers`: only those Spatil named.
    pub fn on_chip(
        chip: &Chip,
        size: (u32, u32),
        modifiers: &[u64],
        mut share: impl FnMut(&[Plane]) -> Option<WlBuffer>,
    ) -> Result<Self, String> {
        let text = |err: &dyn std::fmt::Display| format!("a buffer on the graphics chip: {err}");
        let node = std::fs::File::options().read(true).write(true).open(&chip.node).map_err(|err| text(&err))?;
        let device = Device::new(node).map_err(|err| text(&err))?;
        let mut pool = Self::empty(size);
        for _ in 0..COUNT {
            let modifiers = modifiers.iter().map(|m| Modifier::from(*m));
            let object = device
                .create_buffer_object_with_modifiers2::<()>(size.0, size.1, Format::Xrgb8888, modifiers, BufferObjectFlags::RENDERING)
                .map_err(|err| text(&err))?;
            let modifier = u64::from(object.modifier());
            // SAFETY: plain numbers, for which all zeros is a value.
            let mut about: Box<ffi::AVDRMFrameDescriptor> = Box::new(unsafe { std::mem::zeroed() });
            let fd = object.fd().map_err(|err| text(&err))?;
            // SAFETY: asks for the length of a buffer we hold.
            let bytes = unsafe { libc::lseek(fd.as_raw_fd(), 0, libc::SEEK_END) };
            about.nb_objects = 1;
            about.objects[0].fd = fd.as_raw_fd();
            about.objects[0].size = bytes.max(0) as usize;
            about.objects[0].format_modifier = modifier;
            about.nb_layers = 1;
            about.layers[0].format = Format::Xrgb8888 as u32;
            about.layers[0].nb_planes = object.plane_count() as i32;
            let mut planes = Vec::new();
            for index in 0..object.plane_count().min(ffi::AV_DRM_MAX_PLANES) as i32 {
                let (offset, stride) = (object.offset(index), object.stride_for_plane(index));
                about.layers[0].planes[index as usize].offset = offset as isize;
                about.layers[0].planes[index as usize].pitch = stride as isize;
                planes.push(Plane { fd: fd.as_fd(), offset, stride, modifier });
            }
            let buffer = share(&planes).ok_or("Spatil can't draw into the buffer")?;
            drop(planes);
            pool.add(buffer, Pixels::Graphics(&*about));
            pool._planes.push(about);
            pool._fds.push(fd);
        }
        Ok(pool)
    }

    /// `share`: the shared memory, a picture's place in it and its stride.
    pub fn in_memory(
        size: (u32, u32),
        mut share: impl FnMut(BorrowedFd, usize, usize, usize) -> WlBuffer,
    ) -> Result<Self, String> {
        let stride = size.0 as usize * 4;
        let one = stride * size.1 as usize;
        let bytes = one * COUNT;
        // SAFETY: a new file of our own, mapped at its full length.
        let (fd, start) = unsafe {
            let fd = libc::memfd_create(c"spatil-record".as_ptr(), libc::MFD_CLOEXEC);
            if fd < 0 {
                return Err(std::io::Error::last_os_error().to_string());
            }
            let fd = OwnedFd::from_raw_fd(fd);
            if libc::ftruncate(fd.as_raw_fd(), bytes as i64) < 0 {
                return Err(std::io::Error::last_os_error().to_string());
            }
            let start = libc::mmap(ptr::null_mut(), bytes, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, fd.as_raw_fd(), 0);
            if start == libc::MAP_FAILED {
                return Err(std::io::Error::last_os_error().to_string());
            }
            (fd, start)
        };
        let mut pool = Self::empty(size);
        pool.memory = Some((start, bytes));
        for index in 0..COUNT {
            let buffer = share(fd.as_fd(), bytes, one * index, stride);
            // SAFETY: inside the mapping.
            pool.add(buffer, Pixels::Memory(unsafe { start.cast::<u8>().add(one * index) }, stride));
        }
        Ok(pool)
    }

    fn empty(size: (u32, u32)) -> Self {
        Self { size, pixels: vec![], busy: vec![], buffers: vec![], _planes: vec![], _fds: vec![], memory: None }
    }

    fn add(&mut self, buffer: WlBuffer, pixels: Pixels) {
        self.buffers.push(buffer);
        self.pixels.push(pixels);
        self.busy.push(AtomicBool::new(false));
    }

    pub fn picture(&self, index: usize) -> Picture {
        Picture { size: self.size, pixels: self.pixels[index] }
    }

    /// A free picture, now taken.
    pub fn take(&self) -> Option<usize> {
        self.busy.iter().position(|busy| !busy.swap(true, Ordering::Acquire))
    }

    pub fn give_back(&self, index: usize) {
        self.busy[index].store(false, Ordering::Release);
    }
}
