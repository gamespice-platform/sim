//! Contacts by special infected. The entity id is resolved before an
//! effect can free its attacker, and a hold releases before the victim dies.
use super::Special;
use crate::zz::hazards::landing;
use crate::{
    game_frame::{num, obj},
    stock::Stock,
    zz_asks::{dict, npc_id},
    zz_pins,
    zz_tick::{Obj, as_obj, rows},
};
use godot::classes::RigidBody3D;
use godot::prelude::*;

static HORDE: Stock = Stock::new(
    "zz_horde.gd",
    &[
        "pin",
        "pinning",
        "unpin",
        "projectile",
        "knock",
        "bile",
        "eat_finished",
        "beam",
        "goo_trail",
        "slam",
        "loose_prop_near",
    ],
);
static GAME: Stock = Stock::new(
    "zz_game.gd",
    &[
        "knock_survivor",
        "bile_survivor",
        "eat_victim",
        "player_by_id",
        "key_for_entity",
    ],
);
static HAZARDS: Stock = Stock::new("zz_hazards.gd", &["launch", "beam", "trail", "slam"]);
static POOL: Stock = Stock::new("gs_hazard_pool.gd", &["trail"]);

pub(in crate::zz) fn stock(s: &Special, bit: u32) -> bool {
    s.z.horde
        .as_ref()
        .is_some_and(|horde| HORDE.extends(horde) && HORDE.own(horde) & bit == 0)
}

fn source(s: &Special) -> Option<(Obj, i64)> {
    let mut horde = s.z.horde.clone()?;
    let game = s.game()?;
    let owner = npc_id(&game, &mut horde, &s.z.npc);
    Some((game, owner))
}

pub(in crate::zz) fn pin(s: &Special, victim: &StringName, how: &str) -> bool {
    let kind = StringName::from(how);
    if !stock(s, 1) {
        return s
            .z
            .ask(&s.m.pin, vslice![s.z.npc, *victim, kind])
            .booleanize();
    }
    let Some((game, owner)) = source(s) else {
        return false;
    };
    let Some(mut pins) = obj(&game, "pins") else {
        return false;
    };
    zz_pins::pin(&mut pins, owner, &s.z.npc, victim, &kind)
}

pub(in crate::zz) fn pinned(s: &Special) -> StringName {
    if !stock(s, 2) {
        return s
            .z
            .ask(&s.m.pinning, vslice![s.z.npc])
            .try_to_relaxed()
            .unwrap_or_default();
    }
    let Some((game, owner)) = source(s) else {
        return StringName::default();
    };
    obj(&game, "pins").map_or_else(StringName::default, |mut pins| {
        zz_pins::victim_of(&mut pins, owner)
    })
}

pub(in crate::zz) fn unpin(s: &Special) {
    if !stock(s, 4) {
        s.z.ask(&s.m.unpin, vslice![s.z.npc]);
        return;
    }
    if let Some((game, owner)) = source(s)
        && let Some(mut pins) = obj(&game, "pins")
    {
        zz_pins::release_by(&mut pins, owner, "let go");
    }
}

pub(in crate::zz) fn projectile(
    s: &Special,
    kind: &str,
    from: Vector3,
    velocity: Vector3,
    amount: f64,
) {
    let kind = StringName::from(kind);
    if !stock(s, 8) {
        s.z.ask(
            &s.m.projectile,
            vslice![kind, from, velocity, s.z.npc, amount],
        );
        return;
    }
    let Some((game, owner)) = source(s) else {
        return;
    };
    let Some(mut hazards) = obj(&game, "hazards") else {
        return;
    };
    if HAZARDS.own(&hazards) & 1 != 0 {
        hazards.call("launch", vslice![kind, from, velocity, owner, amount]);
        return;
    }
    let id = landing::take_id(&mut hazards);
    let since = crate::zz_asks::now(&game);
    let row = vdict! {"kind"=>&kind,"at"=>from,"velocity"=>velocity,"owner"=>owner,"amount"=>amount,"since"=>since,"fuse"=>-1.0f64,"detonate_at"=>-1.0f64,"radius"=>4.0f64,"gravity"=>1.0f64,"rest"=>false};
    hazards.get("flying").call("set", vslice![id, row]);
    hazards.emit_signal("launched", vslice![id, kind, from, velocity]);
}

pub(in crate::zz) fn knock(s: &Special, victim: &StringName, from: Vector3, amount: f64) {
    if !stock(s, 16) {
        s.z.ask(&s.m.knock, vslice![*victim, from, amount, s.z.npc]);
        return;
    }
    let Some((mut game, owner)) = source(s) else {
        return;
    };
    if GAME.own(&game) & 1 != 0 {
        game.call("knock_survivor", vslice![*victim, from, amount, owner]);
        return;
    }
    crate::zz::hazards::hits::knock(&mut game, &victim.to_variant(), from, amount, owner);
}

pub(in crate::zz) fn bile(s: &Special, victim: &StringName, seconds: f64) {
    if !stock(s, 32) {
        s.z.ask(&s.m.bile, vslice![*victim, seconds, s.z.npc]);
        return;
    }
    let Some((mut game, owner)) = source(s) else {
        return;
    };
    #[cfg(feature = "volumes")]
    if GAME.own(&game) & 2 == 0 {
        crate::zz::deaths::bile_survivor(&mut game, victim, seconds, owner);
        return;
    }
    game.call("bile_survivor", vslice![*victim, seconds, owner]);
}

