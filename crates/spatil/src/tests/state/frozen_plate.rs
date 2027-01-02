use super::*;

fn look(small: &[&str]) -> Look {
    Look {
        app: "Zen Browser".into(),
        small: small.iter().map(|words| words.to_string()).collect(),
        ring: None,
        lit: None,
        held: None,
        font: "sans-serif".into(),
        tones: spatil_hud::tone::Look::worn(),
        scale: 1.0,
    }
}

#[test]
fn it_is_never_wider_than_its_window() {
    for (w, h) in [(1904.0, 1064.0), (400.0, 300.0), (120.0, 2000.0), (2000.0, 90.0)] {
        for larger in [1.0, 3.0] {
            let (corner, k) = place([w, h], [480.0, 64.0], larger);
            assert!(480.0 * k <= w && corner[0] >= 0.0, "{w}x{h}: {k}");
            assert!(corner[1] >= 0.0 && corner[1] + 64.0 * k <= h, "{w}x{h}: {corner:?} {k}");
            assert!(k <= larger);
        }
    }
    assert_eq!(place([1904.0, 1064.0], [480.0, 64.0], 1.0), ([712.0, 968.0], 1.0), "32 pixels above the bottom, in the middle");
}

#[test]
fn the_others_are_named_before_they_go() {
    let names = |names: &[&str]| also_closes(&names.iter().map(|n| n.to_string()).collect::<Vec<_>>());
    assert_eq!(names(&[]), None);
    assert_eq!(names(&["Inbox"]).unwrap(), "Closing it also closes \u{201C}Inbox\u{201D}.");
    assert_eq!(names(&["Maps", "Inbox"]).unwrap(), "Closing it also closes \u{201C}Maps\u{201D} and \u{201C}Inbox\u{201D}.");
    assert!(names(&["a", "b", "c", "d"]).unwrap().ends_with("\u{201C}b\u{201D} and 2 more."));
}

#[test]
fn every_part_is_on_it() {
    for small in [&[][..], &["Super+q to choose with the keys"][..], &["Closing it also closes something with a very long name, and another one.", "More"][..]] {
        let Some(plate) = draw(&look(small)) else { panic!("no picture") };
        let room = 2.0 * AROUND;
        assert_eq!([plate.picture.width, plate.picture.height], plate.size.map(|side| (side + room) as u32));
        for [x, y, w, h] in plate.buttons {
            assert!(x > 0.0 && y > 0.0 && x + w < plate.size[0] && y + h < plate.size[1], "{small:?}");
        }
        assert!(plate.buttons[0][0] + plate.buttons[0][2] < plate.buttons[1][0], "the buttons don't touch");
    }
}
