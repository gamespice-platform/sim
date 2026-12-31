//! The map's volume callbacks. A survivor predicts its own push. A zombie needs
//! the horizontal shove or leap applied here, and must drop its path on a warp.
use crate::game_frame::{float, num, obj};
use crate::stock::Stock;
use crate::zz_survivor;
use crate::zz_tick::{flag, int};
use godot::classes::{CharacterBody3D, Node3D};
use godot::prelude::*;

type Obj = Gd<Object>;
static GAME: Stock = Stock::new(
    "zz_game.gd",
    &["_volume_damage", "_volume_move", "can_be_harmed"],
);
static MECHANICS: Stock = Stock::new("zz_mechanics.gd", &["_volume_hurt", "_volume_move"]);
static SURVIVOR: Stock = Stock::new("zz_player.gd", &["place_at", "is_alive", "feet"]);
static NPC: Stock = Stock::new("gs_npc_instance.gd", &["is_alive"]);
static HORDE: Stock = Stock::new("zz_horde.gd", &["warp", "throw_zombie", "entity_id_for"]);
static ZOMBIE: Stock = Stock::new("zz_zombie_body.gd", &["leap"]);
static PATH: Stock = Stock::new("gs_npc_path.gd", &["clear"]);
static ENTITIES: Stock = Stock::new("gs_entity_table.gd", &["id_for_node"]);

/// Named callbacks wired when the map builds. A custom callable, a bound
/// argument, or an override belongs to the game.
pub(crate) fn callback(owner: &mut Obj, method: &StringName, args: &[Variant]) -> bool {
    if !MECHANICS.extends(owner) {
        return false;
    }
    let (property, expected, mask) = match method.to_string().as_str() {
        "_volume_hurt" => ("damage_fn", "_volume_damage", 1),
        "_volume_move" => ("move_fn", "_volume_move", 2),
        _ => return false,
    };
    if MECHANICS.own(owner) & mask != 0 {
        return false;
    }
    let Ok(to) = owner.get(property).try_to::<Callable>() else {
        return true;
    };
    if !to.is_valid() {
        return true;
    }
    let forwarded = if mask == 1 {
        let [body, amount, kind, source] = args else {
            return false;
        };
        let index = source
            .try_to::<Obj>()
            .map_or(-1, |entity| int(&entity, "index"));
        vec![
            body.clone(),
            amount.clone(),
            kind.clone(),
            index.to_variant(),
        ]
    } else {
        args.to_vec()
    };
    if to.get_bound_arguments_count() == 0
        && to.method_name().is_some_and(|name| name == expected)
        && let Some(mut game) = to.object()
        && GAME.extends(&game)
        && GAME.own(&game) & mask == 0
    {
        if mask == 1 {
            let [body, amount, kind, index] = forwarded.as_slice() else {
                return false;
            };
            damage(
                &mut game,
                body,
                float(amount),
                &kind.to_string(),
                index.try_to().unwrap_or(-1),
            );
        } else {
            let [body, motion] = forwarded.as_slice() else {
                return false;
            };
            move_body(&game, body, motion);
        }
    } else {
        to.call(&forwarded);
    }
    true
}

fn vulnerable(game: &mut Obj, player: &mut Obj) -> bool {
    let id = player.get("player_id");
    let live = if SURVIVOR.own(player) & 2 != 0 {
        player.call("is_alive", &[]).booleanize()
    } else {
        zz_survivor::is_alive(player)
    };
    if !live || flag(player, "watching") {
        return false;
    }
    if GAME.own(game) & 4 != 0 {
        return game.call("can_be_harmed", &[id]).booleanize();
    }
    let now = int(game, "_tick") as f64 / int(game, "tick_rate").max(1) as f64;
    if now < num(player, "shield_until") {
        return false;
    }
    let gate = game.get("harm_gate").to::<Callable>();
    !gate.is_valid() || gate.call(&[id]).booleanize()
}

