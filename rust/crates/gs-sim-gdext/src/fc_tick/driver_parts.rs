//! What the driver opens before the players' loop: the hull world and who blocks whom, the native tick, the map's
//! trace mirror and the canopies.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{Engine, Node};
use godot::prelude::*;

use super::bot_commands::count_at;
use super::{alive, as_object, float, int, object, path};
use crate::hulls::GSSimHullWorld;
use crate::roster_reads::GSSimRosterReads;
use crate::stock::Stock;

/// `FcGame.HULL_REACH_SQ`: how far apart two hulls can still touch, squared.
const HULL_REACH_SQ: f64 = 16.0;

static GAME: Stock = Stock::new("fc_game.gd", &["block_side", "team_of", "teams"]);
static TEAMS: Stock = Stock::new("gs_team_manager.gd", &["team_of"]);
static BOARD: Stock = Stock::new("gs_scoreboard.gd", &["find"]);

fn callable(of: &Gd<Object>, name: &str) -> Callable {
    of.get(name)
        .try_to::<Callable>()
        .unwrap_or_else(|_| Callable::invalid())
}

/// The game's roster readers, made the first time.
fn reads(game: &Gd<Object>) -> Option<Gd<Object>> {
    let mut reads = object(game, "_reads")?;
    super::bot_world::made(&mut reads)
}

/// Starts gs-sim's hull world for the players' loop: where everybody stands, their hull sizes, who is alive and which
/// movers gather natively. Players who are not solid meet nobody. `None` without the library.
pub(super) fn hull_world(game: &mut Gd<Object>) -> Option<Gd<Object>> {
    let mut world = object(game, "_hull_world")?
        .try_cast::<GSSimHullWorld>()
        .ok()?;
    let rules = object(game, "body_rules")?;
    let lagged = callable(game, "remote_feet_fn").is_valid();
    let ids = game.get("_roster_ids").try_to::<PackedInt64Array>().ok()?;
    let mut reads = reads(game)?.try_cast::<GSSimRosterReads>().ok()?;
    let data = reads.bind_mut().hulls(
        game.get("_roster").try_to().ok()?,
        ids.clone(),
        world.to_variant(),
        true,
        lagged,
        callable(game, "remote_lags_fn"),
    );
    game.set("_hull_world_data", &data.to_variant());
    let reach = if rules.get("solid").booleanize() {
        HULL_REACH_SQ
    } else {
        -1.0
    };
    let pair = rules.get("pair_fn");
    world.bind_mut().begin(
        ids,
        data,
        pair.try_to().unwrap_or_else(|_| Callable::invalid()),
        reach,
    );
    file_sides(&mut world, game, &pair);
    Some(world.upcast())
}

/// Files who blocks whom while the pair rule is gs-team's own, so the loop asks no script about a pair.
fn file_sides(world: &mut Gd<GSSimHullWorld>, game: &Gd<Object>, pair_fn: &Variant) {
    let Some(rules) = object(game, "block_rules") else {
        return;
    };
    let stock = rules.get_script().is_some_and(|script| {
        let path = script.get_path().to_string();
        path.ends_with("/gs_team_block_rules.gd")
    });
    let Ok(overrides) = rules.get("_overrides").try_to::<AnyDictionary>() else {
        return;
    };
    if !stock
        || pair_fn.try_to::<Callable>().ok() != Some(Callable::from_object_method(&rules, "blocks"))
    {
        return;
    }
    let Some(config) = object(&rules, "config") else {
        return;
    };
    let same = config.get("team_block").booleanize();
    let other = config.get("enemy_block").booleanize();
    let side_fn = callable(&rules, "side_fn");
    let set = object(&rules, "team_set");
    if set.is_some() || !overrides.is_empty() {
        let scope = int(&config.get("scope"));
        file_wishes(world, &overrides, set, &side_fn, scope, same, other);
        return;
    }
    if let Some(records) = records(&side_fn).and_then(|d| d.try_to::<AnyDictionary>().ok())
        && world.bind_mut().sides_from(records, same, other)
    {
        return;
    }
    GSSimHullWorld::sides_asked(world.clone(), side_fn, same, other);
}

