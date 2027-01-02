//! gs-props world state shared by the games. Props remain visible to listeners until
//! their removal signal returns, and every rebuild publishes a fresh typed array.
use crate::{
    game_frame::{num, obj},
    stock::Stock,
};
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{Node, Node3D, RigidBody3D};
use godot::prelude::*;
type Obj = Gd<Object>;

static LIST: Stock = Stock::new(
    "gs_prop_live_list.gd",
    &["of", "_rebuild_live", "mark_stale"],
);
static SPAWNER: Stock = Stock::new(
    "gs_prop_spawner.gd",
    &[
        "live_props",
        "get_prop",
        "may_act_for",
        "remove",
        "all_props",
    ],
);
static DAMAGE: Stock = Stock::new(
    "gs_prop_damage.gd",
    &[
        "impact",
        "break_now",
        "is_breakable",
        "hurt",
        "_break",
        "_shove_nearby",
    ],
);
static PROP: Stock = Stock::new("gs_prop_instance.gd", &["is_alive", "position", "body"]);

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimPropsRuntime {}

pub(crate) fn alive(prop: &Obj) -> bool {
    if PROP.own(prop) & 1 != 0 {
        return prop.clone().call("is_alive", &[]).booleanize();
    }
    prop.get("alive").booleanize() && obj(prop, "node").is_some_and(|node| node.is_instance_valid())
}

fn rebuild(cache: &mut Obj, props: AnyDictionary) {
    let list = cache
        .get("_empty")
        .to::<AnyArray>()
        .duplicate_shallow()
        .to_variant();
    let mut counts = cache.get("_counts").to::<AnyDictionary>();
    counts.clear();
    for value in props.values_array().iter_shared() {
        let Ok(prop) = value.try_to::<Obj>() else {
            continue;
        };
        if !alive(&prop) {
            continue;
        }
        list.call("append", std::slice::from_ref(&value));
        if let Some(def) = obj(&prop, "def") {
            let id = def.get("id");
            let count = counts.get(&id).map_or(0, |v| v.to::<i64>()) + 1;
            counts.to_variant().call("set", &[id, count.to_variant()]);
        }
    }
    list.call("make_read_only", &[]);
    cache.set("_list", &list);
    cache.set("_stale", &false.to_variant());
}

pub(crate) fn live(spawner: &mut Obj) -> Variant {
    if !SPAWNER.extends(spawner) || SPAWNER.own(spawner) & 1 != 0 {
        return spawner.call("live_props", &[]);
    }
    let Some(mut cache) = obj(spawner, "_live") else {
        return spawner.call("live_props", &[]);
    };
    if LIST.own(&cache) & 1 != 0 {
        return cache.call("of", &[spawner.get("_props")]);
    }
    if cache.get("_stale").booleanize() {
        if LIST.own(&cache) & 2 != 0 {
            cache.call("_rebuild_live", &[spawner.get("_props")]);
        } else {
            rebuild(&mut cache, spawner.get("_props").to());
        }
    }
    cache.get("_list")
}

/// `GSPropSpawner.remove`, the spawner's own when its class has one.
pub(crate) fn take_away(spawner: &mut Obj, id: i64, reason: StringName) {
    if !SPAWNER.extends(spawner) || SPAWNER.own(spawner) & 8 != 0 {
        spawner.call("remove", vslice![id, reason]);
    } else {
        remove(spawner, id, reason);
    }
}

fn remove(spawner: &mut Obj, id: i64, reason: StringName) -> bool {
    if !spawner.get("authoritative").booleanize() {
        return false;
    }
    let mut props = spawner.get("_props").to::<AnyDictionary>();
    let Some(mut prop) = props.remove(id).and_then(|v| v.try_to::<Obj>().ok()) else {
        return false;
    };
    if let Some(mut list) = obj(spawner, "_live") {
        if LIST.own(&list) & 4 != 0 {
            list.call("mark_stale", &[]);
        } else {
            list.set("_stale", &true.to_variant());
        }
    }
    let owner = prop.get("owner_id");
    for field in ["_by_player", "_undo"] {
        if let Some(mut stack) = spawner
            .get(field)
            .to::<AnyDictionary>()
            .get(&owner)
            .and_then(|v| v.try_to::<AnyArray>().ok())
        {
            stack.erase(&id.to_variant());
        }
    }
    spawner.emit_signal("removed", vslice![prop, reason]);
    prop.set("alive", &false.to_variant());
    if let Ok(mut node) = prop.get("node").try_to::<Gd<Node>>()
        && node.is_instance_valid()
    {
        node.queue_free();
    }
    true
}

