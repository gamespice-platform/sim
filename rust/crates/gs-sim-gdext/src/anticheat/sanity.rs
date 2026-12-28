//! `GSSimCommandSanity`: `GSCommandSanity`'s checks of a move, a position, a look and the command rate. The config is
//! the script's `GSSuspicionConfig`, read as it is now. An answer is the detection's name, or empty.

use std::collections::{HashMap, VecDeque};

use godot::prelude::*;

use crate::names::{names, read};

names!(Keys {
    enabled,
    max_speed,
    max_turn_rate,
    max_command_rate,
    world_extent,
});

const FINE: &str = "";
const SPEED: &str = "cheat.speed";
const TURN: &str = "cheat.aim_snap";
const RATE: &str = "cheat.timing";
const RANGE: &str = "cheat.out_of_range";
const MALFORMED: &str = "cheat.malformed";

/// [param kind] when [param amount] in [param dt] seconds is faster than [param most]; 0 is no limit.
fn too_fast(amount: f64, dt: f64, most: f64, kind: &'static str) -> &'static str {
    let over = most > 0.0
        && if dt <= 0.0 {
            amount > 0.0
        } else {
            amount / dt > most
        };
    if over { kind } else { FINE }
}

/// Seconds no clock runs: negative, infinite or not a number.
fn bad_time(dt: f64) -> bool {
    !dt.is_finite() || dt < 0.0
}

fn outside(at: Vector3, extent: f64) -> &'static str {
    if !at.is_finite() {
        return MALFORMED;
    }
    let far = f64::from(at.x.abs().max(at.y.abs()).max(at.z.abs()));
    if extent > 0.0 && far > extent {
        RANGE
    } else {
        FINE
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimCommandSanity {
    /// When each player's commands of the last second came, oldest first.
    stamps: HashMap<GString, VecDeque<f64>>,
    k: Keys,
}

#[godot_api]
impl GSSimCommandSanity {
    #[func]
    fn check_move(&self, config: Gd<Object>, from: Vector3, to: Vector3, dt: f64) -> GString {
        crate::calls::hit("GSSimCommandSanity.check_move");
        if !read::<bool>(&config, &self.k.enabled) {
            return GString::new();
        }
        if !from.is_finite() || bad_time(dt) {
            return MALFORMED.into();
        }
        let found = outside(to, read(&config, &self.k.world_extent));
        if found != FINE {
            return found.into();
        }
        too_fast(
            f64::from(from.distance_to(to)),
            dt,
            read(&config, &self.k.max_speed),
            SPEED,
        )
        .into()
    }

    /// Asked even while the config is off, as a position is refused for its own sake.
    #[func]
    fn check_range(&self, config: Gd<Object>, at: Vector3) -> GString {
        crate::calls::hit("GSSimCommandSanity.check_range");
        outside(at, read(&config, &self.k.world_extent)).into()
    }

    #[func]
    fn check_look(&self, config: Gd<Object>, yaw_delta: f64, pitch_delta: f64, dt: f64) -> GString {
        crate::calls::hit("GSSimCommandSanity.check_look");
        if !read::<bool>(&config, &self.k.enabled) {
            return GString::new();
        }
        if !yaw_delta.is_finite() || !pitch_delta.is_finite() || bad_time(dt) {
            return MALFORMED.into();
        }
        let turn = (yaw_delta * yaw_delta + pitch_delta * pitch_delta).sqrt();
        too_fast(turn, dt, read(&config, &self.k.max_turn_rate), TURN).into()
    }

    /// Counts a command of [param player] at [param now] seconds.
    #[func]
    fn check_command(&mut self, config: Gd<Object>, player: Variant, now: f64) -> GString {
        crate::calls::hit("GSSimCommandSanity.check_command");
        let most: f64 = read(&config, &self.k.max_command_rate);
        if most <= 0.0 || !read::<bool>(&config, &self.k.enabled) {
            return GString::new();
        }
        if !now.is_finite() {
            return MALFORMED.into();
        }
        let stamps = self.stamps.entry(player.stringify()).or_default();
        stamps.retain(|at| now - at < 1.0);
        stamps.push_back(now);
        if stamps.len() as f64 > most {
            RATE.into()
        } else {
            GString::new()
        }
    }

    #[func]
    fn forget(&mut self, player: Variant) {
        crate::calls::hit("GSSimCommandSanity.forget");
        self.stamps.remove(&player.stringify());
    }
}
