use super::*;
use crate::card::{WIDTH, anchor};
use crate::geom::Rect as Zone;
use crate::panels::displays::Held;
use crate::sample::SessionAction;

const PANELS: [Panel; 15] = [
    Panel::Overview,
    Panel::Wifi,
    Panel::Bluetooth,
    Panel::Sound,
    Panel::Battery,
    Panel::Session,
    Panel::Capture,
    Panel::Alerts,
    Panel::Calendar,
    Panel::Windows,
    Panel::Map,
    Panel::AgentAsk,
    Panel::AgentPlan,
    Panel::AgentRun,
    Panel::Displays,
];

/// The card as it is once it has come to rest, without a screen to draw it on.
pub(crate) fn draw(shell: &mut Shell) {
    for _ in 0..40 {
        shell.card.shown = shell.card.top();
        shell.card.hits.clear();
        let corner = shell.orb_corner();
        let card = anchor(corner, [shell.zone.w as f32 - 80.0, shell.zone.h as f32 - 80.0, 56.0, 56.0], shell.panel_height(shell.card.shown));
        assert_eq!(card[2], WIDTH);
        let mut canvas = Canvas::new(&shell.theme.font, false);
        canvas.alpha = 1.0;
        shell.draw_inside(&mut canvas, card, corner);
        let moves = shell.tick_scroll(0.016) | shell.tick_keys(16.0);
        if !moves {
            return;
        }
    }
}

fn on(panel: Panel) -> Shell {
    on_a_screen(panel, 1080)
}

fn on_a_screen(panel: Panel, height: i32) -> Shell {
    spatil_hud::text::ensure_fonts();
    let mut shell = Shell::new(&spatil_config::SpatilConfig::default());
    shell.use_samples();
    shell.zone = Zone { x: 0, y: 0, w: 1920, h: height };
    // Nothing slides, so one drawing is enough.
    shell.theme.still = true;
    shell.open_orb();
    shell.card_push(panel);
    shell.take_keys();
    draw(&mut shell);
    shell
}

fn press(shell: &mut Shell, keys: &[PanelKey]) -> Target {
    draw(shell);
    for key in keys {
        shell.panel_key(*key);
        draw(shell);
    }
    shell.keys_at().cloned().expect("the keys are on something")
}

/// The same without drawing, for what only walks.
fn pressed(shell: &mut Shell, key: PanelKey) -> Target {
    shell.panel_key(key);
    shell.keys_at().cloned().expect("the keys are on something")
}

fn stops(shell: &Shell) -> Vec<Target> {
    shell.keys_stops().into_iter().map(|stop| stop.target).collect()
}

#[test]
fn tab_comes_to_everything_in_every_panel() {
    for panel in PANELS {
        let mut shell = on(panel);
        let day = shell.calendar_day_at();
        let all: Vec<Target> = stops(&shell).into_iter().filter(|stop| !matches!(stop, Target::CalendarDay(other) if *other != day)).collect();
        let first = press(&mut shell, &[]);
        for key in [PanelKey::Next, PanelKey::Previous] {
            let mut seen = vec![first.clone()];
            while seen.len() < all.len() {
                seen.push(pressed(&mut shell, key));
            }
            assert!(all.iter().all(|stop| seen.contains(stop)), "{panel:?} {key:?}: {all:?} but {seen:?}");
            assert_eq!(pressed(&mut shell, key), first, "{panel:?} {key:?}: and round again");
        }
    }
}

#[test]
fn arrows_come_to_everything_in_every_panel() {
    use PanelKey::*;
    for panel in PANELS {
        let mut shell = on(panel);
        let all = stops(&shell);
        let mut seen = vec![press(&mut shell, &[])];
        let mut next = 0;
        while next < seen.len() {
            for key in [Left, Right, Up, Down] {
                shell.card.keys.at = Some(seen[next].clone());
                shell.panel_key(key);
                let to = shell.keys_at().cloned().filter(|to| !seen.contains(to));
                seen.extend(to);
            }
            next += 1;
        }
        // A slider keeps left and right, so what is beside it can take Tab.
        let beside = |stop: &Target| panel == Panel::Sound && *stop == Target::Speaker;
        let missed: Vec<&Target> = all.iter().filter(|stop| !seen.contains(stop) && !beside(stop)).collect();
        assert!(missed.is_empty(), "{panel:?}: {missed:?}");
    }
}

