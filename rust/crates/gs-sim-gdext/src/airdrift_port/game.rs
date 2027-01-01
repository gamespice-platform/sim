//! The authoritative or offline course and the client's timer-only turn. The
//! movement pass precedes progress, weapon resolution, hunters and the timers.
use crate::course_tick::GSSimCourseTick;
use crate::game_frame::{num, obj};
use crate::net_glue::{flag, whole};
use crate::stock::Stock;
use godot::classes::{INode3D, Node3D};
use godot::prelude::*;
type Obj = Gd<Object>;
static GAME: Stock = Stock::new(
    "airdrift_game_build.gd",
    &[
        "tick_once",
        "tick_timers_only",
        "_simulate_tick",
        "is_covered",
        "_feed_timers",
        "_walk",
        "world_is_static",
    ],
);

#[derive(GodotClass)]
#[class(base=Node3D)]
pub struct GSSimAirdriftGame {
    base: Base<Node3D>,
}

fn interval(game: &Obj) -> f64 {
    1.0 / whole(game, "tick_rate").max(1) as f64
}

#[godot_api]
impl INode3D for GSSimAirdriftGame {
    fn init(base: Base<Node3D>) -> Self {
        Self { base }
    }
    fn physics_process(&mut self, delta: f64) {
        let mut game = self.to_gd().upcast::<Object>();
        if flag(&game, "external_tick") {
            return;
        }
        let step = interval(&game);
        let mut owed = num(&game, "_accumulator") + delta;
        game.set("_accumulator", &owed.to_variant());
        for _ in 0..8 {
            if owed < step {
                break;
            }
            owed -= step;
            game.set("_accumulator", &owed.to_variant());
            let tick = whole(&game, "_tick") + 1;
            game.set("_tick", &tick.to_variant());
            simulate(game.clone(), step);
            owed = num(&game, "_accumulator");
        }
        if owed >= step {
            game.set("_accumulator", &0.0.to_variant());
        }
    }
}

pub(crate) fn tick_once(mut game: Obj, tick: i64) {
    if GAME.own(&game) & 1 != 0 || !GAME.extends(&game) {
        game.call("tick_once", &[tick.to_variant()]);
        return;
    }
    game.set("_tick", &tick.to_variant());
    simulate(game.clone(), interval(&game));
    if flag(&game, "authoritative")
        && let Some(stack) = obj(&game, "player_stack")
    {
        if let Some(mut roster) = obj(&stack, "roster") {
            crate::gs_player::roster_tick(&mut roster, tick);
        }
        if let Some(mut spectate) = obj(&stack, "spectate") {
            crate::spectate_camera::host::controls::step_host(&mut spectate, tick);
        }
    }
}

pub(crate) fn timers(mut game: Obj, tick: i64) {
    if GAME.own(&game) & 2 != 0 || !GAME.extends(&game) {
        game.call("tick_timers_only", &[tick.to_variant()]);
        return;
    }
    game.set("_tick", &tick.to_variant());
    feed(&mut game);
}

fn covered(game: &Obj) -> bool {
    if GAME.own(game) & 8 != 0 {
        return game.clone().call("is_covered", &[]).booleanize();
    }
    game.get("covered")
        .try_to::<Callable>()
        .is_ok_and(|cover| cover.is_valid() && cover.call(&[]).booleanize())
}

fn feed(game: &mut Obj) {
    if GAME.own(game) & 16 != 0 {
        game.call("_feed_timers", &[]);
        return;
    }
    if !covered(game)
        && let Some(mut timers) = obj(game, "timers")
    {
        #[cfg(feature = "runs")]
        if crate::runs::manager::tick_movers(&mut timers).is_some() {
            return;
        }
        timers.call("tick_movers", &[]);
    }
}

