//! The wall probe of one held gun: `_probe_wall` and `_cast_wall` of fc-weapons' `aw_world_model_carry.gd`, asked by
//! [`crate::world_settled`] and [`crate::world_awake`] without the script. Presentation only: it never feeds the
//! simulation.

use crate::gun_wall::{Stops, Tools};
use crate::world_hold::{gv, v3, xf};
use crate::world_settled::node;
use godot::prelude::*;
use gs_sim_math::{Vec3 as V3, maxf, minf};

/// `WALL_ARM`, `WALL_MARGIN`, `WALL_STILL_SECONDS` and `CARRY_WALL_DRAW` of `aw_world_model_carry.gd`.
const ARM: f64 = 0.45;
const MARGIN: f64 = 0.04;
const STILL: f64 = 0.5;
const DRAW: f64 = 0.15;
/// Characters a ray goes through before it gives up.
const HOPS: usize = 6;

pub(crate) struct Probe {
    /// Whose facing the ray follows.
    facing: InstanceId,
    stops: Stops,
    max_pull: f64,
    /// In the weapon's space.
    muzzle: V3,
    from: V3,
    forward: V3,
    last: f64,
    still: f64,
    /// How much of the pull the holder has already moved back by: capped on a carry, all of it for a free gun.
    pub draw: f64,
}

impl Probe {
    pub fn new(
        facing: &Gd<Node3D>,
        carrier: Rid,
        mask: i64,
        max_pull: f64,
        muzzle: Vector3,
    ) -> Self {
        let mut exclude = Array::new();
        if carrier.is_valid() {
            exclude.push(carrier);
        }
        Self {
            facing: facing.instance_id(),
            stops: Stops {
                mask: mask as u32,
                ignore_characters: true,
                exclude,
            },
            max_pull,
            muzzle: v3(muzzle),
            from: V3::default(),
            forward: V3::default(),
            last: 0.0,
            still: f64::INFINITY,
            draw: DRAW,
        }
    }

    /// The pull a wall asks for, `clock` seconds after the last question; `None` when a node is gone, for the script.
    pub fn ask(
        &mut self,
        tools: &mut Option<Tools>,
        holder: InstanceId,
        weapon: InstanceId,
        clock: f64,
        carry_wall: f64,
    ) -> Option<f64> {
        self.still += clock;
        let (facing, holder, weapon) = (
            node::<Node3D>(self.facing)?,
            node::<Node3D>(holder)?,
            node::<Node3D>(weapon)?,
        );
        if !facing.is_inside_tree() || !holder.is_inside_tree() || !weapon.is_inside_tree() {
            return None;
        }
        let Some(mut space) = holder
            .get_world_3d()
            .and_then(|world| world.get_direct_space_state())
        else {
            return Some(0.0);
        };
        let basis = xf(facing.get_global_transform());
        let mut forward = -V3::new(basis.rows[0].z, basis.rows[1].z, basis.rows[2].z);
        forward.y = 0.0;
        if f64::from(forward.length_squared()) < 0.0001 {
            return Some(0.0);
        }
        forward = forward.normalized();
        let grip = v3(holder.get_global_transform().origin);
        let from = grip + forward.scale(minf(carry_wall, self.draw)) - forward.scale(ARM);
        if from == self.from && forward == self.forward && self.still < STILL {
            return Some(self.last);
        }
        let muzzle = v3(weapon.get_global_transform() * gv(self.muzzle));
        let length = f64::from(grip.distance_to(muzzle));
        let reach = ARM + length + MARGIN;
        let tools = tools.get_or_insert_with(Tools::new);
        tools.aim(&self.stops, from);
        let hit = tools.cast(&mut space, &self.stops, from + forward.scale(reach), HOPS);
        self.from = from;
        self.forward = forward;
        self.still = 0.0;
        self.last = hit.map_or(0.0, |hit| {
            let depth = reach - f64::from(from.distance_to(hit.at));
            if depth.is_finite() {
                depth.clamp(0.0, maxf(self.max_pull, 0.0))
            } else {
                0.0
            }
        });
        Some(self.last)
    }
}
