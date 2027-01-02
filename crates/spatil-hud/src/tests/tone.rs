use super::*;

/// The design's blue, one too dark for a line on the card, and one too light for white words.
const ACCENTS: [&str; 5] = ["#4A90E2", "#1E3A8A", "#F2C94C", "#050505", "#FFFFFF"];
const WORDS: [Tone; 10] = [
    Tone::Text, Tone::Soft, Tone::QuietOver, Tone::Quiet, Tone::MenuOff, Tone::Dim, Tone::Off, Tone::OtherDay, Tone::Later, Tone::Tab,
];
const UNDER: [Tone; 20] = [
    Tone::Card, Tone::Band, Tone::Plate, Tone::Bed, Tone::Groove, Tone::Key, Tone::Round, Tone::Raised, Tone::Question, Tone::Well, Tone::NamePlate,
    Tone::Strip, Tone::Watched, Tone::WatchedKey, Tone::Window, Tone::Side, Tone::Group, Tone::Peeps, Tone::PeepsFar, Tone::AccentKey,
];

fn wearing(more: bool, accent: &str, check: impl FnOnce()) {
    let before = Look::worn();
    Look::new(more, accent).wear();
    check();
    before.wear();
}

fn apart(a: Tone, b: Tone) -> f32 {
    contrast(a.rgba(), b.rgba())
}

#[test]
fn words_on_the_accent_are_whichever_is_easier_to_read() {
    for (accent, ink) in [("#4A90E2", "#0F1216"), ("#1E3A8A", "#FFFFFF"), ("#F2C94C", "#0F1216"), ("#050505", "#FFFFFF"), ("#FFFFFF", "#0F1216")] {
        for more in [false, true] {
            wearing(more, accent, || assert_eq!(Tone::OnAccent.to_string(), ink, "on {accent}"));
        }
    }
}

#[test]
fn words_on_any_accent_can_be_read() {
    // Every 17th step of each channel: 4096 accents.
    for i in 0..4096u32 {
        let accent = format!("#{:02X}{:02X}{:02X}", (i >> 8) * 17, (i >> 4 & 15) * 17, (i & 15) * 17);
        let look = Look::new(false, &accent);
        assert!(contrast(look.on, look.accent) >= READ, "{accent}");
        assert!(contrast(look.on, look.hover) >= READ, "{accent} under the pointer");
    }
}

#[test]
fn with_more_contrast_all_words_are_seven_to_one() {
    wearing(true, ACCENTS[0], || {
        for (ink, back) in WORDS.iter().flat_map(|ink| UNDER.iter().map(move |back| (*ink, *back))) {
            assert!(apart(ink, back) >= 7.0, "{ink:?} on {back:?} is {:.2}", apart(ink, back));
        }
    });
}

#[test]
fn at_normal_contrast_what_you_read_is_four_and_a_half_to_one() {
    wearing(false, ACCENTS[0], || {
        for ink in [Tone::Text, Tone::Soft, Tone::QuietOver, Tone::Quiet, Tone::OtherDay, Tone::Later] {
            for back in [Tone::Card, Tone::Plate, Tone::Well] {
                assert!(apart(ink, back) >= READ, "{ink:?} on {back:?} is {:.2}", apart(ink, back));
            }
        }
    });
}

#[test]
fn with_more_contrast_every_edge_and_line_is_three_to_one() {
    for accent in ACCENTS {
        wearing(true, accent, || {
            for edge in [Edge::Plain, Edge::Accent, Edge::Chosen] {
                for back in [Tone::Card, Tone::Plate, Tone::Bed, Tone::Window, Tone::Group] {
                    assert!(apart(edge.tone(), back) >= SEEN, "{edge:?} on {back:?} with {accent}");
                }
            }
            for line in [Tone::SliderTrack, Tone::RingTrack, Tone::Hollow, Tone::HollowFaint, Tone::NoSignal, Tone::CardLine, Tone::Cut] {
                assert!(apart(line, Tone::Card) >= SEEN, "{line:?}");
                assert!(apart(line, Tone::Plate) >= SEEN, "{line:?}");
            }
            assert!(apart(Tone::Knob, Tone::Accent) >= SEEN, "the knob with {accent}");
        });
    }
}

#[test]
fn what_is_chosen_has_the_strongest_edge() {
    assert!(Edge::Chosen.width() > Edge::Accent.width() && Edge::Accent.width() > Edge::Plain.width());
    wearing(true, ACCENTS[1], || {
        assert!(apart(Edge::Chosen.tone(), Tone::Card) > apart(Edge::Accent.tone(), Tone::Card));
        assert!(apart(Edge::Chosen.tone(), Tone::Card) > apart(Edge::Plain.tone(), Tone::Card));
        assert_eq!(Tone::Question.edge(), Some(Edge::Chosen));
    });
}

#[test]
fn an_accent_that_can_be_seen_stays_as_it_is() {
    wearing(true, "#4A90E2", || assert_eq!(Tone::AccentLine.to_string(), "#4A90E2"));
    wearing(true, "#1E3A8A", || {
        assert_ne!(Tone::AccentLine.to_string(), "#1E3A8A");
        assert_eq!(Tone::Accent.to_string(), "#1E3A8A");
    });
}

#[test]
fn nothing_has_an_edge_at_normal_contrast() {
    wearing(false, ACCENTS[0], || {
        assert!(Tone::ALL.iter().all(|tone| tone.edge().is_none()));
        assert!(Edge::Chosen.round([0.0, 0.0, 10.0, 10.0], 4.0, 1.0).is_none());
    });
}

#[test]
fn a_knob_is_light_unless_the_accent_is_too() {
    for more in [false, true] {
        for (accent, light) in [("#4A90E2", true), ("#1E3A8A", true), ("#F2C94C", false), ("#FFFFFF", false)] {
            wearing(more, accent, || assert_eq!(luminance(Tone::Knob.rgba()) > 0.5, light, "{accent}, more: {more}"));
        }
    }
}

#[test]
fn more_contrast_never_makes_a_line_in_the_accent_fainter() {
    for i in 0..4096u32 {
        let accent = format!("#{:02X}{:02X}{:02X}", (i >> 8) * 17, (i >> 4 & 15) * 17, (i & 15) * 17);
        for back in [Tone::Card, Tone::Plate] {
            let [normal, more] = [false, true].map(|more| contrast(Look::new(more, &accent).line, parse_hex_color(back.both()[more as usize])));
            assert!(more >= normal, "{accent} on {back:?}: {normal:.2}, and {more:.2} with more contrast");
        }
    }
}

#[test]
fn every_button_answers_the_pointer_and_can_still_be_read() {
    for more in [false, true] {
        wearing(more, ACCENTS[0], || {
            let white = Tone::Text.rgba();
            for (base, ink) in [(Tone::Key, white), (Tone::Raised, white), (Tone::Plate, white), (Tone::Text, Tone::DarkInk.rgba()), (Tone::AccentKey, Tone::on_key())] {
                let under = base.hovered();
                assert_ne!(under.to_string(), base.to_string(), "{base:?}");
                let apart = contrast(ink, under.rgba());
                assert!(apart >= READ, "the words on {under:?} are {apart:.2}");
            }
        });
    }
}
