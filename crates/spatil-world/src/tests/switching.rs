use super::*;
use crate::body::Pose;
use cgmath::{Vector3, Zero};

fn pose(pan: f32) -> Place {
    Place { pose: Pose::new(Vector3::new(pan, 0.0, 0.0), 0.0, 0.0), window: None }
}

const ALT: Owner = Owner::Keys(Held { ctrl: false, alt: true, logo: false });

#[test]
fn the_order_is_most_recent_first_then_never_focused_by_id() {
    let windows = [(1, 1, None), (2, 2, None), (3, 3, None), (4, 4, None)];
    assert_eq!(switch_order(&[3, 1], &windows), vec![3, 1, 2, 4]);
    assert_eq!(switch_order::<u32>(&[], &windows), vec![1, 2, 3, 4]);
    // Forgotten windows in the MRU are simply not listed.
    assert_eq!(switch_order(&[9, 2], &windows), vec![2, 1, 3, 4]);
}

#[test]
fn minimized_windows_come_last_in_the_order_they_went() {
    let windows = [(1, 1, Some(1)), (2, 2, None), (3, 3, Some(0)), (4, 4, None)];
    assert_eq!(switch_order(&[1, 4, 3, 2], &windows), vec![4, 2, 3, 1]);
}

#[test]
fn the_group_comes_first_and_the_rest_keep_their_order() {
    assert_eq!(group_first(&[5, 4, 3, 2, 1], &[1, 4]), vec![4, 1, 5, 3, 2]);
    // With no group, or one window, the order is recency alone.
    assert_eq!(group_first(&[3, 1, 2], &[]), vec![3, 1, 2]);
    assert_eq!(group_first(&[3, 1, 2], &[3]), vec![3, 1, 2]);
    // A member that cannot be chosen is not made up.
    assert_eq!(group_first(&[1, 2], &[9, 2]), vec![2, 1]);
}

#[test]
fn nothing_to_switch_to_is_a_no_op() {
    assert!(Switch::begin(vec![1], Some(1), pose(0.0), ALT).is_none());
    assert!(Switch::<u32>::begin(vec![], None, pose(0.0), ALT).is_none());
    // A lone window that is not focused (minimized, say) can still be reached.
    assert!(Switch::begin(vec![1], None, pose(0.0), ALT).is_some());
}

#[test]
fn tab_steps_through_the_order_and_wraps_both_ways() {
    let mut switch = Switch::begin(vec![1, 2, 3], Some(1), pose(0.0), ALT).unwrap();
    assert_eq!(switch.candidate(), None);
    assert_eq!(switch.step(true, |_| true), Some(Step { left: None, entered: 2 }));
    assert_eq!(switch.step(true, |_| true), Some(Step { left: Some(2), entered: 3 }));
    assert_eq!(switch.step(true, |_| true), Some(Step { left: Some(3), entered: 1 }));
    assert_eq!(switch.step(false, |_| true), Some(Step { left: Some(1), entered: 3 }));

    let mut back = Switch::begin(vec![1, 2, 3], Some(1), pose(0.0), ALT).unwrap();
    assert_eq!(back.step(false, |_| true).map(|s| s.entered), Some(3));

    let mut unfocused = Switch::begin(vec![1, 2], None, pose(0.0), ALT).unwrap();
    assert_eq!(unfocused.step(true, |_| true).map(|s| s.entered), Some(1));
}

#[test]
fn alt_tab_tab_lands_on_the_third_most_recent() {
    let mut switch = Switch::begin(vec![5, 4, 3, 2, 1], Some(5), pose(0.0), ALT).unwrap();
    switch.step(true, |_| true);
    switch.step(true, |_| true);
    assert_eq!(switch.end(true, |_| true), Ending::Focus(3));
}

#[test]
fn a_closed_candidate_is_skipped() {
    let mut switch = Switch::begin(vec![1, 2, 3], Some(1), pose(0.0), ALT).unwrap();
    assert_eq!(switch.step(true, |w| w != 2).map(|s| s.entered), Some(3));
    assert!(switch.step(true, |_| false).is_none());
}

#[test]
fn commit_focuses_the_candidate_and_cancel_returns_the_camera() {
    let start = pose(2.0);
    let mut switch = Switch::begin(vec![1, 2], Some(1), start, ALT).unwrap();
    switch.step(true, |_| true);
    assert_eq!(switch.clone().end(true, |_| true), Ending::Focus(2));
    assert_eq!(switch.clone().end(false, |_| true), Ending::Return(start));
    // A candidate that closed under the switch cannot take focus.
    assert_eq!(switch.end(true, |w| w != 2), Ending::Return(start));
    assert!(start.pose.position != Vector3::zero());
}

#[test]
fn only_the_owner_ends_a_switch() {
    let up = Held::default();
    let alt = Held { alt: true, ..Default::default() };
    let keys = Owner::Keys(alt);
    assert!(!keys.ends_on_keys(&alt), "Alt still held");
    assert!(keys.ends_on_keys(&up), "Alt released ends a key switch");
    assert!(!keys.ends_on_lift(), "lifting a 4-finger swipe that only stepped it does not");
    assert!(!Owner::Gesture.ends_on_keys(&up), "a gesture switch has no held keys to release");
    assert!(Owner::Gesture.ends_on_lift());
}

#[test]
fn stepping_keeps_the_owner() {
    let mut switch = Switch::begin(vec![1, 2, 3], Some(1), pose(0.0), Owner::Gesture).unwrap();
    switch.step(true, |_| true);
    // Alt+Tab during a gesture switch steps the same session.
    switch.step(true, |_| true);
    assert_eq!(switch.owner, Owner::Gesture);
    assert_eq!(switch.end(true, |_| true), Ending::Focus(3));
}

#[test]
fn minimized_windows_go_last_in_the_order_they_went() {
    let windows = [(1, None), (2, Some(7)), (3, None), (4, Some(3)), (5, None)];
    assert_eq!(minimized_last(&windows), vec![1, 3, 5, 4, 2]);
    assert_eq!(minimized_last::<u32>(&[]), Vec::<u32>::new());
}
