//! What outputs that nobody scans out share: their names, their size, and the order of a frame.

use std::time::Instant;

use smithay::output::Mode;
use spatil_config::SpatilConfig;

use crate::backend::OutputTarget;
use crate::frame_stats::FrameSample;
use crate::outputs::{OutputSpec, nested_name, parse_output_specs};
use crate::state::SpatilState;

/// `SPATIL_NESTED_OUTPUTS`, else `[debug] nested_outputs`.
pub fn specs(config: &SpatilConfig) -> Vec<OutputSpec> {
    let list = std::env::var("SPATIL_NESTED_OUTPUTS").unwrap_or_else(|_| config.debug.nested_outputs.clone());
    let (specs, errors) = parse_output_specs(&list);
    for err in errors {
        tracing::warn!("nested_outputs: {err}; skipped");
    }
    specs
}

impl SpatilState {
    /// The lowest number no output uses.
    pub(super) fn next_nested_name(&self) -> String {
        (1..).map(nested_name).find(|name| !self.outputs.known(name)).unwrap()
    }

    pub(super) fn note_scale(&mut self, name: &str, spec: OutputSpec) {
        self.set_output_scale(name, spec.scale);
        self.outputs_rearranged();
    }

    /// The output is `width` by `height` from now on; what it draws into already is.
    pub(super) fn nested_resized(&mut self, name: &str, width: u32, height: u32, refresh: i32) {
        self.resize_output(name, width, height);
        self.set_output_mode(name, Mode { size: (width.max(1) as i32, height.max(1) as i32).into(), refresh });
        self.outputs.relayout();
    }

    /// In the background, or off once a black frame has shown: nothing is drawn and no frame
    /// callbacks go out.
    pub(crate) fn output_dark(&self, index: usize) -> bool {
        self.in_background() || self.outputs.get(index).is_some_and(|s| !s.power.on && s.target.dark_shown())
    }

    /// One frame of output `index`. `acquire` gives what it is drawn into, or nothing to skip this
    /// one; `present` hands it on. False: it was skipped.
    pub(super) fn draw_frame<F>(
        &mut self,
        index: usize,
        acquire: impl FnOnce(&mut Self, usize) -> Option<(F, wgpu::TextureView)>,
        present: impl FnOnce(&mut Self, usize, F),
    ) -> bool {
        let started = Instant::now();
        self.step(index);
        let ticked = Instant::now();
        if self.go_straight(index) {
            self.after_straight(index, started, ticked);
            return true;
        }

        let acquired = acquire(self, index);
        let shown = acquired.is_some();
        if let Some((frame, view)) = acquired {
            self.render_output(index, &view);
            let feedback = self.take_frame_feedback(index);
            // Measured before present: with a window it blocks on the host compositor's vsync.
            let sample = FrameSample {
                tick: ticked - started,
                render_cpu: ticked.elapsed(),
                gpu_wait: None,
                fenced: false,
                total: started.elapsed(),
            };
            if let Some(slot) = self.outputs.get_mut(index) {
                slot.frame_stats.record_frame(sample, &self.commit_stats);
            }
            present(self, index, frame);
            if let Some(slot) = self.outputs.get_mut(index) {
                let off = !slot.power.on;
                slot.target.set_dark_shown(off);
            }
            self.sent_drawn(index);
            self.made_up_drawn(index);
            self.frame_submitted(index, feedback);
            self.lock_frame_presented(index);
            self.send_frame_callbacks(index);
        } else if let Some(slot) = self.outputs.get_mut(index) {
            slot.frame_stats.record_skipped();
        }
        self.render_capture();
        self.poll_capture();
        shown
    }
}

impl OutputTarget {
    fn dark_shown(&self) -> bool {
        match self {
            Self::Nested(target) => target.dark_shown,
            Self::Headless(target) => target.dark_shown,
            Self::Drm(_) | Self::OnRequest => false,
        }
    }

    fn set_dark_shown(&mut self, dark: bool) {
        match self {
            Self::Nested(target) => target.dark_shown = dark,
            Self::Headless(target) => target.dark_shown = dark,
            Self::Drm(_) | Self::OnRequest => {}
        }
    }
}
