use super::*;

/// Which of a screen's frames gave a picture, in 60 seconds. Each comes `takes` ms after its frame
/// begins, and is only there if it was asked for before that.
fn pictures(fps: u32, hz: f64, takes: f64) -> Vec<i64> {
    let mut pace = Pace::new(fps);
    let mut asked = 0;
    let mut came = Vec::new();
    for frame in 1..(hz * 60.0) as i64 {
        let begins = (frame as f64 * 1e9 / hz) as i64;
        if asked < begins {
            let at = begins + (takes * 1e6) as i64;
            pace.came(at);
            asked = pace.ask_at(hz).max(at);
            came.push(frame);
        }
    }
    came
}

#[test]
fn every_picture_of_a_screen_that_is_as_fast_as_wanted() {
    for hz in [59.93, 60.0, 60.02] {
        for takes in [1.5, 8.5, 14.0] {
            let came = pictures(60, hz, takes);
            assert!(came.windows(2).all(|two| two[1] - two[0] == 1), "{hz} Hz, {takes} ms");
        }
    }
}

#[test]
fn evenly_from_one_twice_as_fast() {
    for (fps, hz) in [(30, 59.93), (30, 60.0), (30, 60.02), (60, 119.9), (60, 120.0)] {
        for takes in [0.5, 1.5, 3.0] {
            let came = pictures(fps, hz, takes);
            assert!(came.windows(2).skip(2).all(|two| two[1] - two[0] == 2), "{fps} of {hz} Hz, {takes} ms");
        }
    }
}

#[test]
fn no_more_than_wanted_from_a_faster_one() {
    for (fps, hz) in [(60, 144.0), (60, 75.0), (30, 144.0), (24, 60.0)] {
        let got = pictures(fps, hz, 2.0).len() as f64 / 60.0;
        assert!((got - f64::from(fps)).abs() < f64::from(fps) * 0.02, "{fps} of {hz} Hz: {got}");
    }
}

#[test]
fn a_still_screen_isnt_made_up_for() {
    let mut pace = Pace::new(60);
    pace.came(1_000_000_000);
    pace.came(9_000_000_000);
    let behind = 9_000_000_000 - pace.ask_at(144.0);
    assert!(behind < 1_000_000_000 / 60, "{behind}");
}
