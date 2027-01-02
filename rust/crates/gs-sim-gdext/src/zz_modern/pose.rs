//! `GSSimModernPose`: the modern pack's procedural weapon pose (`ZzModernWeaponPose`), its clocks, springs and offset.

use godot::builtin::VarDictionary;
use godot::classes::RefCounted;
use godot::prelude::*;
use gs_sim_hold::pack_pose::{ModernIn, sample_eased, smoothstep};

use super::toward;
use crate::names::{held, names, read, write};
use crate::pack_pose::GSSimPackPose;
use crate::world_hold::gt;

names!(PoseNames {
    profile,
    hold,
    scale_factor,
    aim_time,
    body_keys,
    settle,
    slide_locked,
    sight = "aim",
    kernel = "_kernel",
    clock = "_clock",
    walk = "_walk",
    draw = "_draw",
    draw_seconds = "_draw_seconds",
    draw_reverse = "_draw_reverse",
    reload = "_reload",
    reload_seconds = "_reload_seconds",
    reload_empty = "_reload_empty",
    action = "_action",
    action_seconds = "_action_seconds",
    aim = "_aim",
    aim_want = "_aim_want",
    kick_pitch = "_kick_pitch",
    kick_pitch_v = "_kick_pitch_v",
    kick_back = "_kick_back",
    kick_back_v = "_kick_back_v",
    kick_yaw = "_kick_yaw",
    kick_yaw_v = "_kick_yaw_v",
});

thread_local! {
    static KEYS: PoseNames = PoseNames::default();
}

const SPRING_OMEGA: f64 = 22.0;
const KICK_LIMIT_DEG: f64 = 9.0;
/// The longest step: a hitch must not throw the springs.
const MAX_STEP: f64 = 0.1;

pub(super) type Pose = Gd<RefCounted>;

/// One exact step of a critically damped spring at rest at 0, stored as the script's Vector2 did.
fn spring(x: f64, v: f64, dt: f64, omega: f64) -> (f64, f64) {
    let e = (-omega * dt).exp();
    let c = v + omega * x;
    let kept = |n: f64| f64::from(n as f32);
    (kept((x + c * dt) * e), kept((v - omega * c * dt) * e))
}

