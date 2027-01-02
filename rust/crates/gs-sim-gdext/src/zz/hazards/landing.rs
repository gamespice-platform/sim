//! Impact events from the projectile, grenade and meteor lanes. Script
//! extensions can replace the delivery hooks independently.
use super::*;
use crate::any_dict::AnyPush as _;
use crate::game_frame::{num, obj};
use crate::zz_tick::int;

static EVENTS: Stock = Stock::new("zz_hazards.gd", &["_land", "add", "_take_id", "slam"]);
static POOL: Stock = Stock::new(
    "gs_hazard_pool.gd",
    &["add", "_enforce_caps", "count", "_oldest", "remove"],
);
static HORDE: Stock = Stock::new(
    "zz_horde.gd",
    &["lure", "bile_at", "_heeds_lures", "blast", "now"],
);
static COMMON: Stock = Stock::new("zz_common_brain.gd", &["lure_to"]);
static NPC: Stock = Stock::new("gs_npc_spawner.gd", &["npcs_near"]);

pub(crate) fn take_id(hazards: &mut Obj) -> i64 {
    if !EVENTS.extends(hazards) || EVENTS.own(hazards) & 4 != 0 {
        return hazards.call("_take_id", &[]).to();
    }
    let id = int(hazards, "_next_id");
    hazards.set("_next_id", &(id + 1).to_variant());
    id
}

