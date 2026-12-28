//! Windows give way a little when one joins or leaves beside them, and settle again.

use cgmath::{InnerSpace, Vector3, Zero};
use hecs::Entity;
use spatil_world::placing::WIDTH;
use spatil_world::spring::critical_spring_step;
use spatil_world::village::{Stand, Villages, apart};

use crate::scene::components::Give;
use crate::state::SpatilState;

const STIFFNESS: f32 = 300.0;
/// Units per second they set off with: about 0.05 units at the furthest.
const PUSH: f32 = 2.4;
/// Only the windows this near give way, in radii.
const BESIDE: f32 = 1.5 * WIDTH;

impl SpatilState {
    /// The windows beside `spot` move out of the way of `held`, or back in after it.
    pub(crate) fn give_way(&mut self, villages: &Villages<Entity>, held: Entity, spot: &Stand, out: bool) {
        if !self.config.animation.enabled {
            return;
        }
        let village = villages.address_of(held).map(|a| a.village);
        let layout = self.layout();
        let middle = layout.stand(spot).foot;
        for (window, address) in villages.windows().iter().filter(|(w, a)| *w != held && village.is_none_or(|v| v == a.village)) {
            let Some(square) = villages.square_of(*address).filter(|_| address.floor == spot.floor) else { continue };
            if apart(square.spot(*address), spot.at) > BESIDE {
                continue;
            }
            let way = layout.site(&square, *address).foot - middle;
            if way.magnitude() < 1e-3 {
                continue;
            }
            let velocity = way.normalize() * if out { PUSH } else { -PUSH };
            let _ = self.world.insert_one(*window, Give { offset: Vector3::zero(), velocity });
        }
    }

    pub(crate) fn tick_giving(&mut self, dt_ms: f32) {
        let mut settled = Vec::new();
        for (entity, give) in self.world.query_mut::<&mut Give>() {
            (give.offset, give.velocity) = critical_spring_step(give.offset, give.velocity, Vector3::zero(), STIFFNESS, dt_ms / 1000.0);
            if give.offset.magnitude() < 1e-4 && give.velocity.magnitude() < 1e-3 {
                settled.push(entity);
            }
        }
        for entity in settled {
            let _ = self.world.remove_one::<Give>(entity);
        }
    }
}
