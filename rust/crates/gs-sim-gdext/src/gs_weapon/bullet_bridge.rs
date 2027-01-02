//! The GSWeaponBulletBridge handoff from a shot to simulated bullets and from a hit back to combat.
use crate::bullets::GSSimBullets;
use crate::gs_combat::{
    direct,
    resolve::{self, GSSimCombatShots},
};
use crate::stock::Stock;
use godot::builtin::AnyDictionary;
use godot::classes::Resource;
use godot::prelude::*;

type Obj = Gd<Object>;
const STEP: f64 = 1.0 / 120.0;
static BRIDGE: Stock = Stock::new(
    "gs_weapon_bullet_bridge.gd",
    &[
        "tick",
        "resolve_shot",
        "_flown",
        "_cast",
        "_rewind",
        "_restore",
        "_on_hit",
    ],
);
static BULLETS: Stock = Stock::new(
    "gs_weapon_bullets.gd",
    &[
        "step",
        "spawn",
        "count",
        "velocity_of",
        "_drop_cache",
        "despawn",
        "_remove",
    ],
);
static RULES: Stock = Stock::new("gs_weapon_ballistics_rules.gd", &["scaled"]);
static AMMO: Stock = Stock::new("gs_weapon_ammo_type.gd", &["alters_flight", "apply_to"]);
static TYPES: Stock = Stock::new("gs_weapon_ammo_types.gd", &["get_type"]);
static ZONES: Stock = Stock::new("gs_weapon_hitzones.gd", &["multiplier"]);
static COMBAT: Stock = Stock::new(
    "gs_combat_manager.gd",
    &["resolve_shot", "entity_id_of", "_entity_id_of"],
);
static DAMAGE: Stock = Stock::new("gs_damage.gd", &["scale_by"]);

fn custom(object: &Obj, stock: &Stock, hook: u32) -> bool {
    !stock.extends(object) || stock.own(object) & hook != 0
}

fn native(node: &Obj) -> Option<Gd<GSSimBullets>> {
    node.get("_native").try_to().ok()
}

fn step(node: Obj, now: f64) {
    let Some(bullets) = native(&node) else { return };
    if bullets.bind().count() == 0 {
        return;
    }
    let rate = node.get("tick_rate").to::<i64>();
    let subs = (1.0 / (rate as f64 * STEP)).round().max(1.0) as i64;
    let wind = node.get("wind").to::<Vector3>();
    let air = node
        .get("rules")
        .try_to::<Obj>()
        .map_or(wind, |rules| wind * rules.get("wind").to::<f64>() as f32);
    let world = if node.get("cast_fn") == node.get("_world_cast") {
        node.get("_world").try_to::<Obj>().ok()
    } else {
        None
    };
    let hooked = node.get("_hooked").booleanize();
    GSSimBullets::step(bullets, node, now, subs, STEP, air, world, hooked);
}

pub(crate) fn count(node: &mut Obj) -> i64 {
    if custom(node, &BULLETS, 4) {
        return node.call("count", &[]).to();
    }
    native(node).map_or(0, |bullets| bullets.bind().count())
}

pub(crate) fn remove(node: &mut Obj, id: i64) {
    if custom(node, &BULLETS, 96) {
        node.call("despawn", vslice![id]);
        return;
    }
    if let Some(mut bullets) = native(node) {
        let row = bullets.bind().find(id);
        if row >= 0 {
            bullets.bind_mut().remove(row)
        }
    }
}

pub(crate) fn fly(node: &mut Obj, now: f64) {
    if custom(node, &BULLETS, 1) {
        node.call("step", vslice![now]);
    } else {
        step(node.clone(), now)
    }
}

fn advance(bridge: &Obj, now: f64) {
    let Ok(mut node) = bridge.get("bullets").try_to::<Obj>() else {
        return;
    };
    fly(&mut node, now)
}

pub(crate) fn tick(bridge: &mut Obj, now: i64) {
    if custom(bridge, &BRIDGE, 1) {
        bridge.call("tick", vslice![now as f64]);
    } else {
        advance(bridge, now as f64)
    }
}

