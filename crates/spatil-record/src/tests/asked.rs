use super::*;

fn asked(line: &str) -> Result<Asked, String> {
    read(line.split_whitespace().map(OsString::from))
}

#[test]
fn everything_can_be_said() {
    let all = asked("--file a.mp4 --screen eDP-1 --area 4,8,640x480 --sound computer,microphone --cursor --fps 50 --quality 20").unwrap();
    assert!(matches!(all.target, Target::Screen(Some(name)) if name == "eDP-1"));
    assert_eq!(all.part, Some(Rect { x: 4, y: 8, w: 640, h: 480 }));
    assert_eq!(all.sounds, [Source::Computer, Source::Microphone]);
    assert_eq!((all.cursor, all.fps, all.fps_processor, all.quality), (true, 50, 30, 20));
}

#[test]
fn what_makes_no_sense_is_refused() {
    for line in ["", "--file", "--file a --fps 0", "--file a --area 1,2,3", "--file a --area 0,0,8x8", "--file a --sound radio", "--file a --what"] {
        assert!(asked(line).is_err(), "{line}");
    }
    assert!(asked("--list").is_ok());
}

#[test]
fn an_order_is_a_word_and_its_time() {
    assert_eq!(order("quiet 12"), Some(Order::Quiet(12)));
    assert_eq!(order("aloud 9000000000"), Some(Order::Aloud(9_000_000_000)));
    assert_eq!(order("stop"), Some(Order::Stop));
    assert_eq!([order("quiet"), order("quiet soon"), order("louder 3"), order("")], [None; 4]);
}
