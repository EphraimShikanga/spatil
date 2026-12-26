use std::collections::VecDeque;
use std::os::fd::{AsFd, BorrowedFd, FromRawFd, OwnedFd};
use std::time::{Duration, Instant};

use ash::{khr, vk};
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::calloop::{Interest, Mode, PostAction};
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use wgpu_hal::api::Vulkan;

use crate::state::SpatilState;

const SYNC_FD: vk::ExternalSemaphoreHandleTypeFlags = vk::ExternalSemaphoreHandleTypeFlags::SYNC_FD;
const HANG_CHECK: Duration = Duration::from_secs(1);

/// Turns "everything submitted so far" into a `sync_file` the kernel can wait on.
pub struct FenceExporter {
    queue: wgpu::Queue,
    raw: ash::Device,
    external: khr::external_semaphore_fd::Device,
    /// Semaphores whose last signal is known to have happened.
    idle: Vec<vk::Semaphore>,
}

/// A frame's fence, before its flip.
pub struct SealedFrame {
    fd: OwnedFd,
    semaphore: vk::Semaphore,
    sealed: Instant,
}

impl SealedFrame {
    pub fn fd(&self) -> BorrowedFd<'_> {
        self.fd.as_fd()
    }
}

/// `gpu::request_device`'s device, with semaphore export enabled as well.
pub fn open_device(
    adapter: &wgpu::Adapter,
    required_features: wgpu::Features,
) -> Result<(wgpu::Device, wgpu::Queue, FenceExporter), String> {
    let desc = wgpu::DeviceDescriptor {
        label: None,
        required_features,
        required_limits: wgpu::Limits::default(),
        memory_hints: wgpu::MemoryHints::default(),
        ..Default::default()
    };
    // SAFETY: the callback only adds an extension the adapter was just found to support, and
    // the device is opened from this same adapter with the descriptor given to wgpu.
    let (device, queue) = unsafe {
        let open = {
            let hal = adapter.as_hal::<Vulkan>().ok_or("not a Vulkan adapter")?;
            if !hal.physical_device_capabilities().supports_extension(khr::external_semaphore_fd::NAME) {
                return Err("the driver has no VK_KHR_external_semaphore_fd".into());
            }
            let info = vk::PhysicalDeviceExternalSemaphoreInfo::default().handle_type(SYNC_FD);
            let mut props = vk::ExternalSemaphoreProperties::default();
            hal.shared_instance().raw_instance().get_physical_device_external_semaphore_properties(
                hal.raw_physical_device(),
                &info,
                &mut props,
            );
            if !props.external_semaphore_features.contains(vk::ExternalSemaphoreFeatureFlags::EXPORTABLE) {
                return Err("the driver cannot export a semaphore as a sync_file".into());
            }
            hal.open_with_callback(
                desc.required_features,
                &desc.required_limits,
                &desc.memory_hints,
                Some(Box::new(|args| {
                    if !args.extensions.contains(&khr::external_semaphore_fd::NAME) {
                        args.extensions.push(khr::external_semaphore_fd::NAME);
                    }
                })),
            )
            .map_err(|e| format!("opening the device: {e}"))?
        };
        adapter.create_device_from_hal(open, &desc).map_err(|e| format!("create_device_from_hal: {e}"))?
    };
    // SAFETY: both handles are only used while `queue`, which the exporter keeps, is alive.
    let (raw, external) = unsafe {
        let hal = device.as_hal::<Vulkan>().ok_or("not a Vulkan device")?;
        let instance = hal.shared_instance().raw_instance();
        (hal.raw_device().clone(), khr::external_semaphore_fd::Device::new(instance, hal.raw_device()))
    };
    let exporter = FenceExporter { queue: queue.clone(), raw, external, idle: Vec::new() };
    Ok((device, queue, exporter))
}

