use super::*;

fn app(id: &str, title: &str) -> App {
    App { id: id.into(), title: title.into() }
}

#[test]
fn a_back_is_named_after_its_app_else_its_title() {
    let entry = Entry { name: Some("Files".into()), ..Default::default() };
    assert_eq!(app("org.gnome.Nautilus", "").name(Some(&entry)), "Files");
    assert_eq!(app("org.gnome.Nautilus", "").name(None), "Nautilus");
    assert_eq!(app("", "notes v1.2").name(None), "notes v1.2");
    assert_eq!(app("", "").name(None), "A window");
}

#[test]
fn the_icon_sits_centred_over_the_name() {
    let icon = TrayPixmap { width: 2, height: 2, bgra: vec![255; 16] };
    let name = text::ShapedText { width: 6.0, ..Default::default() };
    let label = compose(Some(&icon), &name, 10, GAP);
    assert_eq!((label.width, label.height), (6, 2 + GAP + 10));
    let alpha = |x: u32, y: u32| label.bgra[((y * label.width + x) * 4 + 3) as usize];
    assert_eq!((0..6).map(|x| alpha(x, 0)).collect::<Vec<_>>(), [0, 0, 255, 255, 0, 0]);
    assert_eq!(alpha(2, 2), 0);
}

#[test]
fn drawing_outside_a_label_is_dropped() {
    let mut label = TrayPixmap { width: 1, height: 1, bgra: vec![0; 4] };
    over(&mut label, -1, 0, [9; 4]);
    over(&mut label, 0, 1, [9; 4]);
    assert_eq!(label.bgra, [0; 4]);
    over(&mut label, 0, 0, [100, 100, 100, 128]);
    assert_eq!(label.bgra, [100, 100, 100, 128]);
}

#[test]
fn a_panel_that_needs_x11_says_what_to_do_in_words_that_fit() {
    let says = |why, program: Option<&str>| Says::NeedsX11 { why, program: program.map(str::to_string) };
    assert_eq!(says(NoX11::Missing, None).about("xterm"), "xterm needs X11");
    assert_eq!(says(NoX11::Missing, None).help().unwrap(), "Install xwayland-satellite to use it");
    assert_eq!(says(NoX11::Missing, Some("/a/long/way/to/satellite")).help().unwrap(), "satellite isn\u{2019}t where your settings say");
    assert_eq!(says(NoX11::Off, None).help().unwrap(), "X11 is switched off in your settings");
    assert_eq!(Says::DidNotOpen.help(), None);
    text::ensure_fonts();
    for why in [NoX11::Off, NoX11::Missing, NoX11::TooOld] {
        let help = says(why, None).help().unwrap();
        assert_eq!(text::fit(&help, "sans-serif", HELP_SIZE, WEIGHT, TEXT_WIDTH).0, help);
    }
}