fn walker(game: &mut Obj) -> Option<Obj> {
    if GAME.own(game) & 32 != 0 {
        return game.call("_walk", &[]).try_to().ok();
    }
    if !obj(game, "config").is_some_and(|config| flag(&config, "native_walk")) {
        return None;
    }
    if let Some(walk) = obj(game, "_roster_walk") {
        return Some(walk);
    }
    let walk = obj(game, "AirdriftPlayer")?
        .call("new_walk", &[])
        .try_to::<Obj>()
        .ok()?;
    game.set("_roster_walk", &walk.to_variant());
    Some(walk)
}

/// Whether the bots' course is another map's, or one is held with no map loaded.
fn map_changed(bots: &Obj) -> bool {
    let map = obj(bots, "game")
        .and_then(|game| obj(&game, "maps"))
        .and_then(|maps| obj(&maps, "current"));
    match map {
        Some(map) => map.get("id") != bots.get("_course_map"),
        None => obj(bots, "course").is_some() || bots.get("mode").booleanize(),
    }
}

fn bots(mut bots: Obj, delta: f64) {
    if !bots.get("ids").booleanize() {
        return;
    }
    let Ok(rides) = bots
        .get("_rides")
        .try_to::<Gd<super::rides::GSSimAirdriftRides>>()
    else {
        return;
    };
    if map_changed(&bots) {
        bots.call("_ensure_course", &[]);
    }
    if flag(&bots, "_planning") {
        super::nav_step::plan(&mut bots);
    }
    let count = rides.bind().drive(
        bots.clone(),
        delta,
        num(&bots, "RIDE_SECONDS"),
        num(&bots, "SETTLE_SECONDS"),
        num(&bots, "SETTLE_RADIUS"),
    );
    if let Some(mut route) = obj(&bots, "AirdriftRouteBot") {
        let native_driven = (whole(&route, "native_driven") + count).to_variant();
        route.set(
            "native_driven",
            &native_driven,
        );
    }
}

fn progress(game: &Obj, course: &Gd<GSSimCourseTick>, players: &AnyDictionary, delta: f64) {
    let Some(mut progress) = obj(game, "progress").filter(|progress| flag(progress, "_attached"))
    else {
        return;
    };
    let (Ok(filed), Ok(last), Ok(owed), Ok(played)) = (
        progress.get("_movement_baseline").try_to::<VarDictionary>(),
        progress.get("_last_position").try_to::<VarDictionary>(),
        progress.get("_distance_owed").try_to::<VarDictionary>(),
        progress.get("_playtime").try_to::<VarDictionary>(),
    ) else {
        return;
    };
    let rows = course
        .bind()
        .sample(players.clone(), filed, last, owed, played, delta);
    if !rows.is_empty() {
        progress.call("_file_sampled", &[rows.to_variant()]);
    }
}

fn combat(game: &Obj, tick: i64, delta: f64) {
    let Some(combat) = obj(game, "combat") else {
        return;
    };
    if flag(&combat, "_started") {
        if let Some(mut resting) = obj(&combat, "_resting")
            && let Ok(hands) = resting
                .get("_native")
                .try_to::<Gd<super::hands::GSSimAirdriftHands>>()
            && let Some(contexts) = obj(&resting, "Contexts")
        {
            let shots = resting.get("_shots");
            shots.call("clear", &[]);
            let count = hands
                .bind()
                .run(combat.clone(), contexts, shots, tick, delta);
            resting.set("rested", &count.to_variant());
        }
        if flag(&combat, "enabled")
            && let Some(mut round) = obj(&combat, "match_node")
        {
            tick_match(&mut round, tick);
        }
    }
    if let Some(weapons) = obj(game, "weapon_layer") {
        super::drops::tick(&weapons, delta);
    }
}

fn tick_match(round: &mut Obj, tick: i64) {
    #[cfg(feature = "rank")]
    {
        static MATCH: crate::stock::Stock = crate::stock::Stock::new("gs_match.gd", &["tick"]);
        if MATCH.extends(round) && MATCH.own(round) == 0 {
            crate::match_tick::GSSimMatchTick::tick(round.clone(), tick);
            return;
        }
    }
    round.call("tick", &[tick.to_variant()]);
}