/// [`file_sides`] while somebody asked to pass through or block, or the team set says which sides count.
fn file_wishes(
    world: &mut Gd<GSSimHullWorld>,
    overrides: &AnyDictionary,
    set: Option<Gd<Object>>,
    side_fn: &Callable,
    scope: i64,
    same: bool,
    other: bool,
) {
    let Some(ids) = world.bind().slot_ids() else {
        return;
    };
    let records = records(side_fn).and_then(|d| d.try_to::<AnyDictionary>().ok());
    let mut sides: Vec<String> = if let Some(records) = records {
        let team = |id: &i64| {
            let record = records.get(&id.to_variant().stringify())?;
            let team = record.try_to::<Gd<Object>>().ok()?.get("team");
            team.try_to::<i64>().ok().filter(|team| *team > 0)
        };
        ids.iter()
            .map(|id| team(id).map_or_else(String::new, |team| team.to_string()))
            .collect()
    } else {
        crate::hulls::side_texts(side_fn, &ids)
    };
    let wishes = if overrides.is_empty() {
        Vec::new()
    } else {
        crate::port_gs_team::wishes(overrides, &ids, &sides, scope)
    };
    // A side that does not play holds no teammates, though its request still counts.
    if let Some(set) = set {
        let two = crate::port_gs_team::two_playing(&set);
        for side in &mut sides {
            let plays = two
                && !side.is_empty()
                && crate::port_gs_team::is_playing(&set, &StringName::from(side.as_str()));
            if !plays {
                side.clear();
            }
        }
    }
    world
        .bind_mut()
        .file_sides(&ids, sides, wishes, same, other);
}

/// The scoreboard's records when they alone say who is on which side; `None` when a rule replaces that.
fn records(side_fn: &Callable) -> Option<Variant> {
    let mut game = side_fn.object()?;
    if !GAME.extends(&game)
        || !game.get("is_authority").booleanize()
        || side_fn.method_name()? != "block_side"
        || side_fn.get_bound_arguments_count() != 0
    {
        return None;
    }
    let teams = path(&game, &["match_node", "teams"])?;
    let board = object(&teams, "scoreboard")?;
    if GAME.own(&game) != 0 || TEAMS.own(&teams) != 0 || BOARD.own(&board) != 0 {
        return None;
    }
    if !super::who::has_sides(&mut game) {
        return Some(VarDictionary::new().to_variant());
    }
    Some(board.get("_records"))
}

fn bind_server(tick: &mut Gd<Object>, batch: &mut Gd<Object>, events: Variant) -> bool {
    #[cfg(all(
        feature = "killview",
        feature = "players",
        feature = "events",
        feature = "weapon",
        feature = "present"
    ))]
    {
        use crate::server_tick::GSSimServerTick;
        let mut native = if let Ok(native) = tick.get("native").try_to::<Gd<GSSimServerTick>>() {
            native
        } else {
            let mut native = GSSimServerTick::new_gd();
            let flinch = crate::fc_tick::float(&tick.get("_flinch_sec"));
            native.bind_mut().configure(0, flinch);
            tick.set("native", &native.to_variant());
            tick.set("_native_derives", &true.to_variant());
            native
        };
        let motor = native.bind_mut().motor();
        let state = native.bind_mut().state();
        tick.set("_motor", &motor.to_variant());
        tick.set("state", &state.to_variant());
        batch.set("_native", &motor.to_variant());
        crate::player_controller::batch_rows::capabilities(batch);
        if let Ok(mut table) = events.try_to::<Gd<Object>>() {
            table.set("_native", &native.to_variant());
            table.set("_native_checked", &true.to_variant());
            table.set("_slots_ok", &true.to_variant());
        }
        tick.set("_wired_batch", &batch.to_variant());
        tick.set("_wired_events", &events);
        true
    }
    #[cfg(not(all(
        feature = "killview",
        feature = "players",
        feature = "events",
        feature = "weapon",
        feature = "present"
    )))]
    tick.call("start", &[batch.to_variant(), events])
        .booleanize()
}