/// Why `GSPropDamage` refuses to touch a prop, as its script words them.
const NOT_OURS: i64 = -1;
const NO_AMOUNT: i64 = -2;
const NO_SPAWNER: i64 = -3;
const NO_PROP: i64 = -4;
const UNBREAKABLE: i64 = -5;
const PROTECTED: i64 = -6;

/// `GSPropSpawner.get_prop`, a live one only.
pub(crate) fn prop_of(spawner: &Obj, id: i64) -> Option<Obj> {
    let prop = if SPAWNER.own(spawner) & 2 != 0 {
        spawner
            .clone()
            .call("get_prop", vslice![id])
            .try_to::<Obj>()
            .ok()?
    } else {
        spawner
            .get("_props")
            .to::<AnyDictionary>()
            .get(id)?
            .try_to::<Obj>()
            .ok()?
    };
    alive(&prop).then_some(prop)
}

fn may_act(spawner: &Obj, prop: &Obj, by: &StringName) -> bool {
    if SPAWNER.own(spawner) & 4 != 0 {
        return spawner
            .clone()
            .call("may_act_for", vslice![*prop, *by])
            .booleanize();
    }
    let owner = prop.get("owner_id");
    owner == by.to_variant()
        || !spawner
            .get("_protected")
            .to::<AnyDictionary>()
            .contains_key(&owner)
}

fn target(damage: &Obj, id: i64, by: &StringName) -> Option<Obj> {
    if !damage.get("authoritative").booleanize() {
        return None;
    }
    let spawner = obj(damage, "_spawner")?;
    let prop = prop_of(&spawner, id)?;
    may_act(&spawner, &prop, by).then_some(prop)
}

/// The prop `by` may break, or why not, in the order the script answers.
fn breakable(damage: &Obj, id: i64, by: &StringName) -> Result<Obj, i64> {
    if !damage.get("authoritative").booleanize() {
        return Err(NOT_OURS);
    }
    let spawner = obj(damage, "_spawner").ok_or(NO_SPAWNER)?;
    let prop = prop_of(&spawner, id).ok_or(NO_PROP)?;
    if !damage.get("_health").to::<AnyDictionary>().contains_key(id) {
        return Err(UNBREAKABLE);
    }
    if !may_act(&spawner, &prop, by) {
        return Err(PROTECTED);
    }
    Ok(prop)
}

pub(crate) fn body(prop: &Obj) -> Option<Gd<RigidBody3D>> {
    if PROP.own(prop) & 4 != 0 {
        prop.clone().call("body", &[]).try_to().ok()
    } else {
        prop.get("node").try_to().ok()
    }
}

fn shove(spawner: &mut Obj, id: i64, at: Vector3, radius: f64, force: f64) {
    if force <= 0.0 {
        return;
    }
    let props = if SPAWNER.own(spawner) & 16 != 0 {
        spawner.call("all_props", &[])
    } else {
        live(spawner)
    };
    for item in props.to::<AnyArray>().iter_shared() {
        let Ok(prop) = item.try_to::<Obj>() else {
            continue;
        };
        if prop.get("instance_id").to::<i64>() == id || !alive(&prop) {
            continue;
        }
        let Some(mut body) = body(&prop) else {
            continue;
        };
        if body.is_freeze_enabled() {
            continue;
        }
        let offset = body.get_global_position() - at;
        let distance = f64::from(offset.length());
        if distance > radius {
            continue;
        }
        let dir = if distance > 0.001 {
            offset / distance as f32
        } else {
            Vector3::UP
        };
        body.apply_central_impulse(dir * (force * (1.0 - distance / radius)) as f32);
    }
}