impl FenceExporter {
    /// The fence of all work submitted so far. None: it had already finished.
    pub fn seal(&mut self) -> Result<Option<SealedFrame>, String> {
        let semaphore = self.semaphore()?;
        self.stage(semaphore)?;
        let sealed = Instant::now();
        // The hook attaches to whichever submit comes next, and wgpu chains submits in order,
        // so an empty one signals only after every submit of the frame.
        self.queue.submit([]);
        // SAFETY: removing a semaphore no submit took leaves it unsignalled.
        let unused = unsafe {
            self.queue.as_hal::<Vulkan>().is_some_and(|hal| hal.remove_signal_semaphore(semaphore))
        };
        if unused {
            self.recycle(semaphore);
            return Err("the submit did not take the semaphore".into());
        }
        let Some(fd) = self.export(semaphore)? else {
            self.recycle(semaphore);
            return Ok(None);
        };
        Ok(Some(SealedFrame { fd, semaphore, sealed }))
    }

    pub(super) fn semaphore(&mut self) -> Result<vk::Semaphore, String> {
        match self.idle.pop() {
            Some(semaphore) => Ok(semaphore),
            None => self.exportable_semaphore(),
        }
    }

    /// The next submit, whoever makes it, signals `semaphore`.
    pub(super) fn stage(&self, semaphore: vk::Semaphore) -> Result<(), String> {
        // SAFETY: the semaphore came from `semaphore`: ours, unsignalled, no signal pending.
        unsafe {
            let hal = self.queue.as_hal::<Vulkan>().ok_or("not a Vulkan queue")?;
            hal.add_signal_semaphore(semaphore, None);
        }
        Ok(())
    }

    /// A staged semaphore, once submitted, as a `sync_file`. None: it has already signalled.
    pub(super) fn export(&self, semaphore: vk::Semaphore) -> Result<Option<OwnedFd>, String> {
        let info = vk::SemaphoreGetFdInfoKHR::default().semaphore(semaphore).handle_type(SYNC_FD);
        // SAFETY: a submit has queued this semaphore's signal, as exporting requires.
        let fd = unsafe { self.external.get_semaphore_fd(&info) }.map_err(|e| format!("vkGetSemaphoreFdKHR: {e}"))?;
        // Vulkan returns -1 for a payload that has already signalled. SAFETY: any other value
        // is a new fd that nothing else owns.
        Ok((fd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(fd) }))
    }

    /// `semaphore`'s fence has signalled. Exporting reset its payload, so it can signal again.
    pub fn recycle(&mut self, semaphore: vk::Semaphore) {
        self.idle.push(semaphore);
    }

    fn exportable_semaphore(&self) -> Result<vk::Semaphore, String> {
        let mut export = vk::ExportSemaphoreCreateInfo::default().handle_types(SYNC_FD);
        let info = vk::SemaphoreCreateInfo::default().push_next(&mut export);
        // SAFETY: SYNC_FD export was checked when the device was opened.
        unsafe { self.raw.create_semaphore(&info, None) }.map_err(|e| format!("vkCreateSemaphore: {e}"))
    }
}

/// Things the GPU may still be reading, each kept until the frames that could read it finish.
pub struct InFlight<T> {
    next: u64,
    frames: VecDeque<Frame<T>>,
}

struct Frame<T> {
    id: u64,
    sealed: Instant,
    reported: bool,
    held: Vec<T>,
}

impl<T> Default for InFlight<T> {
    fn default() -> Self {
        Self { next: 0, frames: VecDeque::new() }
    }
}

impl<T: PartialEq> InFlight<T> {
    pub fn begin(&mut self, sealed: Instant) -> u64 {
        self.next += 1;
        self.frames.push_back(Frame { id: self.next, sealed, reported: false, held: Vec::new() });
        self.next
    }

    /// Keeps `item` until the newest frame finishes; gives it back when none is in flight.
    pub fn hold(&mut self, item: T) -> Option<T> {
        match self.frames.back_mut() {
            Some(frame) => {
                frame.held.push(item);
                None
            }
            None => Some(item),
        }
    }

    /// `item` is in use again, so no finished frame may let go of it.
    pub fn reclaim(&mut self, item: &T) {
        for frame in &mut self.frames {
            frame.held.retain(|held| held != item);
        }
    }

