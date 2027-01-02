//! The orb's way from its corner to a card in the middle of the screen, which unfolds under it, and back.

use crate::Shell;
use crate::tuck::Tucked;
use spatil_hud::size::corner;

/// Closing takes this much of the time that opening does.
pub(crate) const CLOSES: f32 = 2.0 / 3.0;
/// The part of the clock in which a small or hidden orb becomes whole, before it leaves its corner.
pub(crate) const GATHERS: f32 = 0.2;
/// The part of the clock in which the orb is still on its own monitor, when the card is on another.
pub(crate) const CROSSES: f32 = 0.34;
/// When it fades, the part of the clock in which the orb is still in its corner.
pub(crate) const HALFWAY: f32 = 0.5;
const RADIUS: f32 = corner::CARD;
/// The orb while it flies, and as the card's icon.
const FLYING: f32 = 60.0;
pub(crate) const RESTING: f32 = 44.0;

/// The way to a card on another monitor than the orb's: out over an edge of its own, and in over
/// one of the other's.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Crossing {
    pub out: [f32; 2],
    pub into: [f32; 2],
}

/// Where a card stands once it is open: its head, which is there first, and the orb's centre in that.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Stand {
    pub head: [f32; 4],
    pub orb: [f32; 2],
}

/// The orb and the card at one moment of the flight.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Pose {
    pub orb: Tucked,
    pub card: [f32; 4],
    pub radius: f32,
    /// How far the card shows.
    pub shown: f32,
    /// How far the text in it shows.
    pub text: f32,
    /// How far the orb has come from its corner.
    pub fly: f32,
}

pub(crate) fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// How much of `from..to` the clock has passed.
pub(crate) fn part(clock: f32, from: f32, to: f32) -> f32 {
    ((clock - from) / (to - from)).clamp(0.0, 1.0)
}

fn in_out(t: f32) -> f32 {
    if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (2.0 - 2.0 * t).powi(3) * 0.5 }
}

fn out(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

/// The same, slowing down as it arrives.
pub(crate) fn appeared_by(clock: f32, from: f32, to: f32) -> f32 {
    out(part(clock, from, to))
}

/// The clock after `dt` seconds: 0 in the orb's corner, 1 open. `waits` while something else has the orb.
pub(crate) fn tick(clock: f32, open: bool, dt: f32, still: bool, opens_s: f32, waits: bool) -> f32 {
    match open {
        _ if still => open as u8 as f32,
        true if clock <= 0.0 && waits => 0.0,
        true => (clock + dt / opens_s).min(1.0),
        false => (clock - dt / (opens_s * CLOSES)).max(0.0),
    }
}

/// How far a small orb has grown back into itself.
pub(crate) fn gathered(clock: f32, fades: bool) -> f32 {
    match fades {
        true => (clock >= HALFWAY) as u8 as f32,
        false => out(part(clock, 0.0, GATHERS)),
    }
}

/// The orb is past the edge between two monitors.
pub(crate) fn crossed(clock: f32, fades: bool) -> bool {
    clock >= if fades { HALFWAY } else { CROSSES }
}

/// The card at `clock` with `rest` under its head, from an orb whose place is `home`: it flies to the
/// middle from `leaves` on, widens into the head, then unfolds.
pub(crate) fn pose(clock: f32, leaves: f32, home: Tucked, stand: Stand, rest: f32, crossing: Option<Crossing>, fades: bool) -> Pose {
    match fades {
        true => faded(clock, home, stand, rest),
        false => flown(clock, leaves, home, stand, rest, crossing),
    }
}

fn flown(clock: f32, leaves: f32, home: Tucked, stand: Stand, rest: f32, crossing: Option<Crossing>) -> Pose {
    let fly = in_out(part(clock, leaves, 0.56));
    let wide = out(part(clock, 0.44, 0.78));
    let tall = out(part(clock, 0.62, 1.0));
    let [x, y, width, head] = stand.head;

    let now_wide = mix(home.rect[2].max(56.0), width, wide);
    let left = x + (width - now_wide) * 0.5;
    let to = [left + mix(28.0, stand.orb[0], wide), y + stand.orb[1]];
    let from = [home.rect[0] + home.rect[2] * 0.5, home.rect[1] + home.rect[3] * 0.5];
    // Along the edge first, then in.
    let bend = [mix(from[0], x + width * 0.5, 0.18), mix(from[1], to[1], 0.75)];
    let back = 1.0 - fly;
    let centre: [f32; 2] = std::array::from_fn(|i| back * back * from[i] + 2.0 * back * fly * bend[i] + fly * fly * to[i]);
    let between = |a: [f32; 2], b: [f32; 2], t: f32| [mix(a[0], b[0], t), mix(a[1], b[1], t)];
    let centre = match crossing {
        Some(way) if clock < CROSSES => between(from, way.out, part(clock, leaves, CROSSES).powi(2)),
        Some(way) => between(way.into, to, out(part(clock, CROSSES, 0.6))),
        None => centre,
    };
    let size = mix(home.rect[2], mix(FLYING, RESTING, wide), fly);

    Pose {
        orb: Tucked {
            rect: [centre[0] - size * 0.5, centre[1] - size * 0.5, size, size],
            opacity: mix(home.opacity, 1.0, part(clock, 0.0, 0.2)),
            minor: mix(home.minor, 1.0, fly),
            stroke: mix(home.stroke, 1.0, fly),
        },
        card: [left, mix(y + 4.0, y, wide), now_wide, mix(56.0, head, wide) + rest * tall],
        radius: mix(28.0, RADIUS, tall),
        shown: part(clock, 0.42, 0.5),
        text: part(clock, 0.6, 0.8),
        fly,
    }
}

/// The same without a flight: the orb is gone from its place before it shows in the card's.
fn faded(clock: f32, home: Tucked, stand: Stand, rest: f32) -> Pose {
    let there = flown(1.0, 0.0, home, stand, rest, None);
    let orb = match clock < HALFWAY {
        true => Tucked { opacity: home.opacity * (1.0 - part(clock, 0.0, HALFWAY)), ..home },
        false => Tucked { opacity: part(clock, HALFWAY, 1.0), ..there.orb },
    };
    let shown = part(clock, 0.2, 1.0);
    Pose { orb, shown, text: shown, fly: clock, ..there }
}

impl Shell {
    /// Where the orb starts for a card that is `out`, and the part of the clock in which it isn't on its way yet.
    pub(crate) fn leaving(&self, home: Tucked, out: bool, gathered: f32) -> (Tucked, f32) {
        let mut home = home;
        let mut leaves = if self.tucked_away() { GATHERS } else { 0.0 };
        if self.stands_aside && out {
            // Hidden with nothing of it on the screen: it slides in from its corner before it leaves.
            leaves = GATHERS;
            let hidden = (1.0 - gathered) * (self.params.size + self.params.margin + 2.0);
            let away = self.corner_way();
            (home.rect[0], home.rect[1]) = (home.rect[0] + away[0] * hidden, home.rect[1] + away[1] * hidden);
        }
        (home, leaves)
    }
}
