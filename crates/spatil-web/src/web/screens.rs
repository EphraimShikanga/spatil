//! The two monitors for the page: pointers in, where each window stands in each view out.

use wasm_bindgen::prelude::*;

use crate::screens::Screens;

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

    /// For each window in the left view, then in the right: left, top and scale.
    pub fn places(&self) -> Vec<f32> {
        self.screens.export()
    }

    /// Pointer positions are px of the 1440 × 900 frame.
    pub fn grab(&mut self, i: usize, x: f32, y: f32) {
        self.screens.grab(i, x, y);
    }

    pub fn drag(&mut self, x: f32, y: f32) {
        self.screens.drag(x, y);
    }

    pub fn release(&mut self) {
        self.screens.release();
    }

    pub fn set_cut(&mut self, cut: bool) {
        self.screens.cut = cut;
    }
}
