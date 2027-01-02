use super::*;
use spatil_config::SpatilConfig;
use spatil_hud::tone::{Look, contrast};

fn line(toml: &str) -> [f32; 4] {
    let config: SpatilConfig = toml::from_str(toml).unwrap();
    Look::from_config(&config).wear();
    InteractionParams::from_config(&config.input).focus_border_color
}

#[test]
fn the_focus_line_is_the_accent_unless_it_has_its_own() {
    assert_eq!(line(""), parse_hex_color("#4A90E2"));
    assert_eq!(line("[shell]\naccent = \"#E8A15A\""), parse_hex_color("#E8A15A"));
    assert_eq!(line("[input]\nfocus_border_color = \" Accent \"\n[shell]\naccent = \"#E8A15A\""), parse_hex_color("#E8A15A"));
    assert_eq!(line("[input]\nfocus_border_color = \"#E8A15A\""), parse_hex_color("#E8A15A"));
}

#[test]
fn it_is_seen_on_both_worlds_with_any_accent_and_contrast() {
    let voids = [Strata::default().void_color, Aether::default().void_color].map(|void| parse_hex_color(&void));
    for accent in ["#4A90E2", "#1E3A8A", "#050505", "#000000", "#F2C94C", "#FFFFFF"] {
        for more in ["normal", "more"] {
            let line = line(&format!("[shell]\naccent = \"{accent}\"\n[seeing]\ncontrast = \"{more}\""));
            for void in voids {
                assert!(contrast(line, void) >= 3.0, "{accent}, {more}: {:.2}", contrast(line, void));
            }
        }
    }
}
