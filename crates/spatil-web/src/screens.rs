//! Two monitors as panes of glass: one eye looks through both into one small world.

use spatil_world::spring::spring_step;

/// Lengths are px of the page's 1440 × 900 frame. The eye stands this far in front of the glass.
pub const DEPTH: f32 = 900.0;
pub const EYE: [f32; 2] = [1020.0, 212.0];
/// The floor's height on the glass, and how far back it is drawn.
pub const FLOOR: f32 = 352.0;
pub const BACK: f32 = -2600.0;
/// Each monitor's rectangle on the desk: left, top, width, height.
pub const MONITORS: [[f32; 4]; 2] = [[640.0, 130.0, 368.0, 230.0], [1032.0, 130.0, 368.0, 230.0]];
const LIFT: f32 = 10.0;
const SPRING: (f32, f32) = (220.0, 22.0);
const SETTLED: f32 = 0.05;

#[derive(Debug, Clone, Copy)]
struct Axis {
    value: f32,
    speed: f32,
    goal: f32,
}

struct Window {
    /// Where its foot's middle stands: across, and above the floor.
    at: [Axis; 2],
    z: f32,
    size: [f32; 2],
    /// Where it stood before its monitor was unplugged.
    before: Option<f32>,
}

pub struct Screens {
    windows: Vec<Window>,
    held: Option<(usize, [f32; 2])>,
    plugged: [bool; 2],
    pub cut: bool,
}

fn scale(z: f32) -> f32 {
    DEPTH / (DEPTH - z)
}

impl Screens {
    /// Notes, the browser, music at the back, and the terminal that stands across the gap.
    pub fn new() -> Self {
        let axis = |v| Axis { value: v, speed: 0.0, goal: v };
        let window = |x, z, size| Window { at: [axis(x), axis(0.0)], z, size, before: None };
        Self {
            windows: vec![
                window(760.0, -170.0, [160.0, 104.0]),
                window(1316.0, -230.0, [190.0, 124.0]),
                window(1010.0, -520.0, [210.0, 132.0]),
                window(1020.0, -20.0, [176.0, 112.0]),
            ],
            held: None,
            plugged: [true; 2],
            cut: false,
        }
    }

    /// Where window `i` shows through monitor `m`, from the monitor's corner: left, top, scale.
    pub fn project(&self, m: usize, i: usize) -> [f32; 3] {
        let w = &self.windows[i];
        let s = scale(w.z);
        let (left, top) = (w.at[0].value - w.size[0] * 0.5, FLOOR - w.at[1].value - w.size[1]);
        [EYE[0] + (left - EYE[0]) * s - MONITORS[m][0], EYE[1] + (top - EYE[1]) * s - MONITORS[m][1], s]
    }

    /// Where window `i` may stand so that the plugged monitors show all of it.
    fn bounds(&self, i: usize) -> [f32; 2] {
        let w = &self.windows[i];
        let s = scale(w.z);
        let (first, last) = (if self.plugged[0] { 0 } else { 1 }, if self.plugged[1] { 1 } else { 0 });
        let at = |px: f32| EYE[0] + (px - EYE[0]) / s;
        [at(MONITORS[first][0]) + w.size[0] * 0.5, at(MONITORS[last][0] + MONITORS[last][2]) - w.size[0] * 0.5]
    }

    /// How far off the floor window `i` may be held with its top still on the glass.
    fn highest(&self, i: usize) -> f32 {
        let w = &self.windows[i];
        FLOOR - w.size[1] - EYE[1] - (MONITORS[0][1] - EYE[1]) / scale(w.z)
    }

    pub fn grab(&mut self, i: usize, x: f32, y: f32) {
        if let Some(w) = self.windows.get_mut(i) {
            w.at[1].goal = w.at[1].goal.max(LIFT);
            w.before = None;
            self.held = Some((i, [x, y]));
        }
    }

    /// The pointer moved; the gap between the monitors is as wide in the world as on the desk.
    pub fn drag(&mut self, x: f32, y: f32) {
        let Some((i, last)) = self.held else { return };
        self.held = Some((i, [x, y]));
        let ([lo, hi], highest) = (self.bounds(i), self.highest(i));
        let w = &mut self.windows[i];
        let s = scale(w.z);
        w.at[0].goal = (w.at[0].goal + (x - last[0]) / s).clamp(lo, hi);
        w.at[1].goal = (w.at[1].goal - (y - last[1]) / s).clamp(0.0, highest);
    }

