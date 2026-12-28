//! The per-tick bookkeeping of the first-person motor's scripts (`GSSimFpsSettle`).

use godot::prelude::*;

/// `GSFpsState.Mode.GROUND` and `AIR`.
const GROUND: i64 = 0;
const AIR: i64 = 1;
/// `GSFpsStateColumns.CLOCKS` and the number of clock columns.
const CLOCKS: usize = 14;
const CLOCK_COUNT: usize = 13;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFpsSettle {}

#[godot_api]
impl GSSimFpsSettle {
    /// `GSFpsMotor._settle_surface`: the surface under the ground just found, through the motor's
    /// own (overridable) `_surface_id_for` and `_resolve_surface`; one that cannot be stood on is
    /// refused by the body and the state goes airborne.
    #[func]
    fn settle_surface(&self, mut motor: Gd<Object>, mut state: Gd<Object>) {
        crate::calls::hit("GSSimFpsSettle.settle_surface");
        if motor.get("surfaces").is_nil() {
            return;
        }
        let none = StringName::default();
        let grounded = state.get("mode").try_to::<i64>().ok() == Some(GROUND);
        let surface = if grounded {
            motor.call("_surface_id_for", &[state.get("ground_id")])
        } else {
            none.to_variant()
        };
        state.set("surface", &surface);
        motor.call("_resolve_surface", &[state.to_variant()]);
        let named = state
            .get("surface")
            .try_to::<StringName>()
            .is_ok_and(|s| s != none);
        let standable = motor
            .get("_surface")
            .try_to::<Gd<Object>>()
            .is_ok_and(|s| s.get("standable").booleanize());
        if named && !standable {
            if let Ok(mut body) = motor.get("body").try_to::<Gd<Object>>() {
                body.call(
                    "refuse_ground",
                    &[state.get("ground_id"), true.to_variant()],
                );
            }
            state.set("mode", &AIR.to_variant());
            state.set("ground_normal", &Vector3::UP.to_variant());
            state.set("ground_id", &0i64.to_variant());
            state.set("surface", &none.to_variant());
            motor.call("_resolve_surface", &[state.to_variant()]);
            motor.set("_rest_valid", &false.to_variant());
        }
        motor.set("_rest_surface", &state.get("surface"));
    }

    /// `GSFpsMotor.categorise_ground`: the body's native tick at the state's own spot, applied
    /// and its ground surface settled through the motor's methods.
    #[func]
    fn categorise(&self, mut motor: Gd<Object>, state: Gd<Object>) {
        crate::calls::hit("GSSimFpsSettle.categorise");
        /// `GSFpsState.Mode.NOCLIP`.
        const NOCLIP: i64 = 2;
        let int = |name: &str| state.get(name).try_to::<i64>().unwrap_or_default();
        let mode = int("mode");
        if mode == NOCLIP {
            return;
        }
        motor.set("_rest_valid", &false.to_variant());
        let tun = motor.call("_native_tun_now", &[]);
        if tun
            .try_to::<PackedFloat64Array>()
            .is_ok_and(|t| t.is_empty())
        {
            return;
        }
        let v3 = |name: &str| state.get(name).try_to::<Vector3>().unwrap_or_default();
        let (p, v, n) = (v3("position"), v3("velocity"), v3("ground_normal"));
        let id = int("ground_id");
        let height = motor.call("_height", &[state.to_variant()]);
        let row = PackedFloat64Array::from(
            &[
                p.x as f64,
                p.y as f64,
                p.z as f64,
                v.x as f64,
                v.y as f64,
                v.z as f64,
                n.x as f64,
                n.y as f64,
                n.z as f64,
                mode as f64,
                (id & 0xffff_ffff) as f64,
                (id >> 32) as f64,
                height.try_to::<f64>().unwrap_or_default(),
                0.0,
                0.0,
                0.0,
                0.0,
            ][..],
        );
        let Ok(mut body) = motor.get("body").try_to::<Gd<Object>>() else {
            return;
        };
        let r = body.call("native_tick", &[0i64.to_variant(), row.to_variant(), tun]);
        if r.try_to::<PackedFloat64Array>()
            .is_ok_and(|r| r.len() >= 23)
        {
            motor.call("_native_tick_apply", &[state.to_variant(), r]);
            motor.call("_settle_surface", &[state.to_variant()]);
        }
    }