fn applies(node: &Obj, tuning: &Obj) -> bool {
    node.get("rules")
        .try_to::<Obj>()
        .is_ok_and(|rules| rules.get("enabled").booleanize())
        && tuning.get("muzzle_velocity").to::<f64>() > 0.0
}

fn multiply(tuning: &Obj, scales: &Obj, fields: &[(&str, &str)]) -> Obj {
    let Some(copy) = tuning
        .clone()
        .cast::<Resource>()
        .duplicate_resource_ex()
        .done_or_null()
    else {
        return tuning.clone();
    };
    let mut copy = copy.upcast::<Object>();
    for &(name, scale) in fields {
        let value = copy.get(name).to::<f64>() * scales.get(scale).to::<f64>();
        copy.set(name, &value.to_variant());
    }
    copy
}

fn scaled(node: &Obj, tuning: &Obj) -> Obj {
    let key = tuning.instance_id().to_i64();
    let mut cache = node.get("_scaled").to::<VarDictionary>();
    if let Some(value) = cache.get(key) {
        return value.to();
    }
    let mut rules = node.get("rules").to::<Obj>();
    let copy = if custom(&rules, &RULES, 1) {
        rules.call("scaled", vslice![*tuning]).to()
    } else {
        multiply(
            tuning,
            &rules,
            &[
                ("muzzle_velocity", "velocity"),
                ("bullet_gravity", "drop"),
                ("drag", "drag"),
                ("max_range", "reach"),
            ],
        )
    };
    cache.set(key, &copy);
    let changed = Callable::from_object_method(node, "_drop_cache");
    if !rules.is_connected("changed", &changed) {
        rules.connect("changed", &changed);
    }
    copy
}

pub(crate) fn spawn(
    node: &mut Obj,
    owner: i64,
    origin: Vector3,
    dir: Vector3,
    tuning: &Obj,
    lag: f64,
) -> i64 {
    if custom(node, &BULLETS, 2) {
        return node
            .call("spawn", vslice![owner, origin, dir, *tuning, lag])
            .to();
    }
    spawn_stock(node, owner, origin, dir, tuning, lag)
}

fn spawn_stock(
    node: &mut Obj,
    owner: i64,
    origin: Vector3,
    dir: Vector3,
    tuning: &Obj,
    lag: f64,
) -> i64 {
    let Some(mut bullets) = native(node) else {
        return 0;
    };
    if !applies(node, tuning) {
        return 0;
    }
    let count = if BULLETS.own(node) & 4 != 0 {
        node.call("count", &[]).to()
    } else {
        bullets.bind().count()
    };
    if count >= node.get("rules").to::<Obj>().get("max_bullets").to::<f64>() as i64 {
        return 0;
    }
    let eff = scaled(node, tuning);
    let mut shots = node.get("_shots").to::<VarDictionary>();
    let n = shots.get(owner).map_or(0, |v| v.to::<i64>()) + 1;
    shots.set(owner, n);
    let interval = eff.get("tracer_interval").to::<i64>();
    let tracer = interval > 0 && n % interval == 0;
    let velocity = dir.try_normalized().unwrap_or(Vector3::ZERO)
        * eff.get("muzzle_velocity").to::<f64>() as f32;
    bullets
        .bind_mut()
        .spawn(owner, origin, velocity, eff, lag, tracer)
}

fn velocity(node: &mut Obj, id: i64) -> Vector3 {
    if custom(node, &BULLETS, 8) {
        return node.call("velocity_of", vslice![id]).to();
    }
    native(node).map_or(Vector3::ZERO, |bullets| bullets.bind().velocity_of(id))
}

