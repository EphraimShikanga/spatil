//! What is around the windows: villages' names, constellations, and the place one would land on.

use std::f32::consts::FRAC_PI_4;

use cgmath::{InnerSpace, Quaternion, Rad, Rotation3, Vector3, Zero};

use crate::body::Family;
use crate::landing::Window;
use crate::layout::Layout;
use crate::placing::Circle;
use crate::village::{Address, PLACES, Square, Villages};

/// From the middle of a square to its constellation, in radii: at a corner, past the buildings.
const CONSTELLATION_AT: f32 = 1.35;
const LINE: f32 = 0.005;
const THREAD: f32 = 0.004;
/// Lines and stars are at least this wide for each unit they are away, about a pixel and a
/// half and three, so that they don't break up.
const LINE_AFAR: f32 = 0.0012;
const STAR_AFAR: f32 = 0.0026;
/// How far in front of the windows' feet a name lies on the floor.
const DOORSTEP: f32 = 0.42;
/// Between the highest thing in a village and the name over it.
const NAME_GAP: f32 = 0.12;
/// From the middle of a square, in radii: where the name over the village starts to show as you
/// leave, and where it is all there.
const LEAVING: [f32; 2] = [1.05, 1.35];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Part {
    Star,
    Line,
    /// Of the place a window would land on.
    Pane,
    Edge,
}

/// A box, by its middle and its half-size vectors.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Block {
    pub part: Part,
    pub centre: Vector3<f32>,
    pub axes: [Vector3<f32>; 3],
}

impl Block {
    /// The same shape seen from `eye`, `k` times as far away.
    pub fn nearer(self, eye: Vector3<f32>, k: f32) -> Self {
        Self { centre: eye + (self.centre - eye) * k, axes: self.axes.map(|axis| axis * k), ..self }
    }

    fn new(part: Part, centre: Vector3<f32>, size: [f32; 3], rotation: Quaternion<f32>) -> Self {
        let axis = |unit: Vector3<f32>, size: f32| rotation * unit * (size / 2.0);
        let axes = [
            axis(Vector3::unit_x(), size[0]),
            axis(Vector3::unit_y(), size[1]),
            axis(Vector3::unit_z(), size[2]),
        ];
        Self { part, centre, axes }
    }

    fn between(part: Part, from: Vector3<f32>, to: Vector3<f32>, thick: f32) -> Self {
        let along = to - from;
        let length = along.magnitude().max(1e-4);
        let rotation = Quaternion::from_arc(Vector3::unit_x(), along / length, None);
        Self::new(part, (from + to) / 2.0, [length, thick, thick], rotation)
    }

    /// The same, `grown` of the way out of its middle.
    pub fn grown(&self, grown: f32) -> Self {
        Self { axes: self.axes.map(|axis| axis * grown.clamp(0.0, 1.0)), ..*self }
    }

    /// The same, `drawn` of the way from its first end to the other.
    fn drawn(&self, drawn: f32) -> Self {
        let drawn = drawn.clamp(0.0, 1.0);
        let [along, ..] = self.axes;
        Self { centre: self.centre - along * (1.0 - drawn), axes: [along * drawn, self.axes[1], self.axes[2]], ..*self }
    }
}

/// These blocks part of the way through being drawn, one after another: stars grow, lines run
/// from star to star.
pub fn drawing(blocks: &[Block], done: f32) -> Vec<Block> {
    const EACH: f32 = 0.4;
    let last = blocks.len().saturating_sub(1).max(1) as f32;
    let own = |i: usize| ((done - i as f32 / last * (1.0 - EACH)) / EACH).clamp(0.0, 1.0);
    let part = |(i, block): (usize, &Block)| match block.part {
        Part::Line => block.drawn(own(i)),
        _ => block.grown(own(i)),
    };
    blocks.iter().enumerate().map(part).collect()
}

