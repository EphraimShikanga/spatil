//! A fullscreen app's own picture handed to the screen, with nothing drawn.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use hecs::Entity;
use smithay::backend::allocator::{Buffer as _, Format, Fourcc};
use smithay::reexports::calloop::Interest;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::wayland_protocols::wp::linux_dmabuf::zv1::server::zwp_linux_dmabuf_feedback_v1::TrancheFlags;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, Rectangle, Size, Transform as Turn};
use smithay::wayland::compositor::{
    BufferAssignment, CompositorHandler, RectangleKind, SubsurfaceCachedState, SurfaceAttributes, SurfaceData, TraversalAction, add_blocker,
    with_states, with_surface_tree_downward,
};
use smithay::wayland::dmabuf::{DmabufFeedback, DmabufFeedbackBuilder, SurfaceDmabufFeedbackState, get_dmabuf};
use smithay::wayland::viewporter::ViewportCachedState;

use crate::backend::straight::Framed;
use crate::frame_stats::FrameSample;
use crate::handlers::compositor::{buffer_size, logical_buffer, surface_view};
use crate::outputs::OutputSlot;
use crate::redraw::Paint;
use crate::scanout::{Light, OnScreen, Picture, Sight, Why, decide};
use crate::scene::animation::{AnimSnapshot, Tween};
use crate::scene::components::{Give, Leaving, ModalDim, Popup, Presentation, Spring, Transform, Velocity, WaylandSurface, WindowState};
use crate::state::SpatilState;
use crate::state::held_buffers::attached_buffer;

/// A picture that went straight and isn't there after this long never will be.
const ARRIVES_WITHIN: Duration = Duration::from_secs(2);
/// Nothing is drawn meanwhile, but small things are still written for the next frame that is: wgpu
/// keeps each of them until something is submitted. About once a second.
const SUBMIT_EVERY: u64 = 64;

/// An app's buffer while a screen has it. The kernel empties the screen when its framebuffer goes.
#[derive(Debug, Clone)]
pub struct Handed {
    buffer: WlBuffer,
    _framed: Arc<Framed>,
}

/// One screen's part.
#[derive(Default)]
pub struct Straight {
    pub on: OnScreen<Handed>,
    /// Why the last frame was drawn. None: it went straight.
    why: Option<Why>,
    /// Filled by this window, whose app knows what the screen takes.
    window: Option<WlSurface>,
    frames: u64,
}

/// A question to the driver that it has answered.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Asked {
    output: String,
    buffer: ObjectId,
    part: [u32; 4],
    /// With the night light in the screen's colour table.
    warm: bool,
}

#[derive(Default)]
pub struct StraightBuffers {
    framed: HashMap<ObjectId, Arc<Framed>>,
    answers: HashMap<Asked, bool>,
    /// Replaced by their apps, and still on a screen.
    owed: Vec<WlBuffer>,
    never_arrived: bool,
    watched: bool,
}

/// The picture that hides the rest of its window, and where its pixels are.
struct Found {
    buffer: WlBuffer,
    picture: Picture,
    /// Shown as if it had no alpha: the app says that it is opaque.
    opaque: bool,
}

/// What `surface`'s pending or current opaque region leaves out nothing of.
fn all_opaque(states: &SurfaceData, size: Size<i32, Logical>) -> bool {
    let mut attributes = states.cached_state.get::<SurfaceAttributes>();
    let Some(region) = &attributes.current().opaque_region else { return false };
    let whole = Rectangle::from_size(size);
    region.rects.iter().all(|(kind, _)| matches!(kind, RectangleKind::Add)) && region.rects.iter().any(|(_, rect)| rect.contains_rect(whole))
}

