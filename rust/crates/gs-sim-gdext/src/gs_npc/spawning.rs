//! Shared 2D and 3D spawn path, using the spawner's resource cache and
//! deterministic streams. Brains are attached after the NPC is indexed.
use crate::any_dict::{AnyPush as _, AnySet as _};
use super::{ticks::GSSimNpcSpawnerTick, turns::GSSimNpcPacing};
use crate::{
    game_frame::{num, obj},
    random::{child, mix, unit_at},
    stock::Stock,
};
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{Node, Node2D, Node3D, PackedScene, ResourceLoader};
use godot::prelude::*;
type Obj = Gd<Object>;
static SPAWNER: Stock = Stock::new(
    "gs_npc_spawner.gd",
    &[
        "spawn",
        "spawn_2d",
        "_refuse",
        "_resource",
        "_resolve_world",
        "world_cost",
        "count_of",
        "has_nav",
    ],
);
static SPAWNING: Stock = Stock::new(
    "gs_npc_spawning.gd",
    &[
        "spawn",
        "spawn_2d",
        "may_spawn",
        "place",
        "attach_brain",
        "seed_for",
    ],
);
static CATALOGUE: Stock = Stock::new("gs_npc_catalogue.gd", &["get_npc", "_reindex"]);
static PACER: Stock = Stock::new("gs_npc_pacing.gd", &["added", "changed"]);
static BRAIN: Stock = Stock::new("gs_npc_brain.gd", &["bind"]);
static NAV: Stock = Stock::new(
    "gs_npc_nav_data.gd",
    &["nearest_point", "nearest_point_where"],
);

fn table(of: &Obj, key: &str) -> AnyDictionary {
    of.get(key).to()
}
fn number(of: &Obj, key: &str) -> i64 {
    of.get(key).try_to().unwrap_or_default()
}

fn refused(s: &mut Obj, owner: &StringName, id: &StringName, error: &str) {
    if SPAWNER.own(s) & 4 != 0 {
        s.call("_refuse", vslice![*owner, *id, error]);
        return;
    }
    let refusal_count = (number(s, "refusal_count") + 1).to_variant();
    s.set(
        "refusal_count",
        &refusal_count,
    );
    s.emit_signal("refused", vslice![*owner, *id, error]);
}

pub(crate) fn def_of(catalogue: &mut Obj, id: &StringName) -> Option<Obj> {
    if !CATALOGUE.extends(catalogue) || CATALOGUE.own(catalogue) != 0 {
        return catalogue.call("get_npc", vslice![*id]).try_to().ok();
    }
    let mut indexed = table(catalogue, "_by_id");
    let defs = catalogue.get("npcs").to::<AnyArray>();
    if indexed.len() != defs.len() {
        indexed.clear();
        for def in defs.iter_shared().filter_map(|v| v.try_to::<Obj>().ok()) {
            indexed.set(&def.get("id"), &def);
        }
    }
    indexed.get(id)?.try_to().ok()
}

fn budget(s: &mut Obj, def: &Obj, owner: &StringName) -> Option<&'static str> {
    let limits = obj(s, "limits")?;
    let interval = num(&limits, "spawn_interval");
    if interval > 0.
        && let Some(last) = table(s, "_last_spawn").get(owner)
        && num(s, "_now") - crate::game_frame::float(&last) < interval
    {
        return Some("Spawning too fast.");
    }
    let cap = number(&limits, "world_budget");
    if cap > 0 {
        let cost = if SPAWNER.own(s) & 32 != 0 {
            s.call("world_cost", &[]).to::<i64>()
        } else {
            table(s, "_npcs")
                .values_array()
                .iter_shared()
                .filter_map(|v| v.try_to::<Obj>().ok())
                .filter_map(|npc| obj(&npc, "def"))
                .map(|def| number(&def, "cost"))
                .sum()
        };
        if cost + number(def, "cost") > cap {
            return Some("The world is at its NPC budget.");
        }
    }
    let max = number(&limits, "per_kind_cap");
    if max > 0 {
        let kind = def.get("id");
        let count = if SPAWNER.own(s) & 64 != 0 {
            s.call("count_of", vslice![kind]).to::<i64>()
        } else {
            table(s, "_by_kind").get(&kind).map_or(0, |v| v.to())
        };
        if count >= max {
            return Some("There are already as many of those as this server allows.");
        }
    }
    None
}