/// A line across the gap from one window's side to another's. None where there is no gap.
pub fn thread(from: &Window, to: &Window) -> Option<Block> {
    let way = to.centre - from.centre;
    let side = |window: &Window, way: Vector3<f32>| {
        let right = window.rotation * Vector3::unit_x();
        window.centre + right * right.dot(way).signum() * window.size[0] / 2.0
    };
    let (start, end) = (side(from, way), side(to, -way));
    ((end - start).dot(way) > 0.0).then(|| Block::between(Part::Edge, start, end, THREAD))
}

/// Where a window held in your hands would stand: a pane of light with a brighter edge.
pub fn light_up(window: &Window) -> Vec<Block> {
    const EDGE: f32 = 0.005;
    const THIN: f32 = 0.002;
    let [w, h] = window.size;
    let (right, up) = (window.rotation * Vector3::unit_x(), window.rotation * Vector3::unit_y());
    // In front of a window that is there already.
    let centre = window.centre + window.normal() * 0.01;
    let edge = |at: Vector3<f32>, size: [f32; 2]| Block::new(Part::Edge, centre + at, [size[0], size[1], THIN], window.rotation);
    vec![
        Block::new(Part::Pane, centre, [w, h, THIN], window.rotation),
        edge(up * (h / 2.0), [w + EDGE, EDGE]),
        edge(-up * (h / 2.0), [w + EDGE, EDGE]),
        edge(right * (w / 2.0), [EDGE, h - EDGE]),
        edge(-right * (w / 2.0), [EDGE, h - EDGE]),
    ]
}

/// Where, from `within` to `without`, `inside` stops being true.
fn crossing(mut within: f32, mut without: f32, inside: impl Fn(f32) -> bool) -> f32 {
    for _ in 0..10 {
        let middle = (within + without) / 2.0;
        if inside(middle) { within = middle } else { without = middle }
    }
    without
}

/// The edge of this ground, as one shape, on the floor.
pub fn outline(layout: &Layout, circles: &[Circle], eye: Vector3<f32>) -> Vec<Block> {
    const PIECES: u32 = 96;
    const WIDE: f32 = 0.006;
    let height = match layout.family {
        Family::Ground { floor, .. } => floor + 0.004,
        Family::Open => layout.foot(0),
    };
    let on_edge = |circle: &Circle, piece: f32| {
        let angle = piece * std::f32::consts::TAU / PIECES as f32;
        [circle.at[0] + circle.radius * angle.sin(), circle.at[1] + circle.radius * angle.cos()]
    };
    let point = |[x, z]: [f32; 2]| Vector3::new(x * layout.radius(), height, z * layout.radius());
    let mut pieces = Vec::new();
    for (i, circle) in circles.iter().enumerate() {
        for piece in 0..PIECES {
            // Where two overlap there is no edge between them.
            let inside = |at: f32| circles.iter().enumerate().any(|(j, other)| j != i && other.has(on_edge(circle, at)));
            let (mut from, mut to) = (piece as f32, piece as f32 + 1.0);
            match (inside(from), inside(to)) {
                (true, true) => continue,
                (true, false) => from = crossing(from, to, inside),
                (false, true) => to = crossing(to, from, inside),
                (false, false) => {}
            }
            let (from, to) = (point(on_edge(circle, from)), point(on_edge(circle, to)));
            let wide = WIDE.max(((from + to) / 2.0 - eye).magnitude() * LINE_AFAR);
            pieces.push(Block::between(Part::Edge, from, to, wide));
        }
    }
    pieces
}

/// Each village's constellation in Aether, turned to someone at `eye`.
pub fn constellations<W: Copy + PartialEq>(layout: &Layout, villages: &Villages<W>, eye: Vector3<f32>) -> Vec<(u32, Vec<Block>)> {
    if layout.family != Family::Open {
        return Vec::new();
    }
    let first = villages.villages().iter().filter_map(|v| Some((v.number, v.squares.first()?)));
    first
        .map(|(village, square)| {
            let foot = constellation_at(layout, square);
            let away = eye - foot;
            let facing = Quaternion::from_angle_y(Rad(away.x.atan2(away.z)));
            (village, Constellation::of(village).blocks(foot, facing, away.magnitude()))
        })
        .collect()
}