fn npc_id(game: &Obj, horde: &mut Obj, npc: &Obj) -> i64 {
    if HORDE.own(horde) & 4 != 0 {
        return horde
            .call("entity_id_for", vslice![npc])
            .try_to()
            .unwrap_or_default();
    }
    let (Some(mut table), Some(node)) = (obj(game, "entities"), obj(npc, "node")) else {
        return 0;
    };
    if !ENTITIES.extends(&table) || ENTITIES.own(&table) != 0 {
        return table
            .call("id_for_node", vslice![node])
            .try_to()
            .unwrap_or_default();
    }
    table
        .get("_by_instance")
        .to::<VarDictionary>()
        .get(node.instance_id().to_i64())
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default()
}

fn damage(game: &mut Obj, body: &Variant, amount: f64, kind: &str, entity: i64) {
    let Ok(mut body) = body.try_to::<Obj>() else {
        return;
    };
    let player = SURVIVOR.extends(&body);
    let (id, dealt) = if player {
        if !vulnerable(game, &mut body) {
            return;
        }
        if amount >= 500. {
            game.call(
                "_die",
                vslice![body, StringName::new(), StringName::from("hazard")],
            );
            return;
        }
        (int(&body, "entity_id"), amount)
    } else if NPC.extends(&body) {
        let Some(mut horde) = obj(game, "horde") else {
            return;
        };
        if !crate::gs_npc_ai::npc::is_alive(&body) {
            return;
        }
        let dealt = if amount >= 500. {
            obj(&body, "node")
                .and_then(|node| node.try_cast::<Node>().ok())
                .and_then(|node| node.get_node_or_null("Health"))
                .map_or(amount, |health| {
                    float(&health.get("health")) + float(&health.get("armour")) + 1.
                })
        } else {
            amount
        };
        (npc_id(game, &mut horde, &body), dealt)
    } else {
        return;
    };
    let Some(mut combat) = obj(game, "combat") else {
        return;
    };
    let damage_type = StringName::from(match kind {
        "burn" | "slowburn" => "fire",
        "blast" if player => "blast",
        _ => "acid",
    });
    let damage_kind = crate::gs_combat::direct::kind(&mut combat, damage_type.clone());
    let Some(mut hit) = crate::gs_combat::direct::make(0, id, dealt, damage_kind) else {
        return;
    };
    let mut context = vdict! {"volume"=>entity};
    if player {
        hit.set("weapon_id", &damage_type.to_variant());
        context.set("why", StringName::from("hazard"));
    }
    hit.set("tick", &game.get("_tick"));
    hit.set("context", &context.to_variant());
    crate::gs_combat::direct::apply(&mut combat, hit);
    if player {
        let at = if SURVIVOR.own(&body) & 4 != 0 {
            body.call("feet", &[]).to::<Vector3>()
        } else {
            zz_survivor::feet(&body)
        };
        game.emit_signal("player_hurt", vslice![body.get("player_id"), amount, at]);
    }
}

fn warp_player(player: &mut Obj, at: Vector3, yaw: f64) {
    #[cfg(all(
        feature = "killview",
        feature = "motor",
        feature = "players",
        feature = "events",
        feature = "weapon",
        feature = "present"
    ))]
    if SURVIVOR.own(player) & 1 == 0 {
        let warps = int(player, "warps") + 1;
        player.set("warps", &warps.to_variant());
        player.set("global_position", &at.to_variant());
        if let Some(mut controller) = obj(player, "controller") {
            crate::map_warp::teleport(&mut controller, at, yaw, 0.);
            if let Some(mut sampler) = obj(player, "sampler") {
                crate::map_warp::look(&mut sampler, yaw, 0.);
            }
            if let Some(mut command) = crate::player_controller::drive::new_command() {
                command.set("yaw", &yaw.to_variant());
                crate::controller_turn::give(&controller, &command.to_variant());
            }
        }
        return;
    }
    player.call("place_at", vslice![at, yaw]);
}

