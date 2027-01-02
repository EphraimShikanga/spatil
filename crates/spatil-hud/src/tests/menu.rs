use super::*;

fn zone(w: i32, h: i32) -> [f32; 4] {
    [0.0, 0.0, w as f32, h as f32]
}

fn item(id: i32, label: &str) -> MenuNode {
    MenuNode {
        id,
        label: label.to_string(),
        ..Default::default()
    }
}

fn separator() -> MenuNode {
    MenuNode {
        separator: true,
        ..Default::default()
    }
}

fn menu(items: Vec<MenuNode>) -> OpenMenu {
    OpenMenu {
        key: "k".into(),
        bus: ":1.1".into(),
        path: "/MenuBar".into(),
        root: MenuNode {
            children: items,
            ..Default::default()
        },
        trail: Vec::new(),
        highlighted: None,
        by_keys: false,
        anchor: [0.0; 4],
    }
}

#[test]
fn separators_and_disabled_rows_are_not_selectable() {
    assert!(item(1, "One").selectable());
    assert!(!separator().selectable());
    assert!(!MenuNode { enabled: false, ..item(1, "One") }.selectable());
}

#[test]
fn the_root_level_is_the_roots_children() {
    let open = menu(vec![item(1, "One"), item(2, "Two")]);
    assert_eq!(open.level().len(), 2);
    assert!(open.title().is_none(), "the root has no breadcrumb");
}

#[test]
fn drilling_into_a_submenu_changes_the_level_and_the_title() {
    let mut child = item(10, "Networks");
    child.children = vec![item(11, "Home"), item(12, "Cafe")];
    child.submenu = true;
    let mut open = menu(vec![item(1, "One"), child]);

    open.trail.push(1);
    assert_eq!(open.level().len(), 2);
    assert_eq!(open.title(), Some("Networks"));
    assert_eq!(open.level()[0].label, "Home");
}

#[test]
fn a_trail_pointing_at_nothing_does_not_panic() {
    let mut open = menu(vec![item(1, "One")]);
    open.trail.push(99);
    let _ = open.level();
    assert!(open.title().is_none());
}

#[test]
fn every_row_gets_a_box_and_separators_are_shorter() {
    let items = vec![item(1, "One"), separator(), item(2, "Two")];
    let (width, height, rows) = layout(&items, "sans-serif", 12.0);
    assert_eq!(rows.len(), 3);
    assert!(width >= MIN_WIDTH && width <= MAX_WIDTH);
    assert!(rows[1].1[3] < rows[0].1[3], "the separator row is thinner");
    let total: f32 = rows.iter().map(|(_, r)| r[3]).sum();
    assert!(height >= total, "the panel encloses every row");
}

#[test]
fn rows_stack_downwards_without_overlapping() {
    let items = vec![item(1, "One"), item(2, "Two"), item(3, "Three")];
    let (_, _, rows) = layout(&items, "sans-serif", 12.0);
    for pair in rows.windows(2) {
        let (a, b) = (pair[0].1, pair[1].1);
        assert!((a[1] + a[3] - b[1]).abs() < 0.01, "{a:?} then {b:?}");
    }
}

#[test]
fn a_menu_opens_to_the_right_when_there_is_room() {
    let placed = place([100.0, 100.0, 26.0, 26.0], 180.0, 120.0, zone(1920, 1080));
    assert!(placed[0] >= 126.0);
}

#[test]
fn a_menu_flips_left_and_up_rather_than_leave_the_zone() {
    let placed = place([1880.0, 1040.0, 26.0, 26.0], 200.0, 300.0, zone(1920, 1080));
    assert!(placed[0] + placed[2] <= 1920.0);
    assert!(placed[1] + placed[3] <= 1080.0);
    assert!(placed[0] >= 0.0 && placed[1] >= 0.0);
}

#[test]
fn a_menu_taller_than_the_zone_is_still_pinned_inside_it() {
    let placed = place([10.0, 10.0, 26.0, 26.0], 200.0, 5000.0, zone(800, 600));
    assert!(placed[0] >= 0.0 && placed[1] >= 0.0);
}
