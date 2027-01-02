use super::*;

#[test]
fn every_cell_stays_in_its_column() {
    for more in [false, true] {
        Look::new(more, Tone::Accent.design()).wear();
        let mut c = Canvas::new("Inter", false);
        for (_, rows) in with_states() {
            for (name, height, cell) in rows {
                for (state, _) in State::ALL {
                    if let Some((ring, _)) = cell(&mut c, name, [0.0, 0.0], state) {
                        let (off, _) = widgets::ring_size();
                        assert!(ring[2] + 2.0 * off < COLUMN, "{name} is {} wide", ring[2]);
                        assert!(ring[3] <= height + 8.0, "{name} is {} tall in {height}", ring[3]);
                    }
                }
            }
        }
    }
}

#[test]
fn every_widget_rests_and_can_have_the_keys() {
    let mut c = Canvas::new("Inter", false);
    for (name, _, cell) in with_states().into_iter().flat_map(|(_, rows)| rows) {
        for state in [State::Resting, State::Keys] {
            assert!(cell(&mut c, name, [0.0, 0.0], state).is_some(), "{name} {state:?}");
        }
    }
}
