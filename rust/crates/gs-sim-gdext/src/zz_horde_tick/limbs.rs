//! Limb damage and the lethal headshot it can cause on the server.
use crate::any_dict::AnySet as _;
use super::GSSimZzHordeTick;
use crate::{
    game_frame::{float, num, obj},
    gs_npc_ai::npc,
    npc_limbs::{self, GSSimNpcLimbs},
    stock::Stock,
    zz_asks::{dict, list, player_for_entity},
    zz_tick::{Obj, flag, int},
};
use godot::classes::{Node, Node3D};
use godot::prelude::*;

/// Entity ids are `kind * ENTITY_STRIDE + n` (GSEntity); a zombie's kind is an NPC's.
const ENTITY_STRIDE: i64 = 1_000_000_000_000;
const ZOMBIE: i64 = 2;

static HORDE: Stock = Stock::new(
    "zz_horde.gd",
    &["limb_hit", "limb_damage", "npc_for_entity"],
);
static LIMBS: Stock = Stock::new("gs_npc_limbs.gd", &["limb_at", "hit_limb", "is_lethal"]);
static BOXES: Stock = Stock::new("zz_boxes.gd", &["is_active", "_find"]);

fn health(body: &Obj) -> Option<Obj> {
    body.clone()
        .try_cast::<Node>()
        .ok()?
        .get_node_or_null("Health")
        .map(|node| node.upcast())
}

fn capped(game: &mut Obj, shot: &Obj) -> bool {
    if num(shot, "base_amount") <= 0. {
        return false;
    }
    let Some(mut boxes) = obj(game, "boxes") else {
        return false;
    };
    let player = player_for_entity(game, int(shot, "attacker"));
    let by = player
        .as_ref()
        .map_or_else(GString::new, |p| p.get("player_id").stringify());
    if !BOXES.extends(&boxes) || BOXES.own(&boxes) != 0 {
        let key = StringName::from("instakill");
        return boxes.call("is_active", vslice![key]).booleanize()
            || player.is_some()
                && boxes
                    .call("is_active", vslice![key, StringName::from(&by)])
                    .booleanize();
    }
    list(&boxes, "effects")
        .iter_shared()
        .filter_map(|v| v.try_to::<VarDictionary>().ok())
        .any(|row| {
            let holder = row.at("who").stringify();
            row.at("what").stringify() == "instakill"
                && row.contains_key("handler")
                && (holder.is_empty() || holder == by)
        })
}

fn damage(horde: &mut Obj, npc: &Obj, shot: &Obj) -> f64 {
    let mut amount = num(shot, "amount");
    let Some(mut game) = obj(horde, "game") else {
        return amount;
    };
    if !obj(&game, "config").is_some_and(|config| flag(&config, "limb_follow_health")) {
        return amount;
    }
    if capped(&mut game, shot) {
        amount = amount.min(num(shot, "base_amount"));
    }
    let max = obj(npc, "node")
        .and_then(|body| health(&body))
        .map_or(0., |health| num(&health, "max_health"));
    let base = obj(npc, "def").map_or(0., |def| num(&def, "max_health"));
    if max > 0. && base > 0. {
        amount *= base / max;
    }
    amount
}

fn lethal(limbs: &mut Gd<Node>) -> bool {
    if !LIMBS.extends(limbs) || LIMBS.own(limbs) & 4 != 0 {
        return limbs.call("is_lethal", &[]).booleanize();
    }
    let defs = limbs.get("defs").to::<VarDictionary>();
    limbs
        .get("_gone")
        .to::<VarDictionary>()
        .keys_array()
        .iter_shared()
        .any(|key| {
            defs.get(&key)
                .and_then(|row| row.try_to::<VarDictionary>().ok())
                .and_then(|row| row.get("kills"))
                .is_some_and(|v| v.booleanize())
        })
}

fn style(shot: &Obj) -> i64 {
    match obj(shot, "type")
        .map(|kind| kind.get("id").stringify().to_string())
        .as_deref()
    {
        Some("blast") => 4,
        Some("strike") => 3,
        _ => {
            let id = shot.get("weapon_id").stringify().to_string();
            if ["shotgun", "spas", "pump"]
                .iter()
                .any(|key| id.contains(key))
            {
                2
            } else {
                1
            }
        }
    }
}

fn land(body: &mut Gd<Node3D>, limb: &StringName, shot: &Obj, height: f64, amount: f64) {
    let point = shot.get("point").to::<Vector3>();
    let transform = body.get_global_transform();
    let relative = point - transform.origin;
    let rel = f64::from(relative.y) / height.max(0.5);
    let (region, zone) = match limb.to_string().as_str() {
        "head" => (1, "head"),
        "armL" | "armR" => (3, if rel < 0.42 { "hand" } else { "arm" }),
        "legL" | "legR" => (
            4,
            if rel < 0.08 {
                "foot"
            } else if (0.2..=0.34).contains(&rel) {
                "knee"
            } else {
                "leg"
            },
        ),
        _ => (2, "chest"),
    };
    dict(shot, "context").set(&StringName::from("limb_zone"), &StringName::from(zone));
    let side = if relative.dot(transform.basis.col_a()) >= 0. {
        8
    } else {
        0
    };
    let code = region | side | ((body.get("hit_code").to::<i64>() & 16) ^ 16);
    body.set("hit_code", &code.to_variant());
    let Ok(mut limbs) = body.get("limbs").try_to::<Gd<Node>>() else {
        return;
    };
    let impulse =
        shot.get("direction").to::<Vector3>() * (num(shot, "amount") * 0.1).clamp(1., 8.) as f32;
    let mut gore = npc_limbs::gore();
    if let Some(gore) = &mut gore {
        gore.set("hit_style", &style(shot).to_variant());
    }
    if !LIMBS.extends(&limbs) || LIMBS.own(&limbs) & 2 != 0 {
        limbs.call("hit_limb", vslice![*limb, point, amount, impulse]);
    } else {
        npc_limbs::hit(&mut limbs, limb, point, amount, impulse);
    }
    if let Some(gore) = &mut gore {
        gore.set("hit_style", &0i64.to_variant());
    }
}

