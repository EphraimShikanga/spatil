use super::*;

#[test]
fn fit_distance_frames_the_requested_fraction_of_the_view() {
    let (fovy, height) = (45.0, 1.08);
    let d = fit_distance(fovy, height, 1.0);
    // At d the viewport is exactly as tall as the quad.
    let viewport = 2.0 * d * (fovy * 0.5f32).to_radians().tan();
    assert!((viewport - height).abs() < 1e-4, "viewport {viewport} vs height {height}");

    // Half the fill needs twice the distance.
    assert!((fit_distance(fovy, height, 0.5) - 2.0 * d).abs() < 1e-4);
}
