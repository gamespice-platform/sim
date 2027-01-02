//! Trigger inputs and contact edges. The volume sweep has already chosen the
//! bodies; each entry, departure and repeated output preserves the queue order.

use crate::map_io::GSSimMapIo;
use godot::builtin::AnyDictionary;
use godot::prelude::*;

use crate::map_entities::{damage, event, key, kill, move_body, output, report};
use crate::map_movers::{flag, number, whole};
use crate::map_queue::{resolve, schedule, ticks_for};
use crate::stock::Stock;

type Obj = Gd<Object>;

static ENTITY: Stock = Stock::new(
    "gs_map_entity.gd",
    &["body_enter", "body_leave", "flag", "_key_changed"],
);
static TRIGGER: Stock = Stock::new(
    "gs_map_trigger.gd",
    &[
        "body_enter",
        "body_leave",
        "body_inside",
        "_activate",
        "touch",
        "_input",
    ],
);
static HURT: Stock = Stock::new(
    "gs_map_hurt.gd",
    &[
        "body_enter",
        "body_leave",
        "_start",
        "_think",
        "_input",
        "_enabled_changed",
    ],
);
static SCAPE: Stock = Stock::new(
    "gs_map_trigger_soundscape.gd",
    &[
        "body_enter",
        "body_leave",
        "_listen",
        "_targets",
        "_enabled_changed",
    ],
);
static SOUND: Stock = Stock::new("gs_map_soundscape.gd", &[]);
static TELEPORT: Stock = Stock::new("gs_map_teleport.gd", &["_input"]);
static VOLUME: Stock = Stock::new("gs_map_volume_node.gd", &["_enter", "_leave", "_teleport"]);
static IO: Stock = Stock::new("gs_map_io.gd", &["schedule_self", "find"]);

fn fire(io: &mut Obj, node: &Obj, name: &str, actor: Variant) {
    output(io, node, name, actor, GString::new());
}

pub(crate) fn activate(io: &mut Obj, node: &mut Obj, actor: Variant) {
    let now = whole(io, "now");
    if now < whole(node, "_blocked_until") {
        return;
    }
    fire(io, node, "OnTrigger", actor);
    if node.get("classname").to_string().to_lowercase() == "trigger_once" {
        kill(io, node);
    } else {
        let wait = number(node, "_wait");
        if wait > 0.0 {
            let until = now + ticks_for(io, wait);
            node.set("_blocked_until", &until.to_variant());
        }
    }
    let now = io.get("now");
    report(io, node, "triggered", now);
}

fn touch(io: &mut Obj, node: &mut Obj, actor: Variant) {
    if flag(node, "enabled") {
        fire(io, node, "OnStartTouch", actor.clone());
        activate(io, node, actor);
    }
}

fn trigger_edge(io: &mut Obj, node: &mut Obj, info: &AnyDictionary, entering: bool) {
    let Ok(mut inside) = node.get("_touching").try_to::<VarDictionary>() else {
        return;
    };
    let id = info.get("id").unwrap_or_default();
    let body = info.get("body").unwrap_or_default();
    if entering {
        if !flag(node, "enabled") {
            return;
        }
        if inside.is_empty() {
            fire(io, node, "OnStartTouchAll", body.clone());
        }
        inside.set(&id, &info.to_variant());
        touch(io, node, body);
    } else if inside.remove(&id).is_some() {
        fire(io, node, "OnEndTouch", body.clone());
        if inside.is_empty() {
            fire(io, node, "OnEndTouchAll", body);
        }
    }
}

fn queue_hurt(io: &mut Obj, node: &Obj, delay: f64) {
    let generation = GString::from(&whole(node, "_gen").to_string());
    if IO.own(io) & 1 != 0 {
        io.call(
            "schedule_self",
            vslice![*node, "__think", generation, delay],
        );
    } else {
        schedule(io, node.clone(), "__think".into(), generation, delay);
    }
}

fn start(io: &mut Obj, node: &mut Obj) {
    node.set("_thinking", &true.to_variant());
    let generation = whole(node, "_gen") + 1;
    node.set("_gen", &generation.to_variant());
    queue_hurt(io, node, 0.0);
}

fn hurt_edge(io: &mut Obj, node: &mut Obj, info: &AnyDictionary, entering: bool) {
    let Ok(mut inside) = node.get("_touching").try_to::<VarDictionary>() else {
        return;
    };
    let id = info.get("id").unwrap_or_default();
    let body = info.get("body").unwrap_or_default();
    if entering {
        if !flag(node, "enabled") {
            return;
        }
        inside.set(&id, &info.to_variant());
        fire(io, node, "OnStartTouch", body);
        if !flag(node, "_thinking") {
            start(io, node);
        }
    } else if inside.remove(&id).is_some() {
        if let Ok(mut hits) = node.get("_hits").try_to::<VarDictionary>() {
            hits.remove(&id);
        }
        fire(io, node, "OnEndTouch", body);
        if !flag(node, "enabled") && inside.is_empty() {
            node.set("_thinking", &false.to_variant());
        }
    }
}