    /// Frame `id` finished, and with it every earlier one: what nothing reads any more.
    pub fn finish(&mut self, id: u64) -> Vec<T> {
        let mut free = Vec::new();
        while self.frames.front().is_some_and(|f| f.id <= id) {
            free.extend(self.frames.pop_front().into_iter().flat_map(|f| f.held));
        }
        free
    }

    /// The age of the oldest frame, once, when it is over `limit`.
    fn stuck(&mut self, limit: Duration) -> Option<Duration> {
        let oldest = self.frames.front_mut()?;
        let age = oldest.sealed.elapsed();
        (age > limit && !std::mem::replace(&mut oldest.reported, true)).then_some(age)
    }
}

#[derive(Default)]
pub struct ScanoutFences {
    /// None: every frame waits on the CPU.
    pub exporter: Option<FenceExporter>,
    pub in_flight: InFlight<WlBuffer>,
    /// Waiting on the CPU for now, to compare the two on one scene.
    paused: bool,
}

impl SpatilState {
    /// `debug_scanout_fence`: back to the CPU wait, or to the fence again.
    pub fn debug_scanout_fence(&mut self, on: bool) {
        if self.scanout_fences.exporter.is_none() {
            return tracing::warn!("debug_scanout_fence needs the real screen, started with [debug] scanout_fence = true");
        }
        self.scanout_fences.paused = !on;
    }

    /// The frame just submitted, as a fence for the display. None: wait on the CPU instead.
    pub(super) fn seal_frame(&mut self) -> Option<SealedFrame> {
        if self.scanout_fences.paused {
            return None;
        }
        match self.scanout_fences.exporter.as_mut()?.seal() {
            Ok(sealed) => sealed,
            Err(err) => {
                tracing::error!("scanout fence failed ({err}); waiting for the GPU on the CPU from now on");
                self.scanout_fences.exporter = None;
                None
            }
        }
    }

    /// Lets go of what `frame` could read once its fence signals.
    pub(super) fn watch_frame(&mut self, output: String, frame: SealedFrame) {
        let SealedFrame { fd, semaphore, sealed } = frame;
        let id = self.scanout_fences.in_flight.begin(sealed);
        let source = Generic::new(fd, Interest::READ, Mode::Level);
        let watched = self.loop_handle.insert_source(source, move |_, _, state: &mut SpatilState| {
            if let Some(slot) = state.outputs.by_name_mut(&output) {
                slot.frame_stats.record_gpu_done(sealed.elapsed());
            }
            if let Some(exporter) = state.scanout_fences.exporter.as_mut() {
                exporter.recycle(semaphore);
            }
            state.frame_finished(id);
            Ok(PostAction::Remove)
        });
        if let Err(err) = watched {
            tracing::error!("cannot watch a scanout fence ({err}); waiting for the GPU on the CPU from now on");
            self.scanout_fences.exporter = None;
            let _ = self.wgpu_state.device.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(super::drm::GPU_WAIT_TIMEOUT),
            });
            self.frame_finished(id);
        }
    }

    fn frame_finished(&mut self, id: u64) {
        let free = self.scanout_fences.in_flight.finish(id);
        if free.is_empty() {
            return;
        }
        for buffer in free {
            buffer.release();
        }
        if let Err(err) = self.display_handle.flush_clients() {
            tracing::warn!("failed to flush clients: {err}");
        }
    }

    /// With the display waiting, no CPU wait times out on a hung GPU: this reports it.
    pub(super) fn watch_for_hangs(&mut self) {
        let timer = Timer::from_duration(HANG_CHECK);
        let watched = self.loop_handle.insert_source(timer, |_, _, state: &mut SpatilState| {
            if let Some(age) = state.scanout_fences.in_flight.stuck(super::drm::GPU_WAIT_TIMEOUT) {
                tracing::error!("the GPU has not finished a frame for {age:?}; the display is waiting for it");
            }
            TimeoutAction::ToDuration(HANG_CHECK)
        });
        if let Err(err) = watched {
            tracing::warn!("no GPU hang check: {err}");
        }
    }
}

#[cfg(test)]
#[path = "../tests/backend/scanout_fence.rs"]
mod tests;
