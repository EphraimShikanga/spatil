use super::*;
use spatil_world::village::{Address, Square};

struct Clock(Instant);

impl Clock {
    fn at(&self, seconds: f32) -> Instant {
        self.0 + Duration::from_secs_f32(seconds)
    }
}

fn clock() -> Clock {
    Clock(Instant::now())
}

fn here() -> Stand {
    Stand { at: [0.0, 0.0], heading: 0.0, floor: 0 }
}

fn place(village: u32, place: u8) -> Address {
    Address { village, building: 1, floor: 0, place }
}

/// Windows 1 and 2 in the middle and on the right of one floor.
fn village() -> Villages<u32> {
    let mut villages = Villages::default();
    villages.settle(1, Destination::Village { number: 1, square: Square { at: [0.0, 0.0], heading: 0.0 }, floor: 0 });
    villages.settle(2, Destination::Place(place(1, 2)));
    villages
}

fn next(villages: &Villages<u32>, _: u32) -> Destination<u32> {
    Destination::Place(villages.next_free(place(1, 1), &[0, 1]))
}

fn never(_: &Villages<u32>, _: u32) -> Destination<u32> {
    panic!("its place is still free")
}

fn picked(picks: &mut Picks<u32>, stand_in: u32, to: Destination<u32>, pid: u32, now: Instant) -> u32 {
    let number = picks.next_number();
    picks.add(number, stand_in, to, Some(pid), now);
    number
}

#[test]
fn an_app_that_shows_nothing_says_so_and_then_goes() {
    let (clock, mut picks) = (clock(), Picks::default());
    let number = picked(&mut picks, 100, Destination::Alone(here()), 7, clock.at(0.0));
    assert_eq!(picks.tick(clock.at(14.9)), []);
    assert_eq!(picks.tick(clock.at(15.0)), [Change::Failed(number)]);
    assert_eq!(picks.tick(clock.at(17.9)), []);
    assert_eq!(picks.tick(clock.at(18.0)), [Change::Gone(number)]);
    assert!(picks.dismiss(number).is_some());
    assert_eq!(picks.tick(clock.at(60.0)), []);
}

#[test]
fn one_that_could_not_be_started_says_so_at_once() {
    let (clock, mut picks) = (clock(), Picks::default());
    let number = picks.next_number();
    picks.add(number, 100, Destination::Alone(here()), None, clock.at(0.0));
    assert!(picks.get(number).unwrap().failed.is_some());
    assert_eq!(picks.tick(clock.at(2.9)), []);
    assert_eq!(picks.tick(clock.at(3.0)), [Change::Gone(number)]);
}

#[test]
fn one_that_was_turned_away_fails_once_nothing_of_it_is_left() {
    let (clock, mut picks) = (clock(), Picks::default());
    let number = picked(&mut picks, 100, Destination::Alone(here()), 7, clock.at(0.0));
    picks.end_turned_away(clock.at(1.0), |_| true);
    assert!(picks.get(number).unwrap().failed.is_none(), "it only ended, as a launcher does");
    picks.turn_away(number, 8, NoX11::Off);
    picks.end_turned_away(clock.at(1.0), |process| process == 8);
    assert!(picks.get(number).unwrap().failed.is_none(), "what was started still runs, and may use Wayland");
    picks.end_turned_away(clock.at(2.0), |_| true);
    assert_eq!(picks.get(number).unwrap().failed, Some(clock.at(2.0)));
    assert_eq!(picks.tick(clock.at(9.9)), []);
    assert_eq!(picks.tick(clock.at(10.0)), [Change::Gone(number)], "it says why for longer");
}

#[test]
fn a_window_that_has_come_but_does_not_show_yet_has_not_failed() {
    let (clock, mut picks) = (clock(), Picks::default());
    let number = picked(&mut picks, 100, Destination::Alone(here()), 7, clock.at(0.0));
    picks.has_window(number, 5);
    assert_eq!(picks.tick(clock.at(20.0)), []);
    assert_eq!(picks.of_window(5).map(|pick| pick.number), Some(number));
    picks.forget_window(5);
    assert_eq!(picks.tick(clock.at(20.0)), [Change::Failed(number)], "it closed before it showed");
}

