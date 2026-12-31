//! The end of the server's tick: what follows the players and their shots, in the game's order. The systems are in
//! systems.rs and horde.rs; the order, the match and the motor batch's close are here.

use super::late::GSSimFcLate;
use godot::builtin::AnyArray;
use godot::prelude::*;

use super::probe::Probe;
use super::{activity, falls_air, float, horde, int, object, systems};
use crate::stat_tally::GSSimStatTally;
use crate::stock::Stock;

pub(super) fn run(
    walks: &super::game::GSSimFcTickGame,
    mut game: Gd<Object>,
    delta: f64,
    probe: &mut Probe,
    noclip: i64,
) {
    let dt = [delta.to_variant()];
    let authority = game.get("is_authority").booleanize();
    let world_start = Probe::now();
    let mut lap = probe.lap_start();
    if let Some(mut props) = object(&game, "map_props") {
        systems::map_props(&mut props, delta);
    }
    if let Some(mut io) = object(&game, "map_io") {
        systems::map_io(&mut io);
        lap = probe.lap("w_map_io", lap);
    }
    // After the shots, before everything that can end the round: a kill here counts in this tick's win check.
    if authority {
        falls_air::resolve_stomps(&mut game);
        lap = probe.lap("w_stomps", lap);
        pulses(walks, &game, noclip);
        lap = probe.lap("w_hurt", lap);
    }
    if let Some(mut of) = object(&game, "projectiles") {
        systems::projectiles(&mut of, delta);
        lap = probe.lap("w_projectiles", lap);
    }
    if let Some(mut of) = object(&game, "grenades") {
        systems::grenades(&mut of, delta);
        lap = probe.lap("w_grenades", lap);
    }
    let tick = game.get("_tick");
    if authority && let Some(mut knives) = object(&game, "knives") {
        static KNIVES: Stock = Stock::new("gs_weapon_knives.gd", &["tick"]);
        if !KNIVES.extends(&knives) || KNIVES.own(&knives) != 0 {
            knives.call("tick", &[tick.clone(), delta.to_variant()]);
        } else if knives.get("is_authority").booleanize() {
            #[cfg(all(feature = "weapon", feature = "present"))]
            if let Ok(native) = knives
                .get("_native")
                .try_to::<Gd<crate::knives::GSSimKnives>>()
            {
                knives.set("_tick", &tick);
                crate::knives::GSSimKnives::tick(native, knives, delta);
            }
        }
        lap = probe.lap("w_knives", lap);
    }
    if let Some(mut of) = object(&game, "props") {
        systems::props(&mut of, delta);
        lap = probe.lap("w_props", lap);
    }
    if let Some(mut of) = object(&game, "horde") {
        horde::tick(&mut of, delta);
        lap = probe.lap("w_horde", lap);
    }
    if let Some(mut of) = object(&game, "effects") {
        systems::effects(&mut of, delta, probe);
        lap = probe.lap("w_effects", lap);
    }
    if let Some(mut of) = object(&game, "objectives") {
        systems::objectives(&mut of, &delta.to_variant());
        lap = probe.lap("w_objectives", lap);
    }
    if let Some(mut of) = object(&game, "spectate") {
        systems::spectate(&mut of, delta);
        probe.lap("w_spectate", lap);
    }
    probe.add("tick_world", world_start);

    // Expires spawn protection, so a player whose protection ran out is killable this tick.
    let stack_start = Probe::now();
    if let Some(mut stack) = object(&game, "player_stack") {
        systems::player_stack(&mut stack, &game, &tick);
    }
    probe.add("tick_stack", stack_start);

    // After everybody moved: a point is taken where its taker ended the tick.
    let drops_start = Probe::now();
    if let Some(mut drops) = object(&game, "drops")
        && authority
    {
        let lap = probe.lap_start();
        let sweepers = combat_port(&game).map_or(Variant::nil(), |mut port| {
            port.bind_mut().drop_sweepers(game.clone())
        });
        let lap = probe.lap("d_sweepers", lap);
        systems::drops(&mut drops, &tick, sweepers);
        probe.lap("d_tick", lap);
    }
    probe.add("tick_drops", drops_start);

    if let Some(mut port) = combat_port(&game) {
        port.bind_mut().sweep_jail(game.clone());
    }

    let rest_start = Probe::now();
    rest(probe, &game, &tick, &dt);
    probe.add("tick_rest", rest_start);
}

