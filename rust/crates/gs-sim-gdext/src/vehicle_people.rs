//! `GSSimVehicleRunOver`: the loop over people on foot in `GSVehicleRunOver.step`, one call a moving vehicle.
//! `GSSimVehicleWalker`: `GSVehicleWalker`'s walks. `GSSimVehiclePilot`: `gs_vehicle_pilot.gd`, one bot pilot. The arithmetic is gs-sim-vehicle's; the scripts are the spec.

use std::collections::HashMap;

use godot::prelude::*;
use gs_sim_math::{Vec3, Xform};
use gs_sim_vehicle::people::{Sweep, Walk};
use gs_sim_vehicle::pilot::{Clear, Pilot};

fn v3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimVehicleRunOver {}

#[godot_api]
impl GSSimVehicleRunOver {
    /// The indices into [param feet] of the people this vehicle runs over now, in order. [param safe] (id to the time
    /// it is safe until) is read and written as the script does: each hit id is safe until `now + cooldown`.
    ///
    /// [param inverse] is the body's inverted world transform, [param middle] the hull's middle in the world and
    /// [param reach] is `(min_speed, radius, height, roof)`.
    #[allow(clippy::too_many_arguments)]
    #[func]
    fn step(
        inverse: Transform3D,
        velocity: Vector3,
        hull: Aabb,
        middle: Vector3,
        ids: PackedInt64Array,
        feet: PackedVector3Array,
        mut safe: VarDictionary,
        now: f64,
        delta: f64,
        cooldown: f64,
        reach: PackedFloat64Array,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimVehicleRunOver.step");
        let mut hits = PackedInt32Array::new();
        let &[min_speed, radius, height, roof] = reach.as_slice() else {
            return hits;
        };
        let sweep = Sweep {
            inverse: Xform {
                rows: inverse.basis.rows.map(v3),
                origin: v3(inverse.origin),
            },
            velocity: v3(velocity),
            hull_position: v3(hull.position),
            hull_size: v3(hull.size),
            middle: v3(middle),
            min_speed,
            radius,
            height,
            roof,
        };
        let ids = ids.as_slice();
        let feet = feet.as_slice();
        sweep.run(delta, feet.iter().map(|&f| v3(f)), |i, foot| {
            let Some(&id) = ids.get(i) else { return };
            let until = safe.get(id).map_or(0.0, |v| v.to::<f64>());
            if now < until || !sweep.driving_at(foot) {
                return;
            }
            safe.set(id, now + cooldown);
            hits.push(i as i32);
        });
        hits
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimVehicleWalker {
    walks: HashMap<i64, Walk>,
}

#[godot_api]
impl GSSimVehicleWalker {
    /// Where [param bot] should walk this tick to get from [param from] to [param to]. [param path] is
    /// `func(from, to)` answering a `PackedVector3Array`, anything else to be asked again soon; invalid for none.
    #[func(gd_self)]
    fn next(
        mut this: Gd<Self>,
        bot: i64,
        from: Vector3,
        to: Vector3,
        delta: f64,
        path: Callable,
    ) -> Vector3 {
        crate::calls::hit("GSSimVehicleWalker.next");
        let search = this
            .bind_mut()
            .walks
            .entry(bot)
            .or_default()
            .tick(v3(to), delta);
        // No borrow is held: the script's path search may call back into this walker.
        let answer = (search && path.is_valid()).then(|| {
            let found = path.call(&[from.to_variant(), to.to_variant()]);
            // By type, as the script's `is`: a conversion would take null for an empty route.
            (found.get_type() == VariantType::PACKED_VECTOR3_ARRAY).then(|| {
                let points: PackedVector3Array = found.to();
                points.as_slice().iter().map(|&p| v3(p)).collect()
            })
        });
        let mut me = this.bind_mut();
        let walk = me.walks.entry(bot).or_default();
        if let Some(points) = answer {
            walk.found(v3(to), points);
        }
        let at = walk.ahead(v3(from), v3(to));
        Vector3::new(at.x, at.y, at.z)
    }

    #[func]
    fn forget(&mut self, bot: i64) {
        crate::calls::hit("GSSimVehicleWalker.forget");
        self.walks.remove(&bot);
    }

    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimVehicleWalker.clear");
        self.walks.clear();
    }
}

fn frame(t: Transform3D) -> Xform {
    Xform {
        rows: t.basis.rows.map(v3),
        origin: v3(t.origin),
    }
}

/// One bot pilot's looks and stick (`GSVehiclePilot`).
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimVehiclePilot {
    pilot: Pilot,
}

#[godot_api]
impl GSSimVehiclePilot {
    #[func]
    fn begin(&mut self, heli: bool, ground: f64) {
        crate::calls::hit("GSSimVehiclePilot.begin");
        self.pilot = Pilot::new(heli, ground);
    }

    /// The ends of the lines to look along: ahead, ahead to the left and right, down and up.
    #[func]
    fn looks(&mut self, at: Transform3D, velocity: Vector3) -> PackedVector3Array {
        crate::calls::hit("GSSimVehiclePilot.looks");
        self.pilot
            .looks(&frame(at), v3(velocity))
            .iter()
            .map(|p| Vector3::new(p.x, p.y, p.z))
            .collect()
    }

    /// The metres clear along each look, infinite where nothing was met.
    #[func]
    fn found(&mut self, clear: PackedFloat64Array) {
        crate::calls::hit("GSSimVehiclePilot.found");
        if let &[ahead, left, right, down, up] = clear.as_slice() {
            self.pilot.clear = Clear {
                ahead,
                left,
                right,
                down,
                up,
            };
        }
    }

    /// This tick's throttle, pitch, roll and yaw, and 1 where a gun along the nose bears.
    #[func]
    fn fly(&mut self, at: Transform3D, to: Vector3, mode: i64, delta: f64) -> PackedFloat64Array {
        crate::calls::hit("GSSimVehiclePilot.fly");
        let s = self.pilot.fly(&frame(at), v3(to), mode, delta);
        let bears = if s.bears { 1.0 } else { 0.0 };
        PackedFloat64Array::from([s.throttle, s.pitch, s.roll, s.yaw, bears])
    }
}