#[test]
fn a_window_answers_its_token_first_and_then_its_nearest_process() {
    let (clock, mut picks) = (clock(), Picks::default());
    let first = picked(&mut picks, 100, Destination::Alone(here()), 7, clock.at(0.0));
    let second = picked(&mut picks, 101, Destination::Alone(here()), 8, clock.at(0.0));
    let answer = |picks: &Picks<u32>, token, family: &[u32]| picks.answered_by(token, family).map(|pick| pick.number);
    assert_eq!(answer(&picks, Some(second), &[7]), Some(second));
    assert_eq!(answer(&picks, None, &[30, 7, 1]), Some(first));
    assert_eq!(answer(&picks, None, &[30, 8, 7]), Some(second), "started from the first app");
    assert_eq!(answer(&picks, None, &[30, 31]), None);
    assert_eq!(answer(&picks, Some(99), &[]), None);
    picks.end(first, clock.at(1.0));
    assert_eq!(answer(&picks, Some(first), &[7]), None, "only its first window is the answer");
}

#[test]
fn a_pick_is_remembered_while_its_token_is_good() {
    let (clock, mut picks) = (clock(), Picks::default());
    let number = picked(&mut picks, 100, Destination::Alone(here()), 7, clock.at(0.0));
    assert!(!picks.has_come(number));
    picks.end(number, clock.at(1.0));
    picks.tick(clock.at(20.0));
    assert!(picks.has_come(number));
    picks.tick(clock.at(31.0));
    assert!(!picks.has_come(number));
}

#[test]
fn only_the_last_pick_comes_up_and_none_once_you_left() {
    let (clock, mut picks) = (clock(), Picks::default());
    let first = picked(&mut picks, 100, Destination::Alone(here()), 7, clock.at(0.0));
    assert!(!picks.left_any());
    let second = picked(&mut picks, 101, Destination::Alone(here()), 8, clock.at(1.0));
    let up = |picks: &Picks<u32>| [first, second].map(|number| picks.get(number).unwrap().comes_up);
    assert_eq!(up(&picks), [false, true]);
    picks.leave();
    assert_eq!(up(&picks), [false, false]);
    assert!(picks.left_any());
}

#[test]
fn two_picks_keep_two_places_and_the_villages_know_of_neither() {
    let (clock, mut picks, villages) = (clock(), Picks::default(), village());
    let to = next(&villages, 0);
    picked(&mut picks, 100, to, 7, clock.at(0.0));
    let kept = picks.kept(&villages, never);
    let to = next(&kept, 0);
    picked(&mut picks, 101, to, 8, clock.at(0.0));
    let kept = picks.kept(&villages, never);
    assert_eq!(kept.address_of(100), Some(place(1, 0)));
    assert_eq!(kept.address_of(101), Some(Address { floor: 1, ..place(1, 1) }));
    assert_eq!(villages, village());
    assert_eq!(taking(&kept, &villages, 101), Some(Destination::Place(Address { floor: 1, ..place(1, 1) })));
}

#[test]
fn a_place_someone_took_is_chosen_again() {
    let (clock, mut picks, mut villages) = (clock(), Picks::default(), village());
    picked(&mut picks, 100, Destination::Place(place(1, 0)), 7, clock.at(0.0));
    villages.settle(3, Destination::Place(place(1, 0)));
    let kept = picks.kept(&villages, next);
    assert_eq!(kept.address_of(3), Some(place(1, 0)), "whoever is there stays");
    assert_eq!(kept.address_of(100), Some(Address { floor: 1, ..place(1, 1) }));
}