fn hunters(game: &Obj, players: &AnyDictionary, delta: f64) {
    let Some(mut hunters) = obj(game, "hunters") else {
        return;
    };
    let Some(mut spawner) = obj(&hunters, "spawner") else {
        return;
    };
    let crew = hunters
        .get("_crew")
        .try_to::<Gd<super::crew::GSSimAirdriftCrew>>()
        .ok();
    if let Some(crew) = crew.as_ref()
        && let Ok(last) = hunters.get("_names").try_to::<VarArray>()
    {
        let seen = crew
            .bind()
            .sensed(players.clone(), StringName::from("u900000001"), last);
        hunters.set("_names", &seen.at(0));
        let faction = StringName::from("player");
        #[cfg(all(feature = "senses", feature = "npc_ai_think"))]
        crate::gs_npc::ticks::set_rows(
            &spawner,
            &seen.at(0).to(),
            &seen.at(1).to(),
            &seen.at(2).to(),
            &faction,
        );
        #[cfg(not(all(feature = "senses", feature = "npc_ai_think")))]
        spawner.call(
            "set_candidate_rows",
            &[seen.at(0), seen.at(1), seen.at(2), faction.to_variant()],
        );
    }
    #[cfg(all(feature = "senses", feature = "npc_ai_think"))]
    crate::gs_npc::ticks::tick(&spawner, delta);
    #[cfg(not(all(feature = "senses", feature = "npc_ai_think")))]
    spawner.call("tick", &[delta.to_variant()]);
    if let Some(squads) = obj(&hunters, "squads") {
        #[cfg(feature = "npc_ai_world")]
        crate::gs_npc_ai::squad::prune_squads(&squads);
        #[cfg(not(feature = "npc_ai_world"))]
        squads.clone().call("prune", &[]);
    }
    let Some(mut director) = obj(&hunters, "director") else {
        return;
    };
    director.set("enabled", &hunters.get("enabled"));
    if let Some(crew) = crew
        && let Ok(names) = hunters.get("_names").try_to::<AnyArray>()
    {
        let kits = obj(game, "combat")
            .and_then(|combat| combat.get("_kit").try_to::<AnyDictionary>().ok())
            .unwrap_or_else(|| VarDictionary::new().upcast_any_dictionary());
        let found = crew.bind().standing(players.clone(), names.clone(), kits);
        #[cfg(all(feature = "npc_director", feature = "npc_ai_senses", feature = "crowd"))]
        crate::director_tick::report_rows(&director, &names, &found.at(0).to(), found.at(1).to());
        #[cfg(not(all(feature = "npc_director", feature = "npc_ai_senses", feature = "crowd")))]
        director.call(
            "report_rows",
            &[names.to_variant(), found.at(0), found.at(1)],
        );
    }
    #[cfg(all(feature = "npc_director", feature = "npc_ai_senses", feature = "crowd"))]
    crate::director_tick::tick(&director, delta);
    #[cfg(not(all(feature = "npc_director", feature = "npc_ai_senses", feature = "crowd")))]
    director.call("tick", &[delta.to_variant()]);
}

fn props(game: &Obj, players: &AnyDictionary, delta: f64) {
    let Some(props) = obj(game, "props") else {
        return;
    };
    if let Some(mut spawner) = obj(&props, "spawner") {
        let now = (num(&spawner, "_now") + delta).to_variant();
        spawner.set("_now", &now);
    }
    #[cfg(feature = "net_pull_batch")]
    if let Ok(hands) = props
        .get("_hands")
        .try_to::<Gd<crate::fc_prop_guns::GSSimFcPropGuns>>()
        && let Ok(guns) = props.get("_phys_guns").try_to::<AnyDictionary>()
    {
        hands.bind().follow(guns, players.clone(), delta);
    }
}

