//! A shot's first model on the map, what it breaks, and what a moving brush
//! hears about it. A direct hit and an I/O input share the same damage state.

use crate::map_io::GSSimMapIo;
use godot::builtin::AnyArray;
use godot::classes::{
    PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D, RigidBody3D, rigid_body_3d::FreezeMode,
};
use godot::prelude::*;

use crate::map_entities::{event, key, kill, output, report, set_active};
use crate::map_movers::{flag, number, whole};
use crate::stock::Stock;

type Obj = Gd<Object>;
static WORLD: Stock = Stock::new("gs_map_world.gd", &["shoot"]);
static IO: Stock = Stock::new("gs_map_io.gd", &["hurt", "effect"]);
static GLASS: Stock = Stock::new("gs_map_glass.gd", &[]);
static MOVER: Stock = Stock::new("gs_map_mover_node.gd", &["shot", "has_spawnflag", "_press"]);
static BREAKABLE: Stock = Stock::new(
    "gs_map_breakable.gd",
    &["hurt", "_break", "_input", "_view_changed", "is_breakable"],
);
static PHYSBOX: Stock = Stock::new(
    "gs_map_physbox.gd",
    &[
        "hurt",
        "_break",
        "_input",
        "_view_changed",
        "_set_motion",
        "_apply_motion",
    ],
);

fn model(world: &Obj, mut node: Gd<Node>) -> Option<i64> {
    while node.instance_id() != world.instance_id() {
        if GLASS.extends(&node) {
            return node.get("model").try_to().ok();
        }
        if node.has_meta("model") {
            return node.get_meta("model").try_to().ok();
        }
        node = node.get_parent()?;
    }
    None
}

#[allow(clippy::too_many_arguments)] // Takes the values its script callers hold.
pub(crate) fn shoot(
    world: &mut Obj,
    space: Gd<PhysicsDirectSpaceState3D>,
    from: Vector3,
    to: Vector3,
    amount: f64,
    by: Variant,
    mask: i64,
    limit: f32,
) -> i64 {
    if WORLD.own(world) != 0 || !WORLD.extends(world) {
        return world
            .call("shoot", vslice![space, from, to, amount, by, mask, limit])
            .try_to_relaxed()
            .unwrap_or(-1);
    }
    trace(world, space, from, to, amount, by, mask, limit)
}

#[allow(clippy::too_many_arguments)] // Takes the values its script callers hold.
fn trace(
    world: &Obj,
    mut space: Gd<PhysicsDirectSpaceState3D>,
    from: Vector3,
    to: Vector3,
    amount: f64,
    by: Variant,
    mask: i64,
    limit: f32,
) -> i64 {
    let Ok(mut io) = world.get("io").try_to::<Obj>() else {
        return -1;
    };
    if !flag(&io, "authoritative") || amount <= 0.0 {
        return -1;
    }
    let Some(mut query) = PhysicsRayQueryParameters3D::create(from, to) else {
        return -1;
    };
    query.set_collision_mask(mask as u32);
    let hit = space.intersect_ray(&query);
    let Some(at) = hit.get("position").and_then(|v| v.try_to::<Vector3>().ok()) else {
        return -1;
    };
    if limit >= 0.0 && from.distance_to(at) > limit + 0.01 {
        return -1;
    }
    let Some(body) = hit
        .get("collider")
        .and_then(|v| v.try_to::<Gd<Node>>().ok())
    else {
        return -1;
    };
    let Some(model) = model(world, body).filter(|i| *i > 0) else {
        return -1;
    };
    let tag = format!("*{model}");
    let Ok(nodes) = io.get("entities").try_to::<AnyArray>() else {
        return -1;
    };
    for node in nodes.iter_shared().filter_map(|v| v.try_to::<Obj>().ok()) {
        if (BREAKABLE.extends(&node) || MOVER.extends(&node))
            && key(&node, "model").to_string() == tag
        {
            let index = whole(&node, "index");
            hurt(&mut io, index, amount, at, by);
            return index;
        }
    }
    -1
}

fn shot(io: &mut Obj, node: &mut Obj, amount: f64, actor: Variant) -> bool {
    let Ok(record) = node.get("mover").try_to::<Obj>() else {
        return false;
    };
    if !flag(node, "alive") || amount <= 0.0 {
        return false;
    }
    output(io, node, "OnDamaged", actor.clone(), GString::new());
    if record.get("kind").to_string().ends_with("button")
        && key(node, "spawnflags").to_float() as i64 & 512 != 0
        && !flag(node, "locked")
    {
        crate::map_orders::press(io, node, &record, actor);
    }
    true
}

fn motion(io: &mut Obj, node: &mut Obj, on: bool, actor: Variant) {
    if flag(node, "motion") == on {
        return;
    }
    node.set("motion", &on.to_variant());
    if let Ok(mut body) = node.get("body").try_to::<Gd<RigidBody3D>>() {
        body.set_freeze_enabled(!on || !flag(io, "authoritative"));
        body.set_freeze_mode(FreezeMode::STATIC);
    }
    report(io, node, "motion", on.to_variant());
    if on {
        output(io, node, "OnMotionEnabled", actor, GString::new());
    }
}

