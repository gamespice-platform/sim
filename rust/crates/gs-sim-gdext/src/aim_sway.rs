//! `GSSimAimSway`: one player's aim sway and held breath (fc-weapons `AwAimSway`), a frame in one call. The amounts
//! are the rules object's own properties, read each step, so a server's cvars apply at once.

use std::f64::consts::TAU;

use godot::prelude::*;
use gs_sim_math::clampf;

use crate::names::read;

/// Least breath left to begin a hold, seconds.
const MIN_HOLD_SEC: f64 = 0.5;
/// How fast the amount of sway follows a change of weapon, stance or breath, per second.
const EASE: f64 = 6.0;

crate::names::names!(Keys {
    scale,
    normal_degrees,
    aimed_share,
    heavy_degrees,
    sniper_degrees,
    sniper_hip_degrees,
    hold_sec,
    recover_sec,
    breath_share,
});

/// One axis of the wandering at `time` seconds, within [-1, 1].
fn axis(time: f64, slow: f64, slow_at: f64, fast: f64, fast_at: f64) -> f32 {
    (((TAU * slow * time + slow_at).sin() + 0.5 * (TAU * fast * time + fast_at).sin()) / 1.5) as f32
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimAimSway {
    #[var]
    holding: bool,
    /// Set when the breath ran out; releasing the key clears it.
    #[var]
    exhausted: bool,
    #[init(val = f64::INFINITY)]
    left: f64,
    time: f64,
    degrees: f64,
    applied: Vector2,
    events: Array<StringName>,
    keys: Keys,
}

#[godot_api]
impl GSSimAimSway {
    /// Advances [param delta] seconds and returns how far the view moves, in degrees. [param kind] is how the gun
    /// handles (none, normal, heavy, sniper) and [param steady] the product of its attachments' sway.
    #[func]
    #[allow(clippy::too_many_arguments)] // the script's one call a frame
    pub(crate) fn step(
        &mut self,
        delta: f64,
        rules: Gd<Object>,
        kind: StringName,
        steady: f64,
        aimed: bool,
        key_held: bool,
        active: bool,
    ) -> Vector2 {
        crate::calls::hit("GSSimAimSway.step");
        let sniper = active && kind == "sniper";
        let scale: f64 = read(&rules, &self.keys.scale);
        if !active {
            self.holding = false; // silently: a death or a menu is nobody breathing out
        }
        self.breathe(
            delta,
            &rules,
            key_held && aimed && sniper && scale > 0.0,
            key_held,
        );
        if !active {
            self.degrees = 0.0;
            self.applied = Vector2::ZERO;
            return Vector2::ZERO;
        }
        let k = &self.keys;
        let share = |of: &StringName| {
            let hip: f64 = read(&rules, of);
            hip * if aimed {
                read(&rules, &k.aimed_share)
            } else {
                1.0
            }
        };
        let peak: f64 = if sniper {
            let of = if aimed {
                &k.sniper_degrees
            } else {
                &k.sniper_hip_degrees
            };
            read(&rules, of)
        } else if kind == "heavy" {
            share(&k.heavy_degrees)
        } else if kind == "normal" {
            share(&k.normal_degrees)
        } else {
            0.0
        };
        let mut target = peak * scale * steady;
        if self.holding {
            target *= read::<f64>(&rules, &k.breath_share);
        }
        self.degrees += (target - self.degrees) * (1.0 - (-EASE * delta).exp());
        self.time = (self.time + delta).rem_euclid(3600.0);
        let t = self.time;
        let wave = Vector2::new(
            axis(t, 0.23, 0.0, 0.41, 1.3),
            axis(t, 0.31, 0.7, 0.57, 2.1) * 0.7,
        );
        let offset = wave * self.degrees as f32;
        let moved = offset - self.applied;
        self.applied = offset;
        moved
    }

    /// Share of a full breath of [param hold_sec] left, 0 to 1.
    #[func]
    fn breath_left(&self, hold_sec: f64) -> f64 {
        crate::calls::hit("GSSimAimSway.breath_left");
        if hold_sec <= 0.0 {
            return 1.0;
        }
        clampf(self.left / hold_sec, 0.0, 1.0)
    }

    /// The sounds due since the last call, oldest first: `breath_in`, `breath_out`, `breath_gasp`.
    #[func]
    pub(crate) fn take_events(&mut self) -> Array<StringName> {
        crate::calls::hit("GSSimAimSway.take_events");
        std::mem::take(&mut self.events)
    }
}

impl GSSimAimSway {
    fn breathe(&mut self, delta: f64, rules: &Gd<Object>, wanted: bool, key_held: bool) {
        let hold: f64 = read(rules, &self.keys.hold_sec);
        let limited = hold > 0.0;
        self.left = if limited {
            self.left.min(hold)
        } else {
            f64::INFINITY
        };
        if !key_held {
            self.exhausted = false;
        }
        let enough = self.holding || !limited || self.left >= MIN_HOLD_SEC.min(hold);
        let can = wanted && !self.exhausted && enough;
        if can != self.holding {
            self.holding = can;
            self.note(if can { "breath_in" } else { "breath_out" });
        }
        if !limited {
            return;
        }
        if self.holding {
            self.left -= delta;
            if self.left <= 0.0 {
                self.left = 0.0;
                self.holding = false;
                self.exhausted = true;
                self.note("breath_gasp");
            }
            return;
        }
        let recover: f64 = read(rules, &self.keys.recover_sec);
        self.left = if recover <= 0.0 {
            hold
        } else {
            hold.min(self.left + delta * hold / recover)
        };
    }

    fn note(&mut self, event: &str) {
        self.events.push(&StringName::from(event));
    }
}