#[test]
fn the_keys_begin_where_something_is_to_do() {
    let first = |panel| press(&mut on(panel), &[]);
    assert_eq!(first(Panel::Overview), Target::Destination(Destination::Alerts));
    assert_eq!(first(Panel::AgentAsk), Target::AskField);
    assert_eq!(first(Panel::Session), Target::SessionLock);
    assert_eq!(first(Panel::Alerts), Target::AlertBody(0));
    assert!(!matches!(first(Panel::Wifi), Target::Back | Target::WifiSwitch));
}

#[test]
fn back_is_where_you_came_from() {
    use PanelKey::*;
    let mut shell = on(Panel::Overview);
    shell.jump_to(Target::Output);
    draw(&mut shell);
    press(&mut shell, &[Press]);
    assert_eq!(shell.card.top(), Panel::Sound);
    shell.card_escape();
    assert_eq!(press(&mut shell, &[]), Target::Output);
    shell.card_escape();
    assert!(!shell.orb_expanded() && !shell.panel_has_keys());

    let mut shell = on(Panel::Alerts);
    shell.card_escape();
    assert_eq!(press(&mut shell, &[]), Target::Destination(Destination::Alerts), "opened right there");
}

#[test]
fn a_list_that_changes_keeps_the_ring_on_the_same_thing() {
    use PanelKey::*;
    let mut shell = on(Panel::Alerts);
    let alert = |shell: &Shell| match shell.keys_at() {
        Some(Target::AlertBody(i) | Target::AlertStack(i)) => shell.demo.alerts[*i].title.clone(),
        other => panic!("{other:?}"),
    };
    let (first, second) = (shell.demo.alerts[0].title.clone(), shell.demo.alerts[1].title.clone());
    assert_eq!(alert(&shell), first);
    shell.demo.alerts.insert(0, crate::sample::Alert { title: "New".into(), ..Default::default() });
    draw(&mut shell);
    assert_eq!(alert(&shell), first, "one came above it");
    press(&mut shell, &[Delete]);
    assert_eq!(alert(&shell), second, "the next one has its place");
    while shell.demo.alerts.len() > 1 {
        press(&mut shell, &[Delete]);
    }
    assert_eq!(alert(&shell), "New", "and after the last the one before it");
    press(&mut shell, &[Delete]);
    assert!(shell.demo.alerts.is_empty() && shell.keys_at().is_some());
}

#[test]
fn an_alerts_buttons_come_before_the_next_alert() {
    use PanelKey::*;
    let mut shell = on(Panel::Alerts);
    let i = shell.demo.alerts.iter().position(|alert| !alert.actions.is_empty()).unwrap();
    shell.jump_to(Target::AlertBody(i));
    draw(&mut shell);
    assert_eq!(press(&mut shell, &[Down]), Target::AlertAction(i, 0));
    assert_eq!(press(&mut shell, &[Up]), Target::AlertBody(i));
    assert!(matches!(press(&mut shell, &[Down, Down]), Target::AlertBody(n) | Target::AlertStack(n) if n == i + 1));
}

#[test]
fn a_password_is_typed_where_the_ring_is() {
    use PanelKey::*;
    let mut shell = on(Panel::Wifi);
    let net = shell.control_data().networks.iter().find(|n| n.secured && !n.saved && !n.enterprise).cloned().unwrap();
    shell.jump_to(Target::Network(net.ssid.clone()));
    draw(&mut shell);
    assert_eq!(press(&mut shell, &[Press]), Target::Password);
    assert!(shell.hud_input_focused());
    assert_eq!(shell.typing_at(), shell.card_target_rect(&Target::Password), "a caret would tell how long it is");
    assert_eq!(press(&mut shell, &[Down, Right]), Target::Connect);
    assert!(!shell.hud_input_focused());
    assert_eq!(press(&mut shell, &[Left, Press]), Target::Network(net.ssid));
}