fn health(io: &mut Obj, node: &Obj, actor: Variant) {
    let value = node.get("health");
    output(io, node, "OnHealthChanged", actor, value.stringify());
    report(io, node, "health", value);
}

fn shatter(io: &mut Obj, node: &mut Obj, actor: Variant, at: Vector3) {
    if flag(node, "broken") {
        return;
    }
    node.set("broken", &true.to_variant());
    node.set("_hit_at", &at.to_variant());
    node.set("health", &0.0.to_variant());
    output(io, node, "OnBreak", actor, GString::new());
    let drop = key(node, "spawnobject").to_float() as i64;
    if drop > 0 {
        event(
            io,
            "spawn_object",
            vdict! {"entity" => &node.get("index"),"name" => &node.get("targetname"),"object" => drop,"at" => at},
        );
    }
    report(io, node, "broken", true.to_variant());
    effect(io, "break", node, true);
    kill(io, node);
}

fn damage(io: &mut Obj, node: &mut Obj, amount: f64, at: Vector3, actor: Variant) -> bool {
    if PHYSBOX.extends(node) && !flag(node, "motion") {
        let wake = number(node, "_wake_damage");
        if wake > 0.0 && amount >= wake {
            motion(io, node, true, actor.clone());
        }
    }
    let hp = number(node, "health");
    if !flag(io, "authoritative")
        || !flag(node, "alive")
        || flag(node, "broken")
        || hp <= 0.0
        || flag(node, "_damage_blocked")
        || amount <= 0.0
        || amount < number(node, "min_damage")
    {
        return false;
    }
    node.set("health", &(hp - amount).to_variant());
    output(io, node, "OnTakeDamage", actor.clone(), GString::new());
    if number(node, "health") <= 0.0 {
        shatter(io, node, actor, at);
        return true;
    }
    health(io, node, actor);
    false
}

fn custom(node: &Obj) -> bool {
    if PHYSBOX.extends(node) {
        PHYSBOX.own(node) != 0
    } else {
        BREAKABLE.own(node) != 0
    }
}

pub(crate) fn hurt(io: &mut Obj, index: i64, amount: f64, at: Vector3, by: Variant) -> bool {
    if IO.own(io) & 1 != 0 || !IO.extends(io) {
        return io.call("hurt", vslice![index, amount, at, by]).booleanize();
    }
    hurt_stock(io, index, amount, at, by)
}

fn hurt_stock(io: &mut Obj, index: i64, amount: f64, at: Vector3, by: Variant) -> bool {
    if !flag(io, "authoritative") {
        return false;
    }
    let Some(mut node) = io
        .get("_by_index")
        .to::<VarDictionary>()
        .get(index)
        .and_then(|v| v.try_to::<Obj>().ok())
    else {
        return false;
    };
    let taken = if MOVER.extends(&node) {
        if MOVER.own(&node) != 0 {
            node.call("shot", vslice![*io, amount, by]).booleanize()
        } else {
            shot(io, &mut node, amount, by)
        }
    } else if BREAKABLE.extends(&node) {
        if custom(&node) {
            node.call("hurt", vslice![*io, amount, at, by]).booleanize()
        } else {
            damage(io, &mut node, amount, at, by)
        }
    } else {
        return false;
    };
    crate::map_io::settle(io);
    taken
}

pub(crate) fn input(
    io: &mut Obj,
    node: &mut Obj,
    name: &str,
    param: &GString,
    actor: &Variant,
) -> Option<bool> {
    if !BREAKABLE.extends(node) || custom(node) {
        return None;
    }
    Some(input_stock(io, node, name, param, actor))
}

fn input_stock(io: &mut Obj, node: &mut Obj, name: &str, param: &GString, actor: &Variant) -> bool {
    let phys = PHYSBOX.extends(node);
    match name {
        "ignite" | "ignitelifetime" | "ignitenumhitpoints" => {}
        "break" | "shatter" => shatter(io, node, actor.clone(), Vector3::ZERO),
        "sethealth" | "addhealth" => {
            let hp = if name == "sethealth" {
                param.to_float().max(0.0)
            } else {
                number(node, "health") + param.to_float()
            };
            node.set("health", &hp.to_variant());
            if name == "sethealth" {
                let max = number(node, "max_health").max(hp);
                node.set("max_health", &max.to_variant());
            }
            health(io, node, actor.clone());
            if name == "sethealth" && number(node, "health") <= 0.0 && !flag(node, "broken") {
                shatter(io, node, actor.clone(), Vector3::ZERO);
            }
        }
        "removehealth" => {
            damage(io, node, param.to_float(), Vector3::ZERO, actor.clone());
        }
        "enablemotion" | "disablemotion" if phys => {
            motion(io, node, name == "enablemotion", actor.clone())
        }
        "enablemotion" | "disablemotion" => {
            if let Ok(mut body) = node.get("node").try_to::<Gd<RigidBody3D>>() {
                body.set_freeze_enabled(name == "disablemotion");
            }
        }
        "wake" | "sleep" if phys => {
            if let Ok(mut body) = node.get("body").try_to::<Gd<RigidBody3D>>() {
                body.set_sleeping(name == "sleep");
            }
            if name == "wake" {
                output(io, node, "OnAwakened", actor.clone(), GString::new());
            }
        }
        "disablefloating" | "forcedrop" if phys => {}
        "enable" | "disable" => node.set("_damage_blocked", &(name == "disable").to_variant()),
        _ => return false,
    }
    true
}

