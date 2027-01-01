use super::*;
use spatil_hud::night_light::{multiplier, tint_srgb8};

fn film() -> Sight {
    Sight {
        allowed: true,
        never_arrived: false,
        can_ask: true,
        on: true,
        locked: false,
        drawn: true,
        turned: false,
        fullscreen: true,
        at_rest: true,
        captured: false,
        over: None,
        screen: (1920, 1080),
        picture: Ok(Picture { part: [0.0, 0.0, 1920.0, 1080.0], covers: true, upright: true, solid: true, taken: true }),
        light: Light::Off,
    }
}

fn why(change: impl FnOnce(&mut Sight)) -> Option<Why> {
    let mut sight = film();
    change(&mut sight);
    decide(&sight).err()
}

fn why_picture(change: impl FnOnce(&mut Picture)) -> Option<Why> {
    why(|s| change(s.picture.as_mut().unwrap()))
}

#[test]
fn a_film_alone_on_the_screen_goes_straight() {
    assert_eq!(why(|_| ()), None);
}

#[test]
fn each_hindrance_is_named() {
    assert_eq!(why(|s| s.allowed = false), Some(Why::SwitchedOff));
    assert_eq!(why(|s| s.fullscreen = false), Some(Why::NothingFullscreen));
    assert_eq!(why(|s| s.never_arrived = true), Some(Why::NeverArrived));
    assert_eq!(why(|s| s.can_ask = false), Some(Why::CannotAsk));
    assert_eq!(why(|s| s.on = false), Some(Why::Off));
    assert_eq!(why(|s| s.locked = true), Some(Why::Locked));
    assert_eq!(why(|s| s.drawn = false), Some(Why::JustOn));
    assert_eq!(why(|s| s.turned = true), Some(Why::Turned));
    assert_eq!(why(|s| s.at_rest = false), Some(Why::Moving));
    assert_eq!(why(|s| s.captured = true), Some(Why::Captured));
    assert_eq!(why(|s| s.over = Some("the orb")), Some(Why::Over("the orb")));
    assert_eq!(why(|s| s.picture = Err(Why::NotAGpuPicture)), Some(Why::NotAGpuPicture));
    assert_eq!(why_picture(|p| p.covers = false), Some(Why::InParts));
    assert_eq!(why_picture(|p| p.solid = false), Some(Why::SeeThrough));
    assert_eq!(why_picture(|p| p.upright = false), Some(Why::PictureTurned));
    assert_eq!(why_picture(|p| p.taken = false), Some(Why::Format));
}

#[test]
fn a_piece_of_a_larger_buffer_is_fine_if_it_is_pixel_for_pixel() {
    assert_eq!(why_picture(|p| p.part = [64.0, 8.0, 1920.0, 1080.0]), None);
    assert_eq!(why_picture(|p| p.part = [0.5, 0.0, 1920.0, 1080.0]), Some(Why::Scaled));
    assert_eq!(why_picture(|p| p.part = [-1.0, 0.0, 1920.0, 1080.0]), Some(Why::Scaled));
    assert_eq!(why_picture(|p| p.part = [0.0, 0.0, 1280.0, 720.0]), Some(Why::Scaled));
}

#[test]
fn night_light_goes_straight_only_when_the_screen_does_it() {
    assert_eq!(why(|s| s.light = Light::On { by_screen: true }), None);
    assert_eq!(why(|s| s.light = Light::On { by_screen: false }), Some(Why::NightLight));
    assert_eq!(why(|s| s.light = Light::Fading), Some(Why::NightLightFades));
}

#[test]
fn a_buffer_is_held_until_the_next_one_has_landed() {
    let mut screen = OnScreen::default();
    screen.send(Some('a'));
    assert!(screen.holds(|b| *b == 'a'));
    screen.land();
    screen.send(Some('b'));
    assert!(screen.holds(|b| *b == 'a') && screen.holds(|b| *b == 'b'));
    screen.land();
    assert!(!screen.holds(|b| *b == 'a') && screen.holds(|b| *b == 'b'));
    screen.send(None);
    assert!(screen.holds(|b| *b == 'b') && !screen.is_straight());
    screen.land();
    assert!(!screen.holds(|_| true));
}

#[test]
fn one_that_never_landed_is_held_until_something_does() {
    let mut screen = OnScreen::default();
    screen.send(Some('a'));
    screen.land();
    screen.send(Some('b'));
    // The console was switched: no answer came.
    screen.send(None);
    assert!(screen.holds(|b| *b == 'a') && screen.holds(|b| *b == 'b'));
    screen.land();
    assert!(!screen.holds(|_| true));
}

#[test]
fn a_landing_without_a_flight_changes_nothing() {
    let mut screen = OnScreen::default();
    screen.send(Some('a'));
    screen.land();
    screen.land();
    assert!(screen.holds(|b| *b == 'a') && screen.is_straight());
}

#[test]
fn the_table_gives_the_colours_that_the_pass_gives() {
    // What Intel, AMD and older chips have.
    for size in [256, 1024, 4096, 262_145] {
        for kelvin in [1000.0, 2700.0, 4000.0, 6500.0] {
            let mult = multiplier(kelvin);
            let table = colour_table(mult, size);
            assert_eq!(table.len(), size);
            for value in 0..=255u8 {
                let at = f32::from(value) / 255.0 * (size - 1) as f32;
                let (below, t) = ((at as usize).min(size - 2), at - (at as usize).min(size - 2) as f32);
                let drawn = tint_srgb8([value; 3], mult);
                for channel in 0..3 {
                    let (a, b) = (f32::from(table[below][channel]), f32::from(table[below + 1][channel]));
                    let shown = (a + (b - a) * t) / 257.0;
                    assert!((shown - f32::from(drawn[channel])).abs() <= 0.52, "{size} {kelvin} {value}: {shown} {drawn:?}");
                }
            }
        }
    }
}
