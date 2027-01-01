//! The panels that stand for windows still to come: each on the glass, at the tile its window will
//! have, or in its place in the world.

use cgmath::{EuclideanSpace, InnerSpace, Vector3};
use hecs::Entity;
use smithay::reexports::calloop::channel::{Event, Sender, channel};
use spatil_hud::tone::Look;
use spatil_services::apps::App;
use spatil_services::tray::TrayPixmap;
use spatil_world::animation::Easing;
use spatil_world::body::Pose;
use spatil_world::growth::{Drawn, Growth};
use spatil_world::landing::Window;

use crate::outputs::OutputSlot;
use crate::renderer::{LABEL_ROOM, Label, RaisedPanel};
use crate::scene::WORLD_SCALE;
use crate::redraw::Next;
use crate::state::SpatilState;
use crate::state::glass::{on_a_pixel, pixels_per_unit};
use crate::state::opening::Fate;
use crate::state::waiting::{Opened, Waiting};
use crate::state::window_back::{Says, WAITING_ICON, waiting_label};

/// How fast a panel and what it says come and go.
const FADE_MS: f32 = 160.0;
/// How long a window takes to appear in the panel that waited for it.
const APPEARS_MS: f32 = 120.0;
/// How long a panel you can see through takes to fade under the one picked after it.
const GIVES_WAY_MS: f32 = 100.0;
/// In the world it says the same in larger letters: you see it from further away.
const LARGER: f32 = 2.0;
/// Between what is on the glass and what it replaces, in the order things are drawn.
const UNDER_WINDOWS: f32 = -50.0;
const OVER_WINDOWS: f32 = 50.0;
const EACH_UNDER: f32 = -100.0;

pub(crate) struct Panel {
    pub number: u32,
    pub app: App,
    /// Where you were when you picked it, to find it another place.
    pub from: Opened,
    /// What keeps its place among the villages.
    pub stand_in: Entity,
    /// The monitor whose glass it is on, or was.
    pub output: String,
    pub way: Way,
    /// Its window, once that shows, and for how long it has.
    pub window: Option<(Entity, f32)>,
    /// It has given up, or its window is there.
    pub ends: bool,
}

pub(crate) enum Way {
    /// On the glass, over what was there.
    Glass(Growth),
    /// Still there, under the one you picked after it.
    Under { drawn: Drawn, from: Pose, depth: u32, left: f32 },
    /// Still there, over what came back.
    Over { left: f32 },
    /// In its place, or on the way there from what is drawn, for so many milliseconds.
    World { from: Option<Drawn>, ms: f32 },
}

pub(crate) struct Flight {
    pub number: u32,
    from: [f32; 4],
    ms: f32,
}

fn as_drawn(window: &Window, opacity: f32) -> Drawn {
    Drawn { centre: window.centre, rotation: window.rotation, size: window.size, opacity }
}

impl Waiting {
    /// The panel that fills an output's glass until its window comes.
    fn on_glass(&self, output: &str) -> Option<&Panel> {
        self.panels.iter().find(|panel| panel.output == output && matches!(panel.way, Way::Glass(_)))
    }
}

impl SpatilState {
    /// Whether `output`'s glass has a panel on it, for a window that is still to come.
    pub(crate) fn waits_on_glass(&self, output: &str) -> bool {
        self.waiting.on_glass(output).is_some()
    }

    /// The same, and nothing has come of it yet.
    pub(super) fn still_waits_on_glass(&self, output: &str) -> bool {
        self.waiting.on_glass(output).is_some_and(|panel| !panel.ends)
    }

    /// The tile a window alone on `output`'s glass has, for someone at `pose`.
    fn plate(&self, output: &str, pose: &Pose) -> Option<Drawn> {
        let slot = self.outputs.by_name(output)?;
        let (area, per) = (self.glass_area(output), pixels_per_unit(slot));
        let (left, top) = (on_a_pixel(area.x as f64, per.0), on_a_pixel(area.y as f64, per.1));
        let middle = (left + area.w as f64 / 2.0, top + area.h as f64 / 2.0);
        Some(Drawn {
            centre: self.through_the_glass(output, middle, pose),
            rotation: pose.rotation(),
            size: [area.w as f32 / WORLD_SCALE, area.h as f32 / WORLD_SCALE],
            opacity: 1.0,
        })
    }

