use super::*;

fn take(of: Of, sound: Sound) -> Take {
    Take { of, cursor: true, sound, by_key: false }
}

fn words(take: &Take, config: &spatil_config::Recording) -> String {
    let words = arguments(take, None, config, Path::new("/v/a.mp4")).unwrap();
    words.iter().map(|word| word.to_string_lossy().into_owned()).collect::<Vec<_>>().join(" ")
}

#[test]
fn the_recorder_is_told_what_the_panel_and_the_config_say() {
    let config = spatil_config::Recording::default();
    let screen = take(Of::Screen("eDP-1".into()), Sound::Computer);
    assert_eq!(words(&screen, &config), "--orders --file /v/a.mp4 --screen eDP-1 --fps 60 --fps-processor 30 --quality 24 --sound computer --cursor");
    let config = spatil_config::Recording { fps: 500, quality: "small".into(), ..config };
    let area = Take { cursor: false, ..take(Of::Area { output: "DP-2".into(), piece: [4, 8, 640, 480] }, Sound::Both) };
    let said = words(&area, &config);
    assert!(said.contains("--screen DP-2 --area 4,8,640x480 --fps 60 --fps-processor 30 --quality 30 --sound computer,microphone"), "{said}");
    assert!(!said.contains("--cursor"));
    assert!(!words(&take(Of::Screen("a".into()), Sound::None), &config).contains("--sound"));
}

#[test]
fn lines_may_come_in_parts() {
    let mut told = b"{\"what\":\"started\"}\n{\"what\":\"no".to_vec();
    assert_eq!(whole_lines(&mut told).iter().filter_map(|line| read_line(line)).collect::<Vec<_>>(), [Said::Started { by_processor: false }]);
    told.extend(b"te\",\"about\":\"microphone\",\"text\":\"Gone.\"}\n");
    let note = Said::Note { about: "microphone".into(), text: "Gone.".into() };
    assert_eq!(whole_lines(&mut told).iter().filter_map(|line| read_line(line)).collect::<Vec<_>>(), [note]);
    assert_eq!(read_line(r#"{"what":"started","encoder":"processor"}"#), Some(Said::Started { by_processor: true }));
    assert!(told.is_empty() && read_line("nonsense").is_none());
}

#[test]
fn the_end_is_said_in_plain_words() {
    let screen = Of::Screen("a".into());
    assert_eq!(farewell("asked", "", &screen), ("Recording saved", String::new()));
    assert_eq!(farewell("gone", "", &screen).1, "The screen was unplugged. ");
    assert_eq!(farewell("disk", "The disk is almost full.", &screen), ("The recording stopped by itself", "The disk is almost full. ".into()));
}

#[test]
fn what_is_missing_is_named_and_a_microphone_that_hears_is_never_left_out() {
    assert_eq!(missing(Sound::Both, Sound::Both), None);
    assert_eq!(missing(Sound::Both, Sound::Computer), Some("Your microphone isn't in it"));
    assert_eq!(missing(Sound::Both, Sound::Microphone), Some("Only your microphone is in it"));
    assert_eq!(missing(Sound::Both, Sound::None), Some("It has no sound"));
    assert_eq!(missing(Sound::Microphone, Sound::None), Some("It has no sound"));
}