pub(crate) fn view(node: &Obj, key: &str, value: &Variant) -> bool {
    if !BREAKABLE.extends(node) || custom(node) {
        return false;
    }
    view_stock(node, key, value);
    true
}

fn view_stock(node: &Obj, key: &str, value: &Variant) {
    let broken = key == "broken" && value.booleanize();
    let removed = key == "alive" && !value.booleanize();
    if broken || removed || (key == "alive" && !flag(node, "broken")) {
        let model = node.get("node").try_to::<Gd<Node3D>>().ok();
        if let Ok(mut pane) = node.get("glass").try_to::<Gd<Node3D>>() {
            if broken {
                let mut at = node.get("_hit_at").try_to::<Vector3>().unwrap_or_default();
                if at == Vector3::ZERO
                    && let Some(model) = &model
                    && model.is_inside_tree()
                {
                    at = model.get_global_position();
                }
                crate::map_glass::broken(&mut pane, at, StringName::default());
            } else if !flag(node, "broken") {
                if removed {
                    crate::map_glass::remove(&mut pane);
                } else {
                    crate::map_glass::mend(&mut pane);
                }
            }
        }
        if (broken || removed)
            && let Some(model) = model
        {
            set_active(model, false);
        }
        if (broken || removed)
            && PHYSBOX.extends(node)
            && let Ok(mut body) = node.get("body").try_to::<Gd<RigidBody3D>>()
        {
            body.set_freeze_enabled(true);
        }
    }
}

pub(crate) fn effect(io: &mut Obj, name: &str, node: &Obj, on: bool) {
    if IO.own(io) & 2 != 0 {
        io.call("effect", vslice![name, *node, on]);
    } else {
        stock_effect(io, name, node, on);
    }
}

pub(crate) fn stock_effect(io: &mut Obj, name: &str, node: &Obj, on: bool) {
    if let Ok(send) = io.get("effect_fn").try_to::<Callable>()
        && send.is_valid()
    {
        if !crate::map_glass::effect(&send, name, node, on) {
            send.call(vslice![name, *node, on]);
        }
    } else {
        crate::map_entities::missing(io, &format!("effect.{name}"));
    }
}

#[godot_api(secondary)]
impl GSSimMapIo {
    #[func]
    #[allow(clippy::too_many_arguments)] // The arguments are the script API.
    fn shoot_map(
        &self,
        world: Obj,
        space: Gd<PhysicsDirectSpaceState3D>,
        from: Vector3,
        to: Vector3,
        amount: f64,
        by: Variant,
        mask: i64,
        limit: f32,
    ) -> i64 {
        crate::calls::hit("GSSimMapIo.shoot_map");
        trace(&world, space, from, to, amount, by, mask, limit)
    }
    #[func]
    fn hurt_entity(&self, mut io: Obj, index: i64, amount: f64, at: Vector3, by: Variant) -> bool {
        crate::calls::hit("GSSimMapIo.hurt_entity");
        hurt_stock(&mut io, index, amount, at, by)
    }
    #[func]
    fn hurt_pane(&self, amount: f64, at: Vector3, by: Variant, mut io: Obj, index: i64) -> bool {
        crate::calls::hit("GSSimMapIo.hurt_pane");
        hurt(&mut io, index, amount, at, by)
    }
    #[func]
    fn mover_shot(&self, mut io: Obj, mut node: Obj, amount: f64, actor: Variant) -> bool {
        crate::calls::hit("GSSimMapIo.mover_shot");
        shot(&mut io, &mut node, amount, actor)
    }
    #[func]
    fn breakable_hurt(
        &self,
        mut io: Obj,
        mut node: Obj,
        amount: f64,
        at: Vector3,
        actor: Variant,
    ) -> bool {
        crate::calls::hit("GSSimMapIo.breakable_hurt");
        damage(&mut io, &mut node, amount, at, actor)
    }
    #[func]
    fn breakable_input(
        &self,
        mut io: Obj,
        mut node: Obj,
        name: GString,
        param: GString,
        actor: Variant,
    ) -> bool {
        crate::calls::hit("GSSimMapIo.breakable_input");
        input_stock(&mut io, &mut node, &name.to_string(), &param, &actor)
    }
    #[func]
    fn breakable_view(node: Obj, key: GString, value: Variant) {
        crate::calls::hit("GSSimMapIo.breakable_view");
        view_stock(&node, &key.to_string(), &value)
    }
    #[func]
    fn physbox_view(&self, io: Obj, mut node: Obj) {
        crate::calls::hit("GSSimMapIo.physbox_view");
        let _entered = crate::stock::entered(&node, "tick_view");
        crate::map_movers::show_body(&mut node, &crate::map_movers::Now::read(io))
    }
}
