use super::{pose, shot};
use godot::classes::Node3D;
use godot::prelude::*;

type Obj = Gd<Object>;

pub(super) fn track(outcome: Option<Obj>, mut tracker: Obj) {
    let Some(outcome) = outcome.filter(|o| o.get("used").booleanize()) else {
        return;
    };
    let seq = tracker.get("seq").to::<i64>() + 1;
    let kind = match outcome.get("kind").to::<StringName>().to_string().as_str() {
        "shot" => 1_i64,
        "swing" => 2,
        "spawn" => 3,
        "beam" => 4,
        "throw" => 5,
        _ => 0,
    };
    tracker.set("seq", &seq.to_variant());
    tracker.set("kind", &kind.to_variant());
}

fn sound(world: &mut Gd<Node3D>, kind: &str) {
    let id = world.get("weapon_id");
    let at = world.get_global_position();
    world.emit_signal("sound_requested", &vslice![StringName::from(kind), id, at]);
}

pub(super) fn apply(mut world: Gd<Node3D>, source: Obj) {
    let seq = source
        .get("net_fire_seq")
        .try_to_relaxed::<i64>()
        .unwrap_or_default()
        % 16;
    let previous = world.get("_last_seq").to::<i64>();
    if previous >= 0 && (seq - previous).rem_euclid(16) > 0 {
        shot::remote(world.clone());
        if !world.is_instance_valid() {
            return;
        }
    }
    world.set("_last_seq", &seq.to_variant());
    let Ok(mut held) = world.get("pose").try_to::<pose::Pose>() else {
        return;
    };
    let reloading = source.get("net_reloading").booleanize();
    let switching = source.get("net_switching").booleanize();
    let aim = source
        .get("net_pose")
        .try_to_relaxed::<i64>()
        .unwrap_or_default();
    if reloading != world.get("_was_reloading").booleanize() {
        if reloading {
            pose::start_reload(&mut held, world.get("reload_seconds").to(), false);
            sound(&mut world, "reload");
        } else {
            held.set("_reload", &(-1.0).to_variant());
        }
        world.set("_was_reloading", &reloading.to_variant());
    }
    if switching != world.get("_was_switching").booleanize() {
        let seconds = if switching {
            0.3
        } else {
            world.get("deploy_seconds").to::<f64>().max(0.05)
        };
        held.set("_draw", &(if switching { 1.0 } else { 0.0 }).to_variant());
        held.set("_draw_seconds", &seconds.to_variant());
        held.set("_draw_reverse", &switching.to_variant());
        if !switching {
            held.set("_reload", &(-1.0).to_variant());
            sound(&mut world, "draw");
        }
        world.set("_was_switching", &switching.to_variant());
    }
    if aim != world.get("_was_pose").to::<i64>() {
        let zoom = pose::profile(&held)
            .get("zoom")
            .and_then(|v| v.try_to_relaxed::<f64>().ok())
            .unwrap_or(1.);
        held.set("_aim_want", &(aim == 1 && zoom < 1.).to_variant());
        if aim == 2
            && held.get("_draw").to::<f64>() >= 1.
            && pose::reload(&held) < 0.
            && held.get("_action").to::<f64>() < 0.
        {
            let key = if held.get("body_keys").booleanize() {
                "WORLD_INSPECT_KEYS"
            } else {
                "INSPECT_KEYS"
            };
            pose::action(&mut held, key, 2.2);
        }
        world.set("_was_pose", &aim.to_variant());
    }
    if let Ok(mut carry) = world.get("carry").try_to::<Obj>() {
        carry.set("raised", &(aim == 1).to_variant());
        carry.set("reloading", &reloading.to_variant());
        carry.set(
            "switching",
            &(switching || world.get("_holding").booleanize()).to_variant(),
        );
    }
}