fn combat_port(game: &Gd<Object>) -> Option<Gd<GSSimFcLate>> {
    object(game, "_port_combat")?.try_cast().ok()
}

/// The hurt volumes and the resupply lockers: a living player standing in one is served once an interval.
fn pulses(walks: &super::game::GSSimFcTickGame, game: &Gd<Object>, noclip: i64) {
    let Some(mechanics) = object(game, "map").and_then(|map| object(&map, "mechanics")) else {
        return;
    };
    for (list, state, hurts) in [
        ("hurt", "_hurt_pulses", true),
        ("regen", "_regen_pulses", false),
    ] {
        let volumes = mechanics.get(list);
        if volumes.call("is_empty", &[]).booleanize() {
            continue;
        }
        let Some(pulses) = object(game, state) else {
            continue;
        };
        if hurts {
            walks.hurt(game.clone(), pulses, volumes, noclip);
        } else {
            walks.regen(game.clone(), pulses, volumes, noclip);
        }
    }
}

static STATS: Stock = Stock::new("gs_stats_tracker.gd", &["apply_pending"]);

/// `GSStatsTracker.apply_pending`: every counter that changed is told of once, to whoever listens.
fn apply_pending(stats: &mut Gd<Object>) {
    if STATS.own(stats) != 0 || !STATS.extends(stats) {
        stats.call("apply_pending", &[]);
        return;
    }
    let Some(tally) = object(stats, "_tally") else {
        return;
    };
    let Ok(mut sums) = tally.get("sim").try_to::<Gd<GSSimStatTally>>() else {
        return;
    };
    let fresh = sums.bind_mut().fresh();
    let recorded = Signal::from_object_signal(stats, "recorded");
    if fresh.is_empty() || recorded.connections().is_empty() {
        return;
    }
    let (Ok(players), Ok(names)) = (
        tally.get("_players").try_to::<AnyArray>(),
        tally.get("_names").try_to::<PackedStringArray>(),
    ) else {
        return;
    };
    for row in fresh.as_slice().chunks_exact(3) {
        let player = players.get(row[0] as usize);
        let name = names.get(row[1] as usize);
        let (Some(player), Some(name)) = (player, name) else {
            continue;
        };
        let name = StringName::from(&name).to_variant();
        recorded.emit(&[player, name, row[2].to_variant()]);
    }
}

/// The match's clock and win check run last of the game's rules, then the held stats and the recordings.
fn rest(probe: &mut Probe, game: &Gd<Object>, tick: &Variant, dt: &[Variant]) {
    if let Some(matched) = object(game, "match_node") {
        if let Some(mut activity) = object(game, "_activity") {
            // The column's notes gs-match's idle check could misjudge, into the records first.
            activity::hand_over(&mut activity, &matched, int(tick));
        }
        crate::match_tick::tick(&matched, int(tick));
    }
    // The hits the stats feed held this tick, folded into the sessions once.
    if let Some(progress) = object(game, "progress")
        && progress.get("held_stats").booleanize()
        && let Some(mut stats) = object(&progress, "stats")
    {
        let lap = probe.lap_start();
        apply_pending(&mut stats);
        probe.lap("st_apply", lap);
    }
    if let Some(rides) = object(game, "surf_rides")
        && let Some(native) = super::rides::native(&rides)
    {
        native.bind().process(rides, float(&dt[0]));
    }
    if let Some(stats) = object(game, "demo_stats") {
        write_demo_stats(stats, float(&dt[0]));
    }
}

/// The recorder writes its queue; while it is on, the shown numbers are asked again every `refresh_interval`.
fn write_demo_stats(mut stats: Gd<Object>, delta: f64) {
    let Some(mut recorder) = object(&stats, "recorder") else {
        return;
    };
    #[cfg(feature = "demo_take")]
    crate::demo_take::recorder::process(&mut recorder, delta);
    #[cfg(not(feature = "demo_take"))]
    recorder.call("process", &[delta.to_variant()]);
    if !super::recording(&recorder) {
        return;
    }
    let since = float(&stats.get("_since_refresh")) + delta;
    stats.set("_since_refresh", &since.to_variant());
    if since >= float(&stats.get("refresh_interval")) {
        stats.call("_refresh_soon", &[]);
    }
}

