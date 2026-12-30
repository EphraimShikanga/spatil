//! A piece of a screen while you choose it, by mouse or by keys, in the screen's whole pixels.

/// What one arrow key moves, and with Ctrl.
const STEP: i64 = 10;
const FINE_STEP: i64 = 1;

/// Which of its sides are being dragged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Sides {
    pub left: bool,
    pub right: bool,
    pub top: bool,
    pub bottom: bool,
}

impl Sides {
    fn any(self) -> bool {
        self != Self::default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Hold {
    /// Pressed, and not far enough from there yet to be a drag.
    Pressed([f64; 2]),
    /// From a corner that stays to the pointer.
    Box([f64; 2]),
    Sides(Sides),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arrow {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Area {
    screen: (u32, u32),
    /// `[x, y, w, h]`, never empty and never off the screen.
    pub rect: [u32; 4],
    hold: Option<Hold>,
}

impl Area {
    /// The last one, if it fits this screen; else the middle half of it.
    pub fn new(screen: (u32, u32), last: Option<[u32; 4]>) -> Self {
        let fits = |[x, y, w, h]: &[u32; 4]| {
            let within = |at: u32, side: u32, whole: u32| side > 0 && at.checked_add(side).is_some_and(|end| end <= whole);
            within(*x, *w, screen.0) && within(*y, *h, screen.1)
        };
        let (w, h) = ((screen.0 / 2).max(1), (screen.1 / 2).max(1));
        let middle = [(screen.0.max(1) - w) / 2, (screen.1.max(1) - h) / 2, w, h];
        Self { screen, rect: last.filter(fits).unwrap_or(middle), hold: None }
    }

    fn contains(&self, [x, y]: [f64; 2]) -> bool {
        let [left, top, w, h] = self.rect.map(f64::from);
        x >= left && y >= top && x < left + w && y < top + h
    }

    /// The sides within `reach` of `at`: two of them at a corner.
    pub fn sides_at(&self, [x, y]: [f64; 2], reach: f64) -> Sides {
        let [left, top, w, h] = self.rect.map(f64::from);
        let (right, bottom) = (left + w, top + h);
        let along = |v: f64, from: f64, to: f64| v >= from - reach && v <= to + reach;
        if !along(x, left, right) || !along(y, top, bottom) {
            return Sides::default();
        }
        // The nearer of two: a small area has both within reach.
        let near = |v: f64, from: f64, to: f64| {
            let (a, b) = ((v - from).abs(), (v - to).abs());
            (a <= reach && a < b, b <= reach && b <= a)
        };
        let ((left, right), (top, bottom)) = (near(x, left, right), near(y, top, bottom));
        Sides { left, right, top, bottom }
    }

    pub fn press(&mut self, at: [f64; 2], reach: f64) {
        let sides = self.sides_at(at, reach);
        self.hold = Some(if sides.any() { Hold::Sides(sides) } else { Hold::Pressed(at) });
    }

    /// The pointer is at `at`, held or not. `slack` is how far a click may wander.
    pub fn drag(&mut self, at: [f64; 2], slack: f64) {
        match self.hold {
            Some(Hold::Pressed(from)) if (at[0] - from[0]).hypot(at[1] - from[1]) > slack => {
                self.hold = Some(Hold::Box(from));
                self.span(from, at);
            }
            Some(Hold::Box(from)) => self.span(from, at),
            Some(Hold::Sides(sides)) => self.pull(sides, at),
            _ => {}
        }
    }

    /// True: it was a click on the area, which takes it.
    pub fn release(&mut self) -> bool {
        matches!(self.hold.take(), Some(Hold::Pressed(at)) if self.contains(at))
    }

    /// Everything from one point to another, both of their pixels in it.
    fn span(&mut self, a: [f64; 2], b: [f64; 2]) {
        let side = |a: f64, b: f64, whole: u32| {
            let from = a.min(b).floor().clamp(0.0, f64::from(whole.max(1) - 1));
            let to = (a.max(b).floor() + 1.0).clamp(from + 1.0, f64::from(whole.max(1)));
            (from as u32, (to - from) as u32)
        };
        let ((x, w), (y, h)) = (side(a[0], b[0], self.screen.0), side(a[1], b[1], self.screen.1));
        self.rect = [x, y, w, h];
    }

    /// Takes the held sides to `at`, no further than one pixel from the opposite one.
    fn pull(&mut self, sides: Sides, at: [f64; 2]) {
        let moved = |(low, high): (bool, bool), at: f64, start: u32, side: u32, whole: u32| {
            let (from, to) = (f64::from(start), f64::from(start + side));
            let at = at.round();
            let from = if low { at.clamp(0.0, to - 1.0) } else { from };
            let to = if high { at.clamp(from + 1.0, f64::from(whole)) } else { to };
            (from as u32, (to - from) as u32)
        };
        let [x, y, w, h] = self.rect;
        let (x, w) = moved((sides.left, sides.right), at[0], x, w, self.screen.0);
        let (y, h) = moved((sides.top, sides.bottom), at[1], y, h, self.screen.1);
        self.rect = [x, y, w, h];
    }

    /// Moves it, or with `size` its right or bottom side.
    pub fn arrow(&mut self, arrow: Arrow, size: bool, fine: bool) {
        let step = if fine { FINE_STEP } else { STEP };
        let (axis, by) = match arrow {
            Arrow::Left => (0, -step),
            Arrow::Right => (0, step),
            Arrow::Up => (1, -step),
            Arrow::Down => (1, step),
        };
        let whole = i64::from([self.screen.0, self.screen.1][axis]);
        let (at, side) = (i64::from(self.rect[axis]), i64::from(self.rect[axis + 2]));
        match size {
            true => self.rect[axis + 2] = (side + by).clamp(1, whole - at) as u32,
            false => self.rect[axis] = (at + by).clamp(0, whole - side) as u32,
        }
    }
}

#[cfg(test)]
#[path = "../tests/capture/area.rs"]
mod tests;
