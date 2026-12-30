//! `GSSimCourseTick.walk`: a movement course's players moved, one tick, in one call: each one's command taken, the hulls
//! stood back to what its own view had when the rules ask, its controller ticked, and a ghost's replay played.
//!
//! Nothing is borrowed while a player moves: the move's own signal comes back into [`GSSimCourseTick`].

use godot::builtin::AnyDictionary;
use godot::classes::Node3D;
use godot::prelude::*;

use crate::course_tick::GSSimCourseTick;
use crate::names::{alive, names, read, write};
use crate::player_controller::drive::{new_command, take_command, walk_one};
use crate::stock::Stock;

type Obj = Gd<Object>;

/// How long a ghost stands at the end of its replay before it starts again.
const REPLAY_HOLD: f64 = 2.0;

static CONTROLLER: Stock = Stock::new("gs_fps_controller.gd", &["apply_command"]);
static WALKER: Stock = Stock::new("gs_fps_roster_walk.gd", &["tick", "walk"]);

names!(Keys {
    advance, apply_command, begin_view, controller, end_view, has_camera, hold = "_replay_hold",
    moving = "_replay_moving", own_tick = "_own_tick", pitch, position, previous = "_replay_previous", progress, replay,
    sample, sampler, seek, settling = "gs_load_gate_settling", simulate_tick, state, tick, velocity, yaw,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

#[godot_api(secondary)]
impl GSSimCourseTick {
    /// One tick of [param players] (id to `AirdriftPlayer`). [param walk] is their roster walk or null, for each
    /// controller's own tick. [param view], when given, is the `GSPlayerHullView` that stands [param bodies] back by
    /// [param rules] around each move. [param covered]: under the load cover only the local body moves, to settle.
    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)]
    fn walk(
        _this: Gd<Self>,
        players: AnyDictionary,
        walk: Option<Gd<Object>>,
        view: Option<Gd<Object>>,
        rules: Variant,
        bodies: Variant,
        tick: i64,
        delta: f64,
        covered: bool,
    ) {
        crate::calls::hit("GSSimCourseTick.walk");
        KEYS.with(|k| {
            let roster: Vec<(Variant, Variant)> = players.iter_shared().collect();
            for (id, player) in roster {
                let Ok(player) = player.try_to::<Gd<Object>>() else {
                    continue;
                };
                if !player.is_instance_valid() {
                    continue;
                }
                if covered {
                    if read(&player, &k.has_camera) {
                        step(k, player, None, tick, delta);
                    }
                    continue;
                }
                let mut view = view.clone();
                if let Some(view) = &mut view {
                    let with = [rules.clone(), id, bodies.clone(), tick.to_variant()];
                    view.call(&k.begin_view, &with);
                }
                step(k, player, walk.as_ref(), tick, delta);
                if let Some(view) = &mut view {
                    view.call(&k.end_view, &[]);
                }
            }
        });
    }
}

/// One player's tick.
fn step(k: &Keys, player: Obj, walk: Option<&Obj>, tick: i64, delta: f64) {
    if let Some(replay) = alive::<Object>(&player, &k.replay) {
        play(k, player, replay, delta);
        return;
    }
    // A body the load gate froze is not moved by the game's tick either.
    if !player
        .clone()
        .try_cast::<Node>()
        .is_ok_and(|node| node.can_process())
    {
        return;
    }
    let Some(mut controller) = alive::<Object>(&player, &k.controller) else {
        return;
    };
    if let Some(mut sampler) = alive::<Object>(&player, &k.sampler) {
        // While the gate settles the body on the floor its keys are not read.
        let command = if player.has_meta(&k.settling) {
            new_command()
        } else {
            sampler.call(&k.sample, &[delta.to_variant()]).try_to().ok()
        };
        if CONTROLLER.own(&controller) == 0 {
            take_command(controller.clone(), command);
        } else {
            controller.call(&k.apply_command, &[command.to_variant()]);
        }
    }
    let told = [tick.to_variant(), delta.to_variant()];
    let Some(mut walk) = walk.cloned() else {
        controller.call(&k.simulate_tick, &told);
        return;
    };
    let own = WALKER.own(&walk) != 0;
    if !own && walk_one(walk.clone(), controller.clone(), tick, delta) {
        return;
    }
    let [tick, delta] = told;
    let name = if own { &k.tick } else { &k.own_tick };
    walk.call(name, &[controller.to_variant(), tick, delta]);
}

/// A ghost's tick: the replay's pose goes straight into the state, and at its end it stands a moment and starts again.
fn play(k: &Keys, mut player: Obj, mut replay: Obj, delta: f64) {
    replay.call(&k.advance, &[delta.to_variant()]);
    let Ok(Some(frame)) = replay.call(&k.sample, &[]).try_to::<Option<Gd<Object>>>() else {
        return;
    };
    let at: Vector3 = read(&frame, &k.position);
    let state = alive::<Object>(&player, &k.controller).and_then(|c| alive::<Object>(&c, &k.state));
    if let Some(mut state) = state {
        let speed = if read(&player, &k.moving) {
            (at - read::<Vector3>(&player, &k.previous)) / delta.max(0.0001) as f32
        } else {
            Vector3::ZERO
        };
        write(&mut state, &k.velocity, speed);
        write(&mut state, &k.position, at);
        state.set(&k.yaw, &frame.get(&k.yaw));
        state.set(&k.pitch, &frame.get(&k.pitch));
    }
    write(&mut player, &k.moving, true);
    write(&mut player, &k.previous, at);
    if let Ok(mut body) = player.clone().try_cast::<Node3D>() {
        body.set_global_position(at);
    }
    let done: f64 = replay.call(&k.progress, &[]).try_to().unwrap_or_default();
    if done < 1.0 {
        return;
    }
    let held = read::<f64>(&player, &k.hold) + delta;
    write(&mut player, &k.moving, false);
    if held >= REPLAY_HOLD {
        write(&mut player, &k.hold, 0.0_f64);
        replay.call(&k.seek, &[0.0_f64.to_variant()]);
    } else {
        write(&mut player, &k.hold, held);
    }
}