fn evict(pool: &mut Obj, kind: &StringName, owner: i64, limit: i64) {
    if limit <= 0 {
        return;
    }
    let mut areas = table(pool, "areas");
    loop {
        let mut count = 0;
        let mut oldest = None;
        let mut since = f64::INFINITY;
        for (id, row) in areas.iter_shared() {
            let Ok(row) = row.try_to::<VarDictionary>() else {
                continue;
            };
            if row.get("kind").is_none_or(|v| v != kind.to_variant())
                || (owner >= 0 && whole(&row, "owner") != owner)
            {
                continue;
            }
            count += 1;
            let start = real(&row, "since", 0.);
            if start < since {
                oldest = Some(id);
                since = start;
            }
        }
        if count < limit {
            break;
        }
        let Some(id) = oldest else { break };
        areas.remove(&id);
        pool.emit_signal("ended", &[id]);
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn pooled(
    hazards: &mut Obj,
    mut pool: Obj,
    profile: Obj,
    at: Vector3,
    now: f64,
    owner: i64,
    amount: f64,
    radius: f64,
    seconds: f64,
) -> i64 {
    if !POOL.extends(&pool) || POOL.own(&pool) != 0 {
        return pool
            .call(
                "add",
                vslice![profile, at, now, owner, amount, radius, seconds],
            )
            .to();
    }
    let kind = read::<StringName>(&profile, "kind");
    evict(&mut pool, &kind, owner, int(&profile, "max_per_owner"));
    evict(&mut pool, &kind, -1, int(&profile, "global_cap"));
    let source = pool.get("id_source").to::<Callable>();
    let id = if source.is_valid()
        && source.method_name().is_some_and(|name| name == "_take_id")
        && source.object().is_some_and(|obj| obj == *hazards)
        && source.get_bound_arguments_count() == 0
    {
        take_id(hazards)
    } else if source.is_valid() {
        source.call(&[]).to()
    } else {
        let id = int(&pool, "_next_id");
        pool.set("_next_id", &(id + 1).to_variant());
        id
    };
    let r = if radius > 0. {
        radius
    } else {
        field(&profile, "radius")
    };
    let s = if seconds > 0. {
        seconds
    } else {
        field(&profile, "seconds")
    };
    let paid = if amount >= 0. {
        amount
    } else {
        field(&profile, "dps") / field(&profile, "amount_mult").max(0.0001)
    };
    table(&pool,"areas").set(id,&vdict!{"kind"=>&kind,"at"=>at,"radius"=>r,"until"=>now+s,"since"=>now,"amount"=>paid,"owner"=>owner,"profile"=>&profile});
    pool.emit_signal("added", vslice![id, kind, at, r, s]);
    id
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn add(
    hazards: &mut Obj,
    kind: StringName,
    at: Vector3,
    radius: f64,
    seconds: f64,
    amount: f64,
    owner: i64,
    height: f64,
) -> i64 {
    if !EVENTS.extends(hazards) || EVENTS.own(hazards) & 2 != 0 {
        return hazards
            .call(
                "add",
                vslice![kind, at, radius, seconds, amount, owner, height],
            )
            .to();
    }
    let Some(game) = obj(hazards, "game") else {
        return 0;
    };
    let now = crate::zz_asks::now(&game);
    if let Some(profile) = table(hazards, "profiles").get(&kind).and_then(object)
        && let Some(pool) = obj(hazards, "pool")
    {
        return pooled(
            hazards, pool, profile, at, now, owner, amount, radius, seconds,
        );
    }
    let id = take_id(hazards);
    table(hazards,"areas").set(id,&vdict!{"kind"=>&kind,"at"=>at,"radius"=>radius,"until"=>now+seconds,"since"=>now,"amount"=>amount,"owner"=>owner,"height"=>height});
    hazards.emit_signal("area_added", vslice![id, kind, at, radius, seconds, height]);
    id
}

pub(crate) fn near(horde: &Obj, at: Vector3, radius: f64) -> Vec<Obj> {
    let Some(mut spawner) = obj(horde, "spawner") else {
        return Vec::new();
    };
    if NPC.own(&spawner) != 0 {
        return spawner
            .call("npcs_near", vslice![at, radius])
            .try_to::<AnyArray>()
            .map_or_else(
                |_| Vec::new(),
                |list| list.iter_shared().filter_map(object).collect(),
            );
    }
    crate::gs_npc_ai::npc::living(&spawner)
        .into_iter()
        .filter(|npc| f64::from(crate::gs_npc_ai::npc::position(npc).distance_to(at)) <= radius)
        .collect()
}

pub(crate) fn heeds(horde: &mut Obj, kind: &Variant) -> bool {
    if HORDE.own(horde) & 4 != 0 {
        return horde.call("_heeds_lures", vslice![*kind]).booleanize();
    }
    if kind.stringify() == "common" {
        return true;
    }
    #[cfg(all(
        feature = "survivors",
        feature = "threat",
        feature = "brain",
        feature = "crowd",
        feature = "npc_director",
        feature = "npc_ai_think"
    ))]
    return crate::zz_horde_tick::spawns::pack_kind(horde, kind);
    #[cfg(not(all(
        feature = "survivors",
        feature = "threat",
        feature = "brain",
        feature = "crowd",
        feature = "npc_director",
        feature = "npc_ai_think"
    )))]
    horde.call("_heeds_lures", vslice![*kind]).booleanize()
}

pub(crate) fn lure(horde: &mut Obj, at: Vector3, seconds: f64, radius: f64) {
    if !HORDE.extends(horde) || HORDE.own(horde) & 1 != 0 {
        horde.call("lure", vslice![at, seconds, radius]);
        return;
    }
    let until = num(horde, "_time") + seconds;
    horde
        .get("_lures")
        .to::<AnyArray>()
        .push(&vdict! {"at"=>at,"until"=>until,"radius"=>radius}.to_variant());
    for npc in near(horde, at, radius) {
        let Some(def) = obj(&npc, "def") else {
            continue;
        };
        let kind = def.get("id");
        let Some(mut brain) = obj(&npc, "brain") else {
            continue;
        };
        if !heeds(horde, &kind) {
            continue;
        }
        if kind.stringify() == "common" && COMMON.extends(&brain) && COMMON.own(&brain) == 0 {
            #[cfg(all(
                feature = "survivors",
                feature = "brain",
                feature = "threat",
                feature = "crowd"
            ))]
            if super::super::brains_common::lure(&brain, at) {
                continue;
            }
        }
        #[cfg(all(
            feature = "survivors",
            feature = "brain",
            feature = "threat",
            feature = "crowd"
        ))]
        if crate::zz::pack_brain::wrapper(&brain).is_some() {
            brain.set("lure", &at.to_variant());
            continue;
        }
        static PACK: Stock = Stock::new("zz_pack_brains.gd", &["lure_to"]);
        if PACK.extends(&brain) && PACK.own(&brain) == 0 {
            brain.set("lure", &at.to_variant());
        } else {
            brain.call("lure_to", vslice![at]);
        }
    }
}

