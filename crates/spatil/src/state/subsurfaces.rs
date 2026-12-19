//! Subsurfaces as quads of their own: in their window's plane, or in the HUD under a layer.
use std::sync::atomic::{AtomicBool, Ordering};

use hecs::Entity;
use smithay::desktop::{WindowSurfaceType, layer_map_for_output};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::compositor::{
    BufferAssignment, SUBSURFACE_ROLE, SubsurfaceCachedState, SurfaceAttributes, SurfaceData, TraversalAction,
    get_parent, get_role, with_states, with_surface_tree_upward,
};

use crate::scene::components::{POPUP_WINDOW_ID, Popup, Sublayer, Transform, WaylandSurface};
use crate::state::SpatilState;

/// Set by a subsurface's commit, taken once a commit applies its state.
struct Pending(AtomicBool);

/// One surface of a tree, in draw order.
pub struct Layered {
    pub surface: WlSurface,
    /// Top-left, in the tree root's surface pixels.
    pub offset: (i32, i32),
    /// Draw order relative to the tree root, which is 0.
    pub place: i32,
    pub mapped: bool,
    /// Committed since it was last uploaded, and that commit has now been applied.
    pub fresh: bool,
}

enum Host {
    /// Posed in this window's plane, from `base` in its buffer pixels, at popup `level`.
    Window { root: Entity, base: (i32, i32), level: u32 },
    /// Drawn by the HUD layout, which walks the tree itself.
    Hud,
}

pub fn is_subsurface(surface: &WlSurface) -> bool {
    get_role(surface) == Some(SUBSURFACE_ROLE)
}

/// The first ancestor that is not a subsurface: the toplevel, popup or layer it belongs to.
pub fn carrier_of(surface: &WlSurface) -> WlSurface {
    let mut current = surface.clone();
    while is_subsurface(&current) {
        match get_parent(&current) {
            Some(parent) => current = parent,
            None => break,
        }
    }
    current
}

pub fn note_subsurface_commit(surface: &WlSurface) {
    with_states(surface, |states| {
        states.data_map.insert_if_missing_threadsafe(|| Pending(AtomicBool::new(false)));
        if let Some(pending) = states.data_map.get::<Pending>() {
            pending.0.store(true, Ordering::Release);
        }
    });
}

fn has_buffer(states: &SurfaceData) -> bool {
    matches!(
        states.cached_state.get::<SurfaceAttributes>().current().buffer,
        Some(BufferAssignment::NewBuffer(_))
    )
}

/// `root`'s surface tree bottom to top. `applied` is the surface whose commit just applied
/// state; the pending marks of its subtree are taken.
pub fn surface_stack(root: &WlSurface, applied: Option<&WlSurface>) -> Vec<Layered> {
    // Carried from parent to child: the parent's offset, whether it is mapped, and whether
    // it sits inside the applied subtree.
    type Fold = ((i32, i32), bool, bool);
    let own = |surface: &WlSurface, states: &SurfaceData, &(origin, mapped, inside): &Fold| -> Fold {
        let location = if surface != root && states.role == Some(SUBSURFACE_ROLE) {
            let location = states.cached_state.get::<SubsurfaceCachedState>().current().location;
            (location.x, location.y)
        } else {
            (0, 0)
        };
        (
            (origin.0 + location.0, origin.1 + location.1),
            mapped && has_buffer(states),
            inside || applied.is_some_and(|a| a == surface),
        )
    };
    let mut stack = Vec::new();
    let mut root_index = 0;
    with_surface_tree_upward(
        root,
        ((0, 0), true, false),
        |surface, states, fold| TraversalAction::DoChildren(own(surface, states, fold)),
        |surface, states, fold| {
            let (offset, mapped, inside) = own(surface, states, fold);
            let fresh = inside
                && states
                    .data_map
                    .get::<Pending>()
                    .is_some_and(|pending| pending.0.swap(false, Ordering::AcqRel));
            if surface == root {
                root_index = stack.len();
            }
            stack.push(Layered { surface: surface.clone(), offset, place: 0, mapped, fresh });
        },
        |_, _, _| true,
    );
    for (index, layered) in stack.iter_mut().enumerate() {
        layered.place = index as i32 - root_index as i32;
    }
    stack
}