/// Where a village's stars are, for one that has them.
pub fn stars<W: Copy + PartialEq>(layout: &Layout, villages: &Villages<W>, village: u32) -> Vec<Vector3<f32>> {
    let square = villages.village(village).and_then(|v| v.squares.first()).filter(|_| layout.family == Family::Open);
    let Some(foot) = square.map(|square| constellation_at(layout, square)) else { return Vec::new() };
    // They turn with you, so each is somewhere on a ring; this is the box round that.
    let ring = |[a, up, _]: [f32; 3]| [(-a, -a), (-a, a), (a, -a), (a, a)].map(|(x, z)| foot + Vector3::new(x, up, z));
    Constellation::of(village).stars.into_iter().flat_map(|(at, _)| ring(at)).collect()
}

/// At the corner to the left of a square's first building, out of sight from any window.
fn constellation_at(layout: &Layout, square: &Square) -> Vector3<f32> {
    let heading = square.heading + FRAC_PI_4;
    let out = Vector3::new(-heading.sin(), 0.0, -heading.cos()) * layout.radius() * CONSTELLATION_AT;
    layout.middle(square) + out + Vector3::unit_y() * layout.foot(0)
}

/// Where a village's name is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Spot {
    /// On the floor, in front of a building.
    Doorstep(u32),
    /// Over the village, always facing you.
    Above,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sign {
    pub village: u32,
    pub spot: Spot,
    pub at: Vector3<f32>,
    /// Which way you look to read it, on the floor.
    pub heading: f32,
}

pub fn signs<W: Copy + PartialEq>(layout: &Layout, villages: &Villages<W>) -> Vec<Sign> {
    let mut out = Vec::new();
    for village in villages.villages() {
        let number = village.number;
        let Some(first) = village.squares.first() else { continue };
        let mut above = |at| out.push(Sign { village: number, spot: Spot::Above, at, heading: 0.0 });
        let Family::Ground { floor, .. } = layout.family else {
            let top = Constellation::of(number).top() + NAME_GAP;
            above(constellation_at(layout, first) + Vector3::unit_y() * top);
            continue;
        };
        let floors = villages.windows().iter().filter(|(_, a)| a.village == number).map(|(_, a)| a.floor + 1).max();
        let middles = village.squares.iter().map(|s| layout.middle(s)).fold(Vector3::zero(), |a, b| a + b);
        let middle = middles / village.squares.len() as f32;
        above(Vector3::new(middle.x, layout.foot(floors.unwrap_or(1)) + NAME_GAP, middle.z));
        for building in villages.buildings(number) {
            let front = Address { village: number, building, floor: 0, place: PLACES / 2 };
            let Some(square) = villages.square_of(front) else { continue };
            let site = layout.site(&square, front);
            let towards_you = Vector3::new(site.heading.sin(), 0.0, site.heading.cos());
            let at = site.foot + towards_you * DOORSTEP;
            out.push(Sign {
                village: number,
                spot: Spot::Doorstep(building),
                at: Vector3::new(at.x, floor, at.z),
                heading: site.heading,
            });
        }
    }
    out
}

/// How much of the name over a village shows from `eye`, 0 to 1: none from among its windows.
pub fn name_above(layout: &Layout, villages: &Villages<impl Copy + PartialEq>, village: u32, eye: Vector3<f32>) -> f32 {
    if layout.family == Family::Open {
        return 1.0;
    }
    let [x, z] = layout.on_land(eye);
    let squares = villages.villages().iter().filter(|v| v.number == village).flat_map(|v| &v.squares);
    let Some(nearest) = squares.map(|s| (s.at[0] - x).hypot(s.at[1] - z)).reduce(f32::min) else {
        return 0.0;
    };
    let t = ((nearest - LEAVING[0]) / (LEAVING[1] - LEAVING[0])).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Stars, and which are joined: every village's own, always the same for the same number.
#[derive(Debug, Clone, PartialEq)]
pub struct Constellation {
    /// Across, up and towards you, and how large, in units.
    pub stars: Vec<([f32; 3], f32)>,
    pub lines: Vec<[usize; 2]>,
}

/// A small generator of numbers that look random (splitmix64), from 0 to 1.
struct Chance(u64);

impl Chance {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 24) as f32
    }

    fn within(&mut self, from: f32, to: f32) -> f32 {
        from + (to - from) * self.next()
    }
}

