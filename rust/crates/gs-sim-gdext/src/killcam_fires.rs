//! `GSSimKillcamFires`: which players' fire counts moved since the last recorded frame, in one call over the players'
//! own objects. Fatal Contact's `fc_killcam_shots.gd` `_fired` is the specification.

use crate::killview_roster::names;
use crate::roster_tick::field;
use godot::builtin::AnyArray;
use godot::classes::Node;
use godot::prelude::*;
use std::collections::HashMap;

/// Counters wrap here, as `_fire_count` wraps them.
const WRAP: i64 = 4096;

names! { player_id, mirrored, mirror_fire_seq, weapons, fire_seq }

/// The last fire count of every player seen, by `player_id`.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimKillcamFires {
    #[init(val = Names::new())]
    k: Names,
    seen: HashMap<i64, i64>,
}

#[godot_api]
impl GSSimKillcamFires {
    #[constant]
    const API: i64 = 1;

    /// The places in [param players] whose fire count went forward since the last call, ascending. A player seen for the
    /// first time has not fired; a freed one is passed over.
    #[func]
    pub(crate) fn fired(&mut self, players: AnyArray) -> PackedInt32Array {
        crate::calls::hit("GSSimKillcamFires.fired");
        let mut out = PackedInt32Array::new();
        for (i, player) in players.iter_shared().enumerate() {
            let Ok(player) = player.try_to::<Gd<Node>>() else {
                continue;
            };
            let player = player.upcast::<Object>();
            let Some(id) = field::<i64>(&player, &self.k.player_id) else {
                continue;
            };
            let count = self.count(&player);
            let before = self.seen.insert(id, count).unwrap_or(count);
            if went_forward(before, count) {
                out.push(i as i32);
            }
        }
        out
    }

    /// Forgets every count, for a new match.
    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimKillcamFires.clear");
        self.seen.clear();
    }
}

impl GSSimKillcamFires {
    /// `_fire_count`.
    fn count(&self, p: &Gd<Object>) -> i64 {
        let k = &self.k;
        if field::<bool>(p, &k.mirrored).unwrap_or(false) {
            return field::<i64>(p, &k.mirror_fire_seq).unwrap_or(0) % WRAP;
        }
        field::<Gd<Object>>(p, &k.weapons)
            .and_then(|rig| field::<i64>(&rig, &k.fire_seq))
            .unwrap_or(0)
            % WRAP
    }
}

/// Whether a wrapped counter moved ahead by less than half its range; a step back (a respawn, a reused id) is no shot.
fn went_forward(before: i64, now: i64) -> bool {
    let fresh = (now - before).rem_euclid(WRAP);
    fresh > 0 && fresh < WRAP / 2
}

#[cfg(test)]
mod tests {
    use super::went_forward;

    #[test]
    fn counts_wrap_and_steps_back_are_no_shot() {
        assert!(!went_forward(7, 7));
        assert!(went_forward(7, 8));
        assert!(went_forward(4095, 0));
        assert!(!went_forward(8, 7));
        assert!(went_forward(0, 2047));
        assert!(!went_forward(0, 2048));
    }
}