/// The topmost picture of `root`'s tree, if nothing else of the tree can be seen. `origin` is the
/// window's corner in the surface, `screen` the screen's size in surface units.
fn find_picture(root: &WlSurface, origin: Point<i32, Logical>, screen: Size<i32, Logical>, takes: impl Fn(Format) -> bool) -> Result<Found, Why> {
    let mut found: Option<Result<Found, Why>> = None;
    with_surface_tree_downward(
        root,
        Point::<i32, Logical>::from((0, 0)) - origin,
        |surface, states, at| {
            let own = if surface == root { Point::default() } else { states.cached_state.get::<SubsurfaceCachedState>().current().location };
            TraversalAction::DoChildren(*at + own)
        },
        |surface, states, at| {
            if found.is_some() {
                return;
            }
            let Some(buffer) = attached_buffer(states) else { return };
            let own = if surface == root { Point::default() } else { states.cached_state.get::<SubsurfaceCachedState>().current().location };
            found = Some(look_at(states, buffer, *at + own, screen, &takes));
        },
        |_, _, _| true,
    );
    found.unwrap_or(Err(Why::NoPicture))
}

fn look_at(states: &SurfaceData, buffer: WlBuffer, at: Point<i32, Logical>, screen: Size<i32, Logical>, takes: impl Fn(Format) -> bool) -> Result<Found, Why> {
    let pixels = buffer_size(&buffer).ok_or(Why::NoPicture)?;
    let (scale, turn) = {
        let mut attributes = states.cached_state.get::<SurfaceAttributes>();
        let current = attributes.current();
        (current.buffer_scale.max(1), Turn::from(current.buffer_transform))
    };
    let viewport = *states.cached_state.get::<ViewportCachedState>().current();
    let (_, (w, h)) = surface_view(viewport.src, viewport.dst, logical_buffer(pixels, scale));
    let size = Size::<i32, Logical>::from((w as i32, h as i32));
    let covers = at == Point::default() && size == screen;
    let Ok(dmabuf) = get_dmabuf(&buffer) else {
        return Err(if covers { Why::NotAGpuPicture } else { Why::InParts });
    };
    let part = viewport.src.map_or([0.0, 0.0, f64::from(pixels.0), f64::from(pixels.1)], |src| {
        [src.loc.x, src.loc.y, src.size.w, src.size.h].map(|side| side * f64::from(scale))
    });
    let fits = part[0] + part[2] <= f64::from(pixels.0) && part[1] + part[3] <= f64::from(pixels.1);
    let format = dmabuf.format();
    let opaque = format.code == Fourcc::Argb8888 && all_opaque(states, size);
    let code = if opaque { Fourcc::Xrgb8888 } else { format.code };
    let picture = Picture {
        part,
        covers,
        upright: turn == Turn::Normal && !dmabuf.y_inverted(),
        solid: code == Fourcc::Xrgb8888,
        taken: fits && dmabuf.num_planes() == 1 && takes(Format { code, modifier: format.modifier }),
    };
    Ok(Found { buffer: buffer.clone(), picture, opaque })
}

impl SpatilState {
    /// Shows screen `index` a fullscreen app's own picture, if there is nothing else to see on it.
    /// False: it has to be drawn.
    pub(crate) fn go_straight(&mut self, index: usize) -> bool {
        let Some(name) = self.outputs.get(index).map(|slot| slot.name().to_string()) else { return false };
        let film = self.fullscreen_on(&name);
        self.tell_what_it_takes(index, film);
        let went = self.try_straight(index, &name, film);
        let Some(slot) = self.outputs.get_mut(index) else { return false };
        if slot.straight.why != went.err() {
            tracing::debug!("{name}: {}", went.err().map_or("the app's picture goes straight to the screen", Why::says));
        }
        slot.straight.why = went.err();
        let Ok(night_light) = went else { return false };
        slot.straight.frames += 1;
        let submits = slot.straight.frames.is_multiple_of(SUBMIT_EVERY);
        slot.last_frame = crate::renderer::FrameDraw { straight: true, windows: 1, night_light, ..Default::default() };
        if submits {
            self.wgpu_state.send_pictures();
        }
        let _ = self.wgpu_state.device.poll(wgpu::PollType::Poll);
        self.watch_arrival(name);
        true
    }