impl Constellation {
    /// No two stars are nearer than this.
    const APART: f32 = 0.5;

    pub fn of(village: u32) -> Self {
        let mut chance = Chance(village as u64);
        let wanted = 5 + (chance.next() * 5.0) as usize;
        let mut stars: Vec<([f32; 3], f32)> = Vec::new();
        // The try is bounded, not the count: crowded skies end up with a star less.
        for _ in 0..200 {
            let at = [chance.within(-1.0, 1.0), chance.within(0.3, 2.7), chance.within(-0.15, 0.15)];
            let size = chance.within(0.018, 0.036);
            if stars.len() < wanted && stars.iter().all(|(s, _)| flat_distance(s, &at) >= Self::APART) {
                stars.push((at, size));
            }
        }
        let lines = Self::joined(&stars, chance.next() < 0.6);
        Self { stars, lines }
    }

    /// The shortest lines that join every star, and sometimes one more that closes a loop.
    fn joined(stars: &[([f32; 3], f32)], looped: bool) -> Vec<[usize; 2]> {
        let far = |[a, b]: [usize; 2]| flat_distance(&stars[a].0, &stars[b].0);
        let mut lines: Vec<[usize; 2]> = Vec::new();
        let mut inside = vec![0];
        while inside.len() < stars.len() {
            let next = inside
                .iter()
                .flat_map(|&a| (0..stars.len()).filter(|b| !inside.contains(b)).map(move |b| [a, b]))
                .min_by(|a, b| far(*a).total_cmp(&far(*b)));
            let Some(line) = next else { break };
            inside.push(line[1]);
            lines.push(line);
        }
        let mut more: Vec<[usize; 2]> = (0..stars.len())
            .flat_map(|a| (a + 1..stars.len()).map(move |b| [a, b]))
            .filter(|&[a, b]| !shares_a_neighbour(&lines, a, b))
            .filter(|&[a, b]| {
                let ends = |[a, b]: [usize; 2]| [stars[a].0, stars[b].0];
                lines.iter().all(|l| l.contains(&a) || l.contains(&b) || !cross(ends([a, b]), ends(*l)))
            })
            .collect();
        more.sort_by(|a, b| far(*a).total_cmp(&far(*b)));
        lines.extend(more.first().filter(|_| looped));
        lines
    }

    fn top(&self) -> f32 {
        self.stars.iter().map(|(at, _)| at[1]).fold(0.0, f32::max)
    }

    fn blocks(&self, foot: Vector3<f32>, facing: Quaternion<f32>, away: f32) -> Vec<Block> {
        let at = |i: usize| foot + facing * Vector3::from(self.stars[i].0);
        let star = |i: usize| Block::new(Part::Star, at(i), [self.stars[i].1.max(away * STAR_AFAR); 3], facing);
        let line = LINE.max(away * LINE_AFAR);
        let lines = self.lines.iter().map(|&[a, b]| Block::between(Part::Line, at(a), at(b), line));
        (0..self.stars.len()).map(star).chain(lines).collect()
    }
}

fn flat_distance(a: &[f32; 3], b: &[f32; 3]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// Joined already, or both to a third: a line between them would draw a small triangle at most.
fn shares_a_neighbour(lines: &[[usize; 2]], a: usize, b: usize) -> bool {
    let next_to = |star: usize| lines.iter().filter(move |l| l.contains(&star)).map(move |l| if l[0] == star { l[1] } else { l[0] });
    next_to(a).any(|n| n == b || next_to(b).any(|m| m == n))
}

/// Whether two lines cross, seen from the front.
fn cross([a, b]: [[f32; 3]; 2], [c, d]: [[f32; 3]; 2]) -> bool {
    let side = |p: [f32; 3], q: [f32; 3], r: [f32; 3]| (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0]);
    side(a, b, c) * side(a, b, d) < 0.0 && side(c, d, a) * side(c, d, b) < 0.0
}

#[cfg(test)]
#[path = "tests/scenery.rs"]
mod tests;
