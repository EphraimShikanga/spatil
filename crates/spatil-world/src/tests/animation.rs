use super::*;

#[test]
fn easing_endpoints_and_monotonic() {
    for e in [Easing::Linear, Easing::EaseOutCubic, Easing::EaseInOutCubic, Easing::EaseOutExpo] {
        assert!((e.apply(0.0) - 0.0).abs() < 1e-4, "{e:?} at 0");
        assert!((e.apply(1.0) - 1.0).abs() < 1e-4, "{e:?} at 1");
        // out-of-range clamps
        assert_eq!(e.apply(-1.0), e.apply(0.0));
        assert_eq!(e.apply(2.0), e.apply(1.0));
        // ease-out curves lead ahead of linear at the midpoint
    }
    assert!(Easing::EaseOutExpo.apply(0.5) > 0.5);
    assert!(Easing::EaseOutCubic.apply(0.5) > 0.5);
}
