//! `GSSimHitFlinch`: what a hit does to a first-person view each frame, the aim wobble and the camera shake of a `GSFpsAimBreak`,
//! and the frame of `GSGameHitFlinch` that lays both on the sampler and the camera.

use godot::builtin::math::ApproxEq;
use godot::classes::Camera3D;
use godot::prelude::*;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimHitFlinch {
    wobble_applied: Vector2,
    last_base: Transform3D,
    last_result: Transform3D,
    have_result: bool,
}

pub(crate) fn blocked(flinch: &mut Gd<Object>) -> bool {
    static HOST: crate::stock::Stock =
        crate::stock::Stock::new("gs_game_hit_flinch.gd", &["blocked"]);
    static AIM: crate::stock::Stock = crate::stock::Stock::new("gs_fps_aim_break.gd", &["blocked"]);
    if !HOST.extends(flinch) || HOST.own(flinch) != 0 {
        return flinch.call("blocked", &[]).booleanize();
    }
    let Some(mut state) = crate::game_frame::obj(flinch, "_aim_break") else {
        return false;
    };
    let now = godot::classes::Time::singleton().get_ticks_msec() as f64 * 0.001;
    if AIM.extends(&state) && AIM.own(&state) == 0 {
        now < read(&state, "_until")
    } else {
        state.call("blocked", vslice![now]).booleanize()
    }
}

fn read(o: &Gd<Object>, key: &str) -> f64 {
    o.get(key).try_to_relaxed::<f64>().unwrap_or(0.0)
}

/// Quadratic fall-off: a hard start that settles, then exactly 0 at the end of the time.
fn envelope(b: &Gd<Object>, now: f64) -> f64 {
    let (amp, time) = (read(b, "_amp"), read(b, "_time"));
    if amp <= 0.0 || time <= 0.0 {
        return 0.0;
    }
    let f = 1.0 - (now - read(b, "_start")) / time;
    if f > 0.0 { amp * f * f } else { 0.0 }
}

pub(crate) fn note_hit(aim: &mut Gd<Object>, now: f64, tune: &Gd<Object>, damage: f64, scale: f64) {
    static AIM: crate::stock::Stock =
        crate::stock::Stock::new("gs_fps_aim_break.gd", &["note_hit", "_envelope"]);
    if !AIM.extends(aim) || AIM.own(aim) != 0 {
        aim.call("note_hit", vslice![now, *tune, damage, scale]);
        return;
    }
    if tune.get("unscope_on_hit").booleanize() {
        let until = read(aim, "_until").max(now + read(tune, "unscope_hit_time"));
        aim.set("_until", &until.to_variant());
        return;
    }
    let time = read(tune, "hit_flinch_time");
    if time <= 0.0 {
        return;
    }
    let strength = if damage > 0.0 {
        1.0 + ((damage / 25.0).clamp(0.25, 3.0) - 1.0) * read(tune, "hit_damage_scale")
    } else {
        1.0
    };
    let amp = (envelope(aim, now) + strength * scale.max(0.0)).min(3.0 * scale.max(1.0));
    let phase = (read(aim, "_phase") + 2.1) % std::f64::consts::TAU;
    for (key, value) in [
        ("_amp", amp),
        ("_start", now),
        ("_time", time),
        ("_hz", read(tune, "hit_wobble_hz")),
        ("_wobble_deg", read(tune, "hit_wobble")),
        ("_shake_deg", read(tune, "hit_shake")),
        ("_phase", phase),
    ] {
        aim.set(key, &value.to_variant());
    }
}

pub(crate) fn clear(aim: &mut Gd<Object>) {
    static AIM: crate::stock::Stock = crate::stock::Stock::new("gs_fps_aim_break.gd", &["clear"]);
    if !AIM.extends(aim) || AIM.own(aim) != 0 {
        aim.call("clear", &[]);
        return;
    }
    aim.set("_until", &f64::NEG_INFINITY.to_variant());
    aim.set("_start", &f64::NEG_INFINITY.to_variant());
    aim.set("_amp", &0.0.to_variant());
}

fn wobble(b: &Gd<Object>, now: f64) -> Vector2 {
    let k = envelope(b, now) * read(b, "_wobble_deg");
    if k <= 0.0 {
        return Vector2::ZERO;
    }
    let t = now - read(b, "_start");
    let (hz, phase, tau) = (read(b, "_hz"), read(b, "_phase"), std::f64::consts::TAU);
    Vector2::new(
        (tau * hz * t + phase).sin() as f32,
        (tau * hz * 1.31 * t + phase).cos() as f32,
    ) * k as f32
}