    /// How a new panel comes to `output`'s glass: out of the icon at `icon` there.
    pub(super) fn panel_growth(&self, output: &str, icon: Option<[f32; 4]>, covered: bool) -> Growth {
        let animation = &self.config.animation;
        let goes = !covered && self.body_of(output).moving();
        let length = if goes { animation.travel_ms } else { animation.open_ms } / 1000.0;
        let area = self.glass_area(output);
        match icon.filter(|_| !self.config.reduced_motion()) {
            Some([x, y, w, h]) => {
                let away = [x + w / 2.0 - (area.x as f32 + area.w as f32 / 2.0), (area.y as f32 + area.h as f32 / 2.0) - (y + h / 2.0)];
                Growth::out_of_spot(away.map(|px| px / WORLD_SCALE), [w, h].map(|px| px / WORLD_SCALE), length)
            }
            None => Growth::in_place(if animation.enabled { length } else { 0.0 }),
        }
    }

    /// Puts a new panel on the glass, over the ones before.
    pub(super) fn add_panel(&mut self, number: u32, app: App, from: Opened, stand_in: Entity, output: &str, growth: Growth) {
        let pose = *self.body_of(output).pose();
        for panel in self.waiting.panels.iter_mut().filter(|panel| panel.output == output) {
            match &mut panel.way {
                Way::Under { depth, .. } => *depth += 1,
                Way::Glass(_) => {
                    let drawn = self.wgpu_state.waiting.iter().find(|drawn| drawn.number == panel.number);
                    panel.way = match drawn {
                        Some(drawn) => Way::Under { drawn: as_drawn(&drawn.window, drawn.shown), from: pose, depth: 1, left: 1.0 },
                        None => Way::World { from: None, ms: 0.0 },
                    };
                }
                _ => {}
            }
        }
        let way = Way::Glass(growth);
        self.waiting.panels.push(Panel { number, app: app.clone(), from, stand_in, output: output.to_string(), way, window: None, ends: false });
        self.wgpu_state.add_waiting(number);
        let scale = self.outputs.by_name(output).map_or(1.0, |slot| slot.scale as f32);
        self.draw_waiting_labels(number, &app, scale * self.config.seeing.size);
    }

    /// What came to be of a panel that holds windows under it. None if there is none by that name.
    pub(super) fn fate_of_panel(&self, stand_in: Entity) -> Option<Fate> {
        let panel = self.waiting.panels.iter().find(|panel| panel.stand_in == stand_in)?;
        Some(match &panel.way {
            Way::Glass(growth) if growth.grows() && self.wgpu_state.windows_are_solid() => Fate::Hides,
            Way::Glass(_) | Way::Under { .. } => Fate::Shows,
            Way::Over { .. } | Way::World { .. } => Fate::Left,
        })
    }

    /// What is on the glass for a window to come goes to its place, seen all the way; with less
    /// motion it fades in there.
    pub(super) fn panels_go_home(&mut self) {
        let fades = self.config.reduced_motion();
        for panel in self.waiting.panels.iter_mut().filter(|panel| panel.window.is_none()) {
            if matches!(panel.way, Way::Glass(_) | Way::Under { .. }) {
                let mut drawn = self.wgpu_state.waiting.iter_mut().find(|drawn| drawn.number == panel.number);
                if let Some(drawn) = drawn.as_mut().filter(|_| fades) {
                    drawn.shown = 0.0;
                }
                panel.way = Way::World { from: drawn.filter(|_| !fades).map(|drawn| as_drawn(&drawn.window, drawn.shown)), ms: 0.0 };
            }
        }
        self.stop_flight();
    }