fn broken(damage: &mut Obj, prop: &Obj, by: &StringName) {
    let id = prop.get("instance_id").to::<i64>();
    let at = if PROP.own(prop) & 2 != 0 {
        prop.clone().call("position", &[]).to()
    } else {
        prop.get("node")
            .try_to::<Gd<Node3D>>()
            .ok()
            .map_or(Vector3::ZERO, |n| n.get_global_position())
    };
    damage.emit_signal("broken", vslice![*prop, at, *by]);
    let Some(mut spawner) = obj(damage, "_spawner") else {
        return;
    };
    if let Some(def) = obj(prop, "def") {
        let radius = num(&def, "explode_radius");
        if radius > 0.0 {
            let amount = num(&def, "explode_damage");
            let force = num(&def, "explode_force");
            damage.emit_signal("exploded", vslice![at, radius, amount, force, *by]);
            if DAMAGE.own(damage) & 32 != 0 {
                damage.call("_shove_nearby", vslice![*prop, at, radius, force]);
            } else {
                shove(&mut spawner, id, at, radius, force)
            }
        }
    }
    damage.get("_health").to::<AnyDictionary>().remove(id);
    let reason = StringName::from("broken");
    take_away(&mut spawner, id, reason);
}

fn finish(damage: &mut Obj, prop: &Obj, by: &StringName) {
    if DAMAGE.own(damage) & 16 != 0 {
        damage.call("_break", vslice![*prop, *by]);
    } else {
        broken(damage, prop, by)
    }
}

pub(crate) fn impact(damage: &mut Obj, id: i64, speed: Option<f64>, by: &StringName) -> bool {
    let own = DAMAGE.own(damage);
    let hook = if speed.is_some() { 1 } else { 2 };
    if !DAMAGE.extends(damage) || own & hook != 0 {
        return if let Some(speed) = speed {
            damage.call("impact", vslice![id, speed, *by]).booleanize()
        } else {
            damage
                .call("break_now", vslice![id, *by])
                .try_to::<Obj>()
                .is_ok_and(|result| result.get("ok").booleanize())
        };
    }
    impact_native(damage, id, speed, by)
}

fn impact_native(damage: &mut Obj, id: i64, speed: Option<f64>, by: &StringName) -> bool {
    let Some(prop) = target(damage, id, by) else {
        return false;
    };
    if let Some(speed) = speed {
        let Some(def) = obj(&prop, "def") else {
            return false;
        };
        let threshold = num(&def, "break_impact_speed");
        if threshold <= 0.0 || speed < threshold {
            return false;
        }
    } else if !damage.get("_health").to::<AnyDictionary>().contains_key(id) {
        return false;
    }
    finish(damage, &prop, by);
    true
}

pub(crate) fn hurt(damage: &mut Obj, id: i64, amount: f64, by: &StringName) -> bool {
    if !DAMAGE.extends(damage) || DAMAGE.own(damage) & 12 != 0 {
        if !damage.call("is_breakable", vslice![id]).booleanize() {
            return false;
        }
        return damage
            .call("hurt", vslice![id, amount, *by])
            .try_to::<Obj>()
            .is_ok_and(|result| {
                result.get("ok").booleanize() && num(&result, "value").abs() < 0.00001
            });
    }
    let left = hurt_native(damage, id, amount, by);
    (0.0..0.00001).contains(&left)
}

/// `GSPropDamage.hurt`: the health left, 0 when that broke it, or one of the refusals above.
#[allow(clippy::cast_precision_loss)] // single-digit codes
fn hurt_native(damage: &mut Obj, id: i64, amount: f64, by: &StringName) -> f64 {
    if !damage.get("authoritative").booleanize() {
        return NOT_OURS as f64;
    }
    if amount <= 0.0 {
        return NO_AMOUNT as f64;
    }
    let prop = match breakable(damage, id, by) {
        Ok(prop) => prop,
        Err(why) => return why as f64,
    };
    let mut health = damage.get("_health").to::<VarDictionary>();
    let left = (health.get(id).map_or(0.0, |old| old.to::<f64>()) - amount).max(0.0);
    health.set(id, left);
    if left > 0.0 {
        damage.emit_signal("damaged", vslice![prop, amount, left, *by]);
    } else {
        finish(damage, &prop, by);
    }
    left
}

