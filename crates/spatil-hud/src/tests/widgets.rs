use super::*;
use crate::hudlog::hex as hex_out;

#[test]
fn rgba_composites_match_the_prompt() {
    assert_eq!(hex_out(over(Tone::Text, 0.16, Tone::Plate)), "#3F4349");
    assert_eq!(hex_out(over(Tone::White, 0.07, Tone::Card)), "#272B31");
    assert_eq!(hex_out(over(Tone::White, 0.06, Tone::Card)), "#25292F");
}

#[test]
fn hover_colours_are_the_defined_ones() {
    assert_eq!(Tone::Key.hovered().design(), "#333841");
    assert_eq!(Tone::Accent.hovered().design(), "#5B9BE6");
    assert_eq!(Tone::Quiet.hovered().design(), "#F2F4F8");
}

#[test]
fn sliders_jump_drag_and_scroll_in_five_percent_steps() {
    let track = [50.0, 369.0, 233.78, 6.0];
    assert_eq!(slider_value_at(track, 50.0), 0.0);
    assert!((slider_value_at(track, 50.0 + 0.74 * 233.78) - 0.74).abs() < 1e-5);
    assert_eq!(slider_value_at(track, 9999.0), 1.0, "a drag past the end pins at full");
    assert_eq!(slider_value_at(track, -50.0), 0.0);
    assert!((slider_scroll(0.74, 1.0) - 0.79).abs() < 1e-5);
    assert_eq!(slider_scroll(0.98, 1.0), 1.0);
    assert_eq!(slider_scroll(0.02, -1.0), 0.0);
    let knob = slider_knob(track, 0.74);
    assert!((knob[0] - 214.98).abs() < 0.05 && knob[1] == 364.0, "the volume knob: {knob:?}");
}

#[test]
fn text_input_edits_like_a_line_editor() {
    let mut input = TextInput::password();
    input.insert("hunter");
    input.insert("22");
    assert_eq!(input.text, "hunter22");
    assert_eq!(input.shown(), ("\u{2022}".repeat(8), 2.0));
    input.key(InputKey::Home);
    input.key(InputKey::Delete);
    assert_eq!(input.text, "unter22");
    input.key(InputKey::End);
    input.key(InputKey::Left);
    input.key(InputKey::Backspace);
    assert_eq!(input.text, "unter2");
    assert_eq!(input.cursor(), 5);
    input.insert("\u{0007}é");
    assert_eq!(input.text, "unteré2", "control characters are dropped, the rest is utf-8");
    assert_eq!(input.key(InputKey::Enter), InputOutcome::Submit);
    assert_eq!(input.key(InputKey::Escape), InputOutcome::Cancel);
    input.error = true;
    input.key(InputKey::Backspace);
    assert!(!input.error, "editing clears the amber ring");
}

#[test]
fn november_2026_is_the_designs_grid() {
    let cells = month_cells(2026, 11);
    assert_eq!(cells.len(), 42, "six weeks");
    assert_eq!((cells[0].month, cells[0].day, cells[0].in_month), (10, 26, false));
    assert_eq!((cells[6].day, cells[6].in_month), (1, true), "the 1st is a Sunday");
    assert_eq!((cells[41].month, cells[41].day), (12, 6));
    assert_eq!(weekday(2026, 11, 27), 4, "the 27th is a Friday");
}

#[test]
fn months_have_as_many_weeks_as_they_need() {
    assert_eq!(month_cells(2027, 2).len(), 28, "Feb 2027 starts on a Monday and fills four weeks");
    assert_eq!(month_cells(2026, 2).len(), 35);
    assert_eq!(days_in_month(2028, 2), 29);
    assert_eq!(days_in_month(2100, 2), 28);
    assert_eq!(add_months(2026, 12, 1), (2027, 1));
    assert_eq!(add_months(2026, 1, -1), (2025, 12));
    assert!(month_cells(2026, 3).iter().all(|d| weekday(d.year, d.month, d.day) == month_cells(2026, 3).iter().position(|e| e == d).unwrap() as u32 % 7));
}

#[test]
fn segments_split_the_track_like_the_specs() {
    // Power modes: three 112x52 segments in a 348x58 track, padding and gap 3.
    let r = segment_rects([16.0, 179.0, 348.0, 58.0], 3, 3.0, 3.0, 52.0, None);
    assert_eq!(r[0], [19.0, 182.0, 112.0, 52.0]);
    assert_eq!(r[2][0], 249.0);
    // Capture kinds: two columns.
    let r = segment_rects([16.0, 64.0, 348.0, 38.0], 2, 3.0, 3.0, 32.0, None);
    assert_eq!(r[1], [191.5, 67.0, 169.5, 32.0]);
    // SettingsFamiliar #54-56: as wide as their labels.
    let r = segment_rects([758.48, 411.0, 193.52, 34.0], 3, 3.0, 3.0, 28.0, Some(&[54.73, 70.77, 56.02]));
    assert!((r[1][0] - 819.21).abs() < 0.02 && (r[2][0] - 892.98).abs() < 0.02);
}

#[test]
fn steps_and_dividers() {
    assert_eq!(step_of(0, 1), Step::Done);
    assert_eq!(step_of(1, 1), Step::Current);
    assert_eq!(step_of(2, 1), Step::Pending);
    // Connected devices: one divider between two 54px rows, 56 in and 12 from the right.
    let d = dividers([16.0, 91.0, 348.0, 109.0], 0.0, &[54.0, 54.0], 56.0, 12.0);
    assert_eq!(d, vec![[72.0, 145.0, 280.0, 1.0]]);
    let rows = radio_rows([16.0, 64.0, 348.0, 128.0], 4.0, 40.0, 3);
    assert_eq!(rows[2], [16.0, 148.0, 348.0, 40.0], "the last output row");
}

#[test]
fn the_topmost_target_wins() {
    let mut hits = HitList::default();
    hits.push("tile", [0.0, 0.0, 100.0, 50.0]);
    hits.push("chip", [10.0, 10.0, 30.0, 30.0]);
    assert_eq!(hits.at((20.0, 20.0)), Some("chip"));
    assert_eq!(hits.at((80.0, 20.0)), Some("tile"));
    assert_eq!(hits.at((200.0, 20.0)), None);
}

#[test]
fn what_is_out_of_sight_cannot_be_pressed() {
    let mut hits = HitList::default();
    hits.cut(Some([0.0, 100.0, 50.0, 100.0]));
    hits.push('a', [0.0, 20.0, 50.0, 40.0]);
    hits.push('b', [0.0, 80.0, 50.0, 40.0]);
    assert_eq!(hits.at((10.0, 30.0)), None);
    assert_eq!(hits.at((10.0, 90.0)), None, "its upper half is cut off");
    assert_eq!(hits.at((10.0, 110.0)), Some('b'));
    assert_eq!(hits.rect_of(|t| *t == 'a'), None);
    assert_eq!(hits.whole_of(|t| *t == 'a'), Some([0.0, 20.0, 50.0, 40.0]), "but it is known where it is");
}
