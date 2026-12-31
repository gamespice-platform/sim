//! The spawner emits synchronously. Attach health first so each hitbox
//! resolves its owner to the zombie, then publish the completed NPC.
use super::{GSSimZzHordeTick, Obj, dict, int, npc, num, obj, zz_asks};
use crate::{
    gs_combat,
    stock::Stock,
    threat::GSSimBotThreat,
    zz_tick::{as_obj, flag, rows},
};
use godot::classes::{CapsuleShape3D, CollisionShape3D, Node, Node3D, RandomNumberGenerator};
use godot::prelude::*;

static HORDE: Stock = Stock::new(
    "zz_horde.gd",
    &[
        "_on_spawned",
        "_register_combat",
        "_register_threat",
        "arms_of",
    ],
);
static BODY: Stock = Stock::new("zz_zombie_body.gd", &["configure"]);
static PHYSICS: Stock = Stock::new(
    "gs_physics_layout.gd",
    &[
        "apply_to",
        "collision_mask",
        "layer_mask",
        "has_layer",
        "_ensure_built",
    ],
);
static LAYER: Stock = Stock::new("gs_physics_layer.gd", &["mask"]);

fn script(horde: &Obj, name: &str) -> Option<Obj> {
    let mut source = horde.get_script();
    while let Some(s) = source {
        if let Some(class) = s
            .get_script_constant_map()
            .get(name)
            .and_then(|v| as_obj(&v))
        {
            return Some(class);
        }
        source = s.get_base_script();
    }
    None
}

fn make(class: &Obj, name: &str) -> Option<Gd<Node3D>> {
    let mut node = class.clone().call("new", &[]).try_to::<Gd<Node3D>>().ok()?;
    node.set_name(name);
    Some(node)
}

fn size(meta: &VarDictionary, key: &str, default: f64) -> f64 {
    meta.get(key)
        .map_or(default, |v| crate::game_frame::float(&v))
}

fn configure(body: &mut Obj, def: &Obj, meta: &VarDictionary) {
    if BODY.own(body) != 0 {
        body.call("configure", vslice![def]);
        return;
    }
    let radius = size(meta, "radius", num(body, "radius"));
    let height = size(meta, "height", num(body, "height"));
    let fit = size(meta, "fit_height", 0.);
    body.set("kind", &def.get("id"));
    body.set("at_prop", &false.to_variant());
    body.set("radius", &radius.to_variant());
    body.set("height", &height.to_variant());
    body.set("fit_height", &fit.to_variant());
    if let Ok(mut shape) = body.get("_shape").try_to::<Gd<CollisionShape3D>>()
        && let Some(mut capsule) = shape
            .get_shape()
            .and_then(|v| v.try_cast::<CapsuleShape3D>().ok())
    {
        capsule.set_radius(radius as f32);
        capsule.set_height((if fit > 0. { fit } else { height }).max(radius * 2. + 0.05) as f32);
        shape.set_position(Vector3::UP * (capsule.get_height() * 0.5));
    }
}

fn mask(layer: &Obj) -> i64 {
    let bit = int(layer, "bit");
    if (0..32).contains(&bit) {
        1i64 << bit
    } else {
        0
    }
}

pub(crate) fn layer(mut physics: Obj, body: &mut Obj, id: &str) {
    let name = StringName::from(id);
    if PHYSICS.extends(&physics) && PHYSICS.own(&physics) == 0 && flag(&physics, "_built") {
        let layers = dict(&physics, "_by_id");
        if let Some(layer) = layers.get(&name.to_variant()).and_then(|v| as_obj(&v))
            && LAYER.own(&layer) == 0
        {
            let mut collision = 0;
            for other in rows(&layer.get("collides_with")) {
                if let Some(other) = layers.get(&other).and_then(|v| as_obj(&v)) {
                    if LAYER.own(&other) != 0 {
                        physics.call("apply_to", vslice![body, name]);
                        return;
                    }
                    collision |= mask(&other);
                }
            }
            body.set("collision_layer", &mask(&layer).to_variant());
            body.set("collision_mask", &collision.to_variant());
            return;
        }
    }
    physics.call("apply_to", vslice![body, name]);
    if id == "zombie" {
        body.set(
            "collision_mask",
            &physics.call("collision_mask", vslice![name]),
        );
    }
}

pub(crate) fn arms(horde: &mut Obj, npc: &Obj, def: &Obj) -> f64 {
    if HORDE.own(horde) & 8 != 0 {
        return horde.call("arms_of", vslice![npc]).to();
    }
    let id = def.get("id");
    let kind = id.to_string();
    if kind == "brute" {
        return 10.;
    }
    if super::spawns::pack_kind(horde, &id) {
        return if int(def, "weight") == 3 { 10. } else { 4. };
    }
    if kind.is_empty() || kind == "common" {
        1.
    } else {
        2.
    }
}

