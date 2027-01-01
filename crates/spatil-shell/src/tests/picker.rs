use super::*;

const SCREEN: [f32; 4] = [0.0, 0.0, 1920.0, 1080.0];

fn picker(windows: usize, screens: usize) -> Picker {
    let offer = |name: String, screen| Offer { name, about: String::new(), picture: None, screen };
    let windows = (0..windows).map(|i| offer(format!("window {i}"), false));
    Picker { offers: windows.chain((0..screens).map(|i| offer(format!("screen {i}"), true))).collect(), ..Picker::default() }
}

fn seen(picker: &Picker, screen: [f32; 4]) -> Vec<usize> {
    picker.layout(screen, "sans-serif").tiles.iter().map(|(i, _)| *i).collect()
}

#[test]
fn nothing_is_chosen_until_you_choose() {
    let mut p = picker(3, 1);
    assert_eq!(p.chosen, None);
    p.arrow(Way::Down, SCREEN);
    assert_eq!(p.chosen, Some(0), "the first arrow takes the first one");
}

#[test]
fn arrows_go_through_windows_and_on_to_the_screens() {
    let mut p = picker(5, 2);
    p.choose(2, SCREEN);
    p.arrow(Way::Down, SCREEN);
    assert_eq!(p.chosen, Some(4), "the line below is shorter: its last one");
    p.arrow(Way::Down, SCREEN);
    assert_eq!(p.chosen, Some(6), "the second screen, below the second window");
    p.arrow(Way::Down, SCREEN);
    p.arrow(Way::Right, SCREEN);
    assert_eq!(p.chosen, Some(6), "and no further");
    p.arrow(Way::Up, SCREEN);
    p.arrow(Way::Left, SCREEN);
    assert_eq!(p.chosen, Some(3));
}

#[test]
fn tab_goes_round() {
    let mut p = picker(1, 1);
    p.step(true, SCREEN);
    p.step(true, SCREEN);
    assert_eq!(p.chosen, Some(1));
    p.step(true, SCREEN);
    assert_eq!(p.chosen, Some(0));
    p.step(false, SCREEN);
    assert_eq!(p.chosen, Some(1));
}

#[test]
fn everything_is_on_the_card_and_the_card_is_on_the_screen() {
    for screen in [SCREEN, [0.0, 0.0, 1280.0, 720.0], [0.0, 0.0, 720.0, 1280.0], [0.0, 0.0, 500.0, 900.0]] {
        for (windows, screens) in [(0, 1), (1, 1), (6, 2), (40, 3)] {
            let layout = picker(windows, screens).layout(screen, "sans-serif");
            let [x, y, w, h] = layout.card;
            assert!(x >= 0.0 && y >= 0.0 && x + w <= screen[2] && y + h <= screen[3], "{screen:?} {windows}: {:?}", layout.card);
            for (i, [tx, ty, tw, th]) in &layout.tiles {
                assert!(*tx >= x && tx + tw <= x + w && *ty >= y + HEAD && ty + th <= layout.share[1], "{screen:?} {i}");
            }
        }
    }
}

#[test]
fn what_you_choose_is_always_in_sight() {
    let mut p = picker(40, 2);
    for screen in [SCREEN, [0.0, 0.0, 1280.0, 720.0]] {
        for _ in 0..100 {
            p.step(true, screen);
            assert!(seen(&p, screen).contains(&p.chosen.unwrap()));
        }
    }
}

#[test]
fn the_wheel_reaches_every_one_and_stops_there() {
    let mut p = picker(20, 1);
    p.scroll(100, SCREEN);
    assert_eq!(seen(&p, SCREEN).last(), Some(&20));
    p.scroll(-100, SCREEN);
    assert_eq!(seen(&p, SCREEN)[0], 0);
    let mut few = picker(2, 1);
    few.scroll(5, SCREEN);
    assert_eq!(seen(&few, SCREEN), [0, 1, 2]);
}

#[test]
fn a_click_finds_what_is_drawn_there() {
    let p = picker(4, 1);
    let layout = p.layout(SCREEN, "sans-serif");
    let middle = |r: [f32; 4]| [r[0] + r[2] / 2.0, r[1] + r[3] / 2.0];
    for (i, rect) in &layout.tiles {
        assert_eq!(p.hit(middle(*rect), SCREEN, "sans-serif"), Some(Hit::Offer(*i)));
    }
    assert_eq!(p.hit(middle(layout.share), SCREEN, "sans-serif"), Some(Hit::Share));
    assert_eq!(p.hit(middle(layout.no), SCREEN, "sans-serif"), Some(Hit::No));
    assert_eq!(p.hit([3.0, 3.0], SCREEN, "sans-serif"), None);
}

#[test]
fn a_window_that_closes_leaves_the_choice_alone() {
    let mut p = picker(4, 1);
    p.choose(3, SCREEN);
    let mut left = p.offers.clone();
    left.remove(1);
    p.put_offers(left.clone(), Some(2), SCREEN);
    assert_eq!(p.offers[p.chosen.unwrap()].name, "window 3");
    left.remove(2);
    p.put_offers(left, None, SCREEN);
    assert_eq!(p.chosen, None, "the chosen one closed: nothing is chosen in its place");
}

#[test]
fn it_fits_the_smallest_screen_at_twice_the_size() {
    let small = [0.0, 0.0, 640.0, 400.0];
    let layout = picker(5, 2).layout(small, "sans-serif");
    let [x, y, w, h] = layout.card;
    assert!(x >= 0.0 && y >= 0.0 && x + w <= 640.0 && y + h <= 400.0, "{:?}", layout.card);
    assert_eq!(layout.tiles.len(), 2, "one line of what there is");
}
