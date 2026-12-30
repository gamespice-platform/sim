//! The end of the server's tick: what follows the players and their shots, in the game's order. Each system still
//! ticks itself; the order, the toys, the match and the motor batch's close are here.

use godot::prelude::*;

use super::probe::Probe;
use super::{falls_air, float, int, object};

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
        props.call("tick", &dt);
    }
    if let Some(mut io) = object(&game, "map_io") {
        io.call("tick", &[]);
        lap = probe.lap("w_map_io", lap);
    }
    // After the shots, before everything that can end the round: a kill here counts in this tick's win check.
    if authority {
        falls_air::resolve_stomps(&mut game);
        lap = probe.lap("w_stomps", lap);
        pulses(walks, &game, noclip);
        lap = probe.lap("w_hurt", lap);
    }
    probe.ticked(&game, "projectiles", &dt, "w_projectiles", &mut lap);
    probe.ticked(&game, "grenades", &dt, "w_grenades", &mut lap);
    let tick = game.get("_tick");
    if authority {
        probe.ticked(
            &game,
            "knives",
            &[tick.clone(), delta.to_variant()],
            "w_knives",
            &mut lap,
        );
    }
    probe.ticked(&game, "props", &dt, "w_props", &mut lap);
    probe.ticked(&game, "horde", &dt, "w_horde", &mut lap);
    probe.ticked(&game, "effects", &dt, "w_effects", &mut lap);
    probe.ticked(&game, "objectives", &dt, "w_objectives", &mut lap);
    probe.ticked(&game, "spectate", &dt, "w_spectate", &mut lap);
    probe.add("tick_world", world_start);

    // Expires spawn protection, so a player whose protection ran out is killable this tick.
    let stack_start = Probe::now();
    if let Some(mut stack) = object(&game, "player_stack") {
        stack.call("tick", std::slice::from_ref(&tick));
    }
    probe.add("tick_stack", stack_start);

    // After everybody moved: a point is taken where its taker ended the tick.
    let drops_start = Probe::now();
    if let Some(mut drops) = object(&game, "drops")
        && authority
    {
        let lap = probe.lap_start();
        let sweepers = combat_walk(&game, "drop_sweepers");
        let lap = probe.lap("d_sweepers", lap);
        drops.call("tick", &[tick.clone(), sweepers]);
        probe.lap("d_tick", lap);
    }
    probe.add("tick_drops", drops_start);

    combat_walk(&game, "sweep_jail");

    let rest_start = Probe::now();
    rest(probe, &game, &tick, &dt);
    probe.add("tick_rest", rest_start);
}

/// One of `GSSimFcLate`'s walks the game keeps for its combat, nil without it.
fn combat_walk(game: &Gd<Object>, walk: &str) -> Variant {
    object(game, "_port_combat").map_or(Variant::nil(), |mut port| {
        port.call(walk, &[game.to_variant()])
    })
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

/// The match's clock and win check run last of the game's rules, then the held stats and the recordings.
fn rest(probe: &mut Probe, game: &Gd<Object>, tick: &Variant, dt: &[Variant]) {
    if let Some(mut matched) = object(game, "match_node") {
        if let Some(mut activity) = object(game, "_activity") {
            // The column's notes gs-match's idle check could misjudge, into the records first.
            activity.call("hand_over", &[matched.to_variant(), tick.clone()]);
        }
        matched.call("tick", std::slice::from_ref(tick));
    }
    // The hits the stats feed held this tick, folded into the sessions once.
    if let Some(progress) = object(game, "progress")
        && progress.get("held_stats").booleanize()
        && let Some(mut stats) = object(&progress, "stats")
    {
        let lap = probe.lap_start();
        stats.call("apply_pending", &[]);
        probe.lap("st_apply", lap);
    }
    if let Some(rides) = object(game, "surf_rides")
        && let Some(mut native) = object(&rides, "_native")
    {
        native.call("process", &[rides.to_variant(), dt[0].clone()]);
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
    recorder.call("process", &[delta.to_variant()]);
    if !recorder.call("is_on", &[]).booleanize() {
        return;
    }
    let since = float(&stats.get("_since_refresh")) + delta;
    stats.set("_since_refresh", &since.to_variant());
    if since >= float(&stats.get("refresh_interval")) {
        stats.call("_refresh_soon", &[]);
    }
}

/// Everybody near a toy against the toys, after they moved, then the box's own tick.
pub(super) fn advance_toys(game: Gd<Object>, delta: f64) {
    let Some(mut toys) = object(&game, "toys") else {
        return;
    };
    if int(&toys.call("count", &[])) == 0 {
        return;
    }
    if let Some(mut people) = object(&game, "_toy_people") {
        let table = super::table(&game);
        people.call("push", &[game.to_variant(), toys.to_variant(), table]);
    }
    toys.call("advance", &[delta.to_variant()]);
}

/// The tick's shots against the toys: the shot goes on as if the toy were not there, so a ball is never cover.
pub(super) fn shoot_toys(game: Gd<Object>, shots: Variant) {
    let Some(mut toys) = object(&game, "toys") else {
        return;
    };
    if int(&toys.call("count", &[])) == 0 || shots.call("is_empty", &[]).booleanize() {
        return;
    }
    let Some(mut people) = object(&game, "_toy_people") else {
        return;
    };
    let layout = object(&game, "player_stack")
        .and_then(|stack| object(&stack, "physics"))
        .and_then(|physics| object(&physics, "layout"));
    let mask = layout.map_or(1, |mut layout| {
        int(&layout.call("layer_mask", &[StringName::from("world").to_variant()]))
    });
    people.call("shoot", &[toys.to_variant(), shots, mask.to_variant()]);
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
        events.call("derive", &[]);
        let mut native = object(game, "FcNativeTick")?;
        let mut dispatch = object(&native, "_rows_script")
            .or_else(|| super::as_object(&native.call("rows_dispatch", &[])))?;
        dispatch.call(
            "dispatch",
            &[events.to_variant(), ids, game.get("_players")],
        );
        events.call("clear", &[]);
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
