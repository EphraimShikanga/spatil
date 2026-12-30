//! For tests/recording.py: a player that beeps at every whole second of the monotonic clock, or a
//! microphone that does so at every half and whose own clock can be wrong.
//!
//! `beeper player HERTZ 0` plays to the speakers. `beeper microphone HERTZ PPM` is a source;
//! `careless` after it: one that never says what time it is.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use pipewire as pw;
use pw::properties::properties;
use pw::spa::param::audio::{AudioFormat, AudioInfoRaw};
use pw::spa::pod::{Object, Pod, Value, serialize::PodSerializer};
use pw::spa::utils::{Direction, SpaTypes};
use pw::stream::{StreamBox, StreamFlags};

const RATE: f64 = 48_000.0;
const QUANTUM: usize = 1024;
const BEEP: f64 = 0.1;

fn now() -> f64 {
    let mut time = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: fills in the struct it is given.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut time) };
    time.tv_sec as f64 + time.tv_nsec as f64 / 1e9
}

fn main() -> Result<(), pw::Error> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let microphone = args[0] == "microphone";
    let careless = args.get(3).is_some_and(|word| word == "careless");
    let (hertz, ppm): (f64, f64) = (args[1].parse().unwrap(), args[2].parse().unwrap());
    let speed = 1.0 + ppm / 1e6;
    pw::init();
    // Kept to the end of the program, which is only ever killed.
    let main_loop = &*Box::leak(Box::new(pw::main_loop::MainLoopBox::new(None)?));
    let context = &*Box::leak(Box::new(pw::context::ContextBox::new(main_loop.loop_(), None)?));
    let core = &*Box::leak(Box::new(context.connect(None)?));
    let mut about = properties! {
        *pw::keys::MEDIA_TYPE => "Audio",
        *pw::keys::NODE_NAME => format!("beeper-{}", args[0]),
        *pw::keys::NODE_LATENCY => format!("{QUANTUM}/48000"),
    };
    let mut flags = StreamFlags::MAP_BUFFERS;
    if microphone {
        about.insert(*pw::keys::MEDIA_CLASS, "Audio/Source");
        about.insert("node.driver", "true");
        about.insert("priority.driver", "3000");
        about.insert("priority.session", "3000");
        flags |= StreamFlags::DRIVER;
    } else {
        about.insert(*pw::keys::MEDIA_CATEGORY, "Playback");
        flags |= StreamFlags::AUTOCONNECT;
    }
    let stream = &*Box::leak(Box::new(StreamBox::new(core, "beeper", about)?));
    // The moment of the next sample. A microphone counts by its own clock, a player asks.
    let mut moment = 0.0;
    let begins = if microphone { 0.5 } else { 0.0 };
    let clock = Rc::new(Cell::new(std::ptr::null_mut::<pw::spa::sys::spa_io_position>()));
    let given = clock.clone();
    let _listener = stream
        .add_local_listener::<()>()
        .io_changed(move |_, _, id, area, _| {
            if id == pw::spa::sys::SPA_IO_Position {
                given.set(area.cast());
            }
        })
        .process(move |stream, _| {
            let time = stream.time();
            let Some(mut buffer) = stream.dequeue_buffer() else { return };
            let frames = if microphone { QUANTUM } else { (buffer.requested() as usize).clamp(1, 4096) };
            let Some(data) = buffer.datas_mut().first_mut() else { return };
            let Some(bytes) = data.data() else { return };
            let frames = frames.min(bytes.len() / 8);
            if !microphone && let Ok(time) = time && time.rate().denom > 0 {
                let delay = time.delay() as f64 * f64::from(time.rate().num) / f64::from(time.rate().denom);
                let next = time.now() as f64 / 1e9 + delay + time.queued() as f64 / 8.0 / RATE;
                if (next - moment).abs() > 0.02 {
                    moment = next;
                }
            }
            // What it heard before now, and it hears nothing while nobody listens.
            let heard = now() - QUANTUM as f64 / RATE;
            if microphone && (heard - moment).abs() > 0.1 {
                moment = heard;
            }
            for both in bytes.as_chunks_mut::<8>().0.iter_mut().take(frames) {
                let since = (moment - begins).rem_euclid(1.0);
                let sample = if since < BEEP { (0.4 * (since * hertz * std::f64::consts::TAU).sin()) as f32 } else { 0.0 };
                both[..4].copy_from_slice(&sample.to_le_bytes());
                both[4..].copy_from_slice(&sample.to_le_bytes());
                moment += 1.0 / (RATE * speed);
            }
            let chunk = data.chunk_mut();
            *chunk.offset_mut() = 0;
            *chunk.stride_mut() = 8;
            *chunk.size_mut() = (frames * 8) as u32;
        })
        .register()?;

    let mut format = AudioInfoRaw::new();
    format.set_format(AudioFormat::F32LE);
    format.set_rate(RATE as u32);
    format.set_channels(2);
    let mut places = [0; pw::spa::param::audio::MAX_CHANNELS];
    places[..2].copy_from_slice(&[pw::spa::sys::SPA_AUDIO_CHANNEL_FL, pw::spa::sys::SPA_AUDIO_CHANNEL_FR]);
    format.set_position(places);
    let format = Object {
        type_: SpaTypes::ObjectParamFormat.as_raw(),
        id: pw::spa::param::ParamType::EnumFormat.as_raw(),
        properties: format.into(),
    };
    let bytes = PodSerializer::serialize(std::io::Cursor::new(Vec::new()), &Value::Object(format)).unwrap().0.into_inner();
    stream.connect(Direction::Output, None, flags, &mut [Pod::from_bytes(&bytes).unwrap()])?;

    let period = QUANTUM as f64 / RATE / speed;
    let _timer = microphone.then(|| {
        let timer = main_loop.loop_().add_timer(move |_| {
            if stream.is_driving() {
                // SAFETY: PipeWire's own area, for the driver to fill in before each round.
                if let Some(at) = unsafe { clock.get().as_mut() }.filter(|_| !careless) {
                    at.clock.nsec = (now() * 1e9) as u64;
                    at.clock.next_nsec = at.clock.nsec + (period * 1e9) as u64;
                    at.clock.rate = pw::spa::sys::spa_fraction { num: 1, denom: RATE as u32 };
                    at.clock.position += QUANTUM as u64;
                    at.clock.duration = QUANTUM as u64;
                    at.clock.rate_diff = speed;
                }
                let _ = stream.trigger_process();
            }
        });
        let _ = timer.update_timer(Some(Duration::from_secs_f64(period)), Some(Duration::from_secs_f64(period)));
        timer
    });
    main_loop.run();
    Ok(())
}