/// Readies the native tick and the motor batch; whether the batch runs this tick.
pub(super) fn start_motors(game: &mut Gd<Object>, delta: f64) -> bool {
    let Some(mut batch) = object(game, "_motor_batch") else {
        return false;
    };
    let was_on = game.get("_native_tick_on").booleanize();
    if let Some(mut native) = object(game, "_native_tick") {
        let events = game.get("_tick_events");
        let wired = object(&native, "_wired_batch").is_some_and(|held| held == batch)
            && native.get("_wired_events") == events
            && !native.get("_motor").is_nil()
            && batch.get("_native") == native.get("_motor");
        let on = wired || bind_server(&mut native, &mut batch, events);
        if on != was_on {
            game.set("_native_tick_on", &on.to_variant());
            // The posture rows go to whichever object runs them this tick (the same answer either way).
            let post = if on {
                native.get("native")
            } else {
                Variant::nil()
            };
            game.set("_post_native", &post);
        }
    }
    #[cfg(all(
        feature = "killview",
        feature = "players",
        feature = "events",
        feature = "weapon",
        feature = "present"
    ))]
    {
        let slots =
            object(game, "_tick_events").is_some_and(|e| e.get("native_slots").booleanize());
        crate::player_controller::batch_rows::start(&mut batch, delta, slots)
    }
    #[cfg(not(all(
        feature = "killview",
        feature = "players",
        feature = "events",
        feature = "weapon",
        feature = "present"
    )))]
    batch.call("start", &[delta.to_variant()]).booleanize()
}

/// The native tick over the roster after the batched loop. A roster with a player not built yet is bound again next
/// tick: until then that player has no row.
pub(super) fn step_native(game: &Gd<Object>, world: &Gd<Object>, delta: f64) -> Option<()> {
    if !game.get("_native_tick_on").booleanize() {
        return Some(());
    }
    let mut tick = object(game, "_native_tick")?;
    let roster = game.get("_roster");
    let generation = game.get("_roster_gen");
    if int(&generation) != int(&tick.get("_state_gen")) || !tick.get("_state_ok").booleanize() {
        tick.set("_state_gen", &generation);
        #[cfg(all(feature = "players", feature = "events"))]
        let whole =
            super::player_row::bind_rows(&mut tick, &roster, &game.get("_roster_ids")).to_variant();
        #[cfg(not(all(feature = "players", feature = "events")))]
        let whole = false.to_variant();
        tick.set("_state_ok", &whole);
    }
    #[cfg(all(feature = "players", feature = "events"))]
    {
        let mut native = tick
            .get("native")
            .try_to::<Gd<crate::server_tick::GSSimServerTick>>()
            .ok()?;
        let mut server = native.bind_mut();
        server.begin_state();
        let moved = world.to_variant();
        if tick.get("_world") != moved {
            tick.set("_world", &moved);
            server.bind_world(
                world
                    .clone()
                    .try_cast::<crate::hulls::GSSimHullWorld>()
                    .ok(),
            );
        }
        server.step(delta);
    }
    let mut totals = object(game, "FcNativeTick")?;
    for name in ["state_steps", "steps"] {
        let sum = int(&totals.get(name)) + 1;
        totals.set(name, &sum.to_variant());
    }
    if let Ok(check) = totals.get("check_step").try_to::<Callable>()
        && check.is_valid()
    {
        check.call(&[tick.to_variant(), roster]);
    }
    Some(())
}

/// `FcTraceMirror.motor_available`, asked of the script once: it keeps its answer.
fn motor_known(script: &mut Gd<Object>) -> bool {
    match script.get("_motor_known").try_to::<i64>() {
        Ok(known) if known >= 0 => known == 1,
        _ => script.call("motor_available", &[]).booleanize(),
    }
}

/// The map's mirror while the owner's switch is on; a new map loads it through the script, the movers follow here.
fn mirror_of(script: &mut Gd<Object>, game: &Gd<Object>) -> Option<Gd<Object>> {
    if !script.get("enabled").booleanize() || !motor_known(script) {
        return None;
    }
    let root = path(game, &["map", "collision_root"])?
        .try_cast::<Node>()
        .ok()?;
    if !root.is_inside_tree() {
        return None;
    }
    let held = object(script, "_mirror")
        .filter(|_| int(&script.get("_root_id")) == root.instance_id().to_i64());
    let Some(mut mirror) = held else {
        return as_object(&script.call("of_game", &[game.to_variant()]));
    };
    let frame = Engine::singleton().get_physics_frames() as i64;
    if int(&script.get("_movers")) > 0 && int(&script.get("_synced_frame")) != frame {
        script.set("_synced_frame", &frame.to_variant());
        #[cfg(feature = "trace")]
        if let Ok(mut native) = mirror
            .clone()
            .try_cast::<crate::trace_mirror::GSSimTraceMirror>()
        {
            native.bind_mut().sync_dynamic();
        }
        #[cfg(not(feature = "trace"))]
        mirror.call("sync_dynamic", &[]);
    }
    Some(mirror)
}

