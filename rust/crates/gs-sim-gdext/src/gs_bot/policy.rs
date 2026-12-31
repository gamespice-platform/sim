//! The cloned policy's say over a bot's intent: whether a bot is driven, the net's run, and its action written out.
//! A game's own `active`, `apply` or `write` is called by name, and only when its class has one.
use super::finish::limited;
use crate::game_frame::{num, obj};
use crate::stock::Stock;
use godot::prelude::*;

type Obj = Gd<Object>;
static POLICY: Stock = Stock::new("gs_bot_policy.gd", &["active", "apply", "write"]);
static MLP: Stock = Stock::new("gs_bot_mlp.gd", &["forward", "output_size"]);
const OWN_ACTIVE: u32 = 1;
const OWN_APPLY: u32 = 1 << 1;
const OWN_WRITE: u32 = 1 << 2;

/// The policy's part of a think. False when it left the intent to the rules' brain.
pub(super) fn drive(
    policy: &mut Obj,
    me: &Variant,
    world: &Variant,
    p: &Variant,
    id: &Variant,
    dt: f64,
    out: &mut Obj,
) -> bool {
    let stock = POLICY.extends(policy);
    let own = POLICY.own(policy);
    let on = if !stock || own & OWN_ACTIVE != 0 {
        policy.call("active", vslice![*p, *id]).booleanize()
    } else {
        active(policy, p, id)
    };
    if !on {
        return false;
    }
    if !stock || own & OWN_APPLY != 0 {
        policy.call("apply", vslice![*me, *world, *p, dt, *out]);
    } else {
        apply(policy, me, world, p, dt, out);
    }
    true
}

/// Whether every condition holds, and the bot's fixed draw falls inside the share the profile asks for.
fn active(policy: &Obj, p: &Variant, id: &Variant) -> bool {
    let Ok(profile) = p.try_to::<Obj>() else {
        return false;
    };
    let share = num(&profile, "policy");
    let map = policy.get("map_key").stringify();
    !policy.get("net").is_nil()
        && share > 0.
        && policy.get("observe_fn").to::<Callable>().is_valid()
        && !map.is_empty()
        && policy
            .get("allowed_maps")
            .to::<PackedStringArray>()
            .as_slice()
            .contains(&map)
        // The string is a hash salt: changing it reshuffles every bot's draw.
        && f64::from(varray!["gsbot-policy", id].to_variant().hash_u32() & 0xffff) / 65536. < share
}

fn apply(policy: &mut Obj, me: &Variant, world: &Variant, p: &Variant, dt: f64, out: &mut Obj) {
    let Some(mut net) = obj(policy, "net") else {
        return;
    };
    let ask = policy.get("observe_fn").to::<Callable>();
    ask.callv(&varray![me, world, &policy.get("_obs")]);
    let input = policy.get("_obs").to::<PackedFloat32Array>();
    let sizes = net.get("sizes").to::<PackedInt32Array>();
    if sizes.is_empty() || input.len() != sizes.as_slice()[0] as usize {
        return;
    }
    #[cfg(feature = "bots")]
    let act = if MLP.extends(&net)
        && MLP.own(&net) & 1 == 0
        && let Ok(mut native) = net.get("_net").try_to::<Gd<crate::bot_mlp::GSSimBotMlp>>()
    {
        native.bind_mut().forward(input)
    } else {
        net.call("forward", vslice![input])
            .to::<PackedFloat32Array>()
    };
    #[cfg(not(feature = "bots"))]
    let act = net
        .call("forward", vslice![input])
        .to::<PackedFloat32Array>();
    if policy.get("_has_look").booleanize()
        && let Ok(me) = me.try_to::<Obj>()
    {
        // The net's look is a change to the view the bot has now.
        let (yaw, pitch) = (num(&me, "view_yaw"), num(&me, "view_pitch"));
        if yaw.is_finite() && pitch.is_finite() {
            out.set("yaw", &yaw.to_variant());
            out.set("pitch", &pitch.to_variant());
        }
    }
    let thinks = policy.get("thinks").to::<i64>() + 1;
    policy.set("thinks", &thinks.to_variant());
    if POLICY.own(policy) & OWN_WRITE != 0 {
        policy.call("write", vslice![act, *p, dt, *out]);
    } else {
        write(policy, &act, p, dt, out);
    }
}

fn write(policy: &Obj, act: &PackedFloat32Array, p: &Variant, dt: f64, out: &mut Obj) {
    let Some(mut net) = obj(policy, "net") else {
        return;
    };
    let size = if MLP.own(&net) & 2 != 0 {
        net.call("output_size", &[]).to::<i64>()
    } else {
        let sizes = net.get("sizes").to::<PackedInt32Array>();
        sizes.as_slice().last().map_or(0, |&n| i64::from(n))
    };
    if act.len() as i64 != size {
        return;
    }
    let Some(profile) = p.try_to::<Obj>().ok() else {
        return;
    };
    for field in policy.get("_layout").to::<VarArray>().iter_shared() {
        let row = field.to::<VarArray>();
        let name = row.at(0).stringify().to_string();
        let offset = row.at(1).to::<i64>() as usize;
        let width = row.at(2).to::<i64>();
        let Some(value) = act.get(offset) else {
            continue;
        };
        if width == 2
            && let Some(y) = act.get(offset + 1)
        {
            let delta = Vector2::new(value, y);
            if name == "move" {
                out.set("move", &limited(delta).to_variant());
            } else if name == "look" {
                let max = (num(&profile, "turn_rate") * dt.max(0.)) as f32;
                let delta = if delta.length() > max {
                    delta.normalized() * max
                } else {
                    delta
                };
                let yaw = godot::global::wrapf(
                    num(out, "yaw") + f64::from(delta.x),
                    -180.,
                    180.,
                );
                let pitch =
                    (num(out, "pitch") + f64::from(delta.y)).clamp(-85., 85.);
                out.set("yaw", &yaw.to_variant());
                out.set("pitch", &pitch.to_variant());
            }
        } else if width == 1
            && row.at(3).booleanize()
            && matches!(
                name.as_str(),
                "fire" | "crouch" | "jump" | "walk" | "use" | "throw"
            )
        {
            let pressed = value > 0. && (name != "fire" || out.get("target_id").to::<i64>() >= 0);
            out.set(name.as_str(), &pressed.to_variant());
        }
    }
    out.set("state", &StringName::from("policy").to_variant());
}

/// `GSBotPolicy`'s own methods, for a game or a suite that calls one itself. They run the stock rule and do not look
/// for a replaced `active` or `apply`, so a replacement may call the one it replaces.
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimBotPolicy {}

#[godot_api]
impl GSSimBotPolicy {
    #[func]
    fn active(policy: Obj, p: Variant, bot_id: i64) -> bool {
        active(&policy, &p, &bot_id.to_variant())
    }
    #[func]
    fn apply(mut policy: Obj, me: Variant, world: Variant, p: Variant, dt: f64, mut out: Obj) {
        apply(&mut policy, &me, &world, &p, dt, &mut out);
    }
    #[func]
    fn write(policy: Obj, act: PackedFloat32Array, p: Variant, dt: f64, mut out: Obj) {
        write(&policy, &act, &p, dt, &mut out);
    }
}