fn warp_npc(npc: &Obj, mut node: Gd<Node3D>, at: Vector3, yaw: f64) {
    node.set_global_position(at);
    node.set("velocity", &Vector3::ZERO.to_variant());
    node.set("push", &Vector3::ZERO.to_variant());
    node.set("wish", &Vector3::ZERO.to_variant());
    node.set("flying", &false.to_variant());
    node.set("last_floor_at", &at.to_variant());
    let mut rotation = node.get_rotation();
    rotation.y = yaw.to_radians() as f32;
    node.set_rotation(rotation);
    if let Some(mut path) = obj(npc, "brain").and_then(|brain| obj(&brain, "path")) {
        if PATH.extends(&path) && PATH.own(&path) == 0 {
            path.set("points", &PackedVector3Array::new().to_variant());
            path.set("index", &0i64.to_variant());
        } else {
            path.call("clear", &[]);
        }
    }
}

fn throw(mut node: Gd<Node3D>, velocity: Vector3) {
    let flying = node.get("flying").booleanize();
    if !flying
        && velocity.y.abs() < 0.5
        && node
            .clone()
            .try_cast::<CharacterBody3D>()
            .is_ok_and(|body| body.is_on_floor())
    {
        let flat = Vector3::new(velocity.x, 0., velocity.z);
        let way = flat.normalized_or_zero();
        let mut push = node.get("push").to::<Vector3>();
        push += way * (flat.length() - push.dot(way)).max(0.);
        node.set("push", &push.to_variant());
        return;
    }
    if flying
        && node
            .get("velocity")
            .to::<Vector3>()
            .dot(velocity.normalized_or_zero())
            >= velocity.length() * 0.9
    {
        return;
    }
    if ZOMBIE.own(&node) != 0 {
        node.call("leap", vslice![velocity]);
        return;
    }
    node.set("climb_top", &f64::NEG_INFINITY.to_variant());
    node.set("ticks_since_leap", &0i64.to_variant());
    node.set("flying", &true.to_variant());
    node.set("velocity", &velocity.to_variant());
    node.set("wish", &Vector3::ZERO.to_variant());
}

fn move_body(game: &Obj, body: &Variant, motion: &Variant) {
    let Ok(mut body) = body.try_to::<Obj>() else {
        return;
    };
    let transform = motion.try_to::<Transform3D>().ok();
    if SURVIVOR.extends(&body) {
        if let Some(pose) = transform {
            warp_player(
                &mut body,
                pose.origin,
                f64::from(pose.basis.get_euler().y).to_degrees(),
            );
        }
        return;
    }
    if !NPC.extends(&body) {
        return;
    }
    let Some(mut horde) = obj(game, "horde") else {
        return;
    };
    let Ok(node) = body.get("node").try_to::<Gd<Node3D>>() else {
        return;
    };
    if !ZOMBIE.extends(&node) || node.get("anchored").booleanize() {
        return;
    }
    let own = HORDE.own(&horde);
    if let Some(pose) = transform {
        let yaw = f64::from(pose.basis.get_euler().y).to_degrees();
        if own & 1 != 0 {
            horde.call("warp", vslice![body, pose.origin, yaw]);
        } else {
            warp_npc(&body, node, pose.origin, yaw)
        }
    } else if let Ok(velocity) = motion.try_to::<Vector3>() {
        if own & 2 != 0 {
            horde.call("throw_zombie", vslice![body, velocity]);
        } else {
            throw(node, velocity)
        }
    }
}

#[godot_api(secondary)]
impl super::mechanics::GSSimZzMechanics {
    #[func]
    fn volume_damage(mut game: Obj, body: Variant, amount: f64, kind: GString, entity: i64) {
        damage(&mut game, &body, amount, &kind.to_string(), entity);
    }
    #[func]
    fn volume_move(game: Obj, body: Variant, motion: Variant) {
        move_body(&game, &body, &motion);
    }
}
