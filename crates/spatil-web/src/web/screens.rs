//! The two monitors for the page: pointers in, where each window shows on each monitor out.

use wasm_bindgen::prelude::*;

use crate::screens::{DEPTH, EYE, MONITORS, Screens};

#[wasm_bindgen]
pub struct ScreensView {
    screens: Screens,
    last_ms: Option<f64>,
}

#[wasm_bindgen]
impl ScreensView {
    #[wasm_bindgen(constructor)]
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Self { screens: Screens::new(), last_ms: None }
    }

    /// Advances to `now_ms`; false once nothing moves.
    pub fn frame(&mut self, now_ms: f64) -> bool {
        let moving = self.screens.tick(self.last_ms.map_or(1000.0 / 60.0, |last| (now_ms - last) as f32));
        self.last_ms = moving.then_some(now_ms);
        moving
    }

    /// For each window on the left monitor, then on the right: left, top and scale.
    pub fn places(&self) -> Vec<f32> {
        self.screens.places()
    }

    /// For each window from above: its left end, its right end, and its depth.
    pub fn from_above(&self) -> Vec<f32> {
        self.screens.from_above()
    }

    /// The floor's grid, as lines of x, y, x, y.
    pub fn floor() -> Vec<f32> {
        Screens::floor()
    }

    /// The eye's x, its distance from the glass, then each monitor's left and right edges.
    pub fn eye() -> Vec<f32> {
        let [a, b] = MONITORS;
        vec![EYE[0], DEPTH, a[0], a[0] + a[2], b[0], b[0] + b[2]]
    }

    /// Pointer positions are px of the 1440 × 900 frame, as every length here is.
    pub fn grab(&mut self, i: usize, x: f32, y: f32) {
        self.screens.grab(i, x, y);
    }

    pub fn drag(&mut self, x: f32, y: f32) {
        self.screens.drag(x, y);
    }

    pub fn release(&mut self) {
        self.screens.release();
    }

    pub fn set_plugged(&mut self, monitor: usize, on: bool) {
        self.screens.set_plugged(monitor.min(1), on);
    }

    pub fn set_cut(&mut self, cut: bool) {
        self.screens.cut = cut;
    }
}