/// Gives every player's motor the map's mirror under `sv_trace_mirror`, or takes it away once it is off.
pub(super) fn bind_mirror(game: &Gd<Object>, players: &Variant) -> Option<()> {
    let mut script = object(game, "FcTraceMirror")?;
    if !script.get("enabled").booleanize() && int(&script.get("_bound_mirror")) == 0 {
        return Some(());
    }
    let mirror = mirror_of(&mut script, game);
    if mirror.is_none() && int(&script.get("_bound_mirror")) == 0 {
        return Some(());
    }
    let bound = mirror.as_ref().map_or(0, |m| m.instance_id().to_i64());
    script.set("_bound_mirror", &bound.to_variant());
    let root = mirror
        .as_ref()
        .and_then(|_| path(game, &["map", "collision_root"]));
    let delta = 1.0 / float(&game.get("tick_rate")).max(1.0);
    let mut near = object(&script, "_near").unwrap_or_else(|| {
        let mut native = crate::fc_near::GSSimTraceNear::new_gd();
        native.set("radius", &2.5f64.to_variant());
        script.set("_near", &native.to_variant());
        native.upcast()
    });
    near.set("props_held", &script.get("_props_held"));
    let mut native = near.try_cast::<crate::fc_near::GSSimTraceNear>().ok()?;
    let told = native.bind_mut().bind_all(
        players.try_to().ok()?,
        mirror,
        root.and_then(|v| v.try_cast().ok()),
        delta,
    );
    let fallbacks = int(&script.get("near_fallbacks")) + i64::from(told.y);
    script.set("near_fallbacks", &fallbacks.to_variant());
    let mut phases = object(game, "FcNativePhases")?;
    let at = int(&phases.get("MIRROR"));
    count_at(&mut phases, "native_calls", at, i64::from(told.x));
    Some(())
}

/// The canopy rule's native half, when somebody wears one.
fn canopies(game: &Gd<Object>) -> Option<(Gd<crate::parachute::GSSimParachute>, AnyDictionary)> {
    let wearers = game.get("chute_wearers").try_to::<AnyDictionary>().ok()?;
    if wearers.is_empty() {
        return None;
    }
    let mut mode = object(game, "FcParachuteMode")?;
    let native = object(&mode, "_native").or_else(|| as_object(&mode.call("native", &[])))?;
    Some((native.try_cast().ok()?, wearers))
}

/// Opens the wearers' canopies before they move. A chute a subclass changed is asked itself.
pub(super) fn open_chutes(game: &Gd<Object>, commands: &Variant) -> Option<()> {
    let (native, wearers) = canopies(game)?;
    let commands = commands.try_to::<AnyDictionary>().ok()?;
    let owed = native.bind().open_all(wearers.clone(), commands.clone());
    for id in owed.as_slice() {
        let command = commands
            .get(*id)
            .and_then(|pair| pair.try_to::<AnyArray>().ok())
            .and_then(|pair| pair.get(0))
            .filter(|command| !command.is_nil());
        let wearer = wearers.get(*id).and_then(|wearer| as_object(&wearer));
        let (Some(command), Some(wearer)) = (command, wearer) else {
            continue;
        };
        if let (true, Some(controller), Some(mut chute)) = (
            alive(&wearer),
            object(&wearer, "controller"),
            object(&wearer, "chute"),
        ) {
            chute.call(
                "update",
                &[controller.get("motor"), controller.get("state"), command],
            );
        }
    }
    Some(())
}

/// Takes the armed weapon turns back from the wearers whose chute is a subclass.
pub(super) fn keep_hands(game: &Gd<Object>, armed: Variant, guns: &Gd<Object>) {
    if let Some((native, wearers)) = canopies(game) {
        native
            .bind()
            .keep_hands(wearers, armed.booleanize(), guns.clone());
    }
}
