//! A possessed zombie keeps the same swing and pin rules as its AI.
//! Pressed edges are consumed even when the body is staggered.
use super::GSSimZzBrains;
use super::{KEYS, Z, anim, brains_special, mutants, npc, resolve_swing};
use crate::{
    game_frame::{num, obj},
    stock::Stock,
};
use godot::{classes::Node3D, prelude::*};
type Obj = Gd<Object>;

static ZOMBIE: Stock = Stock::new(
    "zz_zombie_brain.gd",
    &[
        "_npc_driven",
        "_victim_in_front",
        "swing_at",
        "staggered",
        "swinging",
        "swing_anim",
        "cancel_swing",
    ],
);
static SPECIAL: Stock = Stock::new(
    "zz_special_brain.gd",
    &["_driven_ability", "_driven_special"],
);
static DRIVE: Stock = Stock::new("gs_npc_drive.gd", &["take_pressed", "wish_velocity"]);

fn victim(z: &Z, forward: Vector3) -> StringName {
    if ZOMBIE.own(&z.b) & 2 != 0 {
        return z.call("_victim_in_front", &[]).to();
    }
    let mut nearest = z.tune("reach", 1.5) as f32 + 0.3;
    let mut best = StringName::default();
    let here = z.here();
    for (id, raw) in z.survivors().iter_shared() {
        let row = crate::any_dict::element(&raw);
        if !row.at("alive").booleanize() {
            continue;
        }
        let mut delta = row.at("position").to::<Vector3>() - here;
        delta.y = 0.;
        let gap = delta.length();
        if gap < 0.001
            || gap > nearest
            || (!best.is_empty() && gap == nearest)
            || delta.normalized().dot(forward) < 0.3
        {
            continue;
        }
        nearest = gap;
        best = id.to();
    }
    best
}

fn ability(z: &Z, act: Option<mutants::Act>, delta: f64, pressed: i64) -> bool {
    if !SPECIAL.extends(&z.b) {
        static COMMON: Stock = Stock::new("zz_zombie_brain.gd", &["_driven_ability"]);
        return COMMON.own(&z.b) != 0
            && z.call("_driven_ability", vslice![delta, pressed])
                .booleanize();
    }
    let own = SPECIAL.own(&z.b);
    if own & 1 != 0 {
        return z
            .call("_driven_ability", vslice![delta, pressed])
            .booleanize();
    }
    if brains_special::holding(z, act, delta) {
        return true;
    }
    if own & 2 != 0 {
        return z
            .call("_driven_special", vslice![delta, pressed])
            .booleanize();
    }
    act.is_some_and(|act| mutants::driven_ability(z, act, delta, pressed))
}

fn step(z: &Z, delta: f64) {
    let k = z.k;
    z.put(&k.bashing, false);
    let (Some(mut drive), Some(body)) = (obj(&z.b, "drive"), z.body.clone()) else {
        return;
    };
    if !npc::is_alive(&z.npc) {
        return;
    }
    let clock = (z.get::<f64>(&k.driven_clock) + delta).max(z.now());
    z.put(&k.driven_clock, clock);
    let own = ZOMBIE.own(&z.b);
    if z.horde
        .as_ref()
        .is_some_and(|horde| num(horde, "zombie_speed_scale") <= 0.)
    {
        z.halt();
        if own & 64 != 0 {
            z.call("cancel_swing", &[]);
        } else {
            z.put(&k.swing_at, f64::INFINITY);
        }
        return;
    }
    let act = mutants::Act::of(&z.b);
    resolve_swing(z, act);
    let custom = DRIVE.own(&drive);
    let pressed = if custom & 1 != 0 {
        drive.call("take_pressed", &[]).to::<i64>()
    } else {
        let edges = drive.get("_pressed").to::<i64>();
        drive.set("_pressed", &0i64.to_variant());
        edges
    };
    let staggered = if own & 8 != 0 {
        z.call("staggered", &[]).booleanize()
    } else {
        z.staggered()
    };
    if staggered {
        z.halt();
        return;
    }
    if ability(z, act, delta, pressed) {
        return;
    }
    let speed = obj(&z.npc, "def").map_or(3., |def| num(&def, "move_speed"));
    let yaw = num(&drive, "yaw") as f32;
    let basis = Basis::from_axis_angle(Vector3::UP, yaw);
    let mut wish = if custom & 2 != 0 {
        drive.call("wish_velocity", vslice![speed]).to::<Vector3>()
    } else {
        let hands = drive.get("move").to::<Vector2>();
        basis * Vector3::new(hands.x, 0., -hands.y) * speed as f32
    };
    if (pressed | drive.get("buttons").to::<i64>()) & 1 != 0 {
        let target = victim(z, basis * Vector3::FORWARD);
        if !target.is_empty() {
            if own & 4 != 0 {
                z.call("swing_at", vslice![target]);
            } else {
                z.swing_at(&target);
            }
        }
    }
    let swinging = if own & 16 != 0 {
        z.call("swinging", &[]).booleanize()
    } else {
        z.swinging()
    };
    if swinging {
        wish = Vector3::ZERO;
    }
    let mut body = body;
    body.set("wish", &wish.to_variant());
    if let Ok(mut node) = body.try_cast::<Node3D>() {
        let mut rotation = node.get_rotation();
        rotation.y = yaw;
        node.set_rotation(rotation);
    }
    z.anim(if swinging {
        if own & 32 != 0 {
            z.call("swing_anim", &[]).to()
        } else if z.get::<bool>(&k.swing_down) {
            anim::STRIKE_DOWN
        } else {
            anim::ATTACK
        }
    } else if wish != Vector3::ZERO {
        anim::RUN
    } else {
        anim::IDLE
    });
}

pub(crate) fn run(brain: &Obj, delta: f64) -> bool {
    if !ZOMBIE.extends(brain) || ZOMBIE.own(brain) & 1 != 0 {
        return false;
    }
    KEYS.with(|k| {
        if let Some(z) = Z::of(k, brain) {
            step(&z, delta);
        }
    });
    true
}

#[godot_api(secondary)]
impl GSSimZzBrains {
    #[func]
    fn driven(brain: Obj, delta: f64) {
        KEYS.with(|k| {
            if let Some(z) = Z::of(k, &brain) {
                step(&z, delta);
            }
        });
    }
}