pub(crate) fn nearest(data: &mut Obj, point: Vector3, radius: f64) -> Option<Vector3> {
    #[cfg(feature = "navbuild")]
    let index = if NAV.extends(data) && NAV.own(data) == 0 {
        crate::navpoints::ensure(data);
        let native = data
            .get("_native_points")
            .try_to::<Gd<crate::navpoints::GSSimNavPoints>>()
            .ok()?;
        let limit = if radius < 0. {
            num(data, "point_radius")
        } else {
            radius
        };
        native.bind().nearest(point, limit)
    } else {
        data.call("nearest_point", vslice![point, radius]).to()
    };
    #[cfg(not(feature = "navbuild"))]
    let index = data
        .call("nearest_point", vslice![point, radius])
        .to::<i64>();
    data.get("points")
        .to::<PackedVector3Array>()
        .get(usize::try_from(index).ok()?)
}

fn place(s: &mut Obj, point: Vector3) -> Option<Vector3> {
    let Some(limits) = obj(s, "limits") else {
        return Some(point);
    };
    if !limits.get("require_navigable_spawn").booleanize() {
        return Some(point);
    }
    let has_nav = if SPAWNER.own(s) & 128 != 0 {
        s.call("has_nav", &[]).booleanize()
    } else {
        super::director::finds_paths(s)
    };
    if !has_nav {
        return Some(point);
    }
    let mut data = obj(s, "nav").and_then(|nav| obj(&nav, "data"))?;
    nearest(&mut data, point, num(&limits, "spawn_snap_radius"))
}

fn scene(s: &mut Obj, path: &GString) -> Option<Gd<PackedScene>> {
    let mut held = table(s, "_held");
    if let Some(scene) = held.get(path) {
        return scene.try_to().ok();
    }
    if SPAWNER.own(s) & 8 != 0 {
        return s.call("_resource", vslice![*path]).try_to().ok();
    }
    let loaded = ResourceLoader::singleton().load(path)?;
    held.set(path, &loaded);
    loaded.try_cast().ok()
}

fn seed(s: &Obj, subject: i64, from_game: bool) -> i64 {
    let root = mix(number(s, "seed_base") as u64);
    let stream = child(root, if from_game { "npc_id" } else { "npc" });
    let key = mix(stream ^ mix(subject as u64));
    let span = 0x7ffffffe;
    2 + (unit_at(key, 0) * span as f64) as i64 % span
}

fn pacing(s: &Obj, npc: &Obj, attached: bool) {
    let Some(mut pacing) = obj(s, "_pacing") else {
        return;
    };
    if !PACER.extends(&pacing) || PACER.own(&pacing) != 0 {
        if attached {
            pacing.call("changed", vslice![*npc, true]);
        } else {
            pacing.call("added", vslice![*npc]);
        }
    } else if let Ok(mut turns) = pacing.get("_turns").try_to::<Gd<GSSimNpcPacing>>() {
        if attached {
            GSSimNpcPacing::changed(turns, Some(npc.clone()), true);
        } else {
            turns.bind_mut().added(number(npc, "instance_id"));
        }
    }
}

/// The NPC stays when its brain does not load: an inert one beside this line says which script is broken.
fn brainless(def: &Obj, why: &str) {
    if let Some(mut log) = crate::zz_tick::global("GSLog") {
        let id = def.get("id").stringify().to_variant();
        let fields = vdict! {"npc": &id, "why": &why.to_variant()};
        log.call(
            "warn",
            &[
                "npc".to_variant(),
                "an NPC spawned without its brain".to_variant(),
                fields.to_variant(),
            ],
        );
    }
}

fn attach(layer: &mut Obj, s: &mut Obj, npc: &mut Obj, def: &Obj) {
    let path = def.get("brain_script_path").to::<GString>();
    if path.is_empty() {
        return;
    }
    let fallback = |layer: &mut Obj, npc: &Obj| {
        let Ok(result) = layer.call("attach_brain", vslice![*npc]).try_to::<Obj>() else {
            return;
        };
        if !result.get("ok").booleanize() {
            let why = obj(&result, "error")
                .map_or_else(String::new, |error| error.get("message").to_string());
            brainless(def, &why);
        }
    };
    let Some(mut script) = table(s, "_held")
        .get(&path)
        .and_then(|v| v.try_to::<Obj>().ok())
    else {
        fallback(layer, npc);
        return;
    };
    if SPAWNING.own(layer) & 16 != 0 || !script.is_class("GDScript") {
        fallback(layer, npc);
        return;
    }
    let Some(mut brain) = script
        .call("new", &[])
        .try_to::<Obj>()
        .ok()
        .filter(|b| BRAIN.extends(b))
    else {
        brainless(def, "A brain must extend gs_npc_brain.gd.");
        return;
    };
    npc.set("brain", &brain.to_variant());
    if BRAIN.own(&brain) & 1 != 0 {
        brain.call("bind", vslice![*npc, *s]);
    } else {
        brain.set("npc", &npc.to_variant());
        brain.set("director", &s.to_variant());
        if let Some(mut class) = crate::zz_tick::global("GSNpcPath") {
            brain.set("path", &class.call("new", &[]));
        }
        brain.call("_npc_ready", &[]);
    }
    pacing(s, npc, true);
}