impl SpatilState {
    /// After `applied`'s commit made state current somewhere in `carrier`'s tree: every
    /// subsurface's quad follows its tree, and the ones that committed upload their buffers.
    pub fn apply_subsurfaces(&mut self, carrier: &WlSurface, applied: &WlSurface) {
        let Some(host) = self.subsurface_host(carrier) else {
            return;
        };
        let carrier_id = carrier.id();
        let mut kept = Vec::new();
        for layered in surface_stack(carrier, Some(applied)) {
            if layered.place == 0 {
                continue;
            }
            let id = layered.surface.id();
            if !layered.mapped {
                self.despawn_subsurface(&id);
                continue;
            }
            kept.push(id.clone());
            let new = match &host {
                Host::Window { root, base, level } => {
                    let offset = (base.0 + layered.offset.0, base.1 + layered.offset.1);
                    let sub = Sublayer { carrier: carrier_id.clone(), level: *level, place: layered.place };
                    self.place_subsurface(&layered.surface, *root, offset, sub)
                }
                Host::Hud => !self.wgpu_state.quads.iter().any(|(qid, _)| *qid == id),
            };
            if new || layered.fresh {
                self.import_surface_buffer(&layered.surface, &id);
            }
        }
        let gone: Vec<ObjectId> = self
            .world
            .query::<(&Popup, &WaylandSurface)>()
            .iter()
            .filter(|(_, (popup, surface))| {
                popup.sub.as_ref().is_some_and(|sub| sub.carrier == carrier_id) && !kept.contains(&surface.id)
            })
            .map(|(_, (_, surface))| surface.id.clone())
            .collect();
        for id in gone {
            self.despawn_subsurface(&id);
        }
    }

    fn subsurface_host(&self, carrier: &WlSurface) -> Option<Host> {
        if let Some(entity) = self.entity_for_surface(&carrier.id()) {
            return Some(match self.world.get::<&Popup>(entity) {
                Ok(popup) => Host::Window { root: popup.root, base: popup.offset, level: popup.depth + 1 },
                Err(_) => Host::Window { root: entity, base: (0, 0), level: 0 },
            });
        }
        let on_layer = self.primary_output().is_some_and(|output| {
            layer_map_for_output(&output).layer_for_surface(carrier, WindowSurfaceType::TOPLEVEL).is_some()
        });
        // A popup with no scene entity hangs from a layer surface.
        (on_layer || self.popups.find_popup(carrier).is_some()).then_some(Host::Hud)
    }

    /// Updates the subsurface's entity, or spawns one; true when it is new.
    fn place_subsurface(&mut self, surface: &WlSurface, root: Entity, offset: (i32, i32), sub: Sublayer) -> bool {
        let id = surface.id();
        for (_, (popup, wayland)) in self.world.query_mut::<(&mut Popup, &WaylandSurface)>() {
            if wayland.id == id && popup.sub.is_some() {
                popup.root = root;
                popup.offset = offset;
                popup.sub = Some(sub);
                return false;
            }
        }
        self.world.spawn((
            Transform::default(),
            WaylandSurface::new(surface.clone(), POPUP_WINDOW_ID),
            Popup { root, depth: 0, offset, sub: Some(sub) },
        ));
        true
    }

    pub fn despawn_subsurface(&mut self, id: &ObjectId) {
        let doomed: Vec<Entity> = self
            .world
            .query::<(&Popup, &WaylandSurface)>()
            .iter()
            .filter(|(_, (popup, surface))| popup.sub.is_some() && surface.id == *id)
            .map(|(entity, _)| entity)
            .collect();
        for entity in doomed {
            let _ = self.world.despawn(entity);
        }
        self.wgpu_state.remove_texture(id);
    }

    pub fn despawn_subsurfaces_on(&mut self, carrier: &ObjectId) {
        let doomed: Vec<ObjectId> = self
            .world
            .query::<(&Popup, &WaylandSurface)>()
            .iter()
            .filter(|(_, (popup, _))| popup.sub.as_ref().is_some_and(|sub| sub.carrier == *carrier))
            .map(|(_, (_, surface))| surface.id.clone())
            .collect();
        for id in doomed {
            self.despawn_subsurface(&id);
        }
    }
}