    /// What you had before is under them again: they fade away over it.
    pub(super) fn panels_uncover(&mut self, output: &str) {
        for panel in self.waiting.panels.iter_mut().filter(|panel| panel.output == output) {
            if matches!(panel.way, Way::Glass(_) | Way::Under { .. }) {
                panel.way = Way::Over { left: 1.0 };
            }
        }
        self.stop_flight();
    }

    /// `window` appears in the panel that waited for it: which monitor that is on, and how it goes on.
    pub(crate) fn take_over_panel(&mut self, window: Entity) -> Option<(String, Growth)> {
        let panel = self.waiting.panels.iter().find(|panel| panel.window.is_some_and(|(of, _)| of == window))?;
        let Way::Glass(growth) = &panel.way else { return None };
        let (stand_in, output, growth) = (panel.stand_in, panel.output.clone(), growth.handed_on(APPEARS_MS / 1000.0));
        self.hold_for_another(stand_in, window);
        self.waiting.stood = None;
        Some((output, growth))
    }

    /// How a window that is smaller than its panel appears in it.
    pub(crate) fn appears_as_it_is(&self) -> Growth {
        Growth::in_place(APPEARS_MS / 1000.0)
    }

    /// Every frame, once you have moved: every panel where it is now.
    pub(crate) fn carry_panels(&mut self, dt_ms: f32) -> Next {
        if self.waiting.panels.is_empty() {
            return Next::Rest;
        }
        let looks = |state: &Self| -> Vec<(u32, f32, f32, [f32; 2])> {
            state.wgpu_state.waiting.iter().map(|drawn| (drawn.number, drawn.shown, drawn.words, drawn.window.size)).collect()
        };
        let before = looks(self);
        let (kept, layout) = (self.kept_places(), self.layout());
        let still = !self.config.animation.enabled;
        let step = if still { 1.0 } else { dt_ms / FADE_MS };
        let mut panels = std::mem::take(&mut self.waiting.panels);
        let covers: Vec<(u32, bool)> =
            panels.iter().map(|p| (p.number, p.window.is_some_and(|(window, _)| self.hides_its_tile(window)))).collect();
        let grown = panels.iter().rev().find_map(|p| match &p.way {
            Way::Glass(growth) => Some(!growth.grows()),
            _ => None,
        });
        let solid = self.wgpu_state.windows_are_solid();
        panels.retain_mut(|panel| {
            let pose = *self.body_of(&panel.output).pose();
            let place = self.panel_at(&kept, &layout, panel.stand_in);
            let plate = self.plate(&panel.output, &pose);
            let scale = self.outputs.by_name(&panel.output).map_or(1.0, |slot| slot.scale as f32);
            let nudge = self.outputs.by_name(&panel.output).map(|slot| pixels_per_unit(slot).0 as f32).unwrap_or(1.0);
            let failed = self.waiting.picks.get(panel.number).is_some_and(|pick| pick.failed.is_some());
            let Some(drawn) = self.wgpu_state.waiting.iter_mut().find(|drawn| drawn.number == panel.number) else { return false };
            drawn.failed |= failed;
            if let Some((_, ms)) = panel.window.as_mut() {
                *ms += dt_ms;
            }
            let on = |rank: f32| Some(RaisedPanel { output: panel.output.clone(), rank });
            let mut words = drawn.label_size().is_some() && !panel.ends;
            let (at, larger, raised) = match &mut panel.way {
                Way::Glass(growth) => {
                    let Some(plate) = plate else { return false };
                    growth.tick(dt_ms / 1000.0);
                    words &= !growth.grows() || self.waiting.flight.is_none();
                    let mut at = growth.at(&plate);
                    if let Some((_, ms)) = panel.window {
                        let covered = covers.iter().any(|(number, covers)| *number == panel.number && *covers);
                        let left = 1.0 - ms / APPEARS_MS;
                        if left < 0.0 || still {
                            return false;
                        }
                        words = false;
                        at.opacity *= if covered { 1.0 } else { left };
                    }
                    (at, 1.0, on(UNDER_WINDOWS))
                }
                Way::Under { drawn, from, depth, left } => {
                    if grown != Some(false) || !solid {
                        *left -= if still { 1.0 } else { dt_ms / GIVES_WAY_MS };
                    }
                    let at = Drawn { opacity: drawn.opacity * left.max(0.0), ..drawn.carried(from, &pose) };
                    (at, 1.0, on(UNDER_WINDOWS + EACH_UNDER * *depth as f32))
                }
                Way::Over { left } => {
                    *left -= step;
                    let Some(plate) = plate else { return false };
                    (Drawn { opacity: left.max(0.0), ..plate }, 1.0, on(OVER_WINDOWS))
                }
                Way::World { from, ms } => {
                    *ms += dt_ms;
                    let to = place.unwrap_or(drawn.window);
                    let length = self.config.animation.open_ms.max(1.0);
                    let share = if still || from.is_none() { 1.0 } else { (*ms / length).min(1.0) };
                    let eased = Easing::EaseOutCubic.apply(share);
                    let opacity = (drawn.shown + if panel.ends { -step } else { step }).clamp(0.0, 1.0);
                    let at = match from {
                        Some(from) => from.towards(&as_drawn(&to, opacity), eased),
                        None => as_drawn(&to, opacity),
                    };
                    (Drawn { opacity, ..at }, 1.0 + (LARGER - 1.0) * eased, None)
                }
            };
            let over = matches!(panel.way, Way::Under { left, .. } | Way::Over { left } if left <= 0.0);
            drawn.window = Window { centre: at.centre, rotation: at.rotation, size: at.size, pixel: 1.0 / WORLD_SCALE };
            drawn.shown = at.opacity;
            drawn.words = (drawn.words + if words { step } else { -step }).clamp(0.0, 1.0);
            drawn.label = Label { per_pixel: scale / larger, whole_pixels: raised.as_ref().map(|_| nudge) };
            drawn.raised = raised;
            if over {
                drawn.shown = 0.0;
                panel.way = Way::World { from: None, ms: 0.0 };
            }
            !(panel.ends && panel.window.is_none_or(|(_, ms)| ms > APPEARS_MS) && drawn.shown <= 0.0)
        });
        self.waiting.panels = panels;
        let left: Vec<u32> = self.waiting.panels.iter().map(|panel| panel.number).collect();
        self.wgpu_state.waiting.retain(|drawn| left.contains(&drawn.number));
        let going = self.waiting.panels.iter().any(|panel| panel.window.is_some() || match &panel.way {
            Way::Glass(growth) => growth.grows(),
            Way::Under { .. } | Way::Over { .. } => true,
            Way::World { from, ms } => from.is_some() && *ms < self.config.animation.open_ms,
        });
        Next::moving(going || looks(self) != before)
    }

