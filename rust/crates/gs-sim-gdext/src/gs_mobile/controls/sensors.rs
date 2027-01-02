//! Browser motion callbacks use the bridge's named interfaces. Only the
//! accumulated rotation, in sampler coordinates, survives until the frame.
use super::{GSSimMobileControls, Obj, int, obj};
use godot::classes::{Engine, PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D, Time};
use godot::prelude::*;

fn rates(beta: f64, gamma: f64, angle: i64) -> Vector2 {
    let b = beta as f32;
    let g = gamma as f32;
    match angle.rem_euclid(360) {
        90 => Vector2::new(b, -g),
        180 => Vector2::new(-g, -b),
        270 => Vector2::new(-b, g),
        _ => Vector2::new(g, b),
    }
}

fn read(object: &Obj, key: &str) -> f64 {
    let value = object.get(key);
    let n = match value.get_type() {
        VariantType::FLOAT => value.to::<f64>(),
        VariantType::INT => value.to::<i64>() as f64,
        _ => 0.,
    };
    if n.is_finite() { n } else { 0. }
}

fn angle() -> i64 {
    let engine = Engine::singleton();
    if !engine.has_singleton("JavaScriptBridge") {
        return 0;
    }
    let Some(mut bridge) = engine.get_singleton("JavaScriptBridge") else {
        return 0;
    };
    if let Some(orientation) = bridge
        .call("get_interface", vslice!["screen"])
        .try_to::<Obj>()
        .ok()
        .and_then(|screen| obj(&screen, "orientation"))
    {
        return read(&orientation, "angle") as i64;
    }
    bridge
        .call("get_interface", vslice!["window"])
        .try_to::<Obj>()
        .ok()
        .map_or(0, |window| read(&window, "orientation") as i64)
}

fn feed(gyro: &mut Obj, value: Vector2, seconds: f64) {
    let pending = gyro.get("_pending").to::<Vector2>() + value * seconds.clamp(0., 0.1) as f32;
    gyro.set("_pending", &pending.to_variant());
}

#[godot_api(secondary)]
impl GSSimMobileControls {
    #[func]
    fn map_rates(beta: f64, gamma: f64, angle: i64) -> Vector2 {
        rates(beta, gamma, angle)
    }
    #[func]
    fn feed_gyro(mut gyro: Obj, value: Vector2, seconds: f64) {
        feed(&mut gyro, value, seconds)
    }
    /// The DeviceMotion listener for `gyro`: [method motion] with it bound.
    #[func]
    fn motion_listener(gyro: Obj) -> Callable {
        crate::static_call::GSSimStatic::of("GSSimMobileControls".into(), "motion".into())
            .bind(&[gyro.to_variant()])
    }
    #[func]
    fn motion(args: VarArray, mut gyro: Obj) {
        if int(&gyro, "state") != 5 {
            return;
        }
        let Some(event) = args.get(0).and_then(|v| v.try_to::<Obj>().ok()) else {
            return;
        };
        let now = Time::singleton().get_ticks_usec() as i64;
        let last = int(&gyro, "_last_us");
        gyro.set("_last_us", &now.to_variant());
        if last == 0 || now <= last {
            return;
        }
        let Some(rate) = obj(&event, "rotationRate") else {
            return;
        };
        let velocity = rates(read(&rate, "beta"), read(&rate, "gamma"), angle());
        feed(&mut gyro, velocity, (now - last) as f64 / 1_000_000.);
    }
    #[func]
    fn ray_target(
        space: Option<Gd<PhysicsDirectSpaceState3D>>,
        from: Vector3,
        dir: Vector3,
        reach: f64,
        classify: Callable,
        exclude: Array<Rid>,
        mask: i64,
    ) -> i64 {
        let Some(mut space) = space else { return 0 };
        if !classify.is_valid() || dir.length_squared() < 0.000001 {
            return 0;
        }
        let mut query = PhysicsRayQueryParameters3D::new_gd();
        query.set_from(from);
        query.set_to(from + dir.normalized() * reach as f32);
        query.set_collision_mask(mask as u32);
        query.set_exclude(&exclude);
        query.set_collide_with_areas(true);
        let hit = space.intersect_ray(&query);
        let Some(collider) = hit.get("collider").filter(|v| !v.is_nil()) else {
            return 0;
        };
        classify.call(vslice![collider]).to::<i64>()
    }
}