fn hit(horde: &mut Obj, shot: &Obj) {
    let entity = int(shot, "victim");
    if flag(horde, "_in_limb_hit")
        || flag(shot, "refused")
        || num(shot, "amount") <= 0.
        || entity / 1_000_000_000_000 != 2
    {
        return;
    }
    let npc = if HORDE.own(horde) & 4 != 0 {
        horde
            .call("npc_for_entity", vslice![entity])
            .try_to::<Obj>()
            .ok()
    } else {
        dict(horde, "_by_entity")
            .get(entity)
            .and_then(|v| v.try_to::<Obj>().ok())
    };
    let Some(npc) = npc.filter(npc::is_alive) else {
        return;
    };
    let Some(body) = obj(&npc, "node") else {
        return;
    };
    let Ok(mut limbs) = body.get("limbs").try_to::<Gd<Node>>() else {
        return;
    };
    let Ok(mut node) = body.clone().try_cast::<Node3D>() else {
        return;
    };
    let head = shot.get("hit_group").stringify() == "head";
    let point = shot.get("point").to::<Vector3>();
    let limb = if head {
        StringName::from("head")
    } else if !LIMBS.extends(&limbs) || LIMBS.own(&limbs) & 1 != 0 {
        limbs.call("limb_at", vslice![point]).to()
    } else {
        GSSimNpcLimbs {}.limb_at(limbs.clone(), point)
    };
    if limb.is_empty() || (!head && limb == StringName::from("head")) {
        return;
    }
    let height = obj(&npc, "def")
        .and_then(|def| dict(&def, "meta").get("height"))
        .map_or(1.75, |v| float(&v));
    let amount = if HORDE.own(horde) & 2 != 0 {
        float(&horde.call("limb_damage", vslice![npc, *shot]))
    } else {
        damage(horde, &npc, shot)
    };
    land(&mut node, &limb, shot, height, amount);
    if !lethal(&mut limbs) {
        return;
    }
    let Some(health) = health(&body).filter(|health| flag(health, "alive")) else {
        return;
    };
    let Some(mut combat) = obj(horde, "game").and_then(|game| obj(&game, "combat")) else {
        return;
    };
    let amount = num(&health, "health") + num(&health, "armour") + 1.;
    let Some(mut kill) =
        crate::gs_combat::direct::make(int(shot, "attacker"), entity, amount, shot.get("type"))
    else {
        return;
    };
    kill.set("hit_group", &StringName::from("head").to_variant());
    kill.set("point", &shot.get("point"));
    kill.set("direction", &shot.get("direction"));
    horde.set("_in_limb_hit", &true.to_variant());
    crate::gs_combat::direct::apply(&mut combat, kill);
    horde.set("_in_limb_hit", &false.to_variant());
}

#[godot_api(secondary)]
impl GSSimZzHordeTick {
    #[func]
    fn limb_hit(mut horde: Obj, shot: Obj) {
        hit(&mut horde, &shot);
    }

    /// Whether a zombie's lost limbs alone kill it.
    #[func]
    fn limbs_lethal(mut limbs: Gd<Node>) -> bool {
        lethal(&mut limbs)
    }

    #[func]
    fn limb_damage(mut horde: Obj, npc: Obj, shot: Obj) -> f64 {
        damage(&mut horde, &npc, &shot)
    }

    #[func]
    fn on_limb_hit(shot: Obj, game: Obj) {
        if flag(&game, "authoritative")
            && let Some(mut horde) = obj(&game, "horde")
        {
            if !HORDE.extends(&horde) || HORDE.own(&horde) & 1 != 0 {
                horde.call("limb_hit", vslice![shot]);
            } else {
                hit(&mut horde, &shot);
            }
        }
    }

    /// gs-combat's applied damage as the game's `hit_landed`, for a survivor hitting a zombie. A refused hit and one
    /// that took nothing (a dead body, an immune zombie) did not land.
    #[func]
    fn on_hit_landed(shot: Obj, mut game: Obj) {
        crate::calls::hit("GSSimZzHordeTick.on_hit_landed");
        let victim = int(&shot, "victim");
        if !flag(&game, "authoritative")
            || flag(&shot, "refused")
            || num(&shot, "health_lost") <= 0.
            || victim / ENTITY_STRIDE != ZOMBIE
        {
            return;
        }
        let Some(player) = player_for_entity(&mut game, int(&shot, "attacker")) else {
            return;
        };
        let by = StringName::from(&player.get("player_id").stringify());
        if by.is_empty() {
            return;
        }
        let head = shot.get("hit_group").stringify() == "head";
        game.emit_signal(
            "hit_landed",
            vslice![
                by,
                victim,
                shot.get("health_lost"),
                shot.get("point"),
                shot.get("lethal"),
                head
            ],
        );
    }

    /// The side a hit's attacker or victim is on: every zombie is infected (2), everything else a survivor (1).
    #[func]
    fn side_of(entity: i64) -> i64 {
        crate::calls::hit("GSSimZzHordeTick.side_of");
        if entity / ENTITY_STRIDE == ZOMBIE {
            2
        } else {
            1
        }
    }
}
