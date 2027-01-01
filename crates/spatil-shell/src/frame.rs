//! One frame of the orb and what hangs off it, and the uniform its shader reads.

use spatil_hud::orb::{Band, OrbParams, OrbUniform};
use spatil_hud::tone::{Edge, Look};

#[derive(Debug, Clone)]
pub struct OrbFrame {
    pub rect: [f32; 4],
    /// Opacity, how far the marks between the quarters show, and the strokes' width.
    pub small: [f32; 3],
    pub seconds_of_day: f32,
    pub open: f32,
    pub hover: f32,
    pub ambient: f32,
    pub hand: f32,
    pub dial: f32,
    /// The control-centre card in pixels; the orb's own rect while closed.
    pub card: [f32; 4],
    pub card_radius: f32,
    /// Smooth-union distance in pixels between the orb disc and the card.
    pub blend: f32,
    /// A native module in trouble: the arc at six, in this colour.
    pub warn: f32,
    pub warn_color: [f32; 4],
    /// Dial angle pointing from the orb toward the screen, where the alerts dot sits.
    pub facing: f32,
    pub agent: crate::agent::AgentLook,
    pub crown: crate::crown::CrownLook,
    pub level: crate::level::LevelLook,
    /// Opacity of the card/banner surface; the banner fades in and out with it.
    pub surface_alpha: f32,
    /// The surface's `box-shadow`: alpha, y offset px, blur px.
    pub shadow: [f32; 3],
    pub band: Band,
    /// Something keeps the screen awake: the rim turns accent.
    pub kept: f32,
    /// At the end of the day: how far the marks have gone out, and how far the hands have turned.
    pub leaves: [f32; 2],
}

/// `k` is the HUD scale: every logical pixel value is multiplied by it here.
pub fn uniform(frame: &OrbFrame, params: &OrbParams, screen: [f32; 2], k: f32) -> OrbUniform {
    let a = &frame.agent;
    let palette = &params.palette;
    let px = |r: [f32; 4]| r.map(|v| v * k);
    let c = &frame.crown;
    OrbUniform {
        rect: px(frame.rect),
        screen: [screen[0], screen[1], k, 0.0],
        body_color: params.body_color,
        accent_color: params.accent_color,
        card: px(frame.card),
        seconds_of_day: frame.seconds_of_day,
        open: frame.open,
        hover: frame.hover,
        ambient: frame.ambient,
        hand: frame.hand,
        dial: frame.dial,
        warn: frame.warn,
        edge: if Look::worn().more { Edge::Plain.width() * k } else { 0.0 },
        shape: [frame.card_radius * k, frame.blend * k, 0.0, 0.0],
        // Level folds the hands with Listening's fold.
        agent_a: [a.fold.max(frame.level.dial), a.park, a.voice, a.tint],
        agent_b: [a.dim, a.step_alpha, a.step_angle, a.ring_hub],
        agent_c: [a.solid_hub, a.arc, a.progress, frame.leaves[1]],
        marks: std::array::from_fn(|i| std::array::from_fn(|j| a.marks[i * 4 + j])),
        ink: palette.ink,
        hand_ink: palette.hand_ink,
        dark: palette.dark,
        amber: palette.amber,
        quiet: palette.quiet,
        deep: palette.deep,
        crown: px(c.crown),
        crown_art: px(c.crown_art),
        crown_style: [c.crown_style[0], c.crown_style[1], c.crown_style[2] * k, c.crown_style[3] * k],
        strip: px(c.strip),
        strip_style: [c.strip_style[0], c.strip_style[1], c.strip_style[2], c.strip_style[3] * k],
        strip_color: c.strip_color,
        strip_art: px(c.strip_art),
        glyphs: px(c.glyphs),
        line: [c.line[0] * k, c.line[1] * k, c.line[2] * k, c.line[3]],
        surface: [frame.surface_alpha, frame.shadow[0], frame.shadow[1] * k, frame.shadow[2] * k],
        face_hover: palette.face_hover,
        face_ambient: palette.face_ambient,
        hand_ambient: palette.hand_ambient,
        card_fill: palette.card_fill,
        card_highlight: palette.card_highlight,
        band: px(frame.band.rect),
        band_style: [frame.band.alpha, 22.0 * k, 0.5, 0.0],
        band_fill: frame.band.fill,
        band_highlight: frame.band.highlight,
        level: [frame.level.dial, frame.level.muted, frame.level.plain_strip, frame.kept],
        small: [frame.small[0], frame.small[1], frame.small[2], frame.leaves[0]],
        warn_color: frame.warn_color,
    }
}
