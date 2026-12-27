//! Keeps what is around the windows in step with the villages: it grows in and shrinks away.

use std::collections::BTreeMap;

use spatil_hud::text;
use spatil_world::animation::Easing;
use spatil_world::body::Family;
use spatil_world::landing::Window;
use spatil_world::layout::Layout;
use spatil_world::scenery::{Block, Sign, Spot, constellations, light_up, name_above, signs};
use spatil_world::village::Address;

use crate::state::SpatilState;
use crate::state::window_back::line;

/// Twice what it is drawn at from afar, so it stays sharp close up.
const NAME_SIZE: f32 = 60.0;
const NAME_WEIGHT: u16 = 500;
/// How long the place a window would land on takes to light up.
const LIGHTS_MS: f32 = 120.0;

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
    names: BTreeMap<(bool, u32, Spot), (Sign, String, f32)>,
    /// Where the window in your hands would land, and where it no longer would.
    lit: Vec<Lit>,
}

struct Lit {
    address: Option<Address>,
    window: Window,
    shown: f32,
}

impl SpatilState {
    /// Every frame, once the windows are where they are.
    pub(crate) fn tick_scenery(&mut self, dt_ms: f32) {
        let layout = self.layout();
        let mut wanted: BTreeMap<u32, Vec<Block>> =
            constellations(&layout, &self.villages, self.wgpu_state.body.pose().position).into_iter().collect();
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
            .flat_map(|s| s.blocks.iter().map(|b| b.grown(Easing::EaseOutCubic.apply(s.grown))))
            .collect();
        self.light_the_landing(dt_ms);
        let lit = self.standings.lit.iter().flat_map(|l| light_up(&l.window).into_iter().map(|b| (b, l.shown)));
        self.wgpu_state.set_scenery(blocks.into_iter(), lit);
        self.tick_names(&layout, step);
    }

    fn light_the_landing(&mut self, dt_ms: f32) {
        let step = if self.config.animation.enabled { dt_ms / LIGHTS_MS } else { 1.0 };
        let spot = self.landing_spot();
        let lit = &mut self.standings.lit;
        if let Some((address, window)) = spot {
            match lit.iter_mut().find(|l| l.address == address) {
                Some(there) => there.window = window,
                None => lit.push(Lit { address, window, shown: 0.0 }),
            }
        }
        lit.retain_mut(|l| {
            let on = spot.is_some_and(|(address, _)| address == l.address);
            l.shown = if on { (l.shown + step).min(1.0) } else { l.shown - step };
            l.shown > 0.0
        });
    }

    fn tick_names(&mut self, layout: &Layout, step: f32) {
        if !text::fonts_ready() {
            return;
        }
        let ground = layout.family != Family::Open;
        let mut wanted: BTreeMap<(bool, u32, Spot), Sign> =
            signs(layout, &self.villages).into_iter().map(|s| ((ground, s.village, s.spot), s)).collect();
        let named = |number: u32| self.villages.villages().iter().find(|v| v.number == number).map(|v| v.name());
        let names = &mut self.standings.names;
        for (key, sign) in &wanted {
            names.entry(*key).or_insert((*sign, String::new(), 0.0));
        }
        names.retain(|key, (sign, text, shown)| {
            match wanted.remove(key) {
                Some(now) => (*sign, *shown) = (now, (*shown + step).min(1.0)),
                None => *shown -= step,
            }
            if let Some(name) = named(key.1) {
                *text = name;
            }
            *shown > 0.0
        });
        let eye = self.wgpu_state.body.pose().position;
        let drawn = names
            .iter()
            .map(|((_, village, spot), (sign, text, shown))| {
                let near = match spot {
                    Spot::Above => name_above(layout, &self.villages, *village, eye),
                    Spot::Doorstep(_) => 1.0,
                };
                (*sign, text.clone(), shown * near)
            })
            .collect();
        let font = &self.config.shell.font;
        self.wgpu_state.set_names(drawn, |text| line(text, font, NAME_SIZE, NAME_WEIGHT));
    }
}