fn ammo(bridge: &Obj, shot: &Obj) -> Option<Obj> {
    let mut types = bridge.get("ammo_types").try_to::<Obj>().ok()?;
    let id = shot
        .get_meta_ex("ammo")
        .default(&StringName::default().to_variant())
        .done();
    if custom(&types, &TYPES, 1) {
        return types.call("get_type", &[id]).try_to().ok();
    }
    types
        .get("_types")
        .to::<VarDictionary>()
        .get(&id)?
        .try_to()
        .ok()
}

fn flown(bridge: &mut Obj, tuning: &Obj, round: Option<&Obj>) -> Obj {
    if custom(bridge, &BRIDGE, 4) {
        return bridge
            .call(
                "_flown",
                vslice![
                    *tuning,
                    round.map(|round| round.to_variant()).unwrap_or_default()
                ],
            )
            .to();
    }
    let Some(round) = round else {
        return tuning.clone();
    };
    let alters = if custom(round, &AMMO, 1) {
        round.clone().call("alters_flight", &[]).booleanize()
    } else {
        ["velocity", "drag"]
            .into_iter()
            .any(|key| (round.get(key).to::<f64>() - 1.0).abs() >= 0.00001)
    };
    if !alters {
        return tuning.clone();
    }
    let key = varray![tuning.instance_id().to_i64(), round.instance_id().to_i64()];
    let mut cache = bridge.get("_flight").to::<VarDictionary>();
    if let Some(row) = cache.get(&key) {
        return row.to::<VarArray>().at(2).to();
    }
    let copy = if custom(round, &AMMO, 2) {
        round.clone().call("apply_to", vslice![*tuning]).to()
    } else {
        multiply(
            tuning,
            round,
            &[("muzzle_velocity", "velocity"), ("drag", "drag")],
        )
    };
    cache.set(&key, &varray![tuning, round, &copy]);
    copy
}

pub(crate) fn resolve_combat(mut combat: Obj, shot: Obj, view: f64) -> Obj {
    if custom(&combat, &COMBAT, 1) {
        combat
            .call("resolve_shot", vslice![shot, view])
            .try_to::<Obj>()
            .unwrap_or_else(|_| shot.clone())
    } else {
        if let Ok(native) = combat.get("_shots").try_to::<Gd<GSSimCombatShots>>() {
            native.bind().resolve(combat, shot.clone(), view)
        }
        shot
    }
}

fn resolve(bridge: &mut Obj, shot: Obj, tuning: Option<Obj>, view: f64) -> Obj {
    let result = resolve_combat(bridge.get("combat").to(), shot.clone(), view);
    let Ok(mut node) = bridge.get("bullets").try_to::<Obj>() else {
        return result;
    };
    let Some(tuning) = tuning else { return result };
    if !shot.get("deferred").booleanize() || !applies(&node, &tuning) {
        return result;
    }
    let lag = if view >= 0.0 {
        (shot.get("tick").to::<i64>() as f64 - view).max(0.0)
    } else {
        0.0
    };
    let round = ammo(bridge, &shot);
    let tuning = flown(bridge, &tuning, round.as_ref());
    let owner = shot.get("attacker").to::<i64>();
    let origin = shot.get("origin").to::<Vector3>();
    for direction in shot.get("pellets").to::<Array<Vector3>>().iter_shared() {
        let id = spawn(&mut node, owner, origin, direction, &tuning, lag);
        if id <= 0 {
            continue;
        }
        bridge.get("_shots").to::<VarDictionary>().set(id, &shot);
        let velocity = velocity(&mut node, id);
        bridge.emit_signal(
            "bullet_spawned",
            vslice![id, owner, shot.get("weapon_id"), origin, velocity],
        );
        if let Some(round) = round.as_ref() {
            bridge.get("_ammo").to::<VarDictionary>().set(id, round)
        }
    }
    result
}

pub(crate) fn resolve_shot(bridge: &mut Obj, shot: Obj, tuning: Option<Obj>, view: f64) -> Obj {
    if custom(bridge, &BRIDGE, 2) {
        return bridge
            .call("resolve_shot", vslice![shot, tuning, view])
            .try_to()
            .unwrap_or(shot);
    }
    resolve(bridge, shot, tuning, view)
}

