use super::*;

const EYE: Vector3<f32> = Vector3::new(0.0, 1.0, 0.0);
const AHEAD: Vector3<f32> = Vector3::new(0.0, 0.0, -1.0);

#[test]
fn straight_ahead_and_near_is_full_open_and_centred() {
    let v = voice(EYE, AHEAD, Vector3::new(0.0, 1.0, -2.0));
    assert_eq!(v, Voice { gain: 1.0, pan: 0.0, cutoff_hz: OPEN_HZ });
}

#[test]
fn further_away_is_quieter_on_the_inverse_model() {
    let at = |z: f32| voice(EYE, AHEAD, Vector3::new(0.0, 1.0, -z)).gain;
    assert!((at(REFERENCE) - 1.0).abs() < 1e-6);
    assert!((at(2.0 * REFERENCE) - 0.5).abs() < 1e-6, "twice the reference distance is half the gain");
    assert!(at(3.0 * REFERENCE) < at(2.0 * REFERENCE));
}

#[test]
fn left_pans_left_right_pans_right_and_the_pan_turns_with_the_camera() {
    let left = voice(EYE, AHEAD, Vector3::new(-2.0, 1.0, -2.0));
    let right = voice(EYE, AHEAD, Vector3::new(2.0, 1.0, -2.0));
    assert!(left.pan < -0.7 && right.pan > 0.7);
    assert!((left.pan + right.pan).abs() < 1e-6 && (left.gain - right.gain).abs() < 1e-6, "symmetric");
    let facing_right = Vector3::new(1.0, 0.0, 0.0);
    assert!(voice(EYE, facing_right, Vector3::new(3.0, 1.0, 0.0)).pan.abs() < 1e-6, "dead ahead once the camera turns to it");
    let side = voice(EYE, AHEAD, Vector3::new(3.0, 1.0, 0.0));
    assert!((side.pan - 1.0).abs() < 1e-6, "fully right at ninety degrees");
}

#[test]
fn behind_and_far_are_muffled() {
    let front = voice(EYE, AHEAD, Vector3::new(0.0, 1.0, -3.0));
    let behind = voice(EYE, AHEAD, Vector3::new(0.0, 1.0, 3.0));
    assert_eq!(front.gain, behind.gain, "behind is no quieter, only duller");
    assert!(behind.cutoff_hz < front.cutoff_hz * 0.2);
    let far = voice(EYE, AHEAD, Vector3::new(0.0, 1.0, -REFERENCE * 5.0));
    assert!(far.cutoff_hz < OPEN_HZ * 0.6 && far.cutoff_hz >= 400.0);
}

#[test]
fn a_source_at_the_eye_is_centred() {
    let v = voice(EYE, AHEAD, EYE);
    assert_eq!((v.gain, v.pan), (1.0, 0.0));
}
