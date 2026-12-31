//! Hungario's module work follows the network turn. It fills the next
//! tick's bot commands, advances hunters, resolves hazards and then votes.
use super::{
    AnyArray, AnyDictionary, GSSimHunger, GSSimHungryNet, Obj, flag, monsters, num, obj, whole,
    world,
};
use crate::{hunger::body::GSSimHungerBody, hunger_bot::GSSimHungerBot, stock::Stock};
use godot::prelude::*;
static MODULE: Stock = Stock::new(
    "hungry_module_events.gd",
    &["_game_tick", "_can_tick", "_follow_npc_lod"],
);
static BOTS: Stock = Stock::new("hungry_module_state.gd", &["_drive_bots"]);
static HUNTERS: Stock = Stock::new(
    "hungry_hunters.gd",
    &[
        "tick",
        "is_enabled",
        "_tell_of_players",
        "_keep_out_of_the_level",
        "_resolve_eating",
        "_broadcast_all",
        "eat_ratio",
        "_keep_nav_current",
    ],
);
static HAZARDS: Stock = Stock::new("hungry_hazards.gd", &["resolve", "_resolve_piece"]);
static MAPS: Stock = Stock::new("hungry_maps.gd", &["advance", "_report_score"]);
static QUOTA: Stock = Stock::new("gs_bot_quota.gd", &["wanted", "mode", "quota"]);
static RULES: Stock = Stock::new("gs_2d_mass_rules.gd", &["can_split"]);
static WORLD: Stock = Stock::new("hungry_world.gd", &["can_be_harmed"]);
pub(crate) fn can_tick(module: &Obj) -> bool {
    !MODULE.extends(module)
        || MODULE.own(module) & 2 != 0
        || (obj(module, "game").is_some() && obj(module, "bridge").is_some())
}
fn wanted(module: &Obj, humans: i64) -> i64 {
    let Some(mut quota) = obj(module, "_quota") else {
        return 0;
    };
    let slots = obj(module, "server")
        .and_then(|server| obj(&server, "config"))
        .map_or(-1, |cfg| whole(&cfg, "max_players"));
    if QUOTA.own(&quota) != 0 {
        return quota
            .call("wanted", &[humans.to_variant(), slots.to_variant()])
            .to();
    }
    let read = |key: &str| {
        obj(&quota, key).map(|cv| {
            cv.get("_value")
                .to::<GString>()
                .to_string()
                .trim()
                .to_lowercase()
        })
    };
    if humans == 0
        && read("empty_cvar").is_some_and(|s| {
            !matches!(s.as_str(), "yes" | "true" | "on" | "enabled")
                && s.parse::<f64>().unwrap_or_default() == 0.
        })
    {
        return 0;
    }
    let count = read("quota_cvar")
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or_default()
        .max(0.) as i64;
    let want = match read("mode_cvar").as_deref() {
        Some("off") => 0,
        Some("fixed") => count,
        Some("per_player") => count.saturating_mul(humans),
        _ => count - humans,
    };
    (if slots > 0 {
        want.min(slots - humans)
    } else {
        want
    })
    .max(0)
}
fn bots(module: &mut Obj, world: &Obj, bridge: &Obj) {
    if BOTS.own(module) != 0 {
        module.call("_drive_bots", &[]);
        return;
    }
    let bots = module.get("_bots").to::<AnyDictionary>();
    let players = world.get("_monsters").to::<AnyDictionary>();
    let count = bots.len() as i64;
    let want = wanted(module, (players.len() as i64 - count).max(0));
    if want != count
        && let Some(mut roster) = obj(module, "_roster")
    {
        let mut taken = VarArray::new();
        if want > count {
            for (_, player) in players.iter_shared() {
                if let Ok(player) = player.try_to::<Obj>() {
                    taken.push(&player.get("display_name"));
                }
            }
        }
        roster.call(
            "keep",
            &[
                want.to_variant(),
                bots.keys_array().to_variant(),
                Callable::from_object_method(module, "_add_bot").to_variant(),
                Callable::from_object_method(module, "_remove_bot").to_variant(),
                taken.to_variant(),
            ],
        );
    }
    let commands = module.get("_bot_commands").to::<AnyDictionary>();
    if commands.is_empty() {
        return;
    }
    let (Some(grid), Some(rules), Some(arena), Some(mut script)) = (
        world::grid(world),
        world::rules(world),
        obj(world, "arena"),
        obj(module, "HungryBot"),
    ) else {
        return;
    };
    let Ok(mut batch) = script.get("_batch").try_to::<Gd<GSSimHungerBot>>() else {
        return;
    };
    let Some(medium) = obj(&script, "_medium") else {
        return;
    };
    let profile = world
        .has_meta("gs_bot_settings")
        .then(|| world.get_meta("gs_bot_settings"))
        .and_then(|v| v.try_to::<Obj>().ok())
        .and_then(|setting| obj(&setting, "profile"))
        .unwrap_or_else(|| medium.clone());
    let asks = RULES.own(&rules) != 0;
    let row = batch
        .bind()
        .rules(rules, profile, medium, script.get("_base").to(), asks);
    batch.bind_mut().drive(
        grid,
        players,
        world.get("_pieces").to(),
        commands.clone(),
        arena.get("bounds").to(),
        whole(module, "tick"),
        row,
    );
    if asks {
        script.call(
            "_on_split_asked",
            &[world.to_variant(), commands.to_variant()],
        );
    }
    bridge
        .get("_commands")
        .call("merge", &[commands.to_variant(), true.to_variant()]);
}
fn allowed(world: &Obj, id: i64) -> bool {
    if WORLD.own(world) != 0 {
        return world
            .clone()
            .call("can_be_harmed", &[id.to_variant()])
            .booleanize();
    }
    world
        .get("loading_fn")
        .try_to::<Callable>()
        .ok()
        .is_none_or(|gate| !gate.is_valid() || !gate.call(&[id.to_variant()]).booleanize())
}
fn hazards(mut hazards: Obj, world: &Obj) {
    if HAZARDS.own(&hazards) & 1 != 0 {
        hazards.call("resolve", &[]);
        return;
    }
    if !flag(&hazards, "authoritative") || !hazards.get("_placements").booleanize() {
        return;
    }
    let players = monsters(world);
    if HAZARDS.own(&hazards) & 2 != 0 {
        hazards.call("_on_pieces_asked", &[players.to_variant()]);
        return;
    }
    let Some(wrapper) = obj(&hazards, "_native") else {
        return;
    };
    let Ok(mut native) = wrapper.get("_native").try_to::<Gd<GSSimHunger>>() else {
        return;
    };
    let burst = native.bind_mut().hazards(
        players.clone(),
        hazards.get("_places").to(),
        hazards.get("_effects").to(),
    );
    for &[at, piece] in burst.as_slice().as_chunks::<2>().0 {
        let Some(player) = players
            .get(at as usize)
            .and_then(|v| v.try_to::<Obj>().ok())
        else {
            continue;
        };
        let id = whole(&player, "id");
        if allowed(world, id) {
            hazards.emit_signal(
                "struck",
                &[
                    id.to_variant(),
                    piece.to_variant(),
                    StringName::from("burst").to_variant(),
                ],
            );
        }
    }
}
fn maps(mut maps: Obj, delta: f64) {
    if MAPS.own(&maps) & 1 != 0 {
        maps.call("advance", &[delta.to_variant()]);
        return;
    }
    if let Some(mut director) = obj(&maps, "director") {
        crate::vote_tick::drive(director.clone(), delta);
        if MAPS.own(&maps) & 2 != 0 {
            maps.call("_report_score", &[]);
        } else if let Ok(score) = maps.get("score_fn").try_to::<Callable>()
            && score.is_valid()
        {
            let top = score.call(&[]).try_to_relaxed::<i64>().unwrap_or_default();
            if obj(&director, "clock").is_some_and(|clock| whole(&clock, "top_score") != top) {
                director.call("note_score", &[top.to_variant()]);
            }
        }
    }
    if let Some(mut feed) = obj(&maps, "feed") {
        static FEED: Stock = Stock::new("gs_vote_ballot_feed.gd", &["poll"]);
        if FEED.own(&feed) != 0 {
            feed.call("poll", &[]);
        } else if let Ok(watch) = feed
            .get("_watch")
            .try_to::<Gd<crate::vote_tick::GSSimVoteTick>>()
        {
            crate::vote_tick::GSSimVoteTick::poll(watch, feed);
        }
    }
}
pub(crate) fn tick(module: &mut Obj) -> bool {
    if !MODULE.extends(module) || MODULE.own(module) & 1 != 0 {
        return false;
    }
    let (Some(world), Some(bridge)) = (obj(module, "game"), obj(module, "bridge")) else {
        return true;
    };
    bots(module, &world, &bridge);
    let delta = 1. / whole(&world, "tick_rate").max(1) as f64;
    if let Some(mut hunters) = obj(module, "hunters") {
        if MODULE.own(module) & 4 != 0 {
            module.call("_follow_npc_lod", &[]);
        } else if let Some(spawner) = obj(&hunters, "spawner")
            && obj(module, "npc_lod")
                .and_then(|lod| obj(&lod, "spawner"))
                .as_ref()
                != Some(&spawner)
        {
            module.call("attach_npc_lod", &[spawner.to_variant()]);
        }
        let enabled = if HUNTERS.own(&hunters) & 2 != 0 {
            hunters.call("is_enabled", &[]).booleanize()
        } else {
            obj(&hunters, "director").is_some_and(|director| flag(&director, "enabled"))
        };
        if enabled {
            if HUNTERS.own(&hunters) & 1 != 0 {
                hunters.call("tick", &[delta.to_variant()]);
            } else {
                hunt(hunters, delta);
            }
        }
    }
    if let Some(hazard) = obj(module, "hazards") {
        hazards(hazard, &world);
    }
    if let Some(map) = obj(module, "maps") {
        maps(map, delta);
    }
    true
}
fn npcs(spawner: &Obj) -> AnyArray {
    let mut out = VarArray::new();
    for (_, v) in spawner.get("_npcs").to::<AnyDictionary>().iter_shared() {
        if let Ok(npc) = v.try_to::<Obj>()
            && flag(&npc, "alive")
            && obj(&npc, "node").is_some()
        {
            out.push(&v);
        }
    }
    out.upcast_any_array()
}
fn hunt(mut hunters: Obj, delta: f64) {
    let (Some(world), Some(mut spawner), Some(mut director), Some(wrapper)) = (
        obj(&hunters, "world"),
        obj(&hunters, "spawner"),
        obj(&hunters, "director"),
        obj(&hunters, "_native"),
    ) else {
        return;
    };
    if !flag(&hunters, "authoritative") {
        return;
    }
    let Ok(mut brain) = wrapper.get("_native").try_to::<Gd<GSSimHunger>>() else {
        return;
    };
    let tick = whole(&hunters, "_tick") + 1;
    hunters.set("_tick", &tick.to_variant());
    let own = HUNTERS.own(&hunters);
    if own & 128 != 0
        || !flag(&hunters, "_nav_built")
        || hunters.get("_nav_layout") != world.get("layout")
    {
        hunters.call("_keep_nav_current", &[]);
    }
    let ratio = if own & 64 != 0 {
        hunters.call("eat_ratio", &[]).to()
    } else {
        world::rules(&world).map_or(1.25, |rules| num(&rules, "eat_ratio"))
    };
    let masses = hunters.get("_kind_masses").to::<AnyDictionary>();
    let rows = hunters.get("_hunters").to::<AnyDictionary>();
    if own & 4 != 0 {
        hunters.call("_tell_of_players", &[]);
    } else {
        let seen =
            brain
                .bind_mut()
                .hunted(monsters(&world), rows.clone(), masses.clone(), ratio, 1800.);
        if seen.at(0) != hunters.get("_told_ids") {
            hunters.call("_on_players_changed", &[seen.at(0)]);
        }
        let names = hunters.get("_told_names").to::<AnyArray>();
        let positions = seen.at(1).to::<PackedVector3Array>();
        #[cfg(feature = "senses")]
        crate::gs_npc::ticks::set_rows(
            &spawner,
            &names,
            &positions,
            &seen.at(2).to(),
            &StringName::from("player"),
        );
        #[cfg(not(feature = "senses"))]
        spawner.call(
            "set_candidate_rows",
            &[
                names.to_variant(),
                seen.at(1),
                seen.at(2),
                StringName::from("player").to_variant(),
            ],
        );
        #[cfg(all(feature = "npc_director", feature = "npc_ai_senses", feature = "crowd"))]
        crate::director_tick::report_rows(&director, &names, &positions, seen.at(3).to());
        #[cfg(not(all(feature = "npc_director", feature = "npc_ai_senses", feature = "crowd")))]
        director.call("report_rows", &[names.to_variant(), seen.at(1), seen.at(3)]);
    }
    #[cfg(feature = "senses")]
    crate::gs_npc::ticks::tick(&spawner, delta);
    #[cfg(not(feature = "senses"))]
    spawner.call("tick", &[delta.to_variant()]);
    #[cfg(all(feature = "npc_director", feature = "npc_ai_senses", feature = "crowd"))]
    crate::director_tick::tick(&director, delta);
    #[cfg(not(all(feature = "npc_director", feature = "npc_ai_senses", feature = "crowd")))]
    director.call("tick", &[delta.to_variant()]);
    let mut bodies = hunters.get("_bodies").try_to::<Gd<GSSimHungerBody>>().ok();
    if own & 8 != 0 {
        hunters.call("_keep_out_of_the_level", &[]);
    } else if let (Some(bodies), Some(layout), Some(arena)) =
        (bodies.as_mut(), obj(&world, "layout"), obj(&world, "arena"))
    {
        let blocks = layout.get("blocks").to::<PackedVector3Array>();
        if !blocks.is_empty() {
            bodies.bind_mut().keep_hunters_clear(
                npcs(&spawner),
                masses.clone(),
                arena.get("bounds").to(),
                blocks,
            );
        }
    }
    if own & 16 != 0 {
        hunters.call("_resolve_eating", &[]);
    } else {
        let players = monsters(&world);
        let met = brain
            .bind_mut()
            .bites(players.clone(), rows.clone(), masses, ratio);
        if !met.is_empty() {
            hunters.call("_apply_meetings", &[players.to_variant(), met.to_variant()]);
        }
    }
    if tick % 12 != 0 {
        return;
    }
    if own & 32 != 0 {
        hunters.call("_broadcast_all", &[]);
        return;
    }
    if let Some(bodies) = bodies {
        bodies.bind().place_hunters(
            rows.clone(),
            hunters.get("_instance_of_wire").to(),
            npcs(&spawner),
        );
    }
    let ids = rows.keys_array();
    for id in ids.iter_shared() {
        hunters.emit_signal("hunter_changed", std::slice::from_ref(&id));
    }
    let mut live = hunters.get("_hunters");
    for id in ids.iter_shared() {
        if rows
            .get(&id)
            .and_then(|v| v.try_to::<AnyDictionary>().ok())
            .and_then(|row| row.get("alive"))
            .is_some_and(|alive| !alive.booleanize())
        {
            live.call("erase", std::slice::from_ref(&id));
        }
    }
}
#[godot_api(secondary)]
impl GSSimHungryNet {
    #[func]
    fn drive_bots(mut module: Obj) {
        if let (Some(world), Some(bridge)) = (obj(&module, "game"), obj(&module, "bridge")) {
            bots(&mut module, &world, &bridge);
        }
    }
    #[func]
    fn tick_hunters(hunters: Obj, delta: f64) {
        hunt(hunters, delta);
    }
    #[func(gd_self)]
    fn hunter_changed(this: Gd<Self>, id: i64, hunters: Obj) {
        let bridge = this.upcast::<Object>();
        let row = hunters
            .get("_hunters")
            .to::<AnyDictionary>()
            .get(id)
            .and_then(|v| v.try_to::<AnyDictionary>().ok());
        let Some(row) = row else {
            super::events::hazard(&bridge, None, id, 0, Vector2::ZERO, false, Some(0.));
            return;
        };
        let kind = row.get("kind").unwrap_or_default().stringify();
        let ids = hunters.get("_wire_ids").to::<PackedStringArray>();
        let index = ids
            .as_slice()
            .iter()
            .position(|value| value == &kind)
            .map_or(-1, |i| i as i64);
        let at = row.get("at").unwrap_or_default().to::<Vector2>();
        let radius = row.get("radius").unwrap_or_default().to::<f64>();
        let alive = row.get("alive").is_some_and(|v| v.booleanize());
        super::events::hazard(&bridge, None, id, index, at, alive, Some(radius));
    }
}