pub(in crate::zz) fn eaten(s: &Special, victim: &StringName) {
    if !stock(s, 64) {
        s.z.ask(&s.m.eat_finished, vslice![s.z.npc, *victim]);
        return;
    }
    let Some((mut game, owner)) = source(s) else {
        return;
    };
    if let Some(mut pins) = obj(&game, "pins") {
        zz_pins::release(&mut pins, &victim.to_variant(), "eaten");
    }
    #[cfg(feature = "volumes")]
    if GAME.own(&game) & 4 == 0 {
        let Some(mut p) = s.player(victim).filter(crate::zz_survivor::is_alive) else {
            return;
        };
        let by = if GAME.own(&game) & 16 != 0 {
            game.call("key_for_entity", vslice![owner]).to()
        } else {
            crate::zz_asks::player_for_entity(&mut game, owner)
                .map_or_else(StringName::default, |p| p.get("player_id").to())
        };
        crate::zz::life::die(&mut game, &mut p, by, StringName::from("eaten"), None);
        return;
    }
    game.call("eat_victim", vslice![owner, *victim]);
}

pub(in crate::zz) fn beam(s: &Special, kind: &str, from: Vector3, to: Vector3) {
    let kind = StringName::from(kind);
    if !stock(s, 128) {
        s.z.ask(&s.m.beam, vslice![kind, from, to]);
        return;
    }
    let Some(mut hazards) = s.game().and_then(|game| obj(&game, "hazards")) else {
        return;
    };
    if HAZARDS.own(&hazards) & 2 != 0 {
        hazards.call("beam", vslice![kind, from, to]);
        return;
    }
    let id = landing::take_id(&mut hazards);
    hazards.emit_signal("launched", vslice![id, kind, from, to - from]);
}

pub(in crate::zz) fn trail(s: &Special) {
    if !stock(s, 256) {
        s.z.ask(&s.m.goo_trail, vslice![s.z.npc]);
        return;
    }
    let Some((game, owner)) = source(s) else {
        return;
    };
    let Some(mut hazards) = obj(&game, "hazards") else {
        return;
    };
    let at = crate::gs_npc_ai::npc::position(&s.z.npc);
    let Some(mut pool) = obj(&hazards, "pool") else {
        return;
    };
    let Some(profile) = dict(&hazards, "profiles")
        .get(&StringName::from("goo_trail").to_variant())
        .and_then(|v| as_obj(&v))
    else {
        return;
    };
    let now = crate::zz_asks::now(&game);
    if HAZARDS.own(&hazards) & 4 != 0 {
        hazards.call("trail", vslice![owner, at]);
        return;
    }
    if POOL.own(&pool) != 0 {
        pool.call("trail", vslice![profile, owner, at, now]);
        return;
    }
    let trails = dict(&pool, "_trails");
    if let Some(mut row) = trails
        .get(owner)
        .and_then(|v| v.try_to::<VarDictionary>().ok())
    {
        let previous = row.at("pos").to::<Vector3>();
        if f64::from(previous.distance_to(at)) < num(&profile, "trail_spacing")
            || now - row.at("time").to::<f64>() < num(&profile, "trail_interval")
        {
            return;
        }
        row.set("pos", at);
        row.set("time", now);
    } else {
        pool.get("_trails")
            .call("set", vslice![owner, vdict! {"pos"=>at,"time"=>now}]);
    }
    let radius = num(&profile, "trail_radius");
    let seconds = num(&profile, "trail_seconds");
    landing::pooled(
        &mut hazards,
        pool,
        profile,
        at,
        now,
        owner,
        -1.,
        radius,
        seconds,
    );
}

pub(in crate::zz) fn slam(s: &Special, at: Vector3, radius: f64, amount: f64) {
    if !stock(s, 512) {
        s.z.ask(&s.m.slam, vslice![s.z.npc, at, radius, amount]);
        return;
    }
    let Some((game, owner)) = source(s) else {
        return;
    };
    let Some(mut hazards) = obj(&game, "hazards") else {
        return;
    };
    if HAZARDS.own(&hazards) & 8 != 0 {
        hazards.call("slam", vslice![at, radius, amount, owner]);
        return;
    }
    crate::zz::hazards::GSSimZombieHazards::slam(hazards, at, radius, amount, owner);
}

pub(in crate::zz) fn prop(
    s: &Special,
    at: Vector3,
    radius: f64,
    mass: f64,
    taken: &VarArray,
) -> Option<Gd<RigidBody3D>> {
    if !stock(s, 1024) {
        return s
            .z
            .ask(&s.m.loose_prop_near, vslice![at, radius, mass, *taken])
            .try_to()
            .ok();
    }
    let toys = obj(&s.game()?, "map").and_then(|map| obj(&map, "toys"))?;
    let mut closest = radius;
    let mut best = None;
    for row in rows(&toys.get("toys")) {
        let Some(body) = as_obj(&row)
            .and_then(|toy| obj(&toy, "body"))
            .and_then(|body| body.try_cast::<RigidBody3D>().ok())
        else {
            continue;
        };
        if !body.is_inside_tree()
            || f64::from(body.get_mass()) > mass
            || taken.contains(&body.to_variant())
        {
            continue;
        }
        let gap = f64::from(body.get_global_position().distance_to(at));
        if gap < closest {
            closest = gap;
            best = Some(body);
        }
    }
    best
}
