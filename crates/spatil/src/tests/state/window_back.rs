use super::*;

fn app(id: &str, title: &str) -> App {
    App { id: id.into(), title: title.into() }
}

#[test]
fn a_back_is_named_after_its_app_else_its_title() {
    let entry = DesktopEntry { name: Some("Files".into()), ..Default::default() };
    assert_eq!(app("org.gnome.Nautilus", "").name(Some(&entry)), "Files");
    assert_eq!(app("org.gnome.Nautilus", "").name(None), "Nautilus");
    assert_eq!(app("", "notes v1.2").name(None), "notes v1.2");
    assert_eq!(app("", "").name(None), "A window");
}

#[test]
fn the_icon_sits_centred_over_the_name() {
    let icon = TrayPixmap { width: 2, height: 2, bgra: vec![255; 16] };
    let name = text::ShapedText { width: 6.0, ..Default::default() };
    let label = compose(Some(&icon), &name, 10);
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