fn boxes(horde: &Obj, body: &mut Gd<Node3D>, meta: &VarDictionary) -> Option<Gd<Node3D>> {
    let height = size(meta, "height", 1.75);
    let radius = size(meta, "radius", 0.32);
    let mut set = make(&script(horde, "ZombieHitboxSet")?, "Hitboxes")?;
    let class = script(horde, "ZombieHitbox")?;
    set.set(
        "bounds_offset",
        &(Vector3::UP * (height as f32 * 0.5)).to_variant(),
    );
    set.set("bounds_radius", &height.to_variant());
    let add = |name: &str,
               group: &str,
               shape: i64,
               y: f64,
               depth: f64,
               precedence: i64|
     -> Option<Gd<Node3D>> {
        let mut node = make(&class, name)?;
        node.set("group", &StringName::from(group).to_variant());
        node.set("shape", &shape.to_variant());
        node.set_position(Vector3::new(0., y as f32, depth as f32));
        node.set("precedence", &precedence.to_variant());
        Some(node)
    };
    let head_radius = (radius * 0.7).clamp(0.18, 0.4);
    let mut head = add("Head", "head", 2, height - head_radius * 1.1, 0., 10)?;
    head.set("radius", &head_radius.to_variant());
    set.add_child(&head);
    let mut chest = add("Body", "chest", 0, height * 0.41, 0., 0)?;
    chest.set("radius", &(radius + 0.06).to_variant());
    chest.set("height", &(height * 0.82).to_variant());
    set.add_child(&chest);
    let mut stomach = add("Stomach", "stomach", 1, height * 0.48, 0., 5)?;
    let half = (radius + 0.06) as f32;
    stomach.set(
        "half_extents",
        &Vector3::new(half, (height * 0.08) as f32, half).to_variant(),
    );
    set.add_child(&stomach);
    if let Some(shield) = meta.get("shield") {
        let mut box_node = add("Shield", "chest", 1, height * 0.5, -(radius + 0.16), 20)?;
        box_node.set(
            "half_extents",
            &Vector3::new(0.36, (height * 0.3) as f32, 0.05).to_variant(),
        );
        box_node.set(
            "damage_scale",
            &crate::game_frame::float(&shield).clamp(0., 1.).to_variant(),
        );
        set.add_child(&box_node);
    }
    body.add_child(&set);
    let mut items = set.get("_hitboxes").to::<godot::builtin::AnyArray>();
    items.clear();
    for mut hit in set.get_children().iter_shared() {
        items.push(&hit.to_variant());
        let changed = set.callable("_on_box_altered");
        if !hit.is_connected("altered", &changed) {
            hit.connect("altered", &changed);
        }
    }
    set.set(
        "revision",
        &(int(set.upcast_ref(), "revision") + 1).to_variant(),
    );
    set.set("_owner", &body.to_variant());
    Some(set)
}

fn health(horde: &Obj, body: &mut Gd<Node3D>, game: &Obj, def: &Obj) -> Option<Gd<Node>> {
    let mut node = script(horde, "ZombieHealth")?
        .call("new", &[])
        .try_to::<Gd<Node>>()
        .ok()?;
    node.set_name("Health");
    node.set("max_health", &def.get("max_health"));
    node.set("max_armour", &0.0f64.to_variant());
    node.set("regen_per_second", &0.0f64.to_variant());
    gs_combat::direct::rate(node.upcast_mut(), int(game, "tick_rate"));
    body.add_child(&node);
    let tick = zz_asks::now(game);
    let rate = int(node.upcast_ref(), "_tick_rate");
    let delay = (num(node.upcast_ref(), "regen_delay_sec") * rate as f64).round() as i64;
    let protection = int(node.upcast_ref(), "spawn_protection_ticks");
    node.set("health", &def.get("max_health"));
    node.set("armour", &0.0f64.to_variant());
    node.set("alive", &true.to_variant());
    node.set("damage_taken", &0.0f64.to_variant());
    node.set("last_fatal", &Variant::nil());
    node.set("last_damage_tick", &(tick - delay - 1).to_variant());
    node.set(
        "invulnerable_until_tick",
        &(if protection > 0 {
            tick + protection - 1
        } else {
            -1
        })
        .to_variant(),
    );
    node.emit_signal("armour_changed", vslice![0.0f64]);
    Some(node)
}

fn register(horde: &mut Obj, npc: &mut Obj, game: &Obj, def: &Obj, meta: &VarDictionary) {
    if HORDE.own(horde) & 2 != 0 {
        horde.call("_register_combat", vslice![npc]);
        return;
    }
    let Some(mut body) = obj(npc, "node").and_then(|n| n.try_cast::<Node3D>().ok()) else {
        return;
    };
    let Some(mut entities) = obj(game, "entities") else {
        return;
    };
    let Some(id) = crate::gs_entity::open_npc(&mut entities, body.upcast_ref(), zz_asks::now(game))
        .filter(|&id| id != 0)
    else {
        return;
    };
    let Some(health) = health(horde, &mut body, game, def) else {
        return;
    };
    npc.set("health", &health.get("health"));
    let Some(mut set) = boxes(horde, &mut body, meta) else {
        return;
    };
    let Some(mut combat) = obj(game, "combat") else {
        return;
    };
    gs_combat::direct::register(
        &mut combat,
        id,
        body.upcast_ref(),
        set.upcast_mut(),
        health.upcast_ref(),
    );
    gs_combat::set_origin(&mut combat, id, npc::position(npc));
    horde.get("_by_entity").call("set", vslice![id, npc]);
}

