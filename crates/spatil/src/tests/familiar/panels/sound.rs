use super::*;

#[test]
fn the_diagram_is_the_designs_svg_with_the_demo_dots() {
    let svg = diagram_svg(&crate::familiar::sample::Demo::design().apps);
    assert!(svg.contains(r##"<circle cx="112" cy="66" r="6" fill="#F2F4F8"/>"##));
    assert!(svg.contains(r##"<circle cx="238" cy="26" r="4" fill="#7E8693"/>"##));
    assert!(resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default()).is_ok());
}
