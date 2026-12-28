use super::*;
use crate::village::Destination;

const SQUARE: Square = Square { at: [0.0, 0.0], heading: 0.4 };

fn layout(family: Family) -> Layout {
    Layout { main: [1.92, 1.08], storey: 1.08, distance: 1.304, family }
}

fn at(building: u32, floor: u8, place: u8) -> Address {
    Address { village: 1, building, floor, place }
}

fn town(places: &[Address]) -> Villages<usize> {
    let mut town = Villages::default();
    town.settle(0, Destination::Village { square: SQUARE, floor: 0, number: 1 });
    for (window, place) in places.iter().enumerate() {
        town.settle(window, Destination::Place(*place));
    }
    town
}

#[test]
fn only_aether_has_constellations() {
    let town = town(&[at(1, 0, 1), at(1, 1, 1)]);
    let drawn = |family| constellations(&layout(family), &town, Vector3::zero());
    assert!(drawn(Family::ground(-0.6, 1.08)).is_empty());
    let aether = drawn(Family::Open);
    assert_eq!(aether.len(), 1);
    assert!([Part::Star, Part::Line].iter().all(|p| aether[0].1.iter().any(|b| b.part == *p)));
}

#[test]
fn every_constellation_is_joined_up_clear_and_its_own() {
    let all: Vec<Constellation> = (1..=300).map(Constellation::of).collect();
    for (i, c) in all.iter().enumerate() {
        assert!((4..=9).contains(&c.stars.len()), "{}", c.stars.len());
        assert!(c.lines.len() + 1 >= c.stars.len() && c.lines.len() <= c.stars.len());
        for (a, l) in c.lines.iter().enumerate() {
            for m in &c.lines[a + 1..] {
                let ends = |l: &[usize; 2]| [c.stars[l[0]].0, c.stars[l[1]].0];
                assert!(l.iter().any(|s| m.contains(s)) || !cross(ends(l), ends(m)), "its lines don't cross");
            }
        }
        assert!(all[i + 1..].iter().all(|other| other != c));
        assert_eq!(*c, Constellation::of(i as u32 + 1), "and stays the same");
    }
}

#[test]
fn a_constellation_keeps_clear_of_every_place() {
    let layout = layout(Family::Open);
    let foot = constellation_at(&layout, &SQUARE);
    for building in 1..=4 {
        for place in 0..3 {
            let site = layout.site(&SQUARE, at(building, 0, place));
            let apart = (foot.x - site.foot.x).hypot(foot.z - site.foot.z);
            assert!(apart > layout.place_width() / 2.0 + 1.0, "{building}, {place}: {apart}");
        }
    }
}

#[test]
fn a_name_lies_before_each_building_and_over_the_village_where_no_window_is() {
    let town = town(&[at(1, 0, 1), at(1, 1, 1), at(2, 0, 1)]);
    let strata = layout(Family::ground(-0.6, 1.08));
    let signs = signs(&strata, &town);
    let spots: Vec<Spot> = signs.iter().map(|s| s.spot).collect();
    assert_eq!(spots, [Spot::Above, Spot::Doorstep(1), Spot::Doorstep(2)]);
    let roof = strata.foot(1) + 1.08;
    assert!(signs[0].at.y > roof, "over the highest window");
    for (sign, building) in [(&signs[1], 1), (&signs[2], 2)] {
        let window = strata.window(&strata.site(&SQUARE, at(building, 0, 1)), [1.92, 1.08], 0.001);
        let front = (sign.at - window.centre).dot(window.normal());
        assert!(front > 0.0 && front < strata.distance, "between you and the window");
        assert_eq!(sign.at.y, -0.6);
    }
}

