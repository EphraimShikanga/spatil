use super::*;
use crate::widgets::hex;

fn fonts() -> bool {
    crate::text::ensure_fonts();
    crate::text::fonts_available()
}

#[test]
fn a_plan_step_flows_like_chrome() {
    if !fonts() {
        return;
    }
    let tag = Tag { fill: hex("#2B3037"), pad: 7.0, height: 21.0, radius: 6.0 };
    let w = hex("#F2F4F8");
    let runs = [
        Run::text("Group ", 400, w),
        Run::text("kitty", 400, w).tag(tag),
        Run::text(" and ", 400, w),
        Run::text("Firefox", 400, w).tag(tag),
        Run::text(" into a new constellation, ", 400, w),
        Run::text("Research", 500, w),
    ];
    let f = layout_flow(&runs, "Noto Sans", 12.5, 288.0);
    // AgentPlan.spec.json #18-21, relative to the step's text column at x=62.
    let near = |a: f32, b: f32| (a - b).abs() < 1.0;
    assert!(near(f[0].width, 40.25), "Group: {}", f[0].width);
    assert!(near(f[1].x, 40.25) && near(f[1].width, 39.31), "kitty tag: {:?}", f[1]);
    assert!(near(f[3].x, 108.5) && near(f[3].width, 53.91), "Firefox tag: {:?}", f[3]);
    let research = f.iter().find(|p| p.run == 5).unwrap();
    assert_eq!(research.line, 1, "Research wraps to the second line");
    assert!(near(research.x, 81.94), "Research at {}", research.x);
    assert!(f.iter().filter(|p| p.line == 1).all(|p| p.run >= 4));
}

#[test]
fn paragraphs_wrap_at_the_spec_width() {
    if !fonts() {
        return;
    }
    let text = "Restart to finish installing 14 updates. Your windows will be where you left them.";
    let f = layout_flow(&[Run::text(text, 400, [1.0; 4])], "Noto Sans", 12.0, 282.0);
    assert_eq!(f.len(), 2, "Alerts.spec.json #19 is two lines");
    assert!(f[1].text.starts_with("windows"), "{:?}", f[1].text);
    assert!((f[0].width.max(f[1].width) - 241.48).abs() < 1.0);
    // A space never starts a line.
    assert!(f.iter().all(|p| !p.text.starts_with(' ')));
}