pub(crate) fn bile(horde: &mut Obj, at: Vector3, seconds: f64, radius: f64) {
    if !HORDE.extends(horde) || HORDE.own(horde) & 2 != 0 {
        horde.call("bile_at", vslice![at, seconds, radius]);
        return;
    }
    lure(horde, at, seconds, radius);
    let Some(config) = obj(horde, "config") else {
        return;
    };
    static BODY: Stock = Stock::new("zz_zombie_body.gd", &["set_flag"]);
    for npc in near(horde, at, num(&config, "bile_splash")) {
        if !obj(&npc, "def").is_some_and(|def| def.get("id").stringify() == "common") {
            continue;
        }
        let Some(mut body) = obj(&npc, "node") else {
            continue;
        };
        if !BODY.extends(&body) {
            continue;
        }
        if BODY.own(&body) != 0 {
            body.call("set_flag", vslice![16_i64, true]);
        } else {
            let flags = int(&body, "flags") | 16;
            body.set("flags", &flags.to_variant());
        }
    }
}

pub(crate) fn blast(horde: &mut Obj, at: Vector3, radius: f64) {
    if !HORDE.extends(horde) || HORDE.own(horde) & 8 != 0 {
        horde.call("blast", vslice![at, radius]);
        return;
    }
    for npc in near(horde, at, radius) {
        if obj(&npc, "def").is_some_and(|def| def.get("id").stringify() == "brute") {
            continue;
        }
        if let Some(mut brain) = obj(&npc, "brain")
            && brain.has_method("stagger")
        {
            let away = crate::gs_npc_ai::npc::position(&npc) - at;
            #[cfg(all(
                feature = "survivors",
                feature = "brain",
                feature = "threat",
                feature = "crowd"
            ))]
            if super::super::pack_brain::stagger_stock(&mut brain, away, 1.2, 9.0) {
                continue;
            }
            brain.call("stagger", vslice![away, 1.2, 9.0]);
        }
    }
}

pub(super) fn bang(horde: &mut Obj, at: Vector3, radius: f64) {
    blast(horde, at, radius * 1.2);
    if let Some(mut sounds) = obj(horde, "sounds") {
        let now = if HORDE.own(horde) & 16 != 0 {
            horde.call("now", &[]).to()
        } else {
            obj(horde, "spawner")
                .map_or_else(|| num(horde, "_time"), |spawner| num(&spawner, "_now"))
        };
        #[cfg(feature = "npc_ai_world")]
        crate::npc_ai_world::sound(
            &mut sounds,
            2,
            at,
            50.,
            now,
            0.5,
            StringName::default(),
            -1.,
        );
        #[cfg(not(feature = "npc_ai_world"))]
        sounds.call("emit", vslice![2_i64, at, 50.0, now, 0.5]);
    }
}