#[test]
fn a_question_begins_on_cancel() {
    use PanelKey::*;
    let mut shell = on(Panel::Session);
    shell.jump_to(Target::SessionRow(SessionAction::ShutDown));
    draw(&mut shell);
    assert_eq!(press(&mut shell, &[Press]), Target::SessionCancel);
    assert_eq!(press(&mut shell, &[Press]), Target::SessionRow(SessionAction::ShutDown));
}

#[test]
fn days_are_walked_and_their_events_listed() {
    use PanelKey::*;
    let mut shell = on(Panel::Calendar);
    let today = shell.calendar_day_at();
    shell.jump_to(Target::MonthNext);
    draw(&mut shell);
    assert_eq!(press(&mut shell, &[Next]), Target::CalendarDay(today), "one stop, on today");
    assert_eq!(shell.card.calendar_day, None);
    assert_eq!(press(&mut shell, &[Right]), Target::CalendarDay((2026, 11, 28)));
    assert_eq!(shell.card.calendar_day, Some((2026, 11, 28)));
    assert_eq!(press(&mut shell, &[Right, Right]), Target::CalendarDay((2026, 11, 30)), "from Sunday to Monday");
    assert_eq!(press(&mut shell, &[Up]), Target::CalendarDay((2026, 11, 23)));
    assert!(!matches!(press(&mut shell, &[Next]), Target::CalendarDay(_)));
    shell.calendar_activate(Target::MonthNext);
    assert_eq!(shell.card.calendar_day, None);
}

#[test]
fn a_screen_is_picked_up_moved_and_put_down() {
    use PanelKey::*;
    let mut shell = on(Panel::Displays);
    let before = shell.demo.displays.screens.clone();
    shell.jump_to(Target::DisplaySlab(1));
    draw(&mut shell);
    let at = |shell: &Shell| match &shell.card.displays.held {
        Some(Held::Slab { place, .. }) => Some(*place),
        _ => None,
    };
    press(&mut shell, &[Press]);
    let from = at(&shell).unwrap();
    press(&mut shell, &[Left]);
    let to = at(&shell).unwrap();
    assert!(to[0] < from[0]);
    assert_eq!(shell.demo.displays.screens, before, "nothing has moved yet");
    shell.card_escape();
    assert_eq!((shell.demo.displays.screens.clone(), shell.card.top()), (before, Panel::Displays), "Escape leaves it");
    press(&mut shell, &[Press, Left, Press]);
    let screen = &shell.demo.displays.screens[1];
    assert_eq!([screen.rect[0], screen.rect[1]], to);
    let orb = |shell: &Shell| shell.demo.displays.screens.iter().position(|s| s.orb).unwrap();
    let was = orb(&shell);
    shell.jump_to(Target::DisplayDot);
    draw(&mut shell);
    press(&mut shell, &[Press, if was == 0 { Left } else { Right }, Press]);
    assert_ne!(orb(&shell), was);
}

#[test]
fn what_the_keys_are_on_is_always_in_sight() {
    for panel in PANELS {
        let mut shell = on_a_screen(panel, 420);
        for _ in 0..stops(&shell).len().min(25) {
            let at = press(&mut shell, &[PanelKey::Next]);
            let whole = shell.keys_stops().into_iter().find(|stop| stop.target == at).unwrap().rect;
            let seen = shell.card_target_rect(&at).unwrap_or_default();
            // The map's well is taller than what is left here.
            assert!(seen[3] >= whole[3].min(100.0) - 0.5, "{panel:?}: {at:?} is {seen:?} of {whole:?}");
        }
    }
}

#[test]
fn keys_pressed_before_the_panel_is_there_are_kept() {
    let mut shell = Shell::new(&spatil_config::SpatilConfig::default());
    shell.use_samples();
    shell.open_orb();
    shell.take_keys();
    (0..2).for_each(|_| shell.panel_key(PanelKey::Right));
    assert_eq!(press(&mut shell, &[]), Target::Destination(Destination::Windows));
}

