//! The orb while windows fill its screen: small in its corner, and whole again when it is needed.

use spatil_config::{Corner, FocusedOrb};
use spatil_hud::gap_line::{GapLine, LINES, Round};
use spatil_hud::motion::Eased;
use spatil_hud::tone::Tone;
use spatil_hud::widgets::mix;

use crate::Shell;
use crate::agent::AgentPhase;
use crate::geom::Rect;
use crate::signs::LIGHT;

/// The small clock's side, and the strip of screen it stands in.
pub(crate) const CLOCK: f32 = 24.0;
const CLOCK_STRIP: f32 = 36.0;
/// How far its middle is from the edge the strip is on: the widest timer line passes beside it.
pub(crate) const CLOCK_IN: f32 = 20.0;
/// The gap the rim is drawn for, and the rim's length in it.
const RIM_GAP: f32 = 8.0;
const RIM_LEN: f32 = 92.0;
/// The orb's box fades out over this much of its shrinking, and is gone before the line is done.
const FADES_BELOW: f32 = 15.0;
/// How near its corner the pointer brings the orb back, as a share of how far it may then go.
const ENTERS: f32 = 0.54;
/// Below this the orb is whole enough to be clicked.
const WHOLE: f32 = 0.15;

/// Whether the pointer may bring the orb out of its corner.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Reach {
    #[default]
    Free,
    /// It is holding something: the orb stays as it is.
    Busy,
    /// Nobody is pointing: a finger was the last to touch the screen.
    Away,
}

#[derive(Default)]
pub struct Tuck {
    small: Eased,
    near: bool,
    /// What showed over a fullscreen window was closed, and the orb is on its way out.
    leaves: bool,
    /// The orb is there with something over a fullscreen window.
    over: bool,
}

/// The orb as it is drawn: its box, and what its small size does to its look.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tucked {
    pub rect: [f32; 4],
    pub opacity: f32,
    /// How far the marks between the quarters show.
    pub minor: f32,
    /// The hands' and marks' width, as a multiple of a whole orb's.
    pub stroke: f32,
}

impl Tucked {
    pub fn whole(rect: [f32; 4]) -> Self {
        Self { rect, opacity: 1.0, minor: 1.0, stroke: 1.0 }
    }
}

/// `small` of the way from `whole` to the orb's place in a corner of `zone`.
fn tucked(whole: [f32; 4], zone: [f32; 4], corner: Corner, look: FocusedOrb, gap: f32, small: f32) -> Tucked {
    let (side, x, y) = match look {
        FocusedOrb::Rim => (gap, gap, gap),
        FocusedOrb::Clock => (CLOCK, CLOCK_IN, CLOCK),
    };
    let right = matches!(corner, Corner::TopRight | Corner::BottomRight);
    let bottom = matches!(corner, Corner::BottomLeft | Corner::BottomRight);
    let centre = [
        if right { zone[0] + zone[2] - x } else { zone[0] + x },
        if bottom { zone[1] + zone[3] - y } else { zone[1] + y },
    ];
    let to = [centre[0] - side * 0.5, centre[1] - side * 0.5, side, side];
    let rect: [f32; 4] = std::array::from_fn(|i| whole[i] + (to[i] - whole[i]) * small);
    let minor = ((rect[2] - CLOCK) / (whole[2] - CLOCK).max(1.0)).clamp(0.0, 1.0);
    let opacity = match look {
        FocusedOrb::Rim => ((rect[2] - side) / FADES_BELOW).clamp(0.0, 1.0),
        FocusedOrb::Clock => 1.0,
    };
    Tucked { rect, opacity, minor, stroke: 1.0 + 0.8 * (1.0 - minor) }
}

/// Whether the pointer, `far` from the corner, has the orb out. `room` is how far the whole orb
/// reaches from it.
fn stays_near(near: bool, far: f32, room: f32, reach: Reach) -> bool {
    match reach {
        Reach::Free => far < if near { room } else { room * ENTERS },
        Reach::Busy => near && far < room,
        Reach::Away => false,
    }
}