fn adopt(
    layer: &mut Obj,
    s: &mut Obj,
    def: &Obj,
    mut body: Gd<Node>,
    owner: &StringName,
) -> Option<Obj> {
    let id = def.get("id").to::<StringName>();
    let world = if SPAWNER.own(s) & 16 == 0 && obj(s, "world_ref").is_none() {
        s.clone()
    } else if SPAWNER.own(s) & 16 == 0
        && let Some(world) = obj(s, "_world")
    {
        world
    } else {
        let result = s.call("_resolve_world", &[]).try_to::<Obj>().ok()?;
        if !result.get("ok").booleanize() {
            body.queue_free();
            let error = obj(&result, "error")
                .map_or_else(String::new, |error| error.get("message").to_string());
            refused(s, owner, &id, &error);
            return None;
        }
        obj(&result, "value")?
    };
    let mut world = world.try_cast::<Node>().ok()?;
    let mut class = crate::zz_tick::global("GSNpcInstance")?;
    let mut npc = class.call("new", &[]).try_to::<Obj>().ok()?;
    world.add_child(&body);
    let instance = body.instance_id().to_i64();
    npc.set("def", &def.to_variant());
    npc.set("node", &body.to_variant());
    npc.set("instance_id", &instance.to_variant());
    npc.set("owner_id", &owner.to_variant());
    npc.set("spawned_at", &s.get("_now"));
    npc.set("engaged_at", &s.get("_now"));
    npc.set("health", &def.get("max_health"));
    let serial = number(layer, "_spawn_serial") + 1;
    layer.set("_spawn_serial", &serial.to_variant());
    let source = s.get("seed_source").to::<Callable>();
    let subject = if source.is_valid() {
        source
            .call(vslice![npc])
            .try_to_relaxed::<i64>()
            .unwrap_or_default()
    } else {
        0
    };
    let provided = subject != 0;
    let subject = if provided { subject } else { serial };
    let chosen = if SPAWNING.own(layer) & 32 != 0 {
        layer.call("seed_for", vslice![subject, provided]).to()
    } else {
        seed(s, subject, provided)
    };
    npc.set("seed", &chosen.to_variant());
    table(s, "_npcs").set(instance, &npc);
    pacing(s, &npc, false);
    let mut kinds = table(s, "_by_kind");
    let count = kinds.get(&id).map_or(0, |v| v.to::<i64>());
    kinds.set(&id, count + 1);
    let mut owners = table(s, "_by_owner");
    let mut list = owners
        .get(owner)
        .and_then(|v| v.try_to::<AnyArray>().ok())
        .unwrap_or_else(|| {
            let entries = VarArray::new().upcast_any_array();
            owners.set(owner, entries.clone());
            entries
        });
    list.push(&instance.to_variant());
    table(s, "_last_spawn").set(owner, &s.get("_now"));
    let spawn_count = (number(s, "spawn_count") + 1).to_variant();
    s.set("spawn_count", &spawn_count);
    attach(layer, s, &mut npc, def);
    s.emit_signal("spawned", vslice![npc]);
    Some(npc)
}

#[derive(Clone, Copy)]
enum Pose {
    Spatial(Basis),
    Planar(f64),
}

