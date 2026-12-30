use super::*;

const ZONE: [f32; 4] = [0.0, 40.0, 1920.0, 1040.0];
const ALL: [Corner; 4] = [Corner::TopLeft, Corner::TopRight, Corner::BottomRight, Corner::BottomLeft];

fn close(a: [f32; 2], b: [f32; 2]) -> bool {
    (a[0] - b[0]).hypot(a[1] - b[1]) < 0.01
}

#[test]
fn the_path_keeps_to_the_middle_of_the_gap_all_the_way_round() {
    let round = Round::new(ZONE, 8.0);
    let mut before = round.at(0.0);
    for i in 1..=2000 {
        let at = round.at(round.length() * i as f32 / 2000.0);
        let step = (at[0] - before[0]).hypot(at[1] - before[1]);
        assert!(step < round.length() / 2000.0 + 0.01, "the path never jumps, at {i}: {step}");
        assert!(at[0] >= 3.99 && at[0] <= 1916.01 && at[1] >= 43.99 && at[1] <= 1076.01, "{at:?}");
        before = at;
    }
    assert!(close(round.at(0.0), round.at(round.length())), "and it closes");
}

#[test]
fn each_corners_middle_is_on_its_own_bend() {
    let round = Round::new(ZONE, 8.0);
    let short = 8.8 * (1.0 - std::f32::consts::FRAC_1_SQRT_2);
    for corner in ALL {
        let want = [
            if matches!(corner, Corner::TopLeft | Corner::BottomLeft) { 4.0 + short } else { 1916.0 - short },
            if matches!(corner, Corner::TopLeft | Corner::TopRight) { 44.0 + short } else { 1076.0 - short },
        ];
        let at = round.at(round.corner(corner));
        assert!(close(at, want), "{corner:?}: {at:?}, not {want:?}");
    }
}

#[test]
fn a_stretch_can_run_over_the_place_the_path_starts() {
    let round = Round::new(ZONE, 8.0);
    let line = GapLine::about(round, 10.0, 92.0, 4.0, [1.0; 4]);
    let uniform = line.uniform([1920.0, 1080.0], 1.0);
    assert!((uniform.stretch[0] - (round.length() - 36.0)).abs() < 0.01);
    assert!(close([uniform.ends[0], uniform.ends[1]], round.at(round.length() - 36.0)));
    assert!(close([uniform.ends[2], uniform.ends[3]], round.at(56.0)));
}

#[test]
fn a_scaled_screen_scales_the_line_with_it() {
    let line = GapLine::about(Round::new(ZONE, 8.0), 500.0, 92.0, 4.0, [1.0; 4]);
    let (one, two) = (line.uniform([1920.0, 1080.0], 1.0), line.uniform([3840.0, 2160.0], 2.0));
    for i in 0..4 {
        assert!((one.rect[i] * 2.0 - two.rect[i]).abs() < 0.01);
        assert!((one.stretch[i] * 2.0 - two.stretch[i]).abs() < 0.01);
    }
}

#[test]
fn the_line_stays_clear_of_a_square_windows_corner() {
    let round = Round::new(ZONE, 8.0);
    for corner in ALL {
        let [x, y] = round.at(round.corner(corner));
        let window = [
            if matches!(corner, Corner::TopLeft | Corner::BottomLeft) { 8.0 } else { 1912.0 },
            if matches!(corner, Corner::TopLeft | Corner::TopRight) { 48.0 } else { 1072.0 },
        ];
        assert!((x - window[0]).hypot(y - window[1]) >= 2.0, "{corner:?}: half the line's width fits between");
    }
}

#[test]
fn a_stretch_of_edge_is_measured_from_the_screens_own_corner() {
    for gap in [2.0, 8.0, 24.0] {
        let round = Round::new(ZONE, gap);
        for away in [gap * 2.0, 60.0] {
            let at = round.at(round.corner(Corner::TopLeft) + round.from_corner(away));
            assert!((at[0] - away).abs() < 0.01 || (at[1] - 40.0 - away).abs() < 0.01, "{gap} {away}: {at:?}");
        }
    }
}
