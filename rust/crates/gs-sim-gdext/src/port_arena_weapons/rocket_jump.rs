//! `AwRocketJump`: the Rocketjump warhead's blast throws the one who fired it.

use crate::game_frame::{num, obj};
use godot::prelude::*;

type Obj = Gd<Object>;

/// `AwRocketJump.PARAM`: the def param the warhead sets.
const PARAM: &str = "rocketjump";

pub(crate) fn is_rocketjump(def: &Obj) -> bool {
    crate::any_dict::element(&def.get("params"))
        .get(PARAM)
        .is_some_and(|on| on.booleanize())
}

fn unit(v: Vector3, fallback: Vector3) -> Vector3 {
    if v.length() > 0.001 {
        v.normalized()
    } else {
        fallback
    }
}

/// The body one blast reaches.
pub(crate) struct Thrown {
    pub(crate) velocity: Vector3,
    pub(crate) center: Vector3,
    pub(crate) on_floor: bool,
    pub(crate) move_dir: Vector3,
}

pub(crate) fn launched(
    def: &Obj,
    rules: &Obj,
    body: &Thrown,
    blast_at: Vector3,
) -> Option<Vector3> {
    let strength = if is_rocketjump(def) {
        1.0
    } else {
        num(rules, "plain_jump_scale")
    };
    // A tuning that is not `GSWeaponBallistics` has no splash radius: it reads 0 and throws nobody.
    let tuning = obj(def, "tuning")?;
    let radius = num(&tuning, "splash_radius");
    let dist = f64::from(body.center.distance_to(blast_at));
    if strength <= 0.0 || radius <= 0.0 || dist >= radius {
        return None;
    }
    let mut speed = num(rules, "jump_speed") * strength * (1.0 - dist / radius);
    if body.on_floor {
        speed *= num(rules, "jump_ground_scale");
    }
    let away = unit(body.center - blast_at, Vector3::UP);
    let flat = Vector3::new(body.move_dir.x, 0.0, body.move_dir.z);
    let jump = unit(
        unit(flat, Vector3::ZERO) + Vector3::UP * num(rules, "jump_up") as f32,
        Vector3::ZERO,
    );
    let dir = unit(away + jump * num(rules, "jump_steer") as f32, away);
    let out = body.velocity + dir * speed as f32;
    // A cap never slows someone already going faster than it.
    let most = num(rules, "jump_max_speed");
    let cap = most.max(f64::from(body.velocity.length()));
    if most > 0.0 && f64::from(out.length()) > cap {
        return Some(out.normalized() * cap as f32);
    }
    Some(out)
}

#[derive(GodotClass)]
#[class(no_init, base = RefCounted)]
pub struct GSSimRocketJump {}

#[godot_api]
impl GSSimRocketJump {
    /// `AwRocketJump.launch_velocity`: the shooter's velocity after their own blast.
    #[func]
    #[expect(clippy::too_many_arguments, reason = "the script's own signature")]
    fn launch_velocity(
        def: Option<Obj>,
        rules: Obj,
        velocity: Vector3,
        center: Vector3,
        blast_at: Vector3,
        on_floor: bool,
        move_dir: Vector3,
    ) -> Vector3 {
        crate::calls::hit("GSSimRocketJump.launch_velocity");
        let body = Thrown {
            velocity,
            center,
            on_floor,
            move_dir,
        };
        def.and_then(|def| launched(&def, &rules, &body, blast_at))
            .unwrap_or(velocity)
    }
}