fn multiplier(zones: &mut Obj, hit: &Obj, pierce: f64) -> f64 {
    let group = hit.get("group");
    let entity = hit.get("entity");
    if custom(zones, &ZONES, 1) {
        return zones
            .call("multiplier", vslice![group, entity, pierce])
            .to();
    }
    let mut armour = zones
        .get("armour")
        .to::<VarDictionary>()
        .get(&group)
        .map_or(0.0, |value| value.to::<f64>());
    if armour <= 0.0 {
        return 1.0;
    }
    let presence = zones.get("presence_fn").to::<Callable>();
    if presence.is_valid() {
        armour *= crate::game_frame::float(&presence.call(&[entity])).clamp(0.0, 1.0)
    }
    1.0 - armour * (1.0 - pierce.clamp(0.0, 1.0))
}

fn hitbox(damage: &mut Obj, box_: &Obj) {
    let scale = box_.get("damage_scale").to::<f64>();
    if custom(damage, &DAMAGE, 1) {
        damage.call("scale_by", vslice![scale, "hitbox"]);
        return;
    }
    if (scale - 1.0).abs() < 0.00001 {
        return;
    }
    let amount = damage.get("amount").to::<f64>() * scale;
    damage.set("amount", &amount.to_variant());
    let mut context = damage.get("context").to::<VarDictionary>();
    let mut scales = context
        .get("scales")
        .and_then(|v| v.try_to::<VarArray>().ok())
        .unwrap_or_default();
    scales.push(&GString::from(format!("hitbox x{scale:.3}").as_str()).to_variant());
    context.set("scales", &scales);
}

fn take(bridge: &Obj, key: &str, id: i64) -> Option<Obj> {
    bridge
        .get(key)
        .to::<VarDictionary>()
        .remove(id)?
        .try_to()
        .ok()
}

fn hit(bridge: &mut Obj, id: i64, owner: i64, info: AnyDictionary, distance: f64, mult: f64) {
    let shot = take(bridge, "_shots", id);
    let round = take(bridge, "_ammo", id);
    let Some(shot) = shot else { return };
    let Some(hit) = info.get("trace").and_then(|v| v.try_to::<Obj>().ok()) else {
        return;
    };
    if hit.get("blocked").booleanize() {
        return;
    }
    let Ok(entity) = hit.get("entity").try_to::<Obj>() else {
        return;
    };
    let mut combat = bridge.get("combat").to::<Obj>();
    let victim = if custom(&combat, &COMBAT, 6) {
        combat.call("entity_id_of", vslice![entity]).to()
    } else {
        combat
            .get("_owner_ids")
            .to::<VarDictionary>()
            .get(entity.instance_id().to_i64())
            .map_or(0, |v| v.to::<i64>())
    };
    if victim == 0 {
        return;
    }
    let mut kind = shot.get("damage_type");
    if kind.is_nil() {
        kind = direct::kind(&mut combat, StringName::default())
    }
    let mut scale = mult
        * round
            .as_ref()
            .map_or(1.0, |round| round.get("damage").to::<f64>());
    if let Ok(mut zones) = bridge.get("hitzones").try_to::<Obj>() {
        let pierce = round.map_or(0.0, |round| round.get("armour_pierce").to::<f64>());
        scale *= multiplier(&mut zones, &hit, pierce);
    }
    let amount = shot.get("damage").to::<f64>()
        * scale
        * combat
            .get("config")
            .to::<Obj>()
            .get("damage_scale")
            .to::<f64>();
    let Some(mut damage) = direct::make(owner, victim, amount, kind) else {
        return;
    };
    damage.set("hit_group", &hit.get("group"));
    damage.set("limb", &hit.get("limb"));
    damage
        .get("context")
        .to::<VarDictionary>()
        .set("entity", &entity);
    damage.set("point", &hit.get("point"));
    damage.set("distance", &distance.to_variant());
    damage.set("weapon_id", &shot.get("weapon_id"));
    damage.set("tick", &shot.get("tick"));
    if let Ok(box_) = hit.get("hitbox").try_to::<Obj>() {
        hitbox(&mut damage, &box_)
    }
    direct::apply(&mut combat, damage.clone());
    bridge.emit_signal("bullet_hit", vslice![id, damage]);
}