fn has_toys(toys: &mut Gd<Object>) -> bool {
    static TOYS: Stock = Stock::new("gs_prop_toy_box.gd", &["count"]);
    if TOYS.extends(toys) && TOYS.own(toys) == 0 {
        return toys
            .get("toys")
            .try_to::<AnyArray>()
            .is_ok_and(|a| !a.is_empty());
    }
    int(&toys.call("count", &[])) > 0
}

/// Everybody near a toy against the toys, after they moved, then the box's own tick.
pub(super) fn advance_toys(game: Gd<Object>, delta: f64) {
    let Some(mut toys) = object(&game, "toys") else {
        return;
    };
    if !has_toys(&mut toys) {
        return;
    }
    horde::push_toys(&game, &mut toys);
    crate::toy_box::advance(&mut toys, delta);
}

/// The tick's shots against the toys: the shot goes on as if the toy were not there, so a ball is never cover.
pub(super) fn shoot_toys(game: Gd<Object>, shots: Variant) {
    let Some(mut toys) = object(&game, "toys") else {
        return;
    };
    if !has_toys(&mut toys) || shots.call("is_empty", &[]).booleanize() {
        return;
    }
    let layout = object(&game, "player_stack")
        .and_then(|stack| object(&stack, "physics"))
        .and_then(|physics| object(&physics, "layout"));
    let mask = layout.map_or(1, |mut layout| {
        let world = StringName::from("world");
        super::who::stock_mask(&layout, std::slice::from_ref(&world))
            .unwrap_or_else(|| int(&layout.call("layer_mask", &[world.to_variant()])))
    });
    horde::shoot_toys(&game, &toys, shots, mask);
}

/// The motor batch closed for the tick: the held events and signals to their controllers in roster order, then the
/// batch's counters into the probe (fine only) and the hull grid's totals, and zeroed.
pub(super) fn close_batch(
    game: &Gd<Object>,
    ids: Variant,
    probe: &mut Probe,
    since: i64,
) -> Option<()> {
    let mut events = object(game, "_tick_events")?;
    let mut batch = object(game, "_motor_batch")?;
    let mut grid = object(game, "FcHullGrid")?;
    if int(&events.get("row_count")) != 0 {
        #[cfg(all(
            feature = "killview",
            feature = "players",
            feature = "events",
            feature = "weapon",
            feature = "present"
        ))]
        {
            use crate::player_controller::batch_loop;
            batch_loop::derive(&mut events);
            let driver = object(game, "_ctl_batch")?
                .get("_loop")
                .try_to::<Gd<batch_loop::GSSimControllerBatch>>()
                .ok()?;
            driver.bind().dispatch_players(
                events.clone(),
                ids.try_to().ok()?,
                game.get("_players").try_to().ok()?,
            );
            batch_loop::clear(&mut events);
        }
        #[cfg(not(all(
            feature = "killview",
            feature = "players",
            feature = "events",
            feature = "weapon",
            feature = "present"
        )))]
        {
            events.call("derive", &[]);
            let mut native = object(game, "FcNativeTick")?;
            let mut dispatch = object(&native, "_rows_script")
                .or_else(|| super::as_object(&native.call("rows_dispatch", &[])))?;
            dispatch.call(
                "dispatch",
                &[events.to_variant(), ids, game.get("_players")],
            );
            events.call("clear", &[]);
        }
        probe.lap("tb_events", since);
    }
    if probe.fine {
        for (name, counter) in [
            ("cn_runs", "runs"),
            ("cn_retakes", "retakes"),
            ("cn_stale", "stale"),
            ("cn_rows", "rows"),
        ] {
            probe.count(name, batch.get(counter));
        }
        batch.set("runs", &0.to_variant());
        batch.set("retakes", &0.to_variant());
    }
    for (total, counter) in [("batch_faults", "stale"), ("batch_rows", "rows")] {
        let sum = int(&grid.get(total)) + int(&batch.get(counter));
        grid.set(total, &sum.to_variant());
        batch.set(counter, &0.to_variant());
    }
    Some(())
}
