//! `GSPropCarry`: a standing player's weight on the prop under them, and how far it carries them.

use godot::builtin::AnyDictionary;
use godot::classes::{Node, ProjectSettings, RigidBody3D};
use godot::prelude::*;

use super::bodies::{Obj, flag};
use super::toys;
use crate::game_frame::{float, num, obj};
use crate::gs_props::{body, prop_of};
use crate::stock::Stock;

const PROP_UNDER: u32 = 1;
const VELOCITY_AT: u32 = 1 << 1;
const STAND: u32 = 1 << 2;

static CARRY: Stock = Stock::new("gs_prop_carry.gd", &["prop_under", "velocity_at", "stand"]);
static SPAWNER: Stock = Stock::new("gs_prop_spawner.gd", &["prop_for_node"]);

fn rideable(prop: &Obj) -> bool {
    obj(prop, "def").is_some_and(|def| flag(&def, "rideable"))
}

fn loose(prop: &Obj) -> Option<Gd<RigidBody3D>> {
    body(prop).filter(|body| !body.is_freeze_enabled())
}

/// The rideable prop the collider `ground` belongs to: a hit collider may be a child of the prop's own root.
fn stock_prop_under(carry: &Obj, ground: i64) -> Option<Obj> {
    let spawner = obj(carry, "_spawner")?;
    let node = toys::instance(ground)?.try_cast::<Node>().ok()?;
    let id = if SPAWNER.own(&spawner) != 0 {
        let prop = spawner
            .clone()
            .call("prop_for_node", vslice![node])
            .try_to::<Obj>()
            .ok()?;
        prop.get("instance_id").try_to::<i64>().ok()?
    } else {
        let props = spawner.get("_props").try_to::<AnyDictionary>().ok()?;
        let mut walk = Some(node);
        loop {
            let at = walk?;
            let id = at.instance_id().to_i64();
            if props.contains_key(id) {
                break id;
            }
            walk = at.get_parent();
        }
    };
    prop_of(&spawner, id).filter(rideable)
}

fn under(carry: &mut Obj, ground: i64) -> Option<Gd<RigidBody3D>> {
    let prop = if CARRY.own(carry) & PROP_UNDER != 0 {
        carry
            .call("prop_under", vslice![ground])
            .try_to::<Obj>()
            .ok()?
    } else {
        stock_prop_under(carry, ground)?
    };
    loose(&prop)
}

/// Its turning included: a crate that spins moves whoever stands on its edge faster than its centre.
#[allow(clippy::cast_possible_truncation)] // a Vector3's width
fn speed_at(carry: &Obj, body: &Gd<RigidBody3D>, point: Vector3) -> Vector3 {
    let lever = point - body.get_global_position();
    let velocity = body.get_linear_velocity() + body.get_angular_velocity().cross(lever);
    let most = num(carry, "max_carry_speed") as f32;
    if velocity.length() > most {
        return velocity.normalized_or_zero() * most;
    }
    velocity
}

/// At the contact point rather than centrally, which is what makes a crate tip when somebody stands on its edge.
#[allow(clippy::cast_possible_truncation)] // a Vector3's width
fn press(carry: &Obj, body: &mut Gd<RigidBody3D>, point: Vector3, mass: f64, delta: f64) {
    if mass <= 0.0 || delta <= 0.0 {
        return;
    }
    let gravity = float(&ProjectSettings::singleton().get_setting("physics/3d/default_gravity"));
    let weight = mass * gravity * num(carry, "weight_scale") * delta;
    let lever = point - body.get_global_position();
    body.apply_impulse_ex(Vector3::DOWN * weight as f32)
        .position(lever)
        .done();
}

/// `GSSimPropRide`: the rules of `GSPropCarry`. The script's methods of the same names are one call here each.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPropRide {}

#[godot_api]
impl GSSimPropRide {
    #[func]
    fn prop_under(&self, carry: Obj, ground: i64) -> Option<Obj> {
        crate::calls::hit("GSSimPropRide.prop_under");
        stock_prop_under(&carry, ground)
    }

    #[func]
    fn velocity_at(&self, mut carry: Obj, ground: i64, point: Vector3) -> Vector3 {
        crate::calls::hit("GSSimPropRide.velocity_at");
        under(&mut carry, ground).map_or(Vector3::ZERO, |body| speed_at(&carry, &body, point))
    }

    #[func]
    fn stand(&self, mut carry: Obj, ground: i64, point: Vector3, mass: f64, delta: f64) {
        crate::calls::hit("GSSimPropRide.stand");
        if let Some(mut body) = under(&mut carry, ground) {
            press(&carry, &mut body, point, mass, delta);
        }
    }

    /// The weight, then how far the prop or the roundabout under them moves them this tick.
    #[func]
    #[allow(clippy::cast_possible_truncation)] // a Vector3's width
    fn ride(&self, mut carry: Obj, ground: i64, point: Vector3, mass: f64, delta: f64) -> Vector3 {
        crate::calls::hit("GSSimPropRide.ride");
        if delta <= 0.0 {
            return Vector3::ZERO;
        }
        let own = CARRY.own(&carry);
        let mut body = under(&mut carry, ground);
        if own & STAND != 0 {
            carry.call("stand", vslice![ground, point, mass, delta]);
        } else if let Some(body) = body.as_mut() {
            press(&carry, body, point, mass, delta);
        }
        let velocity = if own & VELOCITY_AT != 0 {
            carry
                .call("velocity_at", vslice![ground, point])
                .try_to()
                .unwrap_or(Vector3::ZERO)
        } else {
            body.map_or(Vector3::ZERO, |body| speed_at(&carry, &body, point))
        };
        let lift = velocity * delta as f32;
        if lift != Vector3::ZERO {
            return lift;
        }
        obj(&carry, "toys")
            .and_then(|mut box_of| {
                toys::carry_for(&mut box_of, point, delta, ground)
                    .get("offset")?
                    .try_to()
                    .ok()
            })
            .unwrap_or(lift)
    }

    #[func]
    fn push(&self, carry: Obj, id: i64, at: Vector3, impulse: Vector3) -> bool {
        crate::calls::hit("GSSimPropRide.push");
        let body = obj(&carry, "_spawner")
            .and_then(|spawner| prop_of(&spawner, id))
            .filter(rideable)
            .and_then(|prop| loose(&prop));
        let Some(mut body) = body else {
            return false;
        };
        let lever = at - body.get_global_position();
        body.apply_impulse_ex(impulse).position(lever).done();
        true
    }
}
