use super::*;

#[test]
fn recolouring_and_fitting_keep_the_markup_otherwise_verbatim() {
    let recolor = vec![("currentColor".to_string(), "#F2F4F8".to_string())];
    let svg = recolored(markup("mode-balanced").unwrap(), &recolor);
    assert!(svg.contains("stroke=\"#F2F4F8\"") && !svg.contains("currentColor"));
    assert_ne!(variant_key("mode-balanced", 2.0, &recolor, None), variant_key("mode-balanced", 2.0, &[], None));
    let fitted = render("suggest-group", 2.0, &[], Some((15.59, 16.0))).unwrap();
    assert_eq!((fitted.width, fitted.height), (31, 32));
}

#[test]
fn every_icon_rasterises_at_its_size_times_the_scale() {
    for (name, svg) in ICONS.iter().chain(std::iter::once(&("world-grid", WORLD_GRID))) {
        let (w, h) = size(name).expect("parses");
        for scale in [1.0, 2.0] {
            let icon = rasterize(svg, scale).expect("renders");
            assert_eq!((icon.width, icon.height), ((w * scale).round() as u32, (h * scale).round() as u32), "{name}");
            assert!(icon.bgra.chunks(4).any(|px| px[3] > 0), "{name} draws something");
        }
    }
}
