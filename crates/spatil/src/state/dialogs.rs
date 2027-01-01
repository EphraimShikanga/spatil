//! Dialogs: tethering to a parent window, modal focus and dim.

use cgmath::Vector3;
use hecs::Entity;
use smithay::reexports::wayland_server::Resource;
use smithay::wayland::shell::xdg::ToplevelSurface;

use crate::scene::WORLD_SCALE;
use crate::scene::components::{
    Modal, ModalDim, Spotlight, Spring, Tethered, Transform, Velocity, WaylandSurface,
};
use crate::scene::animation::Tween;
use crate::scene::tether;
use crate::redraw::Next;
use crate::state::SpatilState;
use crate::state::jobs::step_to;
use crate::state::glass::FILLING;

/// Parent chains are cut here; smithay refuses loops, this is a backstop.
const MAX_CHAIN: usize = 16;

impl SpatilState {
    pub fn is_dialog(&self, entity: Entity) -> bool {
        self.world.satisfies::<&Tethered>(entity).unwrap_or(false)
    }

    /// The free window at the top of a dialog chain; the entity itself if it is not a dialog.
    pub fn family_root(&self, entity: Entity) -> Entity {
        let mut root = entity;
        for _ in 0..MAX_CHAIN {
            match self.world.get::<&Tethered>(root).map(|t| t.parent) {
                Ok(parent) => root = parent,
                Err(_) => break,
            }
        }
        root
    }

    /// The deepest modal dialog hanging off `entity`, which keyboard focus aimed at it goes to.
    pub fn modal_dialog_of(&self, entity: Entity) -> Option<Entity> {
        let mut found = None;
        let mut at = entity;
        for _ in 0..MAX_CHAIN {
            let next = self
                .world
                .query::<(&Tethered, &Modal, &WaylandSurface)>()
                .iter()
                .find(|(_, (t, _, s))| t.parent == at && s.visible && !s.closing)
                .map(|(dialog, _)| dialog);
            match next {
                Some(dialog) => {
                    found = Some(dialog);
                    at = dialog;
                }
                None => break,
            }
        }
        found
    }

    /// The client set, changed or cleared its toplevel's parent (directly or via xdg_foreign).
    pub fn tether_to_parent(&mut self, toplevel: &ToplevelSurface) {
        let Some(entity) = self.entity_for_surface(&toplevel.wl_surface().id()) else {
            return;
        };
        let parent = toplevel
            .parent()
            .and_then(|parent| self.entity_for_surface(&parent.id()))
            .filter(|&parent| parent != entity && self.family_root(parent) != entity);
        let current = self.world.get::<&Tethered>(entity).ok().map(|t| t.parent);
        match (current, parent) {
            (Some(_), None) => self.detach_dialog(entity),
            (None, None) => {}
            (Some(old), Some(new)) if old == new => {}
            (Some(_), Some(new)) => {
                if let Ok(mut tethered) = self.world.get::<&mut Tethered>(entity) {
                    tethered.parent = new;
                    tethered.spot = (0.0, 0.0);
                }
            }
            (None, Some(new)) => self.become_dialog(entity, new, toplevel),
        }
    }

    fn become_dialog(&mut self, entity: Entity, parent: Entity, toplevel: &ToplevelSurface) {
        self.leave_glass(entity);
        self.villages.close(entity);
        let _ = self.world.remove::<(Velocity, Spring, Spotlight)>(entity);
        let mapped = self.world.get::<&WaylandSurface>(entity).is_ok_and(|s| s.committed_at.is_some());
        let tween_running = self.world.remove_one::<Tween>(entity).is_ok();
        let _ = self.world.insert_one(
            entity,
            Tethered {
                parent,
                spot: (0.0, 0.0),
                level: 1,
                velocity: Vector3::new(0.0, 0.0, 0.0),
                grow: 1.0,
                grow_velocity: 0.0,
            },
        );
        if tween_running && self.config.animation.enabled {
            tether::rise_start(&mut self.world, entity);
        }
        // Not drawn yet: let the dialog open at its own size, not a window's. Sent outright:
        // smithay compares with the last acked state, still size-less here.
        toplevel.with_pending_state(|state| {
            for filling in FILLING {
                state.states.unset(filling);
            }
            if !mapped {
                state.size = None;
            }
        });
        if !mapped {
            crate::handlers::xdg_shell::answer(toplevel);
        }
    }

    /// Back to a free window, in the free place nearest to where it is.
    pub fn detach_dialog(&mut self, entity: Entity) {
        if self.world.remove_one::<Tethered>(entity).is_err() {
            return;
        }
        let size = self.world.get::<&WaylandSurface>(entity).map(|s| s.size).unwrap_or((0, 0));
        if let Ok(transform) = self.world.query_one_mut::<&mut Transform>(entity) {
            transform.opacity = 1.0;
            if size.0 > 0 && size.1 > 0 {
                transform.scale = Vector3::new(size.0 as f32 / WORLD_SCALE, size.1 as f32 / WORLD_SCALE, 1.0);
            }
        }
        let Ok(at) = self.world.get::<&Transform>(entity).map(|t| t.translation) else {
            return;
        };
        self.settle_near(entity, at);
        self.go_home(entity, self.config.animation.open_ms);
    }