pub(super) fn land(
    hazards: &mut Obj,
    game: &mut Obj,
    id: Variant,
    mut row: VarDictionary,
    at: Vector3,
    tuned: &dyn Fn(&str) -> f64,
) {
    if !EVENTS.extends(hazards) || EVENTS.own(hazards) & 1 != 0 {
        hazards.call("_land", vslice![id, row, at]);
        return;
    }
    let kind = row.get("kind").unwrap_or_default();
    hazards.emit_signal("landed", vslice![id, kind, at]);
    let owner = whole(&row, "owner");
    let amount = real(&row, "amount", 0.);
    let name = kind.stringify().to_string();
    if name == "pipe"
        || ((name == "grenade" || name == "rocket") && real(&row, "detonate_at", -1.) >= 0.)
    {
        row.set("at", at + Vector3::UP * 0.1);
        row.set("velocity", Vector3::ZERO);
        if name == "pipe" {
            let fuse = tuned("hazard_pipe_fuse");
            row.set("fuse", fuse);
            if let Some(mut horde) = obj(game, "horde") {
                lure(&mut horde, at, fuse, tuned("hazard_pipe_lure"));
            }
        } else {
            row.set("rest", true);
        }
        return;
    }
    table(hazards, "flying").remove(&id);
    match name.as_str() {
        "spit" => {
            add(hazards, "acid".into(), at, 3.2, 7., amount, owner, 0.);
        }
        "goo_spit" => {
            add(hazards, "goo".into(), at, -1., -1., -1., owner, 0.);
        }
        "molotov" => {
            add(hazards, "fire".into(), at, 4., 12., amount, owner, 0.);
        }
        "rock" => explode(game, at, 2.5, 10., owner, "rock".into(), 1., false),
        "shell" => explode(game, at, 7., amount, owner, "shell".into(), 0.6, false),
        "grenade" | "rocket" => explode(
            game,
            at,
            real(&row, "radius", 0.),
            amount,
            owner,
            kind.to(),
            0.5,
            false,
        ),
        "bile" => {
            if let Some(mut horde) = obj(game, "horde") {
                bile(
                    &mut horde,
                    at,
                    tuned("hazard_bile_seconds"),
                    tuned("hazard_bile_lure"),
                );
            }
        }
        _ => {}
    }
}

#[godot_api(secondary)]
impl GSSimZombieHazards {
    #[func]
    fn lure_at(mut horde: Obj, at: Vector3, seconds: f64, radius: f64) {
        let _entered = crate::stock::entered(&horde, "lure");
        lure(&mut horde, at, seconds, radius);
    }
    #[func]
    fn bile_at(mut horde: Obj, at: Vector3, seconds: f64, radius: f64) {
        let _entered = crate::stock::entered(&horde, "bile_at");
        bile(&mut horde, at, seconds, radius);
    }
    #[func]
    #[allow(clippy::too_many_arguments)] // The arguments are the script API.
    fn add_area(
        mut hazards: Obj,
        kind: StringName,
        at: Vector3,
        radius: f64,
        seconds: f64,
        amount: f64,
        owner: i64,
        height: f64,
    ) -> i64 {
        let _entered = crate::stock::entered(&hazards, "add");
        add(
            &mut hazards,
            kind,
            at,
            radius,
            seconds,
            amount,
            owner,
            height,
        )
    }

    #[func]
    pub(crate) fn slam(hazards: Obj, at: Vector3, radius: f64, amount: f64, owner: i64) -> i64 {
        let Some(mut game) = obj(&hazards, "game") else {
            return 0;
        };
        let mut hit = 0;
        for player in survivors_within(&mut game, at, radius, 3.)
            .iter_shared()
            .filter_map(object)
        {
            let falloff = 1.
                - (f64::from(crate::zz_survivor::feet(&player).distance_to(at)) / radius)
                    .clamp(0., 0.7);
            hits::knock(
                &mut game,
                &player.get("player_id"),
                at,
                amount * falloff,
                owner,
            );
            hit += 1;
        }
        if let Some(mut phys) = obj(&game, "map").and_then(|map| obj(&map, "phys_props")) {
            super::blast(
                &game,
                &mut phys,
                at,
                radius,
                amount,
                owner,
                &StringName::from("slam"),
            );
        }
        hit
    }
}