fn shake(b: &Gd<Object>, now: f64) -> Vector3 {
    let k = envelope(b, now) * read(b, "_shake_deg");
    if k <= 0.0 {
        return Vector3::ZERO;
    }
    let t = now - read(b, "_start");
    let (hz, phase, tau) = (read(b, "_hz"), read(b, "_phase"), std::f64::consts::TAU);
    let wave = (tau * hz * 1.7 * t + phase).sin();
    Vector3::new(
        (wave * k) as f32,
        ((tau * hz * 1.3 * t).cos() * k * 0.004) as f32,
        (wave * k * 0.004) as f32,
    )
}

#[godot_api]
impl GSSimHitFlinch {
    #[func]
    fn envelope(&self, aim_break: Gd<Object>, now: f64) -> f64 {
        crate::calls::hit("GSSimHitFlinch.envelope");
        envelope(&aim_break, now)
    }

    /// Degrees to add to (yaw, pitch) at [param now].
    #[func]
    fn wobble(&self, aim_break: Gd<Object>, now: f64) -> Vector2 {
        crate::calls::hit("GSSimHitFlinch.wobble");
        wobble(&aim_break, now)
    }

    /// x is roll in degrees, yz an offset in metres.
    #[func]
    fn shake(&self, aim_break: Gd<Object>, now: f64) -> Vector3 {
        crate::calls::hit("GSSimHitFlinch.shake");
        shake(&aim_break, now)
    }

    /// Forgets the wobble already laid on the sampler (respawn).
    #[func]
    fn forget(&mut self) {
        crate::calls::hit("GSSimHitFlinch.forget");
        self.wobble_applied = Vector2::ZERO;
    }

    /// [method drive], asking the game's sampler, camera and aim hooks first.
    #[func]
    pub(crate) fn drive_with(
        &mut self,
        aim_break: Gd<Object>,
        sampler_fn: Callable,
        camera_fn: Callable,
        aim_fn: Callable,
    ) {
        crate::calls::hit("GSSimHitFlinch.drive_with");
        let ask = |hook: &Callable| {
            if hook.is_valid() {
                if let Some(value) = crate::zz_client_tick::flinch_hook(hook) {
                    return value;
                }
                hook.call(&[])
            } else {
                Variant::nil()
            }
        };
        let now = godot::classes::Time::singleton().get_ticks_msec() as f64 * 0.001;
        let sampler = ask(&sampler_fn);
        let camera = ask(&camera_fn);
        let aiming = ask(&aim_fn).booleanize();
        self.drive(aim_break, now, sampler, camera, aiming);
    }

    /// One frame: the wobble's step onto [param sampler]'s angles, then the shake onto [param camera].
    #[func]
    fn drive(
        &mut self,
        aim_break: Gd<Object>,
        now: f64,
        sampler: Variant,
        camera: Variant,
        aiming: bool,
    ) {
        crate::calls::hit("GSSimHitFlinch.drive");
        match sampler.try_to::<Gd<Object>>() {
            Ok(mut s) if s.is_instance_valid() && s.has_method("look_at_angles") => {
                let target = if aiming {
                    wobble(&aim_break, now)
                } else {
                    Vector2::ZERO
                };
                let step = target - self.wobble_applied;
                self.wobble_applied = target;
                if step != Vector2::ZERO {
                    let yaw = crate::fps_state::value::<f64>(&s, "yaw") + step.x as f64;
                    let pitch = read(&s, "pitch") + step.y as f64;
                    crate::script_answers::look_at(&mut s, yaw, pitch);
                }
            }
            _ => self.wobble_applied = Vector2::ZERO,
        }
        let Ok(mut cam) = camera.try_to::<Gd<Camera3D>>() else {
            self.have_result = false;
            return;
        };
        if !cam.is_instance_valid() || !cam.is_inside_tree() {
            self.have_result = false;
            return;
        }
        // Last frame's shake is undone when the camera still holds exactly what was written, so it never accumulates.
        let mut base = cam.get_transform();
        if self.have_result && base.approx_eq(&self.last_result) {
            base = self.last_base;
        }
        let jolt = shake(&aim_break, now);
        let mut result = base;
        if jolt != Vector3::ZERO {
            let roll = Basis::from_axis_angle(Vector3::BACK, jolt.x.to_radians());
            result = Transform3D::new(
                base.basis * roll,
                base.origin + base.basis * Vector3::new(0.0, jolt.y, jolt.z),
            );
        }
        cam.set_transform(result);
        self.last_base = base;
        self.last_result = result;
        self.have_result = true;
    }
}
