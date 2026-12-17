use super::*;
use zbus::zvariant::Value;

fn owned(v: Value<'_>) -> OwnedValue {
    OwnedValue::try_from(v).expect("owned")
}

#[test]
fn metadata_yields_title_artists_art_and_length() {
    let mut meta = HashMap::new();
    meta.insert("xesam:title".to_string(), owned(Value::from("Slow Afternoon")));
    meta.insert(
        "xesam:artist".to_string(),
        owned(Value::from(vec!["Lua Ensemble".to_string(), "Guest".to_string()])),
    );
    meta.insert("mpris:artUrl".to_string(), owned(Value::from("file:///tmp/art.png")));
    meta.insert("mpris:length".to_string(), owned(Value::from(200_000_000i64)));
    let track = parse_track(&meta);
    assert_eq!(track.title, "Slow Afternoon");
    assert_eq!(track.artist, "Lua Ensemble, Guest");
    assert_eq!(track.art_url, "file:///tmp/art.png");
    assert_eq!(track.length_us, 200_000_000);
}

#[test]
fn missing_or_odd_metadata_degrades_to_empty() {
    let mut meta = HashMap::new();
    meta.insert("mpris:length".to_string(), owned(Value::from(5_000_000u64)));
    meta.insert("xesam:artist".to_string(), owned(Value::from("Solo")));
    let track = parse_track(&meta);
    assert_eq!(track.title, "");
    assert_eq!(track.artist, "Solo", "a bare string artist is accepted too");
    assert_eq!(track.length_us, 5_000_000, "u64 lengths are read as well");
}

#[test]
fn progress_is_a_fraction_and_paused_does_not_advance() {
    let now = NowPlaying {
        bus: String::new(),
        track: Track { length_us: 100, ..Track::default() },
        playback: Playback::Paused,
        position_us: 38,
        rate: 1.0,
        at: Instant::now() - std::time::Duration::from_secs(5),
    };
    assert!((now.progress() - 0.38).abs() < 1e-6);
    let unknown = NowPlaying { track: Track::default(), ..now };
    assert_eq!(unknown.progress(), 0.0);
}