pub(super) fn threat(horde: &mut Obj, npc: &Obj) {
    if HORDE.own(horde) & 4 != 0 {
        horde.call("_register_threat", vslice![npc]);
        return;
    }
    let Ok(mut table) = horde.get("threat_native").try_to::<Gd<GSSimBotThreat>>() else {
        return;
    };
    let Some(def) = obj(npc, "def") else { return };
    let kind = def.get("id").to_string();
    let flags = match kind.as_str() {
        "" => 0,
        "common" => GSSimBotThreat::COMMON,
        _ => GSSimBotThreat::SPECIAL,
    };
    let height = size(&crate::any_dict::read(dict(&def, "meta")), "height", 1.7);
    table
        .bind_mut()
        .register(int(npc, "instance_id"), height, flags);
}

fn limbs(horde: &Obj, body: &mut Obj, def: &Obj) {
    if obj(body, "limbs").is_some() {
        return;
    }
    let Some(mut class) = script(horde, "ZzZombieLimbs") else {
        return;
    };
    let kind = def.get("id");
    let max = num(def, "max_health");
    let variant = int(body, "variant");
    let defs = if let Some(defs) = dict(&class, "_configured_by_kind")
        .get(&kind)
        .and_then(|v| v.try_to::<VarDictionary>().ok())
    {
        defs.duplicate_deep()
    } else {
        class
            .call("defs_for", vslice![kind, max])
            .try_to::<VarDictionary>()
            .unwrap_or_default()
    };
    if defs.is_empty() {
        return;
    }

    let Some(mut script) = script(horde, "ZombieLimbs") else {
        return;
    };
    let Some(mut node) = script.call("new", &[]).try_to::<Gd<Node>>().ok() else {
        return;
    };
    let Some(mut root) = body.clone().try_cast::<Node>().ok() else {
        return;
    };
    node.set_name("Limbs");
    root.add_child(&node);
    if let Some(mut view) = class
        .clone()
        .try_cast::<godot::classes::Script>()
        .ok()
        .and_then(|s| s.get_script_constant_map().get("ZzZombieView"))
        .and_then(|v| as_obj(&v))
    {
        node.set(
            "rest_model",
            &view.call("limb_rest", vslice![kind, variant]),
        );
    }
    let mut held = VarDictionary::new();
    let mut health = VarDictionary::new();
    for (key, row) in defs.iter_shared() {
        let Ok(mut part) = row.try_to::<VarDictionary>() else {
            continue;
        };
        if !part
            .get("bones")
            .is_some_and(|v| v.get_type() == VariantType::ARRAY)
            || held.len() >= 8
        {
            continue;
        }
        if max > 0. && part.contains_key("share") {
            part.set("health", size(&part, "share", 0.) * max);
        }
        let name = StringName::from(&key.stringify());
        health.set(&name, size(&part, "health", 100.));
        held.set(&name, part);
    }
    node.set("species", &kind);
    node.set("defs", &held.to_variant());
    node.set("_health", &health.to_variant());
    node.connect("severed", &body.callable("on_limbs_severed"));
    body.set("limbs", &node.to_variant());
    let mask = int(body, "limb_mask");
    if mask != 0 {
        node.call("apply_mask", vslice![mask]);
    }
}

pub(super) fn spawned(horde: &mut Obj, npc: &mut Obj) {
    if HORDE.own(horde) & 1 != 0 {
        horde.call("_on_spawned", vslice![npc]);
        return;
    }
    let (Some(game), Some(def)) = (obj(horde, "game"), obj(npc, "def")) else {
        return;
    };
    let meta = crate::any_dict::read(dict(&def, "meta"));
    let mut body = obj(npc, "node").filter(|b| BODY.extends(b));
    if let Some(body) = body.as_mut() {
        configure(body, &def, &meta);
        body.set("bash_scale", &arms(horde, npc, &def).to_variant());
        if let Ok(mut rng) = horde.get("_rng").try_to::<Gd<RandomNumberGenerator>>() {
            body.set("variant", &i64::from(rng.randi() & 0xffff).to_variant());
        }
        if let Some(physics) = obj(&game, "physics") {
            layer(physics, body, "zombie");
        }
    }
    register(horde, npc, &game, &def, &meta);
    threat(horde, npc);
    if let Some(mut body) = body {
        limbs(horde, &mut body, &def);
    }
    horde.emit_signal("zombie_spawned", vslice![npc]);
}

#[godot_api(secondary)]
impl GSSimZzHordeTick {
    #[func]
    fn register_threat(mut horde: Obj, npc: Obj) {
        threat(&mut horde, &npc)
    }
    #[func]
    fn spawned(&self, mut npc: Obj, mut horde: Obj) {
        spawned(&mut horde, &mut npc)
    }
}