impl Shell {
    pub(crate) fn corner_point(&self) -> [f32; 2] {
        let zone = self.zone.to_f32();
        let corner = self.orb_corner();
        [
            if matches!(corner, Corner::TopRight | Corner::BottomRight) { zone[0] + zone[2] } else { zone[0] },
            if matches!(corner, Corner::BottomLeft | Corner::BottomRight) { zone[1] + zone[3] } else { zone[1] },
        ]
    }

    /// The way out of the screen over the orb's corner.
    pub(crate) fn corner_way(&self) -> [f32; 2] {
        let corner = self.orb_corner();
        [
            if matches!(corner, Corner::TopRight | Corner::BottomRight) { 1.0 } else { -1.0 },
            if matches!(corner, Corner::BottomLeft | Corner::BottomRight) { 1.0 } else { -1.0 },
        ]
    }

    /// The orb has something to show or is being used, so it is whole wherever the pointer is.
    fn orb_needed(&self) -> bool {
        self.agent.phase() != AgentPhase::Idle
            || self.orb_expanded()
            || self.orb.open_value() > 0.01
            || self.orb_dragging()
            || self.orb.settling()
            || self.banner.out()
            || self.level_out()
            || self.crown_flashing()
            || self.crown_out()
            || self.closing.out()
    }

    /// How far the pointer is from the orb's corner, and how far the whole orb reaches from it.
    fn corner_reach(&self) -> (f32, f32) {
        let zone = self.zone.to_f32();
        let at = [self.pointer.x as f32, self.pointer.y as f32];
        let inside = at[0] >= zone[0] && at[0] <= zone[0] + zone[2] && at[1] >= zone[1] && at[1] <= zone[1] + zone[3];
        let corner = self.corner_point();
        let far = if inside { (at[0] - corner[0]).hypot(at[1] - corner[1]) } else { f32::INFINITY };
        let half = self.params.size * 0.5;
        let room = (self.params.margin + half) * std::f32::consts::SQRT_2 + half;
        (far, room)
    }

    /// Every movement of the pointer may change something, wherever it is.
    pub fn feels_pointer(&self) -> bool {
        let (far, room) = self.corner_reach();
        self.drawer.is_open() || self.password.is_open() || self.menu_is_open() || (self.focused && (self.tuck.near || far < room))
    }

    /// Takes the orb into its corner while windows fill its screen, and out when it is needed.
    /// True: it is on its way.
    pub(crate) fn tick_tuck(&mut self, dt: f32) -> bool {
        let (far, room) = self.corner_reach();
        self.tuck.near = stays_near(self.tuck.near, far, room, self.reach);

        if self.tuck.leaves && (!self.stands_aside || self.gone_into_the_corner()) {
            self.tuck.leaves = false;
        }
        self.tuck.over &= self.stands_aside && self.shows_over();
        let whole = match self.stands_aside && self.shows_over() {
            true => !self.tuck.leaves || self.banner.shows(),
            false => !self.focused || self.tuck.near || self.orb_held() || self.orb_needed(),
        };
        let target = !whole as u8 as f32;
        if self.theme.fades {
            self.tuck.small.snap(target);
            false
        } else {
            self.tuck.small.tick(target, self.theme.stiffness, self.theme.damping, dt)
        }
    }

    /// The pointer is on something the whole orb put out, such as the crown's strip.
    fn orb_held(&self) -> bool {
        self.orb_whole() && self.orb.hovered() && self.reach != Reach::Away
    }

    /// How small it is. A card in the middle has it whole before it takes it from its corner.
    pub(crate) fn small(&self) -> f32 {
        self.tuck.small.value.clamp(0.0, 1.0) * (1.0 - self.drawer.gathered().max(self.password.gathered()))
    }

    /// It has to become whole before it can go anywhere.
    pub(crate) fn tucked_away(&self) -> bool {
        self.tuck.small.value > 1e-3
    }

    /// The orb is there to be clicked. While it is small, its corner is the window's.
    pub fn orb_whole(&self) -> bool {
        self.small() < WHOLE
    }

