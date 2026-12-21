use super::*;

fn mode(w: i32, h: i32, mhz: i32) -> Mode {
    Mode { size: (w, h).into(), refresh: mhz }
}

#[test]
fn a_mode_spec_picks_from_the_outputs_modes() {
    let modes = [mode(1920, 1080, 60_000), mode(1920, 1080, 144_000), mode(1280, 720, 59_940)];
    let preferred = Some(modes[0]);
    assert_eq!(mode_from_spec(&modes, preferred, "auto"), Some(modes[0]));
    assert_eq!(mode_from_spec(&modes, preferred, "1920x1080@144"), Some(modes[1]));
    assert_eq!(mode_from_spec(&modes, preferred, "1280x720@60"), Some(modes[2]));
    assert_eq!(mode_from_spec(&modes, preferred, "1920x1080"), Some(modes[0]));
}

#[test]
fn a_size_the_output_lacks_is_no_mode() {
    let modes = [mode(1920, 1080, 60_000)];
    assert_eq!(mode_from_spec(&modes, Some(modes[0]), "3840x2160"), None);
    assert_eq!(mode_from_spec(&modes, Some(modes[0]), "big"), None);
}

#[test]
fn transforms_name_both_ways() {
    for t in OutputTransform::ALL {
        assert_eq!(transform_name(wl_transform(t)), t.as_str());
    }
}

#[test]
fn no_entry_runs_as_before() {
    let applied = Applied::of(None);
    assert_eq!((applied.mode.as_str(), applied.position, applied.scale, applied.transform, applied.enabled), ("auto", None, 1.0, Transform::Normal, true));
}
