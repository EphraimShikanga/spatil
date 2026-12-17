use super::*;
use spatil_config::parse_hex_color;

#[test]
fn design_hexes_survive_the_round_trip_through_linear() {
    for h in ["#171B22", "#1D2128", "#4A90E2", "#9AA3AF", "#F2F4F8", "#3F4349", "#0F1216"] {
        assert_eq!(hex(parse_hex_color(h)), h);
    }
}