fn think(io: &mut Obj, node: &mut Obj) {
    let Ok(inside) = node.get("_touching").try_to::<VarDictionary>() else {
        return;
    };
    if !flag(node, "enabled") || inside.is_empty() {
        node.set("_thinking", &false.to_variant());
        return;
    }
    let Ok(mut hits) = node.get("_hits").try_to::<VarDictionary>() else {
        return;
    };
    for id in inside.keys_array().iter_shared() {
        let Some(info) = inside
            .get(&id)
            .and_then(|v| v.try_to::<AnyDictionary>().ok())
        else {
            continue;
        };
        let count = hits
            .get(&id)
            .and_then(|v| v.try_to_relaxed::<i64>().ok())
            .unwrap_or(0);
        if flag(node, "once") && count > 0 {
            continue;
        }
        let mut amount = number(node, "damage") * number(node, "period");
        if whole(node, "model") == 1 {
            amount *= 2.0_f64.powf(count as f64);
            let cap = number(node, "cap");
            if cap > 0.0 {
                amount = amount.min(cap);
            }
        }
        hits.set(&id, count + 1);
        let body = info.get("body").unwrap_or_default();
        damage(
            io,
            body.clone(),
            amount,
            &node.get("kind"),
            &node.to_variant(),
        );
        let force = node.get("force").try_to::<Vector3>().unwrap_or_default();
        if force != Vector3::ZERO {
            event(
                io,
                "damage_force",
                vdict! {"body" => &body,"force" => force,"source" => &*node},
            );
        }
        fire(io, node, "OnHurt", body.clone());
        if info.get("kind").is_none_or(|v| v.to_string() == "player") {
            fire(io, node, "OnHurtPlayer", body);
        }
    }
    if flag(node, "_thinking") {
        queue_hurt(io, node, number(node, "period"));
    }
}

fn soundscape(io: &mut Obj, node: &Obj, info: Option<&AnyDictionary>, entering: bool) {
    if entering && !flag(node, "enabled") {
        return;
    }
    let target = key(node, "soundscape");
    let targets = if IO.own(io) & 2 != 0 {
        io.call("find", &[target.to_variant()])
            .try_to::<VarArray>()
            .unwrap_or_default()
    } else {
        resolve(io, target, Variant::nil(), Variant::nil())
    };
    if let Ok(mut class) = io.get("_entity_type").try_to::<Obj>() {
        let rev = whole(&class, "state_rev") + 1;
        class.set("state_rev", &rev.to_variant());
    }
    for target in targets.iter_shared().filter_map(|t| t.try_to::<Obj>().ok()) {
        if !SOUND.extends(&target) {
            continue;
        }
        let Ok(mut listeners) = target.get("listeners").try_to::<VarDictionary>() else {
            continue;
        };
        if let Some(info) = info {
            let id = info.get("id").unwrap_or_default();
            if entering {
                listeners.set(&id, &info.to_variant());
            } else {
                listeners.remove(&id);
            }
        } else {
            listeners.clear();
        }
    }
}

fn edge(io: &mut Obj, node: &mut Obj, info: &AnyDictionary, entering: bool) {
    if (TRIGGER.extends(node) && TRIGGER.own(node) == 0)
        || (HURT.extends(node) && HURT.own(node) == 0)
        || (SCAPE.extends(node) && SCAPE.own(node) == 0)
    {
        edge_stock(io, node, info, entering);
    } else if ENTITY.own(node) & (if entering { 1 } else { 2 }) != 0 {
        node.call(
            if entering { "body_enter" } else { "body_leave" },
            vslice![*io, *info],
        );
    } else {
        fire(
            io,
            node,
            if entering {
                "OnStartTouch"
            } else {
                "OnEndTouch"
            },
            info.get("body").unwrap_or_default(),
        );
    }
}

fn edge_stock(io: &mut Obj, node: &mut Obj, info: &AnyDictionary, entering: bool) {
    if TRIGGER.extends(node) {
        trigger_edge(io, node, info, entering);
    } else if HURT.extends(node) {
        hurt_edge(io, node, info, entering);
    } else if SCAPE.extends(node) {
        soundscape(io, node, Some(info), entering);
    }
}