pub(crate) fn cast(
    call: &Callable,
    from: Vector3,
    to: Vector3,
    owner: i64,
) -> Option<AnyDictionary> {
    #[cfg(feature = "zombie")]
    if call.method_name() == Some("mirror_cast".into())
        && let Some(owner_node) = call.object()
        && let Ok(node) = owner_node.try_cast::<crate::zz_ballistics::GSSimZzBallistics>()
    {
        return Some(node.bind().mirror_cast(from, to, owner).to_variant().to());
    }
    if call.method_name() == Some(StringName::from("_cast"))
        && let Some(mut bridge) = call.object()
        && !custom(&bridge, &BRIDGE, 8)
    {
        return Some(
            resolve::bullets::cast(&mut bridge, from, to, owner)
                .to_variant()
                .to(),
        );
    }
    call.call(vslice![from, to, owner]).try_to().ok()
}

pub(crate) fn rewind(call: &Callable, tick: f64) {
    if call.method_name() == Some(StringName::from("_rewind"))
        && let Some(bridge) = call.object()
        && !custom(&bridge, &BRIDGE, 16)
    {
        let rewind = bridge
            .get("combat")
            .to::<Obj>()
            .get("rewind_fn")
            .to::<Callable>();
        if rewind.is_valid() {
            rewind.call(vslice![tick]);
        }
        return;
    }
    call.call(vslice![tick]);
}

pub(crate) fn restore(call: &Callable) {
    if call.method_name() == Some(StringName::from("_restore"))
        && let Some(bridge) = call.object()
        && !custom(&bridge, &BRIDGE, 32)
    {
        let restore = bridge
            .get("combat")
            .to::<Obj>()
            .get("restore_fn")
            .to::<Callable>();
        if restore.is_valid() {
            restore.call(&[]);
        }
        return;
    }
    call.call(&[]);
}

#[godot_api(secondary)]
impl GSSimBullets {
    #[func]
    fn step_node(node: Obj, now: f64) {
        step(node, now)
    }
    #[func]
    fn spawn_node(
        mut node: Obj,
        owner: i64,
        origin: Vector3,
        dir: Vector3,
        tuning: Option<Obj>,
        lag: f64,
    ) -> i64 {
        tuning.map_or(0, |tuning| {
            spawn_stock(&mut node, owner, origin, dir, &tuning, lag)
        })
    }
    #[func]
    fn bridge_tick(bridge: Obj, now: f64) {
        advance(&bridge, now)
    }
    #[func]
    fn bridge_resolve(mut bridge: Obj, shot: Obj, tuning: Option<Obj>, view: f64) -> Obj {
        resolve(&mut bridge, shot, tuning, view)
    }
    #[func]
    fn bridge_cast(mut bridge: Obj, from: Vector3, to: Vector3, owner: i64) -> VarDictionary {
        resolve::bullets::cast(&mut bridge, from, to, owner)
    }
    // Not bound: a listener may fire or remove a bullet while the hit is dealt.
    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)] // The arguments are the script API.
    fn bridge_hit(
        _this: Gd<Self>,
        id: i64,
        owner: i64,
        info: AnyDictionary,
        distance: f64,
        mult: f64,
        _tuning: Obj,
        mut bridge: Obj,
    ) {
        hit(&mut bridge, id, owner, info, distance, mult)
    }
    #[func]
    fn bridge_expired(&self, id: i64, bridge: Obj) {
        take(&bridge, "_shots", id);
        take(&bridge, "_ammo", id);
    }
    #[func(gd_self)]
    fn bridge_rewinding(_this: Gd<Self>, owner: i64, mut bridge: Obj) {
        bridge.emit_signal("rewinding", vslice![owner]);
    }
}