fn make(
    layer: &mut Obj,
    id: StringName,
    at: Vector3,
    owner: StringName,
    pose: Pose,
) -> Option<Obj> {
    let mut s = obj(layer, "s")?;
    if !s.get("authoritative").booleanize() {
        refused(&mut s, &owner, &id, "This client may not spawn NPCs.");
        return None;
    }
    let Some(mut catalogue) = obj(&s, "catalogue") else {
        refused(&mut s, &owner, &id, "This server has no NPC catalogue.");
        return None;
    };
    let Some(def) = def_of(&mut catalogue, &id).filter(|def| def.get("enabled").booleanize())
    else {
        refused(&mut s, &owner, &id, "No such NPC.");
        return None;
    };
    if SPAWNING.own(layer) & 4 != 0 {
        let result = layer
            .call("may_spawn", vslice![def, owner])
            .try_to::<Obj>()
            .ok()?;
        if !result.get("ok").booleanize() {
            let error = obj(&result, "error")?.get("message").to_string();
            refused(&mut s, &owner, &id, &error);
            return None;
        }
    } else if let Some(error) = budget(&mut s, &def, &owner) {
        refused(&mut s, &owner, &id, error);
        return None;
    }
    let position = if SPAWNING.own(layer) & 8 != 0 {
        let result = layer.call("place", vslice![at]).try_to::<Obj>().ok()?;
        if !result.get("ok").booleanize() {
            let error = obj(&result, "error")?.get("message").to_string();
            refused(&mut s, &owner, &id, &error);
            return None;
        }
        result.get("value").to()
    } else if let Some(at) = place(&mut s, at) {
        at
    } else {
        refused(&mut s, &owner, &id, "There is nowhere to stand there.");
        return None;
    };
    let path = def.get("scene_path").to::<GString>();
    if !table(&s, "_held").contains_key(&path) && !ResourceLoader::singleton().exists(&path) {
        refused(
            &mut s,
            &owner,
            &id,
            "That NPC's content is not loaded on this server.",
        );
        return None;
    }
    let Some(scene) = scene(&mut s, &path) else {
        refused(
            &mut s,
            &owner,
            &id,
            "That NPC's scene is not a PackedScene.",
        );
        return None;
    };
    let mut body = scene.instantiate()?;
    if !match pose {
        Pose::Spatial(basis) => body
            .clone()
            .try_cast::<Node3D>()
            .map(|mut node| node.set_global_transform(Transform3D::new(basis, position)))
            .is_ok(),
        Pose::Planar(angle) => body
            .clone()
            .try_cast::<Node2D>()
            .map(|mut node| {
                node.set_position(Vector2::new(position.x, position.z));
                node.set_rotation(angle as f32);
            })
            .is_ok(),
    } {
        body.queue_free();
        let error = match pose {
            Pose::Spatial(_) => "That NPC's scene is not a Node3D.",
            Pose::Planar(_) => "That NPC's scene is not a Node2D.",
        };
        refused(&mut s, &owner, &id, error);
        return None;
    }
    adopt(layer, &mut s, &def, body, &owner)
}

pub(crate) fn spawn(
    s: &mut Obj,
    id: StringName,
    at: Vector3,
    owner: StringName,
    basis: Basis,
) -> Option<Obj> {
    if !SPAWNER.extends(s) || SPAWNER.own(s) & 1 != 0 {
        return s.call("spawn", vslice![id, at, owner, basis]).try_to().ok();
    }
    let mut layer = obj(s, "_spawning")?;
    if !SPAWNING.extends(&layer) || SPAWNING.own(&layer) & 1 != 0 {
        return layer
            .call("spawn", vslice![id, at, owner, basis])
            .try_to()
            .ok();
    }
    make(&mut layer, id, at, owner, Pose::Spatial(basis))
}

pub(crate) fn spawn_2d(
    s: &mut Obj,
    id: StringName,
    at: Vector2,
    owner: StringName,
    angle: f64,
) -> Option<Obj> {
    if !SPAWNER.extends(s) || SPAWNER.own(s) & 2 != 0 {
        return s
            .call("spawn_2d", vslice![id, at, owner, angle])
            .try_to()
            .ok();
    }
    let mut layer = obj(s, "_spawning")?;
    if !SPAWNING.extends(&layer) || SPAWNING.own(&layer) & 2 != 0 {
        return layer
            .call("spawn_2d", vslice![id, at, owner, angle])
            .try_to()
            .ok();
    }
    make(
        &mut layer,
        id,
        Vector3::new(at.x, 0., at.y),
        owner,
        Pose::Planar(angle),
    )
}

#[godot_api(secondary)]
impl GSSimNpcSpawnerTick {
    #[func]
    fn spawn(
        mut layer: Obj,
        id: StringName,
        at: Vector3,
        owner: StringName,
        basis: Basis,
    ) -> Option<Obj> {
        make(&mut layer, id, at, owner, Pose::Spatial(basis))
    }
    #[func]
    fn spawn_2d(
        mut layer: Obj,
        id: StringName,
        at: Vector2,
        owner: StringName,
        angle: f64,
    ) -> Option<Obj> {
        make(
            &mut layer,
            id,
            Vector3::new(at.x, 0., at.y),
            owner,
            Pose::Planar(angle),
        )
    }
    #[func]
    fn seed_for(layer: Obj, subject: i64, from_game: bool) -> i64 {
        obj(&layer, "s").map_or(0, |s| seed(&s, subject, from_game))
    }
}