    pub(super) fn fly_picked_icon(&mut self, number: u32, key: &str, output: String, from: [f32; 4]) {
        self.waiting.flight = None;
        if !self.config.reduced_motion() && self.wgpu_state.fly_icon(key, output, from) {
            self.waiting.flight = Some(Flight { number, from, ms: 0.0 });
        }
    }

    pub(super) fn stop_flight(&mut self) {
        if let Some(flight) = self.waiting.flight.as_mut() {
            flight.number = 0;
        }
    }

    /// Every frame, once the cameras are set: the picked icon goes from its cell to where its panel
    /// has it, and is gone once that shows its own.
    pub(crate) fn tick_picked_icon(&mut self, dt_ms: f32) -> Next {
        self.move_picked_icon(dt_ms);
        Next::moving(self.waiting.flight.is_some())
    }

    fn move_picked_icon(&mut self, dt_ms: f32) {
        let Some(mut flight) = self.waiting.flight.take() else { return };
        flight.ms += dt_ms;
        let output = self.wgpu_state.flying_icon.as_ref().map(|icon| icon.output.clone()).unwrap_or_default();
        let panel = self.waiting.panels.iter().find(|panel| panel.number == flight.number && panel.window.is_none());
        let share = panel.and_then(|panel| match &panel.way {
            Way::Glass(growth) => Some(growth.eased_share()),
            _ => None,
        });
        let drawn = self.wgpu_state.waiting.iter().find(|panel| panel.number == flight.number);
        let to = drawn.and_then(|drawn| self.icon_on_screen(&output, &drawn.window, drawn.label_size(), drawn.label.per_pixel));
        let words = drawn.map_or(1.0, |drawn| drawn.words);
        let locked = self.session_locked();
        let Some(icon) = self.wgpu_state.flying_icon.as_mut() else { return };
        if let Some((to, share)) = to.zip(share) {
            // It soon rides in its panel, which grows out of the same spot.
            let with_it = Easing::EaseOutCubic.apply(share);
            icon.rect = std::array::from_fn(|i| flight.from[i] + (to[i] - flight.from[i]) * with_it);
        }
        // Its panel has drawn its own over the same spot, or its window is there first.
        if share.is_none() || words >= 1.0 || locked {
            icon.alpha -= dt_ms / FADE_MS;
        }
        if icon.alpha > 0.0 {
            self.waiting.flight = Some(flight);
        } else {
            self.wgpu_state.flying_icon = None;
        }
    }