pub(crate) fn enabled(io: &mut Obj, node: &mut Obj, on: bool) -> bool {
    if (HURT.extends(node) && HURT.own(node) == 0) || (SCAPE.extends(node) && SCAPE.own(node) == 0)
    {
        enabled_stock(io, node, on);
        true
    } else {
        false
    }
}

fn enabled_stock(io: &mut Obj, node: &mut Obj, on: bool) {
    if HURT.extends(node) {
        if on
            && !flag(node, "_thinking")
            && node
                .get("_touching")
                .try_to::<VarDictionary>()
                .is_ok_and(|d| !d.is_empty())
        {
            start(io, node);
        }
    } else if SCAPE.extends(node) && !on {
        soundscape(io, node, None, false);
    }
}

pub(crate) fn input(
    io: &mut Obj,
    node: &mut Obj,
    name: &str,
    param: &GString,
    actor: &Variant,
) -> Option<bool> {
    if (TRIGGER.extends(node) && TRIGGER.own(node) == 0)
        || (HURT.extends(node) && HURT.own(node) == 0)
        || (TELEPORT.extends(node) && TELEPORT.own(node) == 0)
    {
        Some(input_stock(io, node, name, param, actor))
    } else {
        None
    }
}

fn input_stock(io: &mut Obj, node: &mut Obj, name: &str, param: &GString, actor: &Variant) -> bool {
    if TRIGGER.extends(node) {
        if name != "touch" {
            return false;
        }
        touch(io, node, actor.clone());
    } else if HURT.extends(node) {
        match name {
            "__think" => {
                if flag(node, "_thinking") && param.to_string() == whole(node, "_gen").to_string() {
                    think(io, node);
                }
            }
            "setdamage" => node.set("damage", &param.to_float().to_variant()),
            _ => return false,
        }
    } else if TELEPORT.extends(node) {
        if name != "setremotedestination" {
            return false;
        }
        let target = param.to_string().trim().to_variant();
        if let Ok(mut keys) = node.get("keys").try_to::<VarDictionary>() {
            keys.set("target", &target);
        }
        if ENTITY.own(node) & 8 != 0 {
            node.call("_key_changed", vslice![*io, "target", target]);
        }
        report(io, node, "target", target);
    } else {
        return false;
    }
    true
}

fn destination(io: &Obj, name: &GString) -> Option<VarDictionary> {
    let table = io.get("destinations").try_to::<VarDictionary>().ok()?;
    if let Some(dest) = table
        .get(name)
        .and_then(|v| v.try_to::<VarDictionary>().ok())
    {
        return Some(dest);
    }
    let lower = name.to_string().to_lowercase();
    table.iter_shared().find_map(|(key, v)| {
        (key.to_string().to_lowercase() == lower)
            .then(|| v.try_to::<VarDictionary>().ok())
            .flatten()
    })
}

fn point(dest: &VarDictionary) -> Option<Vector3> {
    let row = dest.get("at")?.try_to::<godot::builtin::AnyArray>().ok()?;
    let at = |i| row.get(i)?.try_to_relaxed::<f32>().ok();
    Some(Vector3::new(at(0)?, at(1)?, at(2)?))
}

fn teleport(io: &mut Obj, volume: &Obj, entity: Option<&Obj>, info: &AnyDictionary) {
    let record = volume
        .get("record")
        .try_to::<VarDictionary>()
        .unwrap_or_default();
    let mut target = volume.get("target").stringify();
    if let Some(entity) = entity {
        let live = key(entity, "target");
        if !live.is_empty()
            && live
                != record
                    .get("retargeted_from")
                    .map(|v| v.stringify())
                    .unwrap_or_default()
        {
            target = live;
        }
    }
    let Some(dest) = destination(io, &target).filter(|d| !d.is_empty()) else {
        crate::map_queue::count(io, "unresolved", &format!("teleport:{target}").to_variant());
        return;
    };
    let Some(mut pos) = point(&dest) else {
        return;
    };
    let mut yaw = dest
        .get("yaw")
        .and_then(|v| v.try_to_relaxed::<f64>().ok())
        .unwrap_or(0.0);
    let mut landmark = entity.map(|e| key(e, "landmark")).unwrap_or_default();
    if landmark.is_empty() {
        landmark = record
            .get("landmark")
            .map(|v| v.stringify())
            .unwrap_or_default();
    }
    let own_yaw = info.get("yaw").and_then(|v| v.try_to_relaxed::<f64>().ok());
    let from = if landmark.is_empty() {
        None
    } else {
        destination(io, &landmark).and_then(|d| point(&d))
    };
    if let Some(from) = from {
        pos += info
            .get("position")
            .and_then(|v| v.try_to::<Vector3>().ok())
            .unwrap_or_default()
            - from;
        let snap = entity.map_or_else(
            || {
                record
                    .get("landmark_angles")
                    .is_some_and(|v| v.booleanize())
            },
            |e| key(e, "uselandmarkangles").to_float() != 0.0,
        );
        if !snap {
            yaw = own_yaw.unwrap_or(yaw);
        }
    } else if whole(volume, "spawnflags") & 32 != 0 {
        yaw = own_yaw.unwrap_or(yaw);
    }
    let body = info.get("body").unwrap_or_default();
    let pose = Transform3D::new(
        Basis::from_axis_angle(Vector3::UP, yaw.to_radians() as f32),
        pos,
    );
    move_body(io, body.clone(), pose.to_variant());
    event(
        io,
        "teleport",
        vdict! {"body" => &body,"to" => &target,"position" => pos},
    );
}

