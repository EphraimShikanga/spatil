use super::*;

fn close(a: [f32; 3], b: [f32; 3], eps: f32) -> bool {
    (0..3).all(|i| (a[i] - b[i]).abs() < eps)
}

#[test]
fn neutral_is_exactly_white() {
    assert_eq!(multiplier(6500.0), [1.0, 1.0, 1.0]);
    assert_eq!(multiplier(9000.0), [1.0, 1.0, 1.0], "night light only warms");
    assert_eq!(multiplier(f32::NAN), [1.0, 1.0, 1.0]);
}

#[test]
fn reference_temperatures_match_the_plan() {
    assert!(close(multiplier(4000.0), [1.0, 0.6209, 0.3992], 1e-3), "{:?}", multiplier(4000.0));
    assert!(close(multiplier(2700.0), [1.0, 0.3881, 0.1006], 1e-3), "{:?}", multiplier(2700.0));
    assert!(close(multiplier(1900.0), [1.0, 0.2317, 0.0], 1e-3), "{:?}", multiplier(1900.0));
    assert_eq!(multiplier(500.0), multiplier(MIN_K));
}

#[test]
fn warmer_is_never_bluer() {
    let mut last = multiplier(NEUTRAL_K);
    let mut k = NEUTRAL_K;
    while k >= MIN_K {
        let m = multiplier(k);
        assert!(m[1] <= last[1] + 1e-6 && m[2] <= last[2] + 1e-6, "{k} K: {m:?} after {last:?}");
        last = m;
        k -= 100.0;
    }
}

#[test]
fn the_toggle_eases_over_about_a_second_without_overshoot() {
    let mut light = NightLight::new(false, 4000.0);
    assert!(!light.active());
    light.enabled = true;
    let target = light.target();
    let progress = |l: &NightLight| (1.0 - l.current()[2]) / (1.0 - target[2]);
    let mut t = 0.0;
    let mut half_at = None;
    while !light.settled() && t < 3000.0 {
        let _ = light.tick(1000.0 / 60.0);
        t += 1000.0 / 60.0;
        let p = progress(&light);
        assert!(p <= 1.0 + 1e-3, "overshoot at {t} ms: {p}");
        if half_at.is_none() && p >= 0.5 {
            half_at = Some(t);
        }
    }
    let half_at = half_at.unwrap();
    assert!((180.0..300.0).contains(&half_at), "half way at {half_at} ms");
    assert!((800.0..1400.0).contains(&t), "settled at {t} ms");
    assert!(light.active());
    assert_eq!(light.current(), target);
}

#[test]
fn retargeting_mid_ease_does_not_jump() {
    let mut light = NightLight::new(false, 4000.0);
    light.enabled = true;
    for _ in 0..15 {
        let _ = light.tick(16.0);
    }
    let mid = light.current();
    light.enabled = false;
    let _ = light.tick(0.0);
    assert!(close(light.current(), mid, 1e-6));
    for _ in 0..200 {
        let _ = light.tick(16.0);
    }
    assert_eq!(light.current(), [1.0; 3]);
    assert!(!light.active());
}

#[test]
fn a_session_that_starts_warm_is_warm_at_once() {
    let light = NightLight::new(true, 2700.0);
    assert!(light.settled());
    assert_eq!(light.current(), multiplier(2700.0));
}

#[test]
fn the_cursor_plane_is_tinted_like_the_composite() {
    assert_eq!(tint_srgb8([255, 255, 255], [1.0; 3]), [255, 255, 255]);
    assert_eq!(tint_srgb8([0, 0, 0], multiplier(2700.0)), [0, 0, 0]);
    let warm = tint_srgb8([255, 255, 255], multiplier(4000.0));
    assert_eq!(warm[0], 255);
    assert!(warm[1] < 255 && warm[2] < warm[1], "{warm:?}");
}
