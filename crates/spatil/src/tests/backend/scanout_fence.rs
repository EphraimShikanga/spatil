use super::*;

fn flight() -> InFlight<u32> {
    InFlight::default()
}

#[test]
fn nothing_in_flight_gives_the_item_straight_back() {
    assert_eq!(flight().hold(7), Some(7));
}

#[test]
fn an_item_waits_for_the_newest_frame() {
    let mut f = flight();
    let first = f.begin(Instant::now());
    let second = f.begin(Instant::now());
    assert_eq!(f.hold(7), None);
    assert!(f.finish(first).is_empty());
    assert_eq!(f.finish(second), vec![7]);
    assert_eq!(f.hold(8), Some(8));
}

#[test]
fn a_later_frame_finishing_covers_the_earlier_ones() {
    let mut f = flight();
    let first = f.begin(Instant::now());
    f.hold(1);
    let second = f.begin(Instant::now());
    f.hold(2);
    assert_eq!(f.finish(second), vec![1, 2]);
    assert!(f.finish(first).is_empty());
}

#[test]
fn an_item_in_use_again_is_not_let_go() {
    let mut f = flight();
    let frame = f.begin(Instant::now());
    f.hold(1);
    f.hold(2);
    f.reclaim(&1);
    assert_eq!(f.finish(frame), vec![2]);
}

#[test]
fn a_stuck_frame_is_reported_once() {
    let mut f = flight();
    f.begin(Instant::now() - Duration::from_secs(5));
    assert!(f.stuck(Duration::from_secs(10)).is_none());
    assert!(f.stuck(Duration::from_secs(2)).is_some());
    assert!(f.stuck(Duration::from_secs(2)).is_none());
}

/// Needs a Vulkan GPU: `cargo test -p spatil scanout_fence -- --ignored`.
#[test]
#[ignore]
fn a_sealed_frame_signals_after_its_work() {
    let instance = spatil_hud::render::gpu::vulkan_instance();
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    let (device, queue, mut exporter) = open_device(&adapter, wgpu::Features::empty()).unwrap();
    let size = 64 << 20;
    let usage = wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST;
    let buffer = |_| device.create_buffer(&wgpu::BufferDescriptor { label: None, size, usage, mapped_at_creation: false });
    let [a, b] = [0, 1].map(buffer);
    let mut pending = 0;
    for _ in 0..50 {
        for _ in 0..2 {
            let mut encoder = device.create_command_encoder(&Default::default());
            for _ in 0..4 {
                encoder.copy_buffer_to_buffer(&a, 0, &b, 0, size);
                encoder.copy_buffer_to_buffer(&b, 0, &a, 0, size);
            }
            queue.submit([encoder.finish()]);
        }
        let Some(frame) = exporter.seal().unwrap() else { continue };
        let readable = |ms| {
            let mut poll = libc::pollfd { fd: std::os::fd::AsRawFd::as_raw_fd(&frame.fd), events: libc::POLLIN, revents: 0 };
            unsafe { libc::poll(&mut poll, 1, ms) == 1 }
        };
        pending += u32::from(!readable(0));
        assert!(readable(2000), "the fence never signalled");
        let done = device.poll(wgpu::PollType::Wait { submission_index: None, timeout: Some(Duration::from_millis(5)) });
        assert!(done.is_ok(), "the fence signalled before the GPU was done");
        exporter.recycle(frame.semaphore);
    }
    assert!(pending > 25, "the fence was already signalled {} times of 50", 50 - pending);
    assert_eq!(exporter.idle.len(), 1, "one semaphore serves every frame");
}
