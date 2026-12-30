use super::*;

#[test]
fn a_region_is_cut_to_the_screen() {
    assert_eq!(clip([10, 20, 300, 200], 1.0, (1920, 1080)), Some([10, 20, 300, 200]));
    assert_eq!(clip([-50, -50, 100, 100], 1.0, (1920, 1080)), Some([0, 0, 50, 50]));
    assert_eq!(clip([1900, 1000, 500, 500], 1.0, (1920, 1080)), Some([1900, 1000, 20, 80]));
    assert_eq!(clip([2000, 0, 10, 10], 1.0, (1920, 1080)), None);
    assert_eq!(clip([0, 0, 0, 10], 1.0, (1920, 1080)), None);
}

#[test]
fn neighbouring_regions_share_an_edge_at_a_fractional_scale() {
    let left = clip([0, 0, 101, 10], 1.25, (2400, 1350)).unwrap();
    let right = clip([101, 0, 50, 10], 1.25, (2400, 1350)).unwrap();
    assert_eq!(left[0] + left[2], right[0]);
}