#[test]
fn a_workspace_starts_only_with_the_window() {
    let (clock, mut picks, mut villages) = (clock(), Picks::default(), Villages::default());
    villages.settle(1, Destination::Alone(here()));
    let to = together(1, &here(), [0.0, 0.0], 0);
    picked(&mut picks, 100, to, 7, clock.at(0.0));
    let kept = picks.kept(&villages, never);
    assert_eq!(kept.villages().len(), 1);
    assert!(villages.villages().is_empty());
    let to = taking(&kept, &villages, 100).unwrap();
    assert!(matches!(to, Destination::Together { with: 1, .. }), "{to:?}");
    assert!(villages.settle(5, to));
    assert_eq!(villages.address_of(5), kept.address_of(100));
    assert_eq!(villages.address_of(1), kept.address_of(1));
}

/// Nobody around: the first pick is on its own, the second beside it.
fn two_in_the_open(clock: &Clock) -> (Picks<u32>, Villages<u32>) {
    let (mut picks, villages) = (Picks::default(), Villages::default());
    picked(&mut picks, 100, Destination::Alone(here()), 7, clock.at(0.0));
    picked(&mut picks, 101, together(100, &here(), [0.0, 0.0], 0), 8, clock.at(0.0));
    let kept = picks.kept(&villages, never);
    assert!(kept.address_of(100).is_some() && kept.address_of(101).is_some());
    (picks, villages)
}

fn comes(picks: &mut Picks<u32>, villages: &mut Villages<u32>, stand_in: u32, window: u32, now: Instant) {
    let kept = picks.kept(villages, |_, _| panic!("its place is still free"));
    let to = taking(&kept, villages, stand_in).unwrap();
    assert!(villages.settle(window, to), "{to:?}");
    let number = picks.list().iter().find(|pick| pick.stand_in == stand_in).unwrap().number;
    picks.has_window(number, window);
    picks.stay_beside(&kept, villages, stand_in, window);
    picks.end(number, now);
}

#[test]
fn two_picks_in_the_open_end_up_beside_each_other_whichever_comes_first() {
    let clock = clock();
    for order in [[100, 101], [101, 100]] {
        let (mut picks, mut villages) = two_in_the_open(&clock);
        let kept = picks.kept(&villages, never);
        let spot = |villages: &Villages<u32>, who| {
            let at = villages.address_of(who);
            at.map(|at| villages.square_of(at).unwrap().spot(at)).or(villages.stand_of(who).map(|stand| stand.at)).unwrap()
        };
        let wanted = order.map(|who| spot(&kept, who));
        comes(&mut picks, &mut villages, order[0], 1, clock.at(1.0));
        assert!(villages.villages().is_empty(), "one window is no workspace");
        comes(&mut picks, &mut villages, order[1], 2, clock.at(2.0));
        assert_eq!(villages.villages().len(), 1);
        for (window, wanted) in [1, 2].into_iter().zip(wanted) {
            let at = spot(&villages, window);
            assert!((at[0] - wanted[0]).hypot(at[1] - wanted[1]) < 1e-3, "{order:?}: {window} is at {at:?}, not {wanted:?}");
        }
    }
}

#[test]
fn another_window_opens_beside_the_place_that_is_kept() {
    let (clock, mut picks, mut villages) = (clock(), Picks::default(), village());
    picked(&mut picks, 100, Destination::Place(place(1, 0)), 7, clock.at(0.0));
    let mut kept = picks.kept(&villages, never);
    let to = next(&kept, 0);
    kept.settle(9, to);
    villages.settle(9, taking(&kept, &villages, 9).unwrap());
    assert_eq!(villages.address_of(9), Some(Address { floor: 1, ..place(1, 1) }));
    assert_eq!(picks.kept(&villages, never).address_of(100), Some(place(1, 0)));
}

#[test]
fn a_pick_says_when_it_will_change_by_itself() {
    let (clock, mut picks) = (clock(), Picks::default());
    assert_eq!(picks.next_change(clock.at(0.0)), None, "nothing is opening");
    picked(&mut picks, 9, Destination::Place(place(1, 2)), 100, clock.at(0.0));
    let at = picks.next_change(clock.at(0.0)).unwrap();
    assert!(picks.tick(at - Duration::from_millis(1)).is_empty());
    assert!(!picks.tick(at).is_empty(), "or the card would stand there until something else happens");
}
