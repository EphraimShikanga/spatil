use super::dim_tint;

#[test]
fn a_dim_over_clear_glass_is_just_the_dim() {
    assert_eq!(dim_tint([0.0; 4], [0.1, 0.2, 0.3], 0.35), [0.1, 0.2, 0.3, 0.35]);
    assert_eq!(dim_tint([0.5, 0.5, 0.5, 0.2], [0.0; 3], 0.0), [0.5, 0.5, 0.5, 0.2]);
}

#[test]
fn a_dim_over_tinted_glass_matches_mixing_twice() {
    let (glass, dim, amount) = ([0.8, 0.4, 0.2, 0.3], [0.1, 0.1, 0.1], 0.35);
    let tint = dim_tint(glass, dim, amount);
    let texel = 0.6;
    let twice = |c: usize| {
        let once = texel + (glass[c] - texel) * glass[3];
        once + (dim[c] - once) * amount
    };
    for c in 0..3 {
        let once = texel + (tint[c] - texel) * tint[3];
        assert!((once - twice(c)).abs() < 1e-5, "channel {c}: {once} vs {}", twice(c));
    }
}
