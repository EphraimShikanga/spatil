use super::*;

#[test]
fn scaling_a_projected_plate_keeps_its_corners_in_place() {
    let h = [[0.9, 0.1, 30.0], [0.05, 1.1, 40.0], [0.0005, 0.0002, 1.0]];
    let p = PanelInstance::fill([10.0, 20.0, 50.0, 30.0], 4.0, [1.0; 4]).projected(h);
    let s = p.scaled(2.0);
    let apply = |h: [[f32; 3]; 3], x: f32, y: f32| {
        let w = h[2][0] * x + h[2][1] * y + h[2][2];
        ((h[0][0] * x + h[0][1] * y + h[0][2]) / w, (h[1][0] * x + h[1][1] * y + h[1][2]) / w)
    };
    let (x1, y1) = apply(h, 60.0, 50.0);
    let (x2, y2) = apply(s.homography(), 120.0, 100.0);
    assert!((x2 - 2.0 * x1).abs() < 1e-3 && (y2 - 2.0 * y1).abs() < 1e-3);
    assert_eq!(s.rect, [20.0, 40.0, 100.0, 60.0]);
}

#[test]
fn every_kind_round_trips() {
    for kind in [PanelKind::Fill, PanelKind::Grid, PanelKind::Ring, PanelKind::Stroke] {
        assert_eq!(PanelInstance::new([0.0; 4], 0.0, 1.0, kind).kind(), Some(kind));
    }
}
