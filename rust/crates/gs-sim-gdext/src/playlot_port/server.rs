//! The server's module turn. Its node lives under the GSModule and runs after the net input
//! pass. The arena and wave director must both see the positions this tick just produced.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{child, flag, object, state_of};
use crate::stock::Stock;
use godot::builtin::AnyDictionary;
use godot::classes::{Node, Time};
use godot::prelude::*;
type Obj = Gd<Object>;

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimPlaylotModuleNode {
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimPlaylotModuleNode {
    fn physics_process(&mut self, delta: f64) {
        let Some(module) = self.base().get_parent() else {
            return;
        };
        let _free = self.base_mut();
        run(module.upcast(), delta);
    }
}

fn run(mut module: Obj, delta: f64) {
    if !flag(&module, "loaded") {
        return;
    }
    let (Some(mut bridge), Some(game)) = (child(&module, "bridge"), child(&module, "game")) else {
        return;
    };
    let tick = module.get("_tick").to::<i64>() + 1;
    module.set("_tick", &tick.to_variant());
    if let Some(loading) = child(&module, "loading") {
        let seats = loading.get("_loading");
        if seats.booleanize()
            && let Ok(due) = loading
                .get("_due")
                .try_to::<Gd<crate::deadlines::GSSimDeadlines>>()
        {
            let now: Callable = loading.get("now_fn").to();
            let msec = if now.is_valid() {
                now.callv(&VarArray::new()).to()
            } else {
                Time::singleton().get_ticks_msec() as i64
            };
            crate::deadlines::GSSimDeadlines::poll(due, loading, seats.to(), msec);
        }
    }
    if let Some(spawner) = child(&module, "waves").and_then(|waves| child(&waves, "spawner"))
        && child(&module, "server")
            .and_then(|server| child(&server, "console"))
            .is_some()
    {
        if child(&module, "_npc_lod")
            .and_then(|lod| child(&lod, "spawner"))
            .as_ref()
            != Some(&spawner)
        {
            module.call("_attach_npc_lod", &[spawner.to_variant()]);
        }
        if let Some(lod) = child(&module, "_npc_lod")
            && let Ok(dials) = lod
                .get("_dials")
                .try_to::<Gd<crate::npc_lod_dials::GSSimNpcLodDials>>()
        {
            crate::npc_lod_dials::GSSimNpcLodDials::follow(dials, lod, delta);
        }
    }
    if !crate::gs_net::playlot::server_tick(&bridge, tick) {
        bridge.call("server_tick", &[tick.to_variant()]);
    }
    let step = 1.0 / game.get("tick_rate").to::<i64>().max(1) as f64;
    if let Some(arena) = child(&module, "arena") {
        arena_turn(arena, &game, tick, step);
    }
    if let Some(shop) = child(&module, "shop") {
        shop_turn(shop, &game, step);
    }
    if let Some(host) = child(&module, "spectate") {
        spectators(host, &game, step);
    }
    if let Some(downs) = child(&module, "downs") {
        down_turn(downs, &game, step);
    }
    if let Some(waves) = child(&module, "waves") {
        wave_turn(waves, &game, tick, step);
    }
    if let Some(mut vote) = child(&module, "vote") {
        static VOTE: Stock = Stock::new("gs_vote_timed_game.gd", &["advance"]);
        if VOTE.extends(&vote)
            && VOTE.own(&vote) == 0
            && let Some(director) = child(&vote, "director")
            && let Ok(native) = director
                .get("_native_tick")
                .try_to::<Gd<crate::vote_tick::GSSimVoteTick>>()
        {
            crate::vote_tick::GSSimVoteTick::timed_game(native, vote, step);
        } else {
            vote.call("advance", &[step.to_variant()]);
        }
    }
}

fn arena_turn(mut arena: Obj, game: &Obj, tick: i64, step: f64) {
    static ARENA: Stock = Stock::new("playlot_arena.gd", &["tick"]);
    if ARENA.own(&arena) != 0 {
        arena.call("tick", vslice![tick, step]);
        return;
    }
    arena.set("_tick", &tick.to_variant());
    if !flag(&arena, "enabled") {
        return;
    }
    if let (Some(mut combat), Some(table)) = (child(&arena, "combat"), child(game, "entity_table"))
    {
        crate::gs_combat::healths::GSSimHealths::new_gd()
            .bind()
            .tick_players(
                arena.get("_health").to(),
                game.get("players").to(),
                combat.clone(),
                table,
                tick,
                step,
            );
        static COMBAT: Stock = Stock::new("gs_combat_manager.gd", &["tick"]);
        if COMBAT.own(&combat) != 0 {
            combat.call("tick", vslice![tick, step]);
        } else {
            crate::gs_combat::healths::tick_all(combat.get("_healths").to(), tick, step);
        }
    }
    if let Some(matched) = child(&arena, "match_node") {
        crate::match_tick::tick(&matched, tick);
    }
    if tick % game.get("tick_rate").to::<i64>().max(1) == 0 {
        arena.call("_announce_clock", &[]);
    }
}

fn shop_turn(mut shop: Obj, game: &Obj, step: f64) {
    static SHOP: Stock = Stock::new("playlot_shop.gd", &["tick"]);
    if SHOP.own(&shop) != 0 {
        shop.call("tick", &[step.to_variant()]);
        return;
    }
    let Some(mut economy) = child(&shop, "economy") else {
        return;
    };
    economy.call("advance", &[game.get("_tick")]);
    if !flag(&shop, "enabled") {
        return;
    }
    let elapsed = shop.get("_stipend_ticks").to::<i64>() + 1;
    if elapsed < 60 * game.get("tick_rate").to::<i64>() {
        shop.set("_stipend_ticks", &elapsed.to_variant());
        return;
    }
    shop.set("_stipend_ticks", &0_i64.to_variant());
    let players: AnyDictionary = game.get("players").to();
    for id in players.keys_array().iter_shared() {
        shop.call("award", vslice![id, 40_i64, StringName::from("stipend")]);
    }
}

fn spectators(mut host: Obj, game: &Obj, step: f64) {
    static HOST: Stock = Stock::new("playlot_spectate.gd", &["tick"]);
    if HOST.own(&host) != 0 {
        host.call("tick", &[step.to_variant()]);
        return;
    }
    let Some(manager) = child(&host, "manager") else {
        return;
    };
    let Some(mut native) = child(&manager, "native") else {
        return;
    };
    let walk = if native.get("_walk").is_nil() {
        native.call("ready", &[])
    } else {
        native.get("_walk")
    };
    if let Ok(walk) = walk.try_to::<Gd<crate::spectate::GSSimSpectate>>() {
        crate::spectate::GSSimSpectate::advance(walk, manager, game.get("_tick").to());
    }
}

fn down_turn(mut downs: Obj, game: &Obj, step: f64) {
    static DOWNS: Stock = Stock::new("playlot_downs.gd", &["tick"]);
    if DOWNS.own(&downs) != 0 {
        downs.call("tick", &[step.to_variant()]);
        return;
    }
    let Some(mut effects) = child(&downs, "effects") else {
        return;
    };
    crate::damage_gates::effects_tick(&mut effects, game.get("_tick").to());
    let players: AnyDictionary = game.get("players").to();
    let ids = super::crowd::GSSimPlaylotCrowd {}.mark_downed(
        players.clone(),
        flag(&downs, "enabled").then_some(effects.clone()),
        child(game, "entity_table"),
    );
    for id in ids.iter_shared() {
        let Some(mut state) = players
            .get(&id)
            .and_then(|v| object(&v))
            .and_then(|player| state_of(&player))
        else {
            continue;
        };
        state.set("velocity", &Vector3::ZERO.to_variant());
        let Some(mut table) = child(game, "entity_table") else {
            continue;
        };
        let downed: AnyDictionary = effects.get("_downed").to();
        let row = super::rows(&downed).into_iter().find_map(|(entity, row)| {
            let key = crate::gs_entity::key_for_id(&mut table, entity.try_to().ok()?);
            (key == id).then(|| object(&row)).flatten()
        });
        if let Some(row) = row
            && row.get("state").to::<i64>() == 2
        {
            let reviver = crate::gs_entity::key_for_id(&mut table, row.get("reviver").to());
            let ticks = child(&effects, "rules")
                .map_or(1, |rules| rules.get("downed_revive_ticks").to::<i64>())
                .max(1);
            let progress = (row.get("progress").to::<f64>() / ticks as f64).clamp(0.0, 1.0);
            let told = [id.to_variant(), reviver.to_variant(), progress.to_variant()];
            downs.emit_signal("reviving", &told);
        }
    }
}

fn wave_turn(mut waves: Obj, game: &Obj, tick: i64, step: f64) {
    static WAVES: Stock = Stock::new("playlot_waves.gd", &["tick"]);
    if WAVES.own(&waves) != 0 {
        waves.call("tick", vslice![tick, step]);
        return;
    }
    waves.set("_tick", &tick.to_variant());
    let (Some(director), Some(spawner), Some(host)) = (
        child(&waves, "director"),
        child(&waves, "spawner"),
        child(game, "_tick_native"),
    ) else {
        return;
    };
    if !flag(&director, "enabled") {
        return;
    }
    let players: AnyDictionary = game.get("players").to();
    let rows = waves.get("_candidate_rows");
    if let (Ok(ticks), Ok(candidate)) = (
        host.get("_ticks")
            .try_to::<Gd<super::tick::GSSimPlaylotTick>>(),
        waves
            .get("_candidate_type")
            .try_to::<Gd<godot::classes::Script>>(),
    ) {
        ticks.bind().wave_candidates(
            rows.clone(),
            players.clone(),
            candidate,
            GString::from("p:"),
        );
        crate::gs_npc::ticks::set_list(&spawner, &rows.to());
    }
    let gather = waves
        .get("_gather")
        .try_to::<Gd<crate::director_stress::GSSimDirectorStress>>()
        .unwrap_or_else(|_| {
            let native = crate::director_stress::GSSimDirectorStress::new_gd();
            waves.set("_gather", &native.to_variant());
            native
        });
    let found = crate::director_stress::GSSimDirectorStress::gather_report(
        gather,
        director.clone(),
        players,
        GString::from("p:"),
        waves.get("_names").to(),
        waves.get("health_fn").to(),
    );
    waves.set("_names", &found.at(0));
    if let Some(heat) = child(&waves, "heat") {
        let map = child(game, "maps")
            .and_then(|maps| child(&maps, "current"))
            .map(|map| map.get("id").to())
            .unwrap_or_default();
        crate::npc_ai_world::keep(
            &heat,
            step,
            &map,
            || found.at(1).to(),
            spawner.get("_now").to(),
            &spawner.to_variant(),
        );
    }
    if !director.get("spawn_points").booleanize() {
        waves.call("_seed_spawn_points", &[]);
    }
    crate::gs_npc::ticks::tick(&spawner, step);
    if let Some(squads) = child(&waves, "squads") {
        crate::gs_npc_ai::squad::prune_squads(&squads);
    }
    crate::director_tick::tick(&director, step);
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimPlaylotArenaNode {
    base: Base<Node>,
}

#[godot_api]
impl GSSimPlaylotArenaNode {
    #[func(gd_self)]
    fn tick(this: Gd<Self>, current_tick: i64, delta: f64) {
        let _entered = crate::stock::entered(&this, "tick");
        let host = this.upcast::<Object>();
        if let Some(game) = child(&host, "game") {
            arena_turn(host, &game, current_tick, delta);
        }
    }

    /// The health of player `id`, 0 to 1; full for somebody the arena holds no health for. The wave director asks
    /// for every player on every tick.
    #[func(gd_self)]
    fn health_fraction(this: Gd<Self>, id: Variant) -> f64 {
        crate::calls::hit("GSSimPlaylotArenaNode.health_fraction");
        let table = this
            .upcast::<Object>()
            .get("_health")
            .try_to::<AnyDictionary>();
        let row = table.ok().and_then(|table| object(&table.get(&id)?));
        let Some(health) = row else {
            return 1.0;
        };
        let most = health.get("max_health").to::<f64>();
        if most <= 0.0 {
            return 0.0;
        }
        (health.get("health").to::<f64>() / most).clamp(0.0, 1.0)
    }
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimPlaylotShopNode {
    base: Base<Node>,
}

#[godot_api]
impl GSSimPlaylotShopNode {
    #[func(gd_self)]
    fn tick(this: Gd<Self>, delta: f64) {
        let _entered = crate::stock::entered(&this, "tick");
        let host = this.upcast::<Object>();
        if let Some(game) = child(&host, "game") {
            shop_turn(host, &game, delta);
        }
    }
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimPlaylotDownsNode {
    base: Base<Node>,
}

#[godot_api]
impl GSSimPlaylotDownsNode {
    #[func(gd_self)]
    fn tick(this: Gd<Self>, delta: f64) {
        let _entered = crate::stock::entered(&this, "tick");
        let host = this.upcast::<Object>();
        if let Some(game) = child(&host, "game") {
            down_turn(host, &game, delta);
        }
    }

    /// Where the player of `entity` stands, for the effects' revive reach; far away for somebody nobody knows.
    #[func(gd_self)]
    fn _position_of(this: Gd<Self>, entity: i64) -> Vector3 {
        crate::calls::hit("GSSimPlaylotDownsNode._position_of");
        let find = || {
            let game = child(&this.upcast(), "game")?;
            let key = crate::gs_entity::key_for_id(&mut child(&game, "entity_table")?, entity);
            let players: AnyDictionary = game.get("players").try_to().ok()?;
            let state = state_of(&object(&players.get(&key.to_variant())?)?)?;
            Some(crate::fps_state::value::<Vector3>(&state, "position"))
        };
        find().unwrap_or(Vector3::splat(1e9))
    }
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimPlaylotWavesNode {
    base: Base<Node>,
}

#[godot_api]
impl GSSimPlaylotWavesNode {
    #[func(gd_self)]
    fn tick(this: Gd<Self>, current_tick: i64, delta: f64) {
        let _entered = crate::stock::entered(&this, "tick");
        let host = this.upcast::<Object>();
        if let Some(game) = child(&host, "game") {
            wave_turn(host, &game, current_tick, delta);
        }
    }
}