#[test]
fn the_name_over_a_village_shows_only_from_outside_it() {
    let town = town(&[at(1, 0, 1)]);
    let strata = layout(Family::ground(-0.6, 1.08));
    let from = |radii: f32| {
        let eye = strata.middle(&SQUARE) + Vector3::unit_x() * radii * strata.radius();
        name_above(&strata, &town, 1, eye)
    };
    assert_eq!((from(0.0), from(1.0), from(1.4), from(5.0)), (0.0, 0.0, 1.0, 1.0));
    assert_eq!(name_above(&layout(Family::Open), &town, 1, Vector3::zero()), 1.0);
}

#[test]
fn growing_starts_from_nothing_and_ends_as_it_is() {
    let town = town(&[at(1, 0, 1)]);
    for (_, blocks) in constellations(&layout(Family::Open), &town, Vector3::zero()) {
        for block in blocks {
            assert_eq!(block.grown(1.0), block);
            assert!(block.grown(0.0).axes.iter().all(|axis| axis.magnitude() == 0.0));
        }
    }
}

#[test]
fn the_place_lit_up_is_as_large_as_the_window_and_just_in_front_of_it() {
    let strata = layout(Family::ground(-0.6, 1.08));
    let window = strata.window(&strata.site(&SQUARE, at(1, 1, 2)), [1.2, 0.8], 0.001);
    let lit = light_up(&window);
    let pane = lit.iter().find(|b| b.part == Part::Pane).unwrap();
    assert!((pane.axes[0].magnitude() - 0.6).abs() < 1e-5 && (pane.axes[1].magnitude() - 0.4).abs() < 1e-5);
    let front = (pane.centre - window.centre).dot(window.normal());
    assert!(front > 0.0 && front < 0.02, "{front}");
    assert_eq!(lit.iter().filter(|b| b.part == Part::Edge).count(), 4);
}

#[test]
fn a_thread_runs_across_the_gap_and_only_there() {
    let window = |x: f32| Window { centre: Vector3::new(x, 1.0, 0.0), rotation: Quaternion::from_angle_y(Rad(0.0)), size: [2.0, 1.0], pixel: 1.0 };
    let across = thread(&window(0.0), &window(3.0)).unwrap();
    assert!((across.centre - Vector3::new(1.5, 1.0, 0.0)).magnitude() < 1e-5);
    assert!((across.axes[0].magnitude() - 0.5).abs() < 1e-5);
    assert_eq!(thread(&window(0.0), &window(1.9)), None);
    assert!(thread(&window(0.0), &window(-3.0)).is_some());
}

#[test]
fn a_drawing_starts_empty_and_ends_whole() {
    let blocks = Constellation::of(3).blocks(Vector3::zero(), Quaternion::from_angle_y(Rad(0.0)), 5.0);
    assert!(drawing(&blocks, 0.0).iter().all(|b| b.axes[0].magnitude() < 1e-6));
    for (done, whole) in drawing(&blocks, 1.0).iter().zip(&blocks) {
        assert!((done.centre - whole.centre).magnitude() < 1e-5 && (done.axes[0] - whole.axes[0]).magnitude() < 1e-5);
    }
}

#[test]
fn two_grounds_that_overlap_have_one_edge() {
    let layout = layout(Family::ground(-0.6, 1.08));
    let circle = |x: f32| Circle { at: [x, 0.0], radius: 0.5 };
    let one = outline(&layout, &[circle(0.0)], Vector3::zero());
    assert_eq!(outline(&layout, &[circle(0.0), circle(1.05)], Vector3::zero()).len(), 2 * one.len());
    let both = [circle(0.0), circle(0.5)];
    let edge = outline(&layout, &both, Vector3::zero());
    assert!(edge.len() < 2 * one.len() && edge.len() > one.len());
    let ends: Vec<Vector3<f32>> = edge.iter().flat_map(|b| [b.centre - b.axes[0], b.centre + b.axes[0]]).collect();
    assert!(ends.iter().all(|a| ends.iter().filter(|b| (*a - **b).magnitude() < 0.01).count() >= 2), "all the way round, without a gap");
    for piece in edge {
        assert!(both.iter().all(|c| crate::village::apart(c.at, layout.on_land(piece.centre)) > c.radius * 0.99));
    }
}
