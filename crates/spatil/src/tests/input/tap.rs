use super::*;

const SUPER: u32 = 133;
const SYM: u32 = 0xffeb;
const SOON: Duration = Duration::from_millis(400);

fn ms(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

fn down(now: Instant) -> Tap {
    let mut tap = Tap::default();
    tap.pressed(SUPER, SYM, true, now);
    tap
}

#[test]
fn down_and_up_soon_is_a_tap() {
    let now = Instant::now();
    assert_eq!(down(now).released(SUPER, now + ms(400), SOON), Some(SYM));
    assert_eq!(down(now).released(SUPER, now + ms(401), SOON), None, "held, then thought better of");
}

#[test]
fn anything_else_meanwhile_spoils_it() {
    let now = Instant::now();
    let mut tap = down(now);
    tap.pressed(24, 0x71, false, now + ms(50));
    assert_eq!(tap.released(24, now + ms(90), SOON), None);
    assert_eq!(tap.released(SUPER, now + ms(120), SOON), None, "Super+q");
    let mut tap = down(now);
    tap.spoil();
    assert_eq!(tap.released(SUPER, now + ms(50), SOON), None, "a click");
    let mut tap = Tap::default();
    tap.pressed(SUPER, SYM, false, now);
    assert_eq!(tap.released(SUPER, now + ms(50), SOON), None, "Ctrl was held");
    let mut tap = down(now);
    assert_eq!(tap.released(24, now + ms(20), SOON), None, "a key that was already down");
    assert_eq!(tap.released(SUPER, now + ms(50), SOON), None);
}

#[test]
fn a_mouse_that_is_nudged_doesnt_count() {
    let now = Instant::now();
    let mut tap = down(now);
    tap.moved(2.0, 0.0);
    tap.moved(1.0, 1.0);
    assert_eq!(tap.released(SUPER, now + ms(50), SOON), Some(SYM));
    let mut tap = down(now);
    tap.moved(3.0, 0.0);
    tap.moved(0.0, 3.0);
    assert_eq!(tap.released(SUPER, now + ms(50), SOON), None);
    let mut tap = down(now);
    tap.moved(-3.0, 0.0);
    tap.moved(3.0, 0.0);
    assert_eq!(tap.released(SUPER, now + ms(50), SOON), Some(SYM));
}
