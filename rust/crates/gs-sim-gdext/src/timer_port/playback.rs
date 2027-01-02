//! A ghost's tick on its `GSTimerReplayPlayer`: the clock moved, the pose there and how far through it is, with the
//! player's script asked only for a part its class answers itself.
use godot::prelude::*;

use super::{GSSimGhost, number};
use crate::names::{alive, names, read, write};
use crate::stock::Stock;

type Obj = Gd<Object>;

static PLAYER: Stock = Stock::new(
    "gs_timer_replay_player.gd",
    &[
        "advance",
        "sample",
        "sample_at",
        "progress",
        "duration",
        "seek",
    ],
);
static REPLAY: Stock = Stock::new("gs_timer_replay.gd", &["duration", "frame_count"]);

names!(Keys {
    advance, ghost = "_ghost", looping, pitch, playing, position, progress, replay, sample, seek, speed,
    tick_rate, time, yaw,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// Where a ghost is this tick.
pub(crate) struct Played {
    pub(crate) at: Vector3,
    pub(crate) yaw: f64,
    pub(crate) pitch: f64,
    /// How far through the replay is, 0 to 1.
    pub(crate) done: f64,
}

fn stock(player: &Obj) -> bool {
    PLAYER.extends(player) && PLAYER.own(player) == 0
}

/// Moves [param player] on by [param delta] seconds. `None` when it has no pose to show.
pub(crate) fn play(player: &mut Obj, delta: f64) -> Option<Played> {
    KEYS.with(|k| {
        if !stock(player) {
            return asked(k, player, delta);
        }
        let replay = alive::<Object>(player, &k.replay)?;
        let mut ghost = alive::<GSSimGhost>(player, &k.ghost)?;
        if REPLAY.own(&replay) != 0 {
            return asked(k, player, delta);
        }
        let rate: i64 = read(&replay, &k.tick_rate);
        let mut time = number(&player.get(&k.time));
        let mut ghost = ghost.bind_mut();
        ghost.read(&replay);
        let total = ghost.frames.len() as f64 / rate.max(1) as f64;
        if read(player, &k.playing) {
            let step = delta * number(&player.get(&k.speed));
            let (moved, playing) = super::moved(time, step, total, read(player, &k.looping));
            time = moved;
            write(player, &k.time, time);
            write(player, &k.playing, playing);
        }
        let pose = ghost.pose(rate, time)?;
        Some(Played {
            at: pose.position,
            yaw: pose.yaw,
            pitch: pose.pitch,
            done: if total > 0.0 {
                (time / total).clamp(0.0, 1.0)
            } else {
                0.0
            },
        })
    })
}

/// [`play`] through the player's own methods, for a class that answers one of them itself.
fn asked(k: &Keys, player: &mut Obj, delta: f64) -> Option<Played> {
    player.call(&k.advance, &[delta.to_variant()]);
    let frame = player
        .call(&k.sample, &[])
        .try_to::<Option<Obj>>()
        .ok()
        .flatten()?;
    Some(Played {
        at: read(&frame, &k.position),
        yaw: number(&frame.get(&k.yaw)),
        pitch: number(&frame.get(&k.pitch)),
        done: number(&player.call(&k.progress, &[])),
    })
}

/// Back to the start.
pub(crate) fn rewind(player: &mut Obj) {
    KEYS.with(|k| {
        if stock(player) {
            write(player, &k.time, 0.0_f64);
        } else {
            player.call(&k.seek, &[0.0_f64.to_variant()]);
        }
    });
}
