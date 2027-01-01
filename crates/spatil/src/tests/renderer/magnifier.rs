use super::*;

/// Only measures: `cargo test --release -p spatil the_time_of_a_frame -- --ignored --nocapture`.
#[test]
#[ignore]
fn the_time_of_a_frame() {
    let (_, device, queue) = spatil_hud::render::gpu::headless(|_| wgpu::Features::empty()).unwrap();
    let format = spatil_hud::render::snapshot::FORMAT;
    let magnifier = MagnifierPipeline::new(&device, format);
    for size in [(1920, 1080), (3840, 2160)] {
        let (glass, screen) = (magnifier.glass(&device, size), magnifier.glass(&device, size));
        let words = magnifier.words(&device, &queue, &TrayPixmap { width: 800, height: 200, bgra: vec![128; 800 * 200 * 4] });
        let shown = Shown { part: [0.3, 0.3, 0.25, 0.25], words: Some((&words, [0.3, 0.7, 0.4, 0.2])), light: [1.0; 3] };
        let wait = || device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        magnifier.draw(&device, &queue, &glass, Transform::Normal, &shown, &screen.view);
        wait();
        let began = std::time::Instant::now();
        for _ in 0..500 {
            magnifier.draw(&device, &queue, &glass, Transform::Normal, &shown, &screen.view);
        }
        wait();
        println!("{size:?}: {:.3} ms", began.elapsed().as_secs_f64() * 2.0);
    }
}
