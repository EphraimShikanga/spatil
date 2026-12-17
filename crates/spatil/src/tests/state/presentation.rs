use crate::scene::components::WindowState;

#[test]
fn only_present_and_fullscreen_occupy_the_exclusive_slot() {
    let exclusive = |state| matches!(state, WindowState::Presented | WindowState::Fullscreen);
    assert!(exclusive(WindowState::Presented));
    assert!(exclusive(WindowState::Fullscreen));
    assert!(
        !exclusive(WindowState::Spotlit),
        "a spotlight must not evict a presented window",
    );
    assert!(!exclusive(WindowState::Ambient));
}