    /// The orb as drawn, where `whole` is its box at full size.
    pub(crate) fn tucked(&self, whole: Rect) -> Tucked {
        let whole = whole.to_f32();
        match self.small() {
            small if small < 1e-3 => Tucked::whole(whole),
            small => {
                // Over a fullscreen window nothing of it stays.
                let look = if self.stands_aside { FocusedOrb::Rim } else { self.params.focused };
                tucked(whole, self.zone.to_f32(), self.orb_corner(), look, self.gap, small)
            }
        }
    }

    /// How wide the gap is, for what is drawn for the usual one.
    pub(crate) fn gaps(&self) -> f32 {
        self.gap / RIM_GAP
    }

    pub(crate) fn gone_into_the_corner(&self) -> bool {
        self.tuck.small.value > 0.99
    }

    /// What is important enough has the shell on the screen over a fullscreen window.
    pub(crate) fn shows_over(&self) -> bool {
        self.timer_over().is_some() || self.battery_warns().is_some() || self.panel_has_keys() || self.tuck.leaves
    }

    /// Something shows over a fullscreen window. Off the screen until now, the orb grows out of its corner.
    pub(crate) fn come_over(&mut self) {
        if self.stands_aside && !self.tuck.over {
            self.tuck.small.snap(1.0);
        }
        (self.tuck.over, self.tuck.leaves) = (self.stands_aside, false);
    }

    /// That was closed: the orb goes back, unless something else still needs it.
    pub(crate) fn leave_again(&mut self) {
        self.tuck.leaves = self.stands_aside && self.timer_over().is_none() && self.battery_warns().is_none();
    }

    pub(crate) fn stay_away(&mut self) {
        self.tuck.leaves = false;
    }

    /// The piece of its rim the orb leaves in the gap, wrapped round its corner. The light has the corner while
    /// it is on, and the rim is on both sides of it.
    pub fn rim(&self) -> [Option<GapLine>; 2] {
        let small = self.small();
        if self.frame.is_none() || self.params.focused != FocusedOrb::Rim || self.stands_aside || small * RIM_LEN <= 1.0 {
            return [None; 2];
        }
        let round = Round::new(self.zone.to_f32(), self.gap);
        let (middle, len, width) = (round.corner(self.orb_corner()), RIM_LEN * self.gaps() * small, self.gap * 0.5);
        let lit = self.agent.privacy_light();
        let color = mix(Tone::Tab.rgba(), self.params.palette.amber, lit);
        // Its round ends are under the light's edge, so no timer's line shows between them.
        let open = round.from_corner((LIGHT.max(self.gap) + LIGHT) * 0.5) * lit;
        if open < 0.5 {
            return [Some(GapLine::about(round, middle, len, width, color)), None];
        }
        let side = (len * 0.5 - open).max(0.0);
        [-1.0, 1.0].map(|way| Some(GapLine::about(round, middle + way * (open + side * 0.5), side, width, color)))
    }

    /// The timer's line, and the rim over it.
    pub fn gap_lines(&self) -> [Option<GapLine>; LINES] {
        let [one, other] = self.rim();
        [self.timer_line(), one, other]
    }

    /// The strip of its screen the small clock stands in: how wide, and whether it is on the right.
    pub fn clock_strip(&self) -> Option<(f32, bool)> {
        let on_the_right = matches!(self.orb_corner(), Corner::TopRight | Corner::BottomRight);
        (self.params.enabled && self.params.focused == FocusedOrb::Clock).then_some((CLOCK_STRIP, on_the_right))
    }

    pub(crate) fn tuck_report(&self) -> serde_json::Value {
        serde_json::json!({
            "look": self.params.focused.as_str(),
            "focused": self.focused,
            "small": self.small(),
            "whole": self.orb_whole(),
            "near": self.tuck.near,
            "rim": self.rim()[0].map(|line| {
                let (from, to) = (line.round.at(line.from), line.round.at(line.from + line.len));
                serde_json::json!({ "from": from, "to": to, "middle": line.round.at(line.from + line.len * 0.5), "len": line.len, "width": line.width })
            }),
        })
    }
}

#[cfg(test)]
#[path = "tests/tuck.rs"]
mod tests;
