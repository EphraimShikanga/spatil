use super::*;

const MS: i64 = 1_000_000;

fn heard(quiet: &Quiet, at: i64) -> usize {
    let mut samples = vec![[1.0; 2]; 480];
    quiet.hush(at, &mut samples);
    samples.iter().filter(|sample| **sample == [1.0; 2]).count()
}

#[test]
fn silence_starts_and_ends_within_a_buffer_of_sound() {
    let mut quiet = Quiet::default();
    assert_eq!(heard(&quiet, 0), 480);
    quiet.begin(105 * MS);
    assert_eq!(heard(&quiet, 90 * MS), 480);
    assert_eq!(heard(&quiet, 100 * MS), 240);
    assert_eq!(heard(&quiet, 5000 * MS), 0);
    quiet.end(6002 * MS + MS / 2);
    assert_eq!(heard(&quiet, 5990 * MS), 0);
    assert_eq!(heard(&quiet, 6000 * MS), 360);
    assert_eq!(heard(&quiet, 6010 * MS), 480);
}

#[test]
fn a_second_silence_keeps_the_first() {
    let mut quiet = Quiet::default();
    quiet.begin(100 * MS);
    quiet.begin(200 * MS);
    quiet.end(300 * MS);
    quiet.end(900 * MS);
    quiet.begin(400 * MS);
    assert_eq!([heard(&quiet, 90 * MS), heard(&quiet, 100 * MS), heard(&quiet, 290 * MS)], [480, 0, 0]);
    assert_eq!([heard(&quiet, 300 * MS), heard(&quiet, 390 * MS), heard(&quiet, 400 * MS)], [480, 480, 0]);
}

#[test]
fn a_sound_that_leaves_is_told_once_and_again_when_it_comes_back() {
    let (mut sound, begin) = (Heard::default(), 50_000 * MS);
    assert!(sound.check(0, begin, begin + 2900 * MS).is_none());
    assert!(matches!(sound.check(0, begin, begin + 3100 * MS), Some(News::Silent(0))));
    assert!(sound.check(0, begin, begin + 9000 * MS).is_none() && sound.leave(0).is_none());
    assert!(sound.hear(begin + 9500 * MS));
    assert!(!sound.hear(begin + 9510 * MS));
    assert!(sound.check(0, begin, begin + 12_000 * MS).is_none());
    assert!(matches!(sound.check(0, begin, begin + 13_000 * MS), Some(News::SoundLost(Some(0)))));
    assert!(sound.leave(0).is_none());
}