    /// Where the icon on a panel shows, in the output's logical pixels.
    fn icon_on_screen(&self, output: &str, window: &Window, label: Option<[u32; 2]>, per_pixel: f32) -> Option<[f32; 4]> {
        let slot = self.outputs.by_name(output)?;
        let on_window = |px: f32| px * window.pixel;
        let icon = WAITING_ICON as f32 * self.config.seeing.size;
        // As tall as an icon and its line of text until it is drawn.
        let [width, height] = label.map_or([icon, icon * 1.5], |size| size.map(|px| px as f32 / per_pixel));
        let fit = (window.size[0] * LABEL_ROOM / on_window(width)).min(window.size[1] * LABEL_ROOM / on_window(height)).min(1.0);
        let edge = on_window(icon) * fit;
        let centre = window.centre + window.up() * (on_window(height) * fit / 2.0 - edge / 2.0);
        let ahead = slot.camera.forward().normalize();
        let depth = (centre - slot.camera.eye.to_vec()).dot(ahead);
        if depth <= 0.01 {
            return None;
        }
        let at = on_screen(slot, centre);
        let size = edge / (depth * slot.screen().pixel);
        Some([at[0] - size / 2.0, at[1] - size / 2.0, size, size])
    }

    fn draw_waiting_labels(&mut self, number: u32, app: &App, scale: f32) {
        let Some(drawn) = self.waiting_labels_drawn() else { return };
        let (name, font) = (app.name.clone(), self.config.shell.font.clone());
        let icon = app.icon.clone().unwrap_or_default();
        let look = Look::worn();
        let spawned = std::thread::Builder::new().name("spatil-waiting".into()).spawn(move || {
            look.wear();
            for says in [Says::Opening, Says::DidNotOpen] {
                let _ = drawn.send((number, says.clone(), waiting_label(&name, &icon, &says, &font, scale)));
            }
        });
        if let Err(err) = spawned {
            tracing::warn!("no thread to draw a waiting panel: {err}");
        }
    }

