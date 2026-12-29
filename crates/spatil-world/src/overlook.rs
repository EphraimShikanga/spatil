//! Seeing a whole workspace from above, like a model on a table.

use cgmath::{InnerSpace, Matrix, Vector3, Zero};

use crate::body::Pose;
use crate::landing::{Fit, Screen, Window};

/// How far down you look, in degrees: the first of these from which nothing hides what you look at.
const LOOKS_DOWN: [f32; 3] = [30.0, 45.0, 60.0];
/// The least share of the screen's width that what you look at takes, if its windows can be that
/// large.
const FILLS: f32 = 1.0 / 3.0;
/// The largest share of the screen one window takes, across and up. None is larger than it is.
const ONE_WINDOW: [f32; 2] = [0.5, 0.6];
/// The shares of the screen left free: at each side, and below, for the name, and above.
const FREE: [[f32; 2]; 2] = [[0.04; 2], [0.16, 0.06]];
/// How far your eye stays from any window.
const ROOM: f32 = 1.0;

/// Something to look at from above: a workspace, or a window that stands alone.
#[derive(Debug, Clone, PartialEq)]
pub struct Sight {
    /// The one you used last first.
    pub windows: Vec<Window>,
    /// What else has to be in view.
    pub marks: Vec<Vector3<f32>>,
    /// Which way you look at the front of it.
    pub heading: f32,
}

impl Sight {
    fn points(&self) -> impl Iterator<Item = Vector3<f32>> + '_ {
        self.windows.iter().flat_map(Window::corners).chain(self.marks.iter().copied())
    }

    /// How much of the screen's width it takes.
    pub fn share(&self, pose: &Pose, screen: &Screen) -> f32 {
        let across = self.points().map(|p| on_screen(p, pose, screen)[0]);
        let (low, high) = across.fold((f32::MAX, f32::MIN), |(low, high), x| (low.min(x), high.max(x)));
        (high - low) / 2.0
    }

    /// Whether all of it shows, with room for its name, no smaller than it should be, and the
    /// window you used last from its front with nothing before it.
    pub fn shows_whole(&self, pose: &Pose, others: &[Window], screen: &Screen) -> bool {
        const NEAR: f32 = 0.02;
        let ahead = |p: Vector3<f32>| (p - pose.position).dot(pose.forward()) > 0.0;
        let within = |p: Vector3<f32>| {
            let at = on_screen(p, pose, screen);
            (0..2).all(|i| at[i] >= -1.0 + 2.0 * FREE[i][0] - NEAR && at[i] <= 1.0 - 2.0 * FREE[i][1] + NEAR)
        };
        let Some(last) = self.windows.first() else { return false };
        self.points().all(|p| ahead(p) && within(p))
            && (self.share(pose, screen) >= FILLS - NEAR || self.as_large_as_can_be(pose, screen))
            && !last.seen_from_behind(pose.position)
            && !self.windows.iter().chain(others).any(|other| hides(other, last, pose.position))
    }

    fn as_large_as_can_be(&self, pose: &Pose, screen: &Screen) -> bool {
        const NEAR: f32 = 1.05;
        let away = |w: &Window| (w.centre - pose.position).dot(pose.forward());
        self.windows.iter().any(|w| away(w) <= least_distance(w, screen) * NEAR)
    }

    /// From its front, `down` degrees above it, with `beside` in view too; at `height` if it is
    /// neither too large nor too small from there.
    fn from(&self, down: f32, beside: Option<&Sight>, height: Option<f32>, screen: &Screen) -> Option<Pose> {
        let towards = Pose::new(Vector3::zero(), self.heading, -down.to_radians()).forward();
        let mut pose = Pose::new(Vector3::zero(), self.heading, 0.0).turned_to(towards, screen.centre);
        let points: Vec<Vector3<f32>> = self.points().chain(beside.into_iter().flat_map(Sight::points)).collect();
        let fit = Fit::new(&points, &pose, screen, FREE)?;
        let windows = self.windows.iter().chain(beside.into_iter().flat_map(|b| &b.windows));
        let nearest = windows.map(|w| fit.nearer(w.centre) + least_distance(w, screen)).fold(fit.away, f32::max);
        let mut at = |away: f32| {
            pose.position = fit.eye(away);
            pose
        };
        let rises = fit.eye(1.0).y - fit.eye(0.0).y;
        let level = height.filter(|_| rises > 1e-3).map(|height| (height - fit.eye(0.0).y) / rises);
        let Some(level) = level.filter(|level| *level > nearest) else { return Some(at(nearest)) };
        if self.share(&at(level), screen) >= FILLS {
            return Some(at(level));
        }
        // It only gets smaller further away, so halving finds where it is just large enough.
        let (mut near, mut far) = (nearest, level);
        for _ in 0..20 {
            let middle = (near + far) / 2.0;
            if self.share(&at(middle), screen) >= FILLS { near = middle } else { far = middle }
        }
        Some(at(near))
    }

    /// How many of its windows you can't tell apart from there, and far more if you'd stand in one.
    fn hidden(&self, pose: &Pose, others: &[Window]) -> usize {
        const INSIDE: usize = 1000;
        let everyone = || self.windows.iter().chain(others);
        let covered = self.windows.iter().filter(|w| everyone().any(|other| hides(other, w, pose.position))).count();
        covered + everyone().filter(|w| w.distance(pose.position) < ROOM).count() * INSIDE
    }
}

/// Where you see all of `sight` from above and in front, with a level horizon, and `beside` with it
/// if `sight` stays large enough. `height` is where your eye already is, and stays if it can.
pub fn look_over(sight: &Sight, beside: Option<&Sight>, others: &[Window], height: Option<f32>, screen: &Screen) -> Option<Pose> {
    let from = |down: f32| {
        let both = beside.and_then(|beside| sight.from(down, Some(beside), height, screen));
        both.filter(|pose| sight.share(pose, screen) >= FILLS).or_else(|| sight.from(down, None, height, screen))
    };
    LOOKS_DOWN.into_iter().filter_map(from).min_by_key(|pose| sight.hidden(pose, others))
}

/// How near `window` may be.
fn least_distance(window: &Window, screen: &Screen) -> f32 {
    let filling = |i: usize| window.size[i] / (2.0 * screen.half[i] * ONE_WINDOW[i]);
    (window.pixel / screen.pixel).max(filling(0)).max(filling(1))
}

/// Whether `other` is before the middle of `window`.
fn hides(other: &Window, window: &Window, eye: Vector3<f32>) -> bool {
    other.crossed(eye, window.centre, 0.0).is_some_and(|along| along < 0.99)
}

/// Where a point is on the screen: -1 to 1, from the left and from below.
fn on_screen(point: Vector3<f32>, pose: &Pose, screen: &Screen) -> [f32; 2] {
    let to = pose.axes().transpose() * (point - pose.position);
    let across = [to.x, to.y].map(|v| v / -to.z);
    [0, 1].map(|i| (across[i] - screen.centre[i]) / screen.half[i])
}

#[cfg(test)]
#[path = "tests/overlook.rs"]
mod tests;
