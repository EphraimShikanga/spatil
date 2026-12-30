use super::*;

const PERIOD: Duration = Duration::from_millis(16);

#[test]
fn frames_keep_their_beat_when_each_is_a_little_late() {
    let start = Instant::now();
    let late = start + Duration::from_millis(3);
    assert_eq!(next_due(start, late, PERIOD), start + PERIOD);
}

#[test]
fn missed_frames_are_left_out_not_made_up() {
    let start = Instant::now();
    let next = next_due(start, start + Duration::from_millis(70), PERIOD);
    assert_eq!(next, start + PERIOD * 5);
}

#[test]
fn the_next_frame_is_never_in_the_past() {
    let start = Instant::now();
    for ms in 0..100 {
        let now = start + Duration::from_millis(ms);
        assert!(next_due(start, now, PERIOD) > now, "{ms} ms late");
    }
}