fn effects(game: &Obj, course: &Gd<GSSimCourseTick>, players: &AnyDictionary, tick: i64) {
    let Some(effects) = obj(game, "effects") else {
        return;
    };
    let Some(mut manager) = obj(&effects, "manager") else {
        return;
    };
    crate::damage_gates::effects_tick(&mut manager, tick);
    if !flag(&effects, "_any_scale") {
        course.bind().base_speeds(players.clone());
    } else if let Ok(crew) = effects
        .get("_crew")
        .try_to::<Gd<super::crew::GSSimAirdriftCrew>>()
    {
        let entities = obj(game, "combat").and_then(|_| obj(game, "entities"));
        crew.bind()
            .scaled_speeds(players.clone(), manager, entities);
    }
}

fn simulate(mut game: Obj, delta: f64) {
    if GAME.own(&game) & 4 != 0 {
        game.call("_simulate_tick", &[delta.to_variant()]);
        return;
    }
    let Some(course) = obj(&game, "course_tick")
        .and_then(|course| course.get("native").try_to::<Gd<GSSimCourseTick>>().ok())
    else {
        return;
    };
    let Ok(players) = game.get("players").try_to::<AnyDictionary>() else {
        return;
    };
    let tick = whole(&game, "_tick");
    let rules = game.get("body_rules");
    if covered(&game) {
        GSSimCourseTick::walk(
            course,
            players,
            None,
            None,
            rules,
            Variant::nil(),
            tick,
            delta,
            true,
        );
        return;
    }
    if let Some(maps) = obj(&game, "maps") {
        crate::map_clock::advance(&maps, delta);
    }
    if let Some(riders) = obj(&game, "bots") {
        bots(riders, delta);
    }
    let solid = flag(&game, "hulls_live");
    course.bind().open(obj(&game, "mechanics"), solid);
    let view = if solid && obj(&game, "body_rules").is_some_and(|rules| flag(&rules, "unlag")) {
        obj(&game, "hull_view")
    } else {
        None
    };
    let walk = walker(&mut game);
    GSSimCourseTick::walk(
        course.clone(),
        players.clone(),
        walk,
        view,
        rules,
        game.get("hull_bodies"),
        tick,
        delta,
        false,
    );
    let still = if GAME.own(&game) & 64 != 0 {
        game.call("world_is_static", &[]).booleanize()
    } else {
        obj(&game, "props").is_none() && !flag(&game, "hulls_live")
    };
    course.bind().close(still);
    progress(&game, &course, &players, delta);
    combat(&game, tick, delta);
    hunters(&game, &players, delta);
    props(&game, &players, delta);
    effects(&game, &course, &players, tick);
    if let Some(mut spectate) = obj(&game, "spectate") {
        crate::spectate_camera::host::controls::live(&mut spectate);
    }
    feed(&mut game);
}

#[godot_api]
impl GSSimAirdriftGame {
    #[func(gd_self)]
    fn tick_once(this: Gd<Self>, tick: i64) {
        let _entered = crate::stock::entered(&this, "tick_once");
        tick_once(this.upcast(), tick)
    }
    #[func(gd_self)]
    fn tick_timers_only(this: Gd<Self>, tick: i64) {
        let _entered = crate::stock::entered(&this, "tick_timers_only");
        timers(this.upcast(), tick)
    }
    #[func(gd_self)]
    fn _simulate_tick(this: Gd<Self>, step: f64) {
        let _entered = crate::stock::entered(&this, "_simulate_tick");
        simulate(this.upcast(), step)
    }
    #[func(gd_self)]
    fn _feed_timers(this: Gd<Self>) {
        let _entered = crate::stock::entered(&this, "_feed_timers");
        feed(&mut this.upcast())
    }
    #[func(gd_self)]
    fn is_covered(this: Gd<Self>) -> bool {
        let _entered = crate::stock::entered(&this, "is_covered");
        covered(&this.upcast())
    }
    #[func(gd_self)]
    fn current_tick(this: Gd<Self>) -> i64 {
        whole(&this.upcast(), "_tick")
    }
}