    /// Lets go; the window stays where it is, or stands on the floor if it was barely lifted.
    pub fn release(&mut self) {
        if let Some((i, _)) = self.held.take() {
            let up = &mut self.windows[i].at[1];
            if up.goal <= LIFT {
                up.goal = 0.0;
            }
        }
    }

    /// Unplugs monitor `m`: what it showed walks over to the other one. Plugged back in, whatever
    /// wasn't touched meanwhile walks back.
    pub fn set_plugged(&mut self, m: usize, on: bool) {
        if self.plugged[m] == on || (!on && !self.plugged[1 - m]) {
            return;
        }
        self.plugged[m] = on;
        // Those wholly on it spread out over the other one, in the order they stood.
        let gone = MONITORS[m][0]..=MONITORS[m][0] + MONITORS[m][2];
        let mut over: Vec<usize> = (0..self.windows.len()).filter(|&i| !on && gone.contains(&self.windows[i].at[0].goal)).collect();
        over.sort_by(|&a, &b| self.windows[a].at[0].goal.total_cmp(&self.windows[b].at[0].goal));
        for i in 0..self.windows.len() {
            let [lo, hi] = self.bounds(i);
            let w = &mut self.windows[i];
            if on {
                if let Some(x) = w.before.take() {
                    w.at[0].goal = x;
                }
            } else if w.at[0].goal < lo || w.at[0].goal > hi {
                w.before = Some(w.at[0].goal);
                w.at[0].goal = match over.iter().position(|&k| k == i) {
                    Some(k) => lo + (hi - lo) * (k + 1) as f32 / (over.len() + 1) as f32,
                    // Half on the other already, it only steps in.
                    None => w.at[0].goal.clamp(lo, hi),
                };
            }
        }
    }

    pub fn plugged(&self, m: usize) -> bool {
        self.plugged[m]
    }

    /// Advances the springs; false once nothing moves.
    pub fn tick(&mut self, dt_ms: f32) -> bool {
        let dt = dt_ms.clamp(0.0, 50.0) / 1000.0;
        let mut moving = false;
        for axis in self.windows.iter_mut().flat_map(|w| &mut w.at) {
            (axis.value, axis.speed) = spring_step(axis.value, axis.speed, axis.goal, SPRING.0, SPRING.1, dt);
            if self.cut || ((axis.goal - axis.value).abs() < SETTLED && axis.speed.abs() < SETTLED * 10.0) {
                (axis.value, axis.speed) = (axis.goal, 0.0);
            } else {
                moving = true;
            }
        }
        moving
    }

    /// `project` for every window through each monitor in turn.
    pub fn places(&self) -> Vec<f32> {
        (0..MONITORS.len()).flat_map(|m| (0..self.windows.len()).flat_map(move |i| self.project(m, i))).collect()
    }

    /// Every window from above: its left end, its right end, and its depth.
    pub fn from_above(&self) -> Vec<f32> {
        self.windows.iter().flat_map(|w| [w.at[0].value - w.size[0] * 0.5, w.at[0].value + w.size[0] * 0.5, w.z]).collect()
    }

    /// The floor's grid on the glass, as lines of x, y, x, y on the desk.
    pub fn floor() -> Vec<f32> {
        let point = |x: f32, z: f32| [EYE[0] + (x - EYE[0]) * scale(z), EYE[1] + (FLOOR - EYE[1]) * scale(z)];
        let cell = 70.0;
        let near = 120.0;
        let across = (0..).map(|k| near - cell * k as f32).take_while(|z| *z >= BACK).flat_map(|z| {
            let y = point(0.0, z)[1];
            [600.0, y, 1440.0, y]
        });
        let away = (-40..=40).flat_map(|k| {
            let x = EYE[0] + cell * k as f32;
            let ([x1, y1], [x2, y2]) = (point(x, near), point(x, BACK));
            [x1, y1, x2, y2]
        });
        across.chain(away).collect()
    }
}

impl Default for Screens {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
#[path = "tests/screens.rs"]
mod tests;