    /// A whole native tick's clocks and wall counters (values `o + 23..36`) into the state's
    /// column block, and its wall normal (`o + 36..39`).
    #[func]
    fn write_clocks(&self, mut state: Gd<Object>, r: PackedFloat64Array, o: i64) {
        crate::calls::hit("GSSimFpsSettle.write_clocks");
        let (r, o) = (r.as_slice(), o as usize);
        let Ok(mut f) = state.get("_f").try_to::<PackedFloat64Array>() else {
            return;
        };
        if f.len() < CLOCKS + CLOCK_COUNT || r.len() < o + 39 {
            return;
        }
        f.as_mut_slice()[CLOCKS..CLOCKS + CLOCK_COUNT]
            .copy_from_slice(&r[o + 23..o + 23 + CLOCK_COUNT]);
        state.set("_f", &f.to_variant());
        let normal = Vector3::new(r[o + 36] as f32, r[o + 37] as f32, r[o + 38] as f32);
        state.set("wall_normal", &normal.to_variant());
    }

    /// `GSFpsMotorBatch.start`: which row paths this loop takes, from the batch's switches
    /// (`native_*`, `steady_rows`) and what the library offers (`_*_ok`).
    #[func]
    fn batch_flags(&self, mut batch: Gd<Object>) {
        crate::calls::hit("GSSimFpsSettle.batch_flags");
        let on = |batch: &Gd<Object>, name: &str| batch.get(name).booleanize();
        let cols = on(&batch, "_cols_ok") && on(&batch, "native_cols");
        let states = cols && on(&batch, "_states_ok") && on(&batch, "native_state");
        let finish = states && on(&batch, "_finish_ok") && on(&batch, "native_finish");
        let steady = states
            && [
                "steady_rows",
                "_crouch_ok",
                "native_crouch",
                "_fill_ok",
                "native_fill",
            ]
            .iter()
            .all(|name| on(&batch, name));
        let bodies = steady && on(&batch, "_body_ok") && on(&batch, "native_body");
        batch.set("_use_cols", &cols.to_variant());
        batch.set("_use_states", &states.to_variant());
        batch.set("_use_finish", &finish.to_variant());
        batch.set("_use_steady", &steady.to_variant());
        batch.set("opens_bodies", &bodies.to_variant());
    }

    /// `GSFpsBody._hit_of`: a native answer into `hit` (a new `GSFpsBody.Hit`), left a miss when
    /// `a` is empty.
    #[func]
    fn fill_hit(&self, mut hit: Gd<RefCounted>, a: PackedFloat64Array) -> Gd<RefCounted> {
        crate::calls::hit("GSSimFpsSettle.fill_hit");
        let a = a.as_slice();
        if a.len() < 10 {
            return hit;
        }
        let v3 = |i: usize| Vector3::new(a[i] as f32, a[i + 1] as f32, a[i + 2] as f32);
        hit.set("hit", &true.to_variant());
        hit.set("fraction", &a[0].to_variant());
        hit.set("normal", &v3(1).to_variant());
        hit.set("point", &v3(4).to_variant());
        hit.set("depth", &a[7].to_variant());
        let id = a[8] as i64 | ((a[9] as i64) << 32);
        hit.set("collider_id", &id.to_variant());
        hit
    }

    /// `GSFpsController._add_laps`: `laps` added onto `total`, phase by phase.
    #[func]
    fn add_laps(&self, mut total: PackedInt64Array, laps: PackedInt64Array) -> PackedInt64Array {
        crate::calls::hit("GSSimFpsSettle.add_laps");
        for (sum, lap) in total.as_mut_slice().iter_mut().zip(laps.as_slice()) {
            *sum += *lap;
        }
        total
    }
}
