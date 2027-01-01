use super::*;

const SILENT: Duration = Duration::from_secs(5);

fn ms(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

/// Looks whenever it asks to be looked at, late by so much each time. When it was found frozen.
fn frozen_after(late: Duration, looks: usize) -> Option<Duration> {
    let start = Instant::now();
    let (mut asked, mut now) = (Asked::new(start, SILENT), start);
    for _ in 0..looks {
        match asked.look(now, SILENT) {
            Some(at) => now = at + late,
            None => return Some(now - start),
        }
    }
    None
}

#[test]
fn an_app_that_says_nothing_is_frozen_once_its_time_is_up() {
    assert_eq!(frozen_after(ms(0), 10), Some(SILENT + DOUBT));
    assert_eq!(frozen_after(ms(16), 10), Some(SILENT + DOUBT + ms(32)));
}

#[test]
fn looking_early_changes_nothing() {
    let start = Instant::now();
    let mut asked = Asked::new(start, SILENT);
    for early in [0, 1000, 4999] {
        assert_eq!(asked.look(start + ms(early), SILENT), Some(start + SILENT));
    }
    assert!(!asked.frozen && !asked.doubt);
}

/// Spatil was stopped or too busy to hear an answer.
#[test]
fn an_app_gets_its_time_again_after_spatil_was_away() {
    let start = Instant::now();
    let mut asked = Asked::new(start, SILENT);
    let back = start + Duration::from_secs(60);
    assert_eq!(asked.look(back, SILENT), Some(back + SILENT));
    assert_eq!(asked.look(back + SILENT, SILENT), Some(back + SILENT + DOUBT), "and the same doubt");
    assert_eq!(asked.look(back + SILENT + DOUBT, SILENT), None);
    assert_eq!(frozen_after(LATE + ms(1), 50), None, "one that is always late blames nobody");
}

#[test]
fn a_long_name_is_cut_between_letters() {
    assert_eq!(shortened("Inbox"), "Inbox");
    let cut = shortened("Überlange Überschriften über Übergröße");
    assert!(cut.ends_with('\u{2026}') && cut.chars().count() <= LONGEST_NAME + 1, "{cut}");
}