pub(super) fn advance(pose: &mut Pose, delta: f64, speed: f64) {
    if !delta.is_finite() || delta <= 0.0 {
        return;
    }
    let dt = delta.min(MAX_STEP);
    KEYS.with(|k| {
        let num = |pose: &Pose, name| read::<f64>(pose, name);
        write(pose, &k.clock, num(pose, &k.clock) + dt);
        let gait = if speed.is_finite() {
            (speed / 6.0).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let walk = num(pose, &k.walk);
        write(pose, &k.walk, walk + (gait - walk) * (dt * 8.0).min(1.0));

        let drawn = dt / num(pose, &k.draw_seconds);
        let by = if read::<bool>(pose, &k.draw_reverse) {
            -drawn
        } else {
            drawn
        };
        write(pose, &k.draw, (num(pose, &k.draw) + by).clamp(0.0, 1.0));

        let mut reload = num(pose, &k.reload);
        if reload >= 0.0 {
            reload += dt / num(pose, &k.reload_seconds);
            if reload >= 1.0 {
                reload = -1.0;
                write(pose, &k.slide_locked, false);
            }
            write(pose, &k.reload, reload);
        }
        let mut action = num(pose, &k.action);
        if action >= 0.0 {
            action += dt / num(pose, &k.action_seconds);
            write(pose, &k.action, if action >= 1.0 { -1.0 } else { action });
        }
        let want = if read::<bool>(pose, &k.aim_want) {
            1.0
        } else {
            0.0
        };
        let aim = toward(num(pose, &k.aim), want, dt / num(pose, &k.aim_time));
        write(pose, &k.aim, aim);

        let omega = SPRING_OMEGA * num(pose, &k.settle);
        for (at, speed, limit) in [
            (&k.kick_pitch, &k.kick_pitch_v, KICK_LIMIT_DEG),
            (&k.kick_back, &k.kick_back_v, f64::INFINITY),
            (&k.kick_yaw, &k.kick_yaw_v, f64::INFINITY),
        ] {
            let (x, v) = spring(num(pose, at), num(pose, speed), dt, omega);
            write(pose, at, x.clamp(-limit, limit));
            write(pose, speed, v);
        }
    });
}

pub(super) fn offset(pose: &Pose) -> Transform3D {
    KEYS.with(|k| {
        let Some(kernel) = held::<GSSimPackPose>(pose, &k.kernel) else {
            return Transform3D::IDENTITY;
        };
        let num = |name| read::<f64>(pose, name);
        // A carried weapon's draw and reload are the body's: only the inspection plays on the gun.
        let body = read::<bool>(pose, &k.body_keys);
        let aim = num(&k.aim);
        let kernel = kernel.bind();
        gt(kernel.modern.offset(&ModernIn {
            clock: num(&k.clock),
            walk: num(&k.walk),
            aim,
            aimed: smoothstep(0.0, 1.0, aim),
            draw: if body { f64::NAN } else { num(&k.draw) },
            reload: if body { -1.0 } else { num(&k.reload) },
            action: num(&k.action),
            kick_pitch: num(&k.kick_pitch),
            kick_back: num(&k.kick_back),
            kick_yaw: num(&k.kick_yaw),
            scale: num(&k.scale_factor),
        }))
    })
}

pub(super) fn slide_back(pose: &Pose) -> f64 {
    KEYS.with(|k| {
        let reload = read::<f64>(pose, &k.reload);
        if reload >= 0.0 {
            let Some(kernel) = held::<GSSimPackPose>(pose, &k.kernel) else {
                return 0.0;
            };
            let empty = usize::from(read::<bool>(pose, &k.reload_empty));
            let (pos, _) = sample_eased(&kernel.bind().slide[empty], reload);
            return f64::from(pos.x).clamp(0.0, 1.0);
        }
        if read::<bool>(pose, &k.slide_locked) {
            return 1.0;
        }
        let kick = (read::<f64>(pose, &k.kick_pitch).abs() / KICK_LIMIT_DEG).clamp(0.0, 1.0);
        (kick * 1.5).clamp(0.0, 1.0)
    })
}

pub(super) fn set_weapon(
    pose: &mut Gd<Object>,
    id: &StringName,
    source: &mut Gd<godot::classes::Script>,
) {
    use super::equip::art;
    static POSE: crate::stock::Stock =
        crate::stock::Stock::new("zz_weapon_pose.gd", &["set_weapon"]);
    if !POSE.extends(pose) || POSE.own(pose) != 0 {
        pose.call("set_weapon", vslice![*id]);
        return;
    }
    let entry = art::row(source, id);
    pose.set("weapon_id", &id.to_variant());
    pose.set("profile", &art::profile(source, id).to_variant());
    pose.set("motion", &art::motion(&entry).to_variant());
    pose.set("_reload", &(-1.0f64).to_variant());
    pose.set("slide_locked", &false.to_variant());
    let name = match art::reload_class(source, id).to_string().as_str() {
        "revolver" => "RELOAD_KEYS_REVOLVER",
        "smg" => "RELOAD_KEYS_SMG",
        "tube" => "RELOAD_KEYS_TUBE",
        "bolt" => "RELOAD_KEYS_BOLT",
        "pistol" => "RELOAD_KEYS_PISTOL",
        "dmr" => "RELOAD_KEYS_DMR",
        _ => "RELOAD_KEYS_GUN",
    };
    set_keys(pose, 1, name);
    pose.set("_action", &(-1.0f64).to_variant());
    for field in [
        "_kick_pitch",
        "_kick_pitch_v",
        "_kick_back",
        "_kick_back_v",
        "_kick_yaw",
        "_kick_yaw_v",
    ] {
        pose.set(field, &0.0f64.to_variant());
    }
}

fn set_keys(pose: &Gd<impl Inherits<Object>>, index: i64, name: &str) {
    use godot::classes::Script;
    let Some(mut kernel) = pose
        .clone()
        .upcast::<Object>()
        .get("_kernel")
        .try_to::<Gd<GSSimPackPose>>()
        .ok()
    else {
        return;
    };
    let Some(keys) =
        godot::tools::try_load::<Script>("res://addons/zz_modern_weapons/view/zz_weapon_pose.gd")
            .ok()
            .and_then(|script| script.get_script_constant_map().get(name))
            .and_then(|v| v.try_to::<VarArray>().ok())
    else {
        return;
    };
    let mut rows = PackedFloat64Array::new();
    for row in keys.iter_shared() {
        let key = row.to::<VarArray>();
        let pos = key.at(1).to::<Vector3>();
        let rot = key.at(2).to::<Vector3>();
        rows.push(key.at(0).try_to_relaxed::<f64>().unwrap_or_default());
        for component in [pos.x, pos.y, pos.z, rot.x, rot.y, rot.z] {
            rows.push(f64::from(component));
        }
    }
    kernel.bind_mut().set_keys(index, rows);
}

pub(super) fn action(pose: &mut Pose, name: &str, seconds: f64) {
    set_keys(pose, 2, name);
    pose.set("_action", &0.0.to_variant());
    pose.set("_action_seconds", &seconds.to_variant());
}

pub(super) fn fire(pose: &mut Pose, strength: f64, yaw: f64) {
    let motion = pose.get("motion").to::<StringName>();
    if motion != StringName::from("gun") {
        if motion == StringName::from("melee") {
            action(pose, "SWING_KEYS", 0.42);
        } else {
            action(pose, "THROW_KEYS", 0.6);
        }
        return;
    }
    let profile = profile(pose);
    let strength = strength.clamp(0., 4.);
    let kick = (profile
        .get("kick")
        .and_then(|v| v.try_to_relaxed::<f64>().ok())
        .unwrap_or_default()
        * strength)
        .min(KICK_LIMIT_DEG);
    let back = profile
        .get("back")
        .and_then(|v| v.try_to_relaxed::<f64>().ok())
        .unwrap_or_default()
        * strength;
    let side = pose.get("_yaw_side").to::<f64>();
    let direction = if yaw.is_nan() {
        side
    } else {
        yaw.clamp(-1., 1.)
    };
    for (key, amount) in [
        ("_kick_pitch_v", kick),
        ("_kick_back_v", back),
        ("_kick_yaw_v", kick * direction * 0.25),
    ] {
        let velocity = pose.get(key).to::<f64>() + amount * SPRING_OMEGA * 2.7;
        pose.set(key, &velocity.to_variant());
    }
    pose.set("_yaw_side", &(-side).to_variant());
}

pub(super) fn start_reload(pose: &mut Pose, seconds: f64, empty: bool) {
    let empty = empty || pose.get("slide_locked").booleanize();
    pose.set("_reload", &0.0.to_variant());
    pose.set("_reload_empty", &empty.to_variant());
    pose.set("_reload_seconds", &seconds.max(0.2).to_variant());
}

/// The reload's progress, below zero while none runs.
pub(super) fn reload(pose: &Pose) -> f64 {
    KEYS.with(|k| read(pose, &k.reload))
}

pub(super) fn aimed(pose: &Pose) -> f64 {
    KEYS.with(|k| smoothstep(0.0, 1.0, read(pose, &k.aim)))
}

pub(super) fn profile(pose: &Pose) -> VarDictionary {
    KEYS.with(|k| read(pose, &k.profile))
}

/// Where the weapon rests: the hip hold eased to the aim hold.
pub(super) fn hold(pose: &Pose, profile: &VarDictionary) -> Vector3 {
    KEYS.with(|k| {
        let at = |name: &StringName| {
            profile
                .get(name)
                .and_then(|v| v.try_to::<Vector3>().ok())
                .unwrap_or_default()
        };
        at(&k.hold).lerp(at(&k.sight), aimed(pose) as f32)
            * read::<f64>(pose, &k.scale_factor) as f32
    })
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimModernPose {}

#[godot_api]
impl GSSimModernPose {
    #[func]
    fn optic_glass(model: Option<Gd<Node3D>>, sight: Vector3) -> Option<Gd<Node3D>> {
        super::equip::art::glass::dress(&model?, sight)
    }
    #[func]
    fn model(id: StringName) -> Option<Gd<Node3D>> {
        let source = super::equip::art::source()?;
        super::equip::art::models::instantiate(&source, &id)
    }
    #[func]
    fn muzzle(id: StringName) -> Vector3 {
        super::equip::art::source().map_or(Vector3::ZERO, |mut source| {
            super::equip::art::muzzle(&mut source, &id)
        })
    }
    #[func]
    fn sockets(id: StringName) -> VarDictionary {
        super::equip::art::source().map_or_else(VarDictionary::new, |mut source| {
            super::equip::art::sockets(&mut source, &id)
        })
    }
    #[func]
    fn parts(model: Option<Gd<Node3D>>, id: StringName) -> VarDictionary {
        let Some((model, source)) = model.zip(super::equip::art::source()) else {
            return VarDictionary::new();
        };
        super::equip::art::parts(&model, &super::equip::art::row(&source, &id))
    }
    #[func]
    fn profile_for(id: StringName) -> VarDictionary {
        super::equip::art::source().map_or_else(VarDictionary::new, |mut source| {
            super::equip::art::profile(&mut source, &id)
        })
    }
    #[func]
    fn split_magazine(
        model: Option<Gd<Node3D>>,
        id: StringName,
    ) -> Option<Gd<godot::classes::MeshInstance3D>> {
        super::equip::art::cut::split(&model?, &id)
    }
    #[func]
    fn loose_magazine(id: StringName) -> Option<Gd<godot::classes::Mesh>> {
        super::equip::art::cut::loose(&id)
    }
    #[func]
    fn magazine(id: StringName) -> VarDictionary {
        super::equip::art::source().map_or_else(VarDictionary::new, |mut source| {
            super::equip::art::magazine(&mut source, &id)
        })
    }
    #[func]
    fn weapon(mut pose: Gd<Object>, id: StringName) {
        let _entered = crate::stock::entered(&pose, "set_weapon");
        if let Some(mut source) = super::equip::art::source() {
            set_weapon(&mut pose, &id, &mut source);
        }
    }

    /// One frame of a `ZzModernWeaponPose`: its clocks, the aim and the kick springs. `speed` drives the walk bob.
    #[func]
    fn advance(mut pose: Pose, delta: f64, speed: f64) {
        crate::calls::hit("GSSimModernPose.advance");
        advance(&mut pose, delta, speed);
    }

    /// The weapon's transform from its rest placement.
    #[func]
    fn offset(pose: Pose) -> Transform3D {
        crate::calls::hit("GSSimModernPose.offset");
        offset(&pose)
    }

    /// How far back the slide is, 0..1.
    #[func]
    fn slide_back(pose: Pose) -> f64 {
        crate::calls::hit("GSSimModernPose.slide_back");
        slide_back(&pose)
    }
}

#[cfg(test)]
mod tests {
    use super::spring;

    #[test]
    fn a_kick_settles_without_swinging_past_rest() {
        let (mut x, mut v) = (4.0, 0.0);
        for _ in 0..120 {
            (x, v) = spring(x, v, 1.0 / 60.0, 22.0);
            assert!(x >= 0.0);
        }
        assert!(x < 0.001 && v.abs() < 0.01);
    }
}