    /// True: with the night light in the screen's table.
    fn try_straight(&mut self, index: usize, name: &str, film: Option<Entity>) -> Result<bool, Why> {
        let (sight, found) = self.sight(index, name, film);
        let picture = decide(&sight)?;
        let found = found.ok_or(Why::NoPicture)?;
        let slot = self.outputs.get(index).ok_or(Why::CannotAsk)?;
        if !slot.last_frame.straight && !slot.last_frame.bare {
            return Err(Why::MoreWasDrawn);
        }
        let warm = sight.light != Light::Off;
        let asked = Asked { output: name.to_string(), buffer: found.buffer.id(), part: picture.part.map(|side| side as u32), warm };
        if self.straight.answers.get(&asked) == Some(&false) {
            return Err(Why::Refused);
        }
        let framed = match self.straight.framed.get(&asked.buffer) {
            Some(framed) => framed.clone(),
            None => {
                let framed = Arc::new(self.frame_buffer(index, &found.buffer, found.opaque).map_err(|err| self.refused(&asked, &err))?);
                self.straight.framed.insert(asked.buffer.clone(), framed.clone());
                framed
            }
        };
        let light = warm.then_some(self.wgpu_state.night_light);
        if !self.straight.answers.contains_key(&asked) {
            self.ask_screen(index, &framed, asked.part, light).map_err(|err| self.refused(&asked, &err))?;
            self.straight.answers.insert(asked.clone(), true);
        }
        // Not remembered: it said yes, so this one came at a bad moment.
        self.flip_straight(index, &framed, asked.part, light).map_err(|err| {
            tracing::debug!("{name}: an app's picture wasn't taken after all: {err}");
            Why::Refused
        })?;
        if let Some(slot) = self.outputs.get_mut(index) {
            slot.straight.on.send(Some(Handed { buffer: found.buffer, _framed: framed }));
        }
        Ok(warm)
    }

    fn refused(&mut self, asked: &Asked, err: &str) -> Why {
        tracing::info!("{}: the screen doesn't take an app's picture ({err}); Spatil draws it", asked.output);
        self.straight.answers.insert(asked.clone(), false);
        Why::Refused
    }

    fn sight(&self, index: usize, name: &str, film: Option<Entity>) -> (Sight, Option<Found>) {
        let slot = self.outputs.get(index);
        let reach = self.screen_reach(index);
        let root = film.and_then(|film| self.toplevel_for(film)).map(|toplevel| toplevel.wl_surface().clone());
        let size = slot.map_or((0.0, 0.0), |slot| slot.size());
        let found = match (film, &root) {
            (Some(film), Some(root)) => {
                let own = self.world.get::<&WaylandSurface>(film).map_or((0, 0), |s| s.size);
                let origin = self.window_geometry(root, own).loc;
                find_picture(root, origin, (size.0 as i32, size.1 as i32).into(), |format| reach.takes(format))
            }
            _ => Err(Why::NoPicture),
        };
        let light = match () {
            _ if !self.night_light.settled() => Light::Fading,
            _ if !self.night_light.active() => Light::Off,
            _ => Light::On { by_screen: reach.colour_table },
        };
        let sight = Sight {
            allowed: self.config.debug.direct_scanout,
            never_arrived: self.straight.never_arrived,
            can_ask: reach.can_ask,
            on: slot.is_some_and(|slot| slot.power.on),
            locked: self.session_locked(),
            drawn: reach.drawn,
            turned: slot.is_some_and(|slot| slot.transform != Turn::Normal),
            fullscreen: film.is_some(),
            at_rest: film.is_some_and(|film| self.stands_still(film, name)),
            captured: self.capture.busy(),
            over: film.and_then(|film| self.shows_over(film, index, name)),
            screen: slot.map_or((0, 0), |slot| slot.render_size),
            picture: found.as_ref().map(|found| found.picture).map_err(|why| *why),
            light,
        };
        (sight, found.ok())
    }

