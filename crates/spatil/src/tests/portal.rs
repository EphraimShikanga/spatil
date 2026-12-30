use super::*;

fn ours() -> Ours {
    Ours { display: "spatil-0".into(), desktop: "spatil".into(), persist: false }
}

fn part(pid: u32, program: &str, display: &str, desktop: &str) -> Part {
    Part {
        pid,
        program: program.into(),
        unit: format!("{program}.service"),
        display: Some(display.into()),
        desktop: Some(desktop.into()),
        persist: false,
    }
}

#[test]
fn a_portal_for_this_session_is_left_alone() {
    let parts = [part(1, FAMILY, "spatil-0", "spatil"), part(2, PORTAL, "spatil-0", "spatil")];
    assert_eq!(plan(&parts, &ours(), &[2]), Plan::Nothing);
    assert_eq!(plan(&[], &ours(), &[]), Plan::Nothing);
}

#[test]
fn what_another_session_left_behind_is_stopped() {
    let parts = [part(1, FAMILY, "wayland-1", "Hyprland"), part(2, PORTAL, "spatil-0", "spatil")];
    assert_eq!(plan(&parts, &ours(), &[2]), Plan::Stop(vec!["xdg-desktop-portal.service".into()]));
    let no_display = Part { display: None, ..part(1, FAMILY, "", "spatil") };
    assert_eq!(plan(&[no_display], &ours(), &[]), Plan::Stop(vec!["xdg-desktop-portal.service".into()]));
}

#[test]
fn a_call_in_the_other_session_is_not_ended() {
    let parts = [part(1, FAMILY, "wayland-1", "Hyprland"), part(2, "xdg-desktop-portal-hyprland", "wayland-1", "Hyprland")];
    assert_eq!(plan(&parts, &ours(), &[2]), Plan::Wait);
    assert_eq!(plan(&parts, &ours(), &[99]), Plan::Stop(vec!["xdg-desktop-portal.service".into(), "xdg-desktop-portal-hyprland.service".into()]));
}

#[test]
fn only_the_backend_cares_whether_it_may_remember() {
    let ours = Ours { persist: true, ..ours() };
    let parts = [part(1, FAMILY, "spatil-0", "spatil"), part(2, PORTAL, "spatil-0", "spatil")];
    assert_eq!(plan(&parts, &ours, &[]), Plan::Stop(vec!["xdg-desktop-portal-wlr.service".into()]));
    assert_eq!(plan(&parts, &ours, &[2]), Plan::Wait, "not while it shows something");
}

#[test]
fn units_and_values_are_read_from_proc() {
    let cgroup = "0::/user.slice/user-1000.slice/user@1000.service/session.slice/xdg-desktop-portal.service\n";
    assert_eq!(unit_of(cgroup).as_deref(), Some("xdg-desktop-portal.service"));
    assert_eq!(unit_of("0::/user.slice/session-2.scope\n"), None);
    assert_eq!(value_of(b"A=1\0WAYLAND_DISPLAY=spatil-0\0B=x=y\0", "WAYLAND_DISPLAY").as_deref(), Some("spatil-0"));
    assert_eq!(value_of(b"B=x=y\0", "B").as_deref(), Some("x=y"));
    assert_eq!(value_of(b"XWAYLAND_DISPLAY=1\0", "WAYLAND_DISPLAY"), None);
}