    /// `closing`'s dialogs move up to its own parent from where they are, or go free.
    pub fn release_dialogs_of(&mut self, closing: Entity) {
        let grandparent = self.world.get::<&Tethered>(closing).ok().map(|t| t.parent);
        let dialogs: Vec<Entity> = self
            .world
            .query::<&Tethered>()
            .iter()
            .filter(|(_, t)| t.parent == closing)
            .map(|(dialog, _)| dialog)
            .collect();
        for dialog in dialogs {
            // On its way out already: a place of its own would end that and leave it there for good.
            if self.world.get::<&WaylandSurface>(dialog).is_ok_and(|s| s.closing) {
                let _ = self.world.remove_one::<Tethered>(dialog);
                continue;
            }
            let spot = grandparent.and_then(|g| tether::spot_now(&self.world, dialog, g));
            match (grandparent, spot) {
                (Some(grandparent), Some(spot)) => {
                    if let Ok(mut tethered) = self.world.get::<&mut Tethered>(dialog) {
                        tethered.parent = grandparent;
                        tethered.spot = spot;
                    }
                }
                _ => self.detach_dialog(dialog),
            }
        }
    }

    /// A dialog let go after a drag or resize stays where it was put, relative to its parent.
    pub fn repin_dialog(&mut self, entity: Entity) {
        let Some(parent) = self.world.get::<&Tethered>(entity).ok().map(|t| t.parent) else {
            return;
        };
        let Some(spot) = tether::spot_now(&self.world, entity, parent) else {
            return;
        };
        let _ = self.world.remove::<(Velocity, Spring)>(entity);
        if let Ok(mut tethered) = self.world.get::<&mut Tethered>(entity) {
            tethered.spot = spot;
            tethered.velocity = Vector3::new(0.0, 0.0, 0.0);
        }
    }

    pub fn set_dialog_modal(&mut self, toplevel: &ToplevelSurface, modal: bool) {
        let Some(entity) = self.entity_for_surface(&toplevel.wl_surface().id()) else {
            return;
        };
        if !modal {
            let _ = self.world.remove_one::<Modal>(entity);
            return;
        }
        let _ = self.world.insert_one(entity, Modal);
        let parent = self.world.get::<&Tethered>(entity).ok().map(|t| t.parent);
        if parent.is_some() && parent == self.focused_window() {
            self.focus_entity(entity);
        }
    }

    /// The window (dialog or not) holding keyboard focus.
    pub fn focused_window(&self) -> Option<Entity> {
        let focused = self.wgpu_state.focused_surface.as_ref()?;
        self.world
            .query::<&WaylandSurface>()
            .iter()
            .find(|(_, s)| &s.id == focused && !s.closing)
            .map(|(entity, _)| entity)
    }

    /// A press on a window with a modal dialog: the dialog takes focus and jumps toward the
    /// viewer, so the user sees where the answer is needed.
    pub fn modal_redirect(&mut self, window: Entity) -> Option<Entity> {
        let dialog = self.modal_dialog_of(window)?;
        if self.config.animation.enabled {
            tether::nudge(&mut self.world, dialog);
        }
        Some(dialog)
    }

    pub fn tick_dialogs(&mut self, dt_ms: f32) -> Next {
        self.drop_orphaned_dialogs();
        let stiffness = self.config.animation.tether_stiffness;
        let stiffness = (!self.config.reduced_motion() && stiffness > 0.0).then_some(stiffness);
        let mut held: Vec<Entity> = self.drag.as_ref().and_then(|d| d.window()).into_iter().collect();
        held.extend(self.resize.as_ref().filter(|r| !r.released).map(|r| r.entity));
        let follows = tether::tether_dialogs(&mut self.world, dt_ms, stiffness, &held);
        Next::moving(self.tick_modal_dims(dt_ms) || follows)
    }

    fn drop_orphaned_dialogs(&mut self) {
        let orphans: Vec<Entity> = self
            .world
            .query::<&Tethered>()
            .iter()
            .filter(|(_, t)| {
                self.world
                    .get::<&WaylandSurface>(t.parent)
                    .map_or(true, |s| s.closing)
            })
            .map(|(entity, _)| entity)
            .collect();
        for entity in orphans {
            self.detach_dialog(entity);
        }
    }

    /// True: one still gets darker or lighter.
    fn tick_modal_dims(&mut self, dt_ms: f32) -> bool {
        let wanted: Vec<Entity> = self
            .world
            .query::<(&Tethered, &Modal, &WaylandSurface)>()
            .iter()
            .filter(|(_, (_, _, s))| s.visible && !s.closing)
            .map(|(_, (t, _, _))| t.parent)
            .collect();
        let mut dimmed: Vec<Entity> = self.world.query::<&ModalDim>().iter().map(|(e, _)| e).collect();
        for &parent in &wanted {
            if !dimmed.contains(&parent) {
                let _ = self.world.insert_one(parent, ModalDim(0.0));
                dimmed.push(parent);
            }
        }
        let step = if self.config.animation.enabled {
            dt_ms / self.config.animation.open_ms.max(1.0)
        } else {
            1.0
        };
        let mut changes = false;
        for entity in dimmed {
            let target = if wanted.contains(&entity) { 1.0 } else { 0.0 };
            let Ok(mut dim) = self.world.get::<&mut ModalDim>(entity) else {
                continue;
            };
            changes |= step_to(&mut dim.0, target, step);
            let gone = dim.0 <= 0.0 && target == 0.0;
            drop(dim);
            if gone {
                let _ = self.world.remove_one::<ModalDim>(entity);
            }
        }
        changes
    }
}
