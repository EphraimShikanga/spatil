use super::*;

#[test]
fn base64_round_trips_every_tail_length() {
    for len in 0..10u8 {
        let bytes: Vec<u8> = (0..len).map(|i| i.wrapping_mul(97).wrapping_add(13)).collect();
        assert_eq!(base64_decode(&base64_encode(&bytes)).as_deref(), Some(&bytes[..]), "length {len}");
    }
    assert_eq!(base64_encode(b"Man"), "TWFu");
    assert_eq!(base64_encode(b"Ma"), "TWE=");
}

#[test]
fn panel_instances_survive_the_float_list() {
    let panel = PanelInstance { rect: [1.0, 2.0, 3.0, 4.0], h2: [0.0, 0.0, 1.0, 0.5], ..bytemuck::Zeroable::zeroed() };
    let floats: Vec<f32> = bytemuck::cast_slice(&[panel]).to_vec();
    assert_eq!(floats.len(), PANEL_FLOATS);
    let back: PanelInstance = *bytemuck::from_bytes(bytemuck::cast_slice(&floats));
    assert_eq!(back, panel);
}
