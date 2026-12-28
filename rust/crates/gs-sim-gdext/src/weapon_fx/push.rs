//! `GSSimViewPush`: the wall push of a drawn first-person gun, one call a frame. It probes the wall ahead of the muzzle,
//! steps the spring that holds the gun off it and moves the drawn gun by the answer. The spring's fields stay the
//! script's (`AwWallSlam`): they go in and come back as one row.

use godot::classes::{Node3D, RefCounted};
use godot::prelude::*;
use gs_sim_arms::wall_spring::{Give, Push, Spring};
use gs_sim_math::maxf;

use crate::gun_wall::{Stops, Tools, number, numbers};
use crate::names::{held, names, read};
use crate::world_hold::{gt, v3, xf};

names!(PushNames {
    animated = "_animated",
    aim_node = "_aim_node",
    holder = "_holder",
    wall_mask,
    wall_ignore_characters,
});

thread_local! {
    static KEYS: PushNames = PushNames::default();
}

/// A muzzle nearer to the eye than this (metres) has no direction to probe.
const LEAST_REACH: f64 = 0.01;
/// The least view scale a reach and a spread are divided by.
const LEAST_SCALE: f64 = 0.1;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimViewPush {
    tools: Option<Tools>,
}

#[godot_api]
impl GSSimViewPush {
    /// One frame. `state` is the spring's row, `row` the weapon's wall numbers by name, `pose` `[looks for a wall,
    /// view scale, retract scale, tilt scale, aim, lens share, speed, sideways speed, delta]` and `muzzle` the
    /// muzzle's world place. Returns the spring's new row, empty when one given is short.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn advance(
        &mut self,
        view: Gd<Node3D>,
        state: PackedFloat64Array,
        row: VarDictionary,
        pose: PackedFloat64Array,
        muzzle: Vector3,
        exclude: Array<Rid>,
        bound: bool,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimViewPush.advance");
        let &[looks, scale, retract, tilt, aim, lens, speed, strafe, delta] = pose.as_slice()
        else {
            return PackedFloat64Array::new();
        };
        let Some(mut spring) = Spring::read(state.as_slice()) else {
            return PackedFloat64Array::new();
        };
        KEYS.with(|k| {
            let mut hit = [0.0f64; 8];
            let mut eye = Transform3D::IDENTITY;
            let mut to_muzzle = Vector3::ZERO;
            let mut seen = false;
            if looks != 0.0
                && let Some(mut space) = view
                    .get_world_3d()
                    .and_then(|world| world.get_direct_space_state())
            {
                eye = view
                    .get_parent()
                    .and_then(|parent| parent.try_cast::<Node3D>().ok())
                    .map_or_else(
                        || view.get_global_transform(),
                        |parent| parent.get_global_transform(),
                    );
                to_muzzle = muzzle - eye.origin;
                let far = f64::from(to_muzzle.length());
                if far > LEAST_REACH {
                    let scale = maxf(scale, LEAST_SCALE);
                    let stops = Stops {
                        mask: read::<i64>(&view, &k.wall_mask) as u32,
                        ignore_characters: read(&view, &k.wall_ignore_characters),
                        exclude,
                    };
                    hit = self.tools.get_or_insert_with(Tools::new).probed(
                        &mut space,
                        &stops,
                        &xf(eye),
                        far / scale * maxf(number(&row, "reach"), 0.0),
                        v3(to_muzzle / far as f32),
                        &numbers(&row),
                        number(&row, "spread") / scale,
                        bound,
                    );
                    seen = true;
                }
            }
            let impulse = number(&row, "impulse");
            let push = Push {
                seen,
                speed,
                strafe,
                impulse,
                cap: number(&row, "max"),
                lean: number(&row, "lean"),
                stiffness: number(&row, "stiffness"),
                damping: number(&row, "damping"),
                lean_rate: number(&row, "lean_rate"),
                delta,
            };
            spring.settle(&hit, &xf(eye), v3(to_muzzle), &push);
            if spring.amount > 0.0
                && let Some(mut gun) = held::<Node3D>(&view, &k.animated)
            {
                let give = Give {
                    retract,
                    tilt,
                    push: number(&row, "push"),
                    nudge: number(&row, "nudge"),
                    guard: aim,
                    impulse,
                    lens_share: lens,
                };
                let at = gun.get_transform();
                let grip = match (
                    held::<Node3D>(&view, &k.aim_node),
                    held::<Node3D>(&view, &k.holder),
                ) {
                    (Some(aim_node), Some(holder)) => {
                        (at * aim_node.get_transform() * holder.get_transform()).origin
                    }
                    _ => at.origin,
                };
                gun.set_transform(gt(spring.carry(&give, &xf(at), v3(grip))));
            }
            PackedFloat64Array::from(spring.write())
        })
    }
}