#[test]
fn a_slider_keeps_left_and_right() {
    use PanelKey::*;
    let mut shell = on(Panel::Overview);
    shell.jump_to(Target::Slider(Slider::Brightness));
    draw(&mut shell);
    let before = shell.control_data().brightness.unwrap();
    assert_eq!(press(&mut shell, &[Right]), Target::Slider(Slider::Brightness));
    assert!((shell.control_data().brightness.unwrap() - before - 0.05).abs() < 1e-4);
    assert_eq!(press(&mut shell, &[Up]), Target::Slider(Slider::Volume));
}

#[test]
fn the_ring_slides_unless_nothing_moves() {
    for still in [false, true] {
        let mut shell = on(Panel::Session);
        shell.theme.still = still;
        let from = shell.card.keys.ring.unwrap();
        shell.panel_key(PanelKey::Right);
        let mut canvas = Canvas::new(&shell.theme.font, false);
        shell.tick_keys(16.0);
        let to = shell.keys_stops().into_iter().find(|stop| Some(&stop.target) == shell.keys_at()).unwrap();
        shell.draw_ring(&mut canvas, to.ring.0, to.ring.1, None);
        let drawn = shell.card.keys.ring.unwrap();
        assert_eq!(drawn == to.ring.0, still, "{drawn:?} on the way from {from:?} to {:?}", to.ring.0);
    }
}

#[test]
fn enter_does_what_a_click_does() {
    for panel in PANELS {
        let all = stops(&on(panel));
        for target in all {
            // These are dragged, or picked up, by a click: each has a test of its own.
            if matches!(target, Target::Slider(_) | Target::MapWell | Target::DisplaySlab(_) | Target::DisplayDot | Target::Tray(_)) {
                continue;
            }
            let done = |by_key: bool| {
                let mut shell = on(panel);
                shell.requests.clear();
                shell.card.rect = Some([1500.0, 0.0, 420.0, 1080.0]);
                shell.card.keys.at = Some(target.clone());
                if by_key {
                    shell.panel_key(PanelKey::Press);
                } else {
                    shell.card_activate_as_clicked(&target);
                }
                let shown = (shell.card.top(), shell.orb_expanded(), shell.card.calendar_day, shell.card.calendar, shell.card.wifi.expanded.clone());
                (format!("{:?} {shown:?} {:?}", shell.requests, shell.demo), shell.menu_is_open())
            };
            assert!(done(true) == done(false), "{panel:?}: {target:?}");
        }
    }
}

impl Shell {
    fn card_activate_as_clicked(&mut self, target: &Target) {
        let [x, y, w, h] = self.card_target_rect(target).expect("it is in sight");
        // The middle may be under something that lies on it, such as an alert's buttons.
        let spots = [0.5, 0.05, 0.95].into_iter().flat_map(|a| [0.5, 0.05, 0.95].map(|b| crate::geom::Point { x: (x + w * b) as f64, y: (y + h * a) as f64 }));
        let at = spots.into_iter().find(|at| self.card.hits.at((at.x, at.y)).as_ref() == Some(target)).expect("somewhere it can be clicked");
        assert!(self.card_press(at));
        self.card_release();
    }
}

#[test]
fn what_is_pressed_is_held_until_the_button_comes_up() {
    let at = |shell: &Shell, target: &Target| {
        let [x, y, w, h] = shell.card_target_rect(target).unwrap();
        crate::geom::Point::new((x + w * 0.5) as f64, (y + h * 0.5) as f64)
    };
    let mut shell = on(Panel::Sound);
    shell.card.rect = Some([1500.0, 0.0, 420.0, 1080.0]);
    let spot = at(&shell, &Target::SpatialSwitch);
    assert!(!shell.let_go(), "nothing is held yet");
    shell.card_press(spot);
    assert_eq!(shell.card.held, Some(Target::SpatialSwitch));
    assert!(shell.let_go() && shell.card.held.is_none());

    let slider = stops(&shell).into_iter().find(|target| matches!(target, Target::Slider(_))).unwrap();
    let spot = at(&shell, &slider);
    shell.card_press(spot);
    assert_eq!(shell.card.held, None, "a slider is dragged");
    shell.card_release();

    let spot = at(&shell, &Target::SpatialSwitch);
    shell.card_press(spot);
    shell.card.reset();
    assert!(!shell.let_go(), "a closed card holds nothing");
}