    /// What the panel says if the app doesn't open now is why.
    pub(super) fn draw_why(&mut self, number: u32, says: Says) {
        let Some(panel) = self.waiting.panels.iter().find(|panel| panel.number == number) else { return };
        let (name, icon, output) = (panel.app.name.clone(), panel.app.icon.clone().unwrap_or_default(), panel.output.clone());
        let Some(drawn) = self.waiting_labels_drawn() else { return };
        let scale = self.outputs.by_name(&output).map_or(1.0, |slot| slot.scale as f32) * self.config.seeing.size;
        let font = self.config.shell.font.clone();
        let look = Look::worn();
        let spawned = std::thread::Builder::new().name("spatil-waiting".into()).spawn(move || {
            look.wear();
            let label = waiting_label(&name, &icon, &says, &font, scale);
            let _ = drawn.send((number, says, label));
        });
        if let Err(err) = spawned {
            tracing::warn!("no thread to draw a waiting panel: {err}");
        }
    }

    fn waiting_labels_drawn(&mut self) -> Option<Sender<(u32, Says, TrayPixmap)>> {
        if self.waiting.drawn.is_none() {
            let (tx, rx) = channel();
            let inserted = self.loop_handle.insert_source(rx, |event, _, state: &mut SpatilState| {
                state.wake("a waiting panel");
                if let Event::Msg((number, says, label)) = event {
                    let knows_why = state.waiting.picks.get(number).is_some_and(|pick| pick.turned_away.is_some());
                    // The usual words may be drawn after the better ones.
                    if says != Says::DidNotOpen || !knows_why {
                        state.wgpu_state.set_waiting_label(number, says != Says::Opening, &label);
                    }
                }
            });
            if let Err(err) = inserted {
                tracing::warn!("no waiting panels: {err}");
                return None;
            }
            self.waiting.drawn = Some(tx);
        }
        self.waiting.drawn.clone()
    }

    /// For `scene_state`.
    pub(crate) fn waiting_report(&self) -> serde_json::Value {
        let panel = |panel: &Panel| {
            let pick = self.waiting.picks.get(panel.number);
            let drawn = self.wgpu_state.waiting.iter().find(|drawn| drawn.number == panel.number)?;
            let seen_by = |slot: &&OutputSlot| {
                let to_screen = slot.camera.build_view_projection_matrix() * drawn.model();
                [[-0.5, -0.5], [0.5, -0.5], [-0.5, 0.5], [0.5, 0.5]].iter().all(|[x, y]| {
                    let corner = to_screen * cgmath::Vector4::new(*x, *y, 0.0, 1.0);
                    corner.w > 0.0 && (corner.x / corner.w).abs() <= 1.01 && (corner.y / corner.w).abs() <= 1.01
                })
            };
            let way = match panel.way {
                Way::Glass(_) => "glass",
                Way::Under { .. } => "under",
                Way::Over { .. } => "over",
                Way::World { .. } => "world",
            };
            Some(serde_json::json!({
                "app": panel.app.id,
                "way": way,
                "shown": drawn.shown,
                "words": drawn.words,
                "failed": drawn.failed,
                "why": pick.and_then(|pick| pick.turned_away).map(|(_, why)| format!("{why:?}")),
                "ends": panel.ends,
                "comes_up": pick.is_some_and(|pick| pick.comes_up),
                "at": [drawn.window.centre.x, drawn.window.centre.y, drawn.window.centre.z],
                "size": drawn.window.size,
                "whole_on": self.outputs.iter().filter(seen_by).map(|slot| slot.name().to_string()).collect::<Vec<_>>(),
            }))
        };
        serde_json::json!({
            "panels": self.waiting.panels.iter().filter_map(panel).collect::<Vec<_>>(),
            "you_wait": self.waiting.you_wait(),
            "icon": self.wgpu_state.flying_icon.as_ref().map(|icon| serde_json::json!({ "output": icon.output, "rect": icon.rect, "alpha": icon.alpha })),
        })
    }
}

/// Where a point in the world shows, in the output's logical pixels.
fn on_screen(slot: &OutputSlot, point: Vector3<f32>) -> [f32; 2] {
    let clip = slot.camera.build_view_projection_matrix() * point.extend(1.0);
    let (w, h) = slot.size();
    [(clip.x / clip.w + 1.0) / 2.0 * w as f32, (1.0 - clip.y / clip.w) / 2.0 * h as f32]
}