/// [`hurt_native`], a script's own `hurt` first: the health left, or below 0 when it was refused.
pub(crate) fn hurt_left(damage: &mut Obj, id: i64, amount: f64, by: &StringName) -> f64 {
    if DAMAGE.extends(damage) && DAMAGE.own(damage) & 8 == 0 {
        return hurt_native(damage, id, amount, by);
    }
    damage
        .call("hurt", vslice![id, amount, *by])
        .try_to::<Obj>()
        .ok()
        .filter(|result| result.get("ok").booleanize())
        .map_or(-1.0, |result| num(&result, "value"))
}

#[godot_api]
impl GSSimPropsRuntime {
    #[func]
    fn rebuild(&self, mut cache: Obj, props: AnyDictionary) {
        crate::calls::hit("GSSimPropsRuntime.rebuild");
        rebuild(&mut cache, props)
    }
    #[func]
    fn remove_prop(&self, mut spawner: Obj, id: i64, reason: StringName) -> bool {
        crate::calls::hit("GSSimPropsRuntime.remove_prop");
        remove(&mut spawner, id, reason)
    }
    #[func]
    fn impact(&self, mut damage: Obj, id: i64, speed: f64, by: StringName) -> bool {
        crate::calls::hit("GSSimPropsRuntime.impact");
        impact_native(&mut damage, id, Some(speed), &by)
    }
    /// The health left, or why it was refused (below 0): `GSPropDamage._refused` words it.
    /// What a refused `hurt` or `break_now` means, in words, as `[code, message, detail]`.
    #[func]
    fn refusal(&self, damage: Obj, why: i64, id: i64, verb: GString) -> PackedStringArray {
        crate::calls::hit("GSSimPropsRuntime.refusal");
        refusal_of(&damage, why, id, &verb.to_string())
    }

    #[func]
    fn hurt(&self, mut damage: Obj, id: i64, amount: f64, by: StringName) -> f64 {
        crate::calls::hit("GSSimPropsRuntime.hurt");
        hurt_native(&mut damage, id, amount, &by)
    }
    /// 0, or why it was refused.
    #[func]
    fn break_now(&self, mut damage: Obj, id: i64, by: StringName) -> i64 {
        crate::calls::hit("GSSimPropsRuntime.break_now");
        match breakable(&damage, id, &by) {
            Ok(prop) => {
                finish(&mut damage, &prop, &by);
                0
            }
            Err(why) => why,
        }
    }
    #[func]
    fn break_prop(&self, mut damage: Obj, prop: Obj, by: StringName) {
        crate::calls::hit("GSSimPropsRuntime.break_prop");
        broken(&mut damage, &prop, &by)
    }
}
/// A refusal as `[code, message, detail]`, from the reason the hurt or break gave.
fn refusal_of(damage: &Obj, why: i64, id: i64, verb: &str) -> PackedStringArray {
    let (code, message, detail) = match why {
        NOT_OURS => (
            "forbidden",
            format!("Only an authoritative prop-damage node may {verb} a prop."),
            String::new(),
        ),
        NO_AMOUNT => (
            "invalid",
            "Damage must be positive.".to_string(),
            String::new(),
        ),
        NO_SPAWNER => ("state", "No spawner.".to_string(), String::new()),
        NO_PROP => ("invalid", "No such prop.".to_string(), id.to_string()),
        _ => {
            let name = obj(damage, "_spawner")
                .and_then(|spawner| prop_of(&spawner, id))
                .and_then(|prop| obj(&prop, "def"))
                .map_or_else(String::new, |mut def| {
                    def.call("name_or_id", &[]).stringify().to_string()
                });
            if why == UNBREAKABLE {
                (
                    "unsupported",
                    "That prop cannot be broken.".to_string(),
                    name,
                )
            } else {
                ("forbidden", "Its owner has protected it.".to_string(), name)
            }
        }
    };
    [code, &message, &detail]
        .iter()
        .map(|s| GString::from(*s))
        .collect()
}
