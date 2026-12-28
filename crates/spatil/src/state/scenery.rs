//! Keeps what is around the windows in step with the villages: it grows in and shrinks away.

use std::collections::BTreeMap;

use spatil_hud::text;
use spatil_world::animation::Easing;
use spatil_world::body::Family;
use spatil_world::layout::Layout;
use spatil_world::scenery::{Block, Sign, Spot, constellations, drawing, name_above, signs};
use spatil_world::village::Address;

use crate::renderer::scenery::Written;
use crate::state::SpatilState;
use crate::state::window_back::{line, typed_line};

/// Twice what it is drawn at from afar, so it stays sharp close up.
const NAME_SIZE: f32 = 60.0;
const NAME_WEIGHT: u16 = 500;
/// How long the place a window would land on takes to light up.
const LIGHTS_MS: f32 = 120.0;
/// Longer than this a name is cut short where it is drawn, in pixels of its texture.
const NAME_WIDEST: f32 = 960.0;
/// How long a name takes to write itself, or to brighten and settle again.
const NAME_MS: f32 = 350.0;

struct Standing {
    blocks: Vec<Block>,
    /// 0 to 1.
    grown: f32,
}

/// What is around the windows, and the names, each with how much of it shows.
#[derive(Default)]
pub struct Standings {
    /// By village.
    constellations: BTreeMap<u32, Standing>,
    /// In Strata (true) and in Aether.
    names: BTreeMap<(bool, u32, Spot), Lettering>,
    /// Names that brighten once: how far along they are, 0 to 1.
    bright: BTreeMap<u32, f32>,
    /// What is lit for the window in your hands, and what no longer is.
    lit: Vec<Lit>,
}

struct Lettering {
    sign: Sign,
    text: String,
    shown: f32,
    /// How much of it is written yet.
    written: f32,
}

/// What a light is for, so that it can fade out where it was.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Light {
    /// Where a window would stand; None on its own.
    Place(Option<Address>),
    /// Where the window it joins would glide to.
    Beside,
    Thread,
}

struct Lit {
    light: Light,
    blocks: Vec<Block>,
    shown: f32,
}

impl Standings {
    pub(crate) fn brighten(&mut self, village: u32) {
        self.bright.insert(village, 0.0);
    }
}

impl SpatilState {
    /// Every frame, once the windows are where they are.
    pub(crate) fn tick_scenery(&mut self, dt_ms: f32) {
        let layout = self.layout();
        let mut wanted: BTreeMap<u32, Vec<Block>> =
            constellations(&layout, self.everyone_after(), self.wgpu_state.body.pose().position).into_iter().collect();
        let animation = &self.config.animation;
        let step = if animation.enabled { dt_ms / animation.open_ms.max(1.0) } else { 1.0 };
        let standing = &mut self.standings.constellations;
        for village in wanted.keys() {
            standing.entry(*village).or_insert(Standing { blocks: Vec::new(), grown: 0.0 });
        }
        standing.retain(|village, s| {
            match wanted.remove(village) {
                Some(blocks) => (s.blocks, s.grown) = (blocks, (s.grown + step).min(1.0)),
                None => s.grown -= step,
            }
            s.grown > 0.0
        });
        let blocks: Vec<Block> = standing
            .values()
            .flat_map(|s| drawing(&s.blocks, Easing::EaseOutCubic.apply(s.grown)))
            .collect();
        self.light_the_landing(dt_ms);
        let lit = self.standings.lit.iter().flat_map(|l| l.blocks.iter().map(|b| (*b, l.shown)));
        self.wgpu_state.set_scenery(blocks.into_iter(), lit);
        self.tick_names(&layout, step, dt_ms);
    }

    fn light_the_landing(&mut self, dt_ms: f32) {
        let step = if self.config.animation.enabled { dt_ms / LIGHTS_MS } else { 1.0 };
        let lights = self.landing_lights();
        let lit = &mut self.standings.lit;
        for (light, ..) in &lights {
            if !lit.iter().any(|l| l.light == *light) {
                lit.push(Lit { light: *light, blocks: Vec::new(), shown: 0.0 });
            }
        }
        let mut lights = lights;
        lit.retain_mut(|l| {
            let wanted = match lights.iter().position(|(light, ..)| *light == l.light) {
                Some(index) => {
                    let (_, blocks, strength) = lights.swap_remove(index);
                    l.blocks = blocks;
                    strength
                }
                None => 0.0,
            };
            l.shown += (wanted - l.shown).clamp(-step, step);
            l.shown > 0.0 || wanted > 0.0
        });
    }

    fn tick_names(&mut self, layout: &Layout, step: f32, dt_ms: f32) {
        if !text::fonts_ready() {
            return;
        }
        let ground = layout.family != Family::Open;
        let villages = self.everyone_after();
        let mut wanted: BTreeMap<(bool, u32, Spot), Sign> =
            signs(layout, villages).into_iter().map(|s| ((ground, s.village, s.spot), s)).collect();
        let named: BTreeMap<u32, String> = villages.villages().iter().map(|v| (v.number, v.name())).collect();
        let eye = self.wgpu_state.body.pose().position;
        let near: BTreeMap<u32, f32> = named.keys().map(|n| (*n, name_above(layout, villages, *n, eye))).collect();
        let writes = if self.config.animation.enabled { dt_ms / NAME_MS } else { 1.0 };
        let handle = &self.names;
        let Standings { names, bright, .. } = &mut self.standings;
        let known: Vec<u32> = names.keys().map(|(_, village, _)| *village).collect();
        for (key, sign) in &wanted {
            // A new village's name writes itself; one there already only comes into view.
            let written = if known.contains(&key.1) { 1.0 } else { 0.0 };
            names.entry(*key).or_insert(Lettering { sign: *sign, text: String::new(), shown: 1.0 - written, written });
        }
        names.retain(|key, name| {
            match wanted.remove(key) {
                Some(now) => (name.sign, name.shown) = (now, (name.shown + step).min(1.0)),
                None => name.shown -= step,
            }
            name.written = (name.written + writes).min(1.0);
            if let Some(text) = named.get(&key.1) {
                name.text.clone_from(text);
            }
            name.shown > 0.0
        });
        bright.retain(|_, done| {
            *done += writes;
            *done < 1.0
        });
        let drawn = names
            .iter()
            .map(|((_, village, spot), name)| {
                let near = match spot {
                    Spot::Above => near.get(village).copied().unwrap_or(1.0),
                    Spot::Doorstep(_) => 1.0,
                };
                let glow = handle.glow(*village);
                let (text, typing) = match handle.typed(*village) {
                    Some((text, typing)) => (text, Some(typing)),
                    None => (name.text.clone(), None),
                };
                Written {
                    sign: name.sign,
                    glow,
                    typing,
                    text,
                    shown: name.shown * near,
                    written: Easing::EaseOutCubic.apply(name.written),
                    bright: bright.get(village).map_or(0.0, |done| (done * std::f32::consts::PI).sin()),
                }
            })
            .collect();
        let font = &self.config.shell.font;
        self.wgpu_state.set_names(drawn, |text, typing| match typing {
            Some(typing) => typed_line(text, typing, font, NAME_SIZE, NAME_WEIGHT),
            None => line(&text::fit(text, font, NAME_SIZE, NAME_WEIGHT, NAME_WIDEST).0, font, NAME_SIZE, NAME_WEIGHT),
        });
    }
}