    /// It is where a fullscreen window belongs, and nothing moves it or fades it.
    fn stands_still(&self, film: Entity, output: &str) -> bool {
        let world = &self.world;
        let moves = self.is_opening(film)
            || world.satisfies::<hecs::Or<&Tween, &Give>>(film).unwrap_or(true)
            || world.satisfies::<(&Velocity, &Spring)>(film).unwrap_or(true);
        let Ok(now) = world.get::<&Transform>(film).map(|t| AnimSnapshot::of(&t)) else { return false };
        let there = self.raised_pose(film, &self.body_of(output).place().pose).is_some_and(|end| now.is_at(&end));
        !moves && there && now.opacity >= 1.0
    }

    /// What can be seen on screen `index` besides `film`.
    fn shows_over(&self, film: Entity, index: usize, output: &str) -> Option<&'static str> {
        let hud = self.hud_slot().is_some_and(|slot| slot.name() == output);
        let pointer = self.outputs.index_at(self.pointer_location) == Some(index);
        let enlarged = self.outputs.get(index).is_some_and(|slot| slot.lens.is_some());
        enlarged.then_some("the magnifier").or_else(|| self.wgpu_state.drawn_besides_windows(output, hud, pointer)).or_else(|| self.windows_over(film, output))
    }

    fn windows_over(&self, film: Entity, output: &str) -> Option<&'static str> {
        if self.world.get::<&ModalDim>(film).is_ok_and(|dim| dim.0 > 0.0) {
            return Some("a dialog");
        }
        let alone = self.independent();
        let mut windows = self.world.query::<(&WaylandSurface, Option<&Popup>)>();
        windows.iter().filter(|(_, (surface, _))| surface.visible).find_map(|(entity, (_, popup))| {
            let window = popup.map_or(entity, |popup| popup.root);
            let root = self.family_root(window);
            if window == film {
                return popup.is_some_and(Popup::is_menu).then_some("a menu");
            }
            if root == film {
                return Some("a dialog");
            }
            if let Ok(leaving) = self.world.get::<&Leaving>(root) {
                return (!alone || leaving.output == output).then_some("a window that leaves");
            }
            let raised = self.world.get::<&Presentation>(root).is_ok_and(|p| {
                matches!(p.state, WindowState::Spotlit | WindowState::Fullscreen) && (!alone || p.output == output)
            });
            raised.then_some("another window")
        })
    }

    /// After a frame of ours was sent to screen `index`.
    pub(crate) fn sent_drawn(&mut self, index: usize) {
        if let Some(slot) = self.outputs.get_mut(index) {
            slot.straight.on.send(None);
        }
    }

    /// What was on its way to screen `index` is there.
    pub(crate) fn straight_landed(&mut self, index: usize) {
        if let Some(slot) = self.outputs.get_mut(index) {
            slot.straight.on.land();
        }
        self.let_go_of_buffers();
    }

    /// The screen shows nothing of ours any more.
    pub(crate) fn straight_cleared(&mut self, index: usize) {
        if let Some(slot) = self.outputs.get_mut(index) {
            slot.straight.on.clear();
        }
        self.let_go_of_buffers();
    }

    /// Screen `index` starts afresh: another mode, or back from another console.
    pub(crate) fn forget_answers(&mut self, index: usize) {
        if let Some(name) = self.outputs.get(index).map(|slot| slot.name().to_string()) {
            self.straight.answers.retain(|asked, _| asked.output != name);
        }
    }

    fn on_a_screen(&self, buffer: &WlBuffer) -> bool {
        self.outputs.iter().any(|slot| slot.straight.on.holds(|handed| &handed.buffer == buffer))
    }

    /// A buffer its app has replaced. False: no screen has it.
    pub(super) fn owe(&mut self, buffer: &WlBuffer) -> bool {
        let shown = self.on_a_screen(buffer);
        if shown && !self.straight.owed.contains(buffer) {
            self.straight.owed.push(buffer.clone());
        }
        shown
    }

    /// The app shows it again.
    pub(super) fn owe_no_longer(&mut self, buffer: &WlBuffer) {
        self.straight.owed.retain(|owed| owed != buffer);
    }

    /// Gives back what no screen has any more.
    pub(crate) fn let_go_of_buffers(&mut self) {
        let (kept, free) = std::mem::take(&mut self.straight.owed).into_iter().partition(|buffer| self.on_a_screen(buffer));
        self.straight.owed = kept;
        for buffer in free {
            self.release_when_unread(buffer);
        }
    }

    pub(crate) fn forget_framed(&mut self, buffer: &ObjectId) {
        self.straight.framed.remove(buffer);
        self.straight.answers.retain(|asked, _| &asked.buffer != buffer);
    }

    /// One timer, kept while pictures go straight: the newest must have landed when it rings.
    fn watch_arrival(&mut self, name: String) {
        if std::mem::replace(&mut self.straight.watched, true) {
            return;
        }
        let flight = self.outputs.by_name(&name).map(|slot| slot.painting.flight());
        let watched = self.loop_handle.insert_source(Timer::from_duration(ARRIVES_WITHIN), move |_, _, state: &mut SpatilState| {
            state.straight.watched = false;
            let Some(index) = state.outputs.index_of(&name) else { return TimeoutAction::Drop };
            let flying = state.outputs.get(index).filter(|slot| slot.straight.on.is_straight() && matches!(slot.painting.paint, Paint::Flying { .. }));
            match flying.map(|slot| slot.painting.flight()) {
                None => {}
                newest if newest == flight && (!state.backend.native() || state.backend.active()) => {
                    tracing::error!("{name}: an app's picture never arrived on the screen; Spatil draws everything itself from now on");
                    state.straight.never_arrived = true;
                    state.start_afresh(index);
                }
                Some(_) => state.watch_arrival(name.clone()),
            }
            TimeoutAction::Drop
        });
        if let Err(err) = watched {
            tracing::warn!("no watch over pictures that go straight: {err}");
            self.straight.watched = false;
        }
    }

    /// The app in front learns what the screen takes, so that it can draw that; the one before it
    /// learns what Spatil takes, as it was.
    fn tell_what_it_takes(&mut self, index: usize, film: Option<Entity>) {
        let window = film
            .filter(|_| self.config.debug.direct_scanout)
            .and_then(|film| self.toplevel_for(film))
            .map(|toplevel| toplevel.wl_surface().clone())
            .filter(|_| self.screen_reach(index).can_ask);
        let Some(slot) = self.outputs.get_mut(index) else { return };
        if slot.straight.window == window {
            return;
        }
        let before = std::mem::replace(&mut slot.straight.window, window.clone());
        if let Some(before) = before.filter(Resource::is_alive) {
            tell(&before, self.wgpu_state.dmabuf_feedback(None));
        }
        if let Some(window) = window {
            tell(&window, self.feedback_of(index));
        }
    }

    fn feedback_of(&self, index: usize) -> Option<DmabufFeedback> {
        let reach = self.screen_reach(index);
        self.wgpu_state.dmabuf_feedback(Some(&|format| reach.takes(format)))
    }

    /// For an app that asks only once its window fills a screen. `surface` is locked while Smithay
    /// asks this, so its window can't be looked up: any surface of that app will do.
    pub(crate) fn feedback_for(&self, surface: &WlSurface) -> Option<DmabufFeedback> {
        let app = surface.client()?;
        let fills = |slot: &OutputSlot| slot.straight.window.as_ref().and_then(Resource::client).is_some_and(|client| client.id() == app.id());
        self.feedback_of(self.outputs.iter().position(fills)?)
    }

    /// The screen that `surface`'s window may go straight to.
    fn filled_by(&self, surface: &WlSurface) -> Option<usize> {
        if self.outputs.iter().all(|slot| slot.straight.window.is_none()) {
            return None;
        }
        let root = self.root_surface(&crate::state::subsurfaces::carrier_of(surface));
        self.outputs.iter().position(|slot| slot.straight.window.as_ref() == Some(&root))
    }

    /// Before a commit of a window that may go straight: it counts once the graphics chip has
    /// drawn its buffer, and the loop doesn't wait for that.
    pub(crate) fn wait_for_the_drawing(&mut self, surface: &WlSurface) {
        if self.filled_by(surface).is_none() {
            return;
        }
        let dmabuf = with_states(surface, |states| match &states.cached_state.get::<SurfaceAttributes>().pending().buffer {
            Some(BufferAssignment::NewBuffer(buffer)) => get_dmabuf(buffer).ok().cloned(),
            _ => None,
        });
        let (Some(dmabuf), Some(client)) = (dmabuf, surface.client()) else { return };
        let Ok((blocker, drawn)) = dmabuf.generate_blocker(Interest::READ) else { return };
        let watched = self.loop_handle.insert_source(drawn, move |_, _, state: &mut SpatilState| {
            let display = state.display_handle.clone();
            state.client_compositor_state(&client).blocker_cleared(state, &display);
            Ok(())
        });
        match watched {
            Ok(_) => add_blocker(surface, blocker),
            Err(err) => tracing::warn!("cannot wait for an app's drawing: {err}"),
        }
    }

    /// What follows a picture that went straight, as it follows a drawn frame.
    pub(crate) fn after_straight(&mut self, index: usize, started: Instant, ticked: Instant) {
        let feedback = self.take_frame_feedback(index);
        if let Some(slot) = self.outputs.get_mut(index) {
            let sample = FrameSample { tick: ticked - started, render_cpu: ticked.elapsed(), gpu_wait: None, fenced: false, total: started.elapsed() };
            slot.frame_stats.record_frame(sample, &self.commit_stats);
            // A vblank says when it is there.
            if self.backend.native() {
                slot.presentation_in_flight.extend(feedback);
            } else {
                self.frame_submitted(index, feedback);
            }
        }
        self.poll_capture();
        self.send_frame_callbacks(index);
    }

    /// Adds to output `index`'s part of `frame_stats`.
    pub(crate) fn report_straight(&self, index: usize, report: &mut serde_json::Value) {
        let Some(slot) = self.outputs.get(index) else { return };
        let straight = &slot.straight;
        report["straight"] = (straight.why.is_none() && straight.on.is_straight()).into();
        report["straight_frames"] = straight.frames.into();
        report["drawn_because"] = straight.why.map(Why::says).into();
        report["made_up"] = self.made_up_report(index);
    }
}

