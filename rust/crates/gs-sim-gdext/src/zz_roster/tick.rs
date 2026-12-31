//! The Survivor roster entry point. The roster and controller seats change on joins and leaves.
//! Every other tick uses the lanes already held by the native roster.

use super::GSSimZzRoster;
use crate::game_frame::obj;
use crate::roster_lanes::{Walk, run_between};
use crate::server_tick::GSSimServerTick;
use crate::stock::Stock;
use crate::zz_motor_turns::GSSimZzMotorTurns;
use crate::zz_tick::{flag, global, int};
use godot::builtin::AnyDictionary;
use godot::prelude::*;

type Obj = Gd<Object>;

static ROSTER: Stock = Stock::new("zz_roster_rows.gd", &["step"]);
static GAME: Stock = Stock::new("zz_game.gd", &["motor_turns_now"]);

pub(crate) fn step_game(game: &Obj, delta: f64, bodies_only: bool) {
    let Some(mut host) = obj(game, "player_rows") else {
        return;
    };
    let tick = int(game, "_tick");
    if !ROSTER.extends(&host) || ROSTER.own(&host) != 0 {
        host.call(
            "step",
            &[
                game.to_variant(),
                tick.to_variant(),
                delta.to_variant(),
                bodies_only.to_variant(),
            ],
        );
        return;
    }
    step(&mut host, game, tick, delta, bodies_only);
}

pub(super) fn step(host: &mut Obj, game: &Obj, tick: i64, delta: f64, bodies_only: bool) {
    let Ok(mut roster) = host.get("_loop").try_to::<Gd<GSSimZzRoster>>() else {
        return;
    };
    let Ok(players) = game.get("players").try_to::<AnyDictionary>() else {
        return;
    };
    if roster.bind().stale(players.clone()) {
        host.call("_bind_seats", &[players.to_variant()]);
    }
    let turns = if bodies_only {
        PackedFloat64Array::new()
    } else {
        turns(game, players, tick, delta)
    };
    roster
        .bind_mut()
        .open(game.clone(), turns, tick, delta, bodies_only);
    if !bodies_only
        && delta > 0.0
        && obj(game, "config").is_some_and(|cfg| flag(&cfg, "motor_batch"))
        && let Some(walk) = batch(host, tick, delta)
    {
        let lanes = roster.bind().lanes.clone();
        let mut runner = walk.walk.clone();
        runner.set("_busy", &true.to_variant());
        let mut script = 0;
        GSSimZzRoster::with_work(roster, |work| script = run_between(lanes, walk, work));
        runner.set("_busy", &false.to_variant());
        let mut host = host.clone();
        let count = int(&host, "script_rows") + script;
        host.set("script_rows", &count.to_variant());
        return;
    }
    GSSimZzRoster::plain(roster);
}

fn turns(game: &Obj, players: AnyDictionary, tick: i64, delta: f64) -> PackedFloat64Array {
    if !GAME.extends(game) || GAME.own(game) != 0 {
        return game
            .clone()
            .call("motor_turns_now", &[delta.to_variant()])
            .try_to()
            .unwrap_or_default();
    }
    let Some(config) = obj(game, "config") else {
        return PackedFloat64Array::new();
    };
    let Ok(mut motor) = game.get("motor_turns").try_to::<Gd<GSSimZzMotorTurns>>() else {
        return PackedFloat64Array::new();
    };
    let memories = obj(game, "bots")
        .and_then(|bots| bots.get("_state").try_to().ok())
        .unwrap_or_else(crate::any_dict::no_dict);
    let stride = config
        .get("bot_motor_stride_far")
        .try_to()
        .unwrap_or_default();
    motor.bind_mut().turns(
        players,
        memories,
        int(&config, "bot_motor_idle_every"),
        stride,
        tick,
        delta,
    )
}

fn batch(host: &Obj, tick: i64, delta: f64) -> Option<Walk> {
    let probe = obj(host, "_probe")?;
    let walk = obj(host, "_walk")?;
    if !flag(host, "native")
        || !flag(&walk, "_available")
        || flag(&walk, "_busy")
        || obj(&probe, "_loop").is_none()
        || !flag(&walk, "enabled")
        || global("GSFpsMotor").is_some_and(|class| flag(&class, "profile"))
    {
        return None;
    }
    let mut batch = obj(&walk, "_motors")?;
    let events = obj(&walk, "_events")?;
    let slots = flag(&events, "native_slots");
    if !slots || !flag(&events, "_slots_ok") {
        return None;
    }
    let server = events.get("_native").try_to::<Gd<GSSimServerTick>>().ok()?;
    if !crate::player_controller::batch_rows::start(&mut batch, delta, slots) {
        return None;
    }
    let flags = int(&batch, "_loop_flags");
    if flags < 0 || flags & 6 != 6 {
        return None;
    }
    Some(Walk {
        walk,
        batch,
        events,
        server,
        tick,
        flags,
    })
}
