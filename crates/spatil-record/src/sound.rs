//! What the computer plays and what the microphone hears, from PipeWire.

use std::sync::mpsc::Sender;

use pipewire as pw;
use pw::properties::properties;
use pw::spa::param::audio::{AudioFormat, AudioInfoRaw};
use pw::spa::param::ParamType;
use pw::spa::pod::{Object, Pod, Value, serialize::PodSerializer};
use pw::spa::utils::{Direction, SpaTypes};
use pw::stream::{StreamBox, StreamFlags, StreamState};

use crate::mix::{RATE, Sample};
use crate::record::Work;

/// No sound that was just handed over is told a time this far from now.
const WRONG_NS: i64 = 500_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Computer,
    Microphone,
}

/// Listens until the program ends. Errors at the start come back; later ones as `Work::SoundLost`.
pub fn listen(sources: Vec<Source>, out: Sender<Work>) -> Result<(), String> {
    let (told, begun) = std::sync::mpsc::channel();
    let run = move || {
        let failed = run(&sources, &out, &told).err();
        let _ = told.send(Err(failed.map_or_else(|| "the sound server ended".into(), |err| err.to_string())));
        let _ = out.send(Work::SoundLost(None));
    };
    std::thread::Builder::new().name("sound".into()).spawn(run).map_err(|err| err.to_string())?;
    begun.recv().map_err(|err| err.to_string())?
}

fn run(sources: &[Source], out: &Sender<Work>, told: &Sender<Result<(), String>>) -> Result<(), pw::Error> {
    pw::init();
    let main_loop = pw::main_loop::MainLoopBox::new(None)?;
    let context = pw::context::ContextBox::new(main_loop.loop_(), None)?;
    let core = context.connect(None)?;
    let _core_listener = core
        .add_listener_local()
        .error({
            let raw = main_loop.as_raw_ptr();
            move |id, _, _, _| {
                if id == pw::core::PW_ID_CORE {
                    // SAFETY: called from this loop's own thread, while it runs.
                    unsafe { pw::sys::pw_main_loop_quit(raw) };
                }
            }
        })
        .register();

    let format = format();
    let mut streams = Vec::new();
    for (index, source) in sources.iter().enumerate() {
        let mut about = properties! {
            *pw::keys::MEDIA_TYPE => "Audio",
            *pw::keys::MEDIA_CATEGORY => "Capture",
            *pw::keys::MEDIA_ROLE => "Production",
            *pw::keys::NODE_NAME => "spatil-record",
            *pw::keys::APP_NAME => "Spatil",
        };
        if *source == Source::Computer {
            about.insert(*pw::keys::STREAM_CAPTURE_SINK, "true");
        }
        let stream = StreamBox::new(&core, "Recording", about)?;
        let (lost, heard) = (out.clone(), out.clone());
        let mut before = 0;
        let listener = stream
            .add_local_listener::<()>()
            .state_changed(move |_, _, _, now| {
                if let StreamState::Error(_) = now {
                    let _ = lost.send(Work::SoundLost(Some(index)));
                }
            })
            .process(move |stream, _| {
                let Ok(time) = stream.time() else { return };
                let Some(mut buffer) = stream.dequeue_buffer() else { return };
                let Some(data) = buffer.datas_mut().first_mut() else { return };
                let (from, bytes) = (data.chunk().offset() as usize, data.chunk().size() as usize);
                let Some(bytes) = data.data().and_then(|data| data.get(from..from + bytes)) else { return };
                let samples: Vec<Sample> = bytes
                    .as_chunks::<8>()
                    .0
                    .iter()
                    .map(|both| [0, 4].map(|at| f32::from_le_bytes([both[at], both[at + 1], both[at + 2], both[at + 3]])))
                    .collect();
                if samples.is_empty() || time.rate().denom == 0 {
                    return;
                }
                let delay = i128::from(time.delay()) * 1_000_000_000 * i128::from(time.rate().num) / i128::from(time.rate().denom);
                let kept = (samples.len() as i64 + time.buffered() as i64) * 1_000_000_000 / RATE;
                // A program that is a microphone may forget to say what time it is, and says the same for ever.
                let (said, real) = (time.now(), crate::now());
                let now = if said == before || (real - said).abs() > WRONG_NS { real } else { said };
                before = said;
                let _ = heard.send(Work::Sound { index, at: now - delay as i64 - kept, samples });
            })
            .register()?;
        let pod = Pod::from_bytes(&format).expect("a format");
        stream.connect(Direction::Input, None, StreamFlags::AUTOCONNECT | StreamFlags::MAP_BUFFERS, &mut [pod])?;
        streams.push((stream, listener));
    }
    let _ = told.send(Ok(()));
    main_loop.run();
    Ok(())
}

fn format() -> Vec<u8> {
    let mut about = AudioInfoRaw::new();
    about.set_format(AudioFormat::F32LE);
    about.set_rate(RATE as u32);
    about.set_channels(2);
    let mut places = [0; pw::spa::param::audio::MAX_CHANNELS];
    places[..2].copy_from_slice(&[pw::spa::sys::SPA_AUDIO_CHANNEL_FL, pw::spa::sys::SPA_AUDIO_CHANNEL_FR]);
    about.set_position(places);
    let format = Object {
        type_: SpaTypes::ObjectParamFormat.as_raw(),
        id: ParamType::EnumFormat.as_raw(),
        properties: about.into(),
    };
    let bytes = PodSerializer::serialize(std::io::Cursor::new(Vec::new()), &Value::Object(format));
    bytes.expect("a format").0.into_inner()
}
