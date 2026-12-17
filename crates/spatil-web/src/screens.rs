//! Two monitors, each a camera of its own, looking into one small world.

use spatil_hud::motion::spring_step;

/// The eye's distance, px of the page's 1440 × 900 frame, as everything here is.
const EYE: f32 = 1300.0;
const FLOOR: f32 = 550.0;
const LIFT: f32 = 10.0;
const SPRING: (f32, f32) = (220.0, 22.0);
const SETTLED: f32 = 0.05;

/// A monitor: its rectangle on the desk and where its camera's eye looks from.
pub struct View {
    pub rect: [f32; 4],
    eye: [f32; 2],
}

pub const VIEWS: [View; 2] = [
    View { rect: [690.0, 150.0, 330.0, 470.0], eye: [981.0, 320.0] },
    View { rect: [1040.0, 150.0, 330.0, 470.0], eye: [1079.0, 320.0] },
];

#[derive(Debug, Clone, Copy)]
struct Axis {
    value: f32,
    speed: f32,
    goal: f32,
}

struct Pane {
    /// Where its foot's centre stands: across, and above the floor.
    at: [Axis; 2],
    z: f32,
    size: [f32; 2],
}

pub struct Screens {
    panes: Vec<Pane>,
    held: Option<(usize, [f32; 2])>,
    pub cut: bool,
}

fn scale(z: f32) -> f32 {
    EYE / (EYE - z)
}

impl Screens {
    /// Notes, Mail, Music, and the window that crosses the gap.
    pub fn new() -> Self {
        let axis = |v| Axis { value: v, speed: 0.0, goal: v };
        let pane = |x, z, size| Pane { at: [axis(x), axis(0.0)], z, size };
        let small = [190.0, 124.0];
        Self {
            panes: vec![pane(870.0, -100.0, small), pane(1120.0, -100.0, small), pane(1000.0, -700.0, small), pane(1030.0, 40.0, [200.0, 130.0])],
            held: None,
            cut: false,
        }
    }

    /// Where pane `i` shows in `view`, from the view's own corner: left, top and scale.
    pub fn project(&self, view: &View, i: usize) -> [f32; 3] {
        let p = &self.panes[i];
        let s = scale(p.z);
        let (left, top) = (p.at[0].value - p.size[0] * 0.5, FLOOR - p.at[1].value - p.size[1]);
        [view.eye[0] + (left - view.eye[0]) * s - view.rect[0], view.eye[1] + (top - view.eye[1]) * s - view.rect[1], s]
    }

    pub fn grab(&mut self, i: usize, x: f32, y: f32) {
        if let Some(p) = self.panes.get_mut(i) {
            p.at[1].goal = p.at[1].goal.max(LIFT);
            self.held = Some((i, [x, y]));
        }
    }

    /// The pointer moved; the gap between the monitors is as wide in the world as on the desk.
    pub fn drag(&mut self, x: f32, y: f32) {
        let Some((i, last)) = self.held else { return };
        self.held = Some((i, [x, y]));
        let p = &mut self.panes[i];
        let s = scale(p.z);
        let half = p.size[0] * 0.5;
        let (first, last_view) = (VIEWS[0].rect, VIEWS[1].rect);
        p.at[0].goal = (p.at[0].goal + (x - last[0]) / s).clamp(first[0] + half, last_view[0] + last_view[2] - half);
        p.at[1].goal = (p.at[1].goal - (y - last[1]) / s).clamp(0.0, 260.0);
    }

    /// Lets go; the window settles back on the floor.
    pub fn release(&mut self) {
        if let Some((i, _)) = self.held.take() {
            self.panes[i].at[1].goal = 0.0;
        }
    }

    /// Advances the springs; false once nothing moves.
    pub fn tick(&mut self, dt_ms: f32) -> bool {
        let dt = dt_ms.clamp(0.0, 50.0) / 1000.0;
        let mut moving = false;
        for axis in self.panes.iter_mut().flat_map(|p| &mut p.at) {
            (axis.value, axis.speed) = spring_step(axis.value, axis.speed, axis.goal, SPRING.0, SPRING.1, dt);
            if self.cut || ((axis.goal - axis.value).abs() < SETTLED && axis.speed.abs() < SETTLED * 10.0) {
                (axis.value, axis.speed) = (axis.goal, 0.0);
            } else {
                moving = true;
            }
        }
        moving
    }

    /// `project` for every pane in each view in turn.
    pub fn export(&self) -> Vec<f32> {
        VIEWS.iter().flat_map(|v| (0..self.panes.len()).flat_map(move |i| self.project(v, i))).collect()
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