/// Tells every part of `root`'s window that has asked.
fn tell(root: &WlSurface, feedback: Option<DmabufFeedback>) {
    let Some(feedback) = feedback else { return };
    with_surface_tree_downward(
        root,
        (),
        |_, _, _| TraversalAction::DoChildren(()),
        |_, states, _| {
            if let Some(asked) = SurfaceDmabufFeedbackState::from_states(states) {
                asked.set_feedback(&feedback);
            }
        },
        |_, _, _| true,
    );
}

impl crate::renderer::WgpuState {
    /// What apps can be given to draw in. `takes`: first of all what a screen takes as it is.
    pub(crate) fn dmabuf_feedback(&self, takes: Option<&dyn Fn(Format) -> bool>) -> Option<DmabufFeedback> {
        let device = self.main_device_id?;
        let formats = self.dmabuf_formats();
        let builder = DmabufFeedbackBuilder::new(device, formats.clone());
        let builder = match takes {
            // With alpha too: an app that says it is opaque is shown without.
            Some(takes) => {
                let straight = formats.into_iter().filter(|f| takes(Format { code: Fourcc::Xrgb8888, modifier: f.modifier }));
                builder.add_preference_tranche(device, Some(TrancheFlags::Scanout), straight)
            }
            None => builder,
        };
        builder.build().map_err(|err| tracing::warn!("no dmabuf feedback: {err}")).ok()
    }

    pub(crate) fn dmabuf_formats(&self) -> Vec<Format> {
        let codes = [Fourcc::Argb8888, Fourcc::Xrgb8888];
        self.dmabuf_modifiers.iter().flat_map(|modifier| codes.map(|code| Format { code, modifier: *modifier })).collect()
    }
}