pub(crate) fn volume_edge(io: &mut Obj, node: &mut Obj, info: &Variant, entering: bool) {
    if VOLUME.own(node) & (if entering { 1 } else { 2 }) != 0 {
        node.call(
            if entering { "_enter" } else { "_leave" },
            vslice![*io, *info],
        );
        return;
    }
    volume_edge_stock(io, node, info, entering);
}

fn volume_edge_stock(io: &mut Obj, node: &mut Obj, info: &Variant, entering: bool) {
    let Ok(info) = info.try_to::<AnyDictionary>() else {
        return;
    };
    let mut entity = node.get("entity").try_to::<Obj>().ok();
    if let Some(entity) = entity.as_mut() {
        edge(io, entity, &info, entering);
    }
    let Ok(volume) = node.get("volume").try_to::<Obj>() else {
        return;
    };
    match volume.get("kind").to_string().as_str() {
        "teleport" if entering => {
            if VOLUME.own(node) & 4 != 0 {
                node.call("_teleport", vslice![*io, info]);
            } else {
                teleport(io, &volume, entity.as_ref(), &info);
            }
        }
        "gravity" => {
            let persist = entity
                .as_ref()
                .is_some_and(|e| key(e, "persist").to_float() != 0.0);
            if !entering && persist {
                return;
            }
            let scale = if entering {
                volume
                    .get("record")
                    .try_to::<VarDictionary>()
                    .ok()
                    .and_then(|d| d.get("gravity"))
                    .and_then(|v| v.try_to_relaxed::<f64>().ok())
                    .unwrap_or(1.0)
            } else {
                1.0
            };
            event(
                io,
                "gravity",
                vdict! {"body" => &info.get("body").unwrap_or_default(),"scale" => scale,"inside" => entering},
            );
        }
        _ => {}
    }
}

#[godot_api(secondary)]
impl GSSimMapIo {
    #[func]
    fn trigger_input(
        &self,
        mut io: Obj,
        mut node: Obj,
        name: GString,
        param: GString,
        actor: Variant,
    ) -> bool {
        crate::calls::hit("GSSimMapIo.trigger_input");
        input_stock(&mut io, &mut node, &name.to_string(), &param, &actor)
    }
    #[func]
    fn trigger_edge(&self, mut io: Obj, mut node: Obj, info: AnyDictionary, entering: bool) {
        crate::calls::hit("GSSimMapIo.trigger_edge");
        edge_stock(&mut io, &mut node, &info, entering);
    }
    #[func]
    fn trigger_enabled(&self, mut io: Obj, mut node: Obj, on: bool) {
        crate::calls::hit("GSSimMapIo.trigger_enabled");
        enabled_stock(&mut io, &mut node, on);
    }
    #[func]
    fn trigger_touch(&self, mut io: Obj, mut node: Obj, actor: Variant) {
        crate::calls::hit("GSSimMapIo.trigger_touch");
        touch(&mut io, &mut node, actor);
    }
    #[func]
    fn trigger_activate(&self, mut io: Obj, mut node: Obj, actor: Variant) {
        crate::calls::hit("GSSimMapIo.trigger_activate");
        activate(&mut io, &mut node, actor);
    }
    #[func]
    fn volume_edge(&self, mut io: Obj, mut node: Obj, info: Variant, entering: bool) {
        crate::calls::hit("GSSimMapIo.volume_edge");
        volume_edge_stock(&mut io, &mut node, &info, entering);
    }
    #[func]
    fn teleport(&self, mut io: Obj, node: Obj, info: AnyDictionary) {
        crate::calls::hit("GSSimMapIo.teleport");
        if let Ok(volume) = node.get("volume").try_to::<Obj>() {
            let entity = node.get("entity").try_to::<Obj>().ok();
            teleport(&mut io, &volume, entity.as_ref(), &info);
        }
    }
}
