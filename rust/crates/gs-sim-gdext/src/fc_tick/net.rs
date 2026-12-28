//! The net bridge's per-tick walks: the hits owed to each attacker, the asks held for this tick and the pull of
//! every player's row.

use godot::builtin::AnyArray;
use godot::prelude::*;

use super::{as_object, int, object};

const DUE: i64 = 1;
const SKIP_IDLE: i64 = 2;
const HOLD: i64 = 4;

/// Fatal Contact's net bridge tick.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcTickNet {
    hold: bool,
    wire: Variant,
}

#[godot_api]
impl GSSimFcTickNet {
    /// Sends every held hit to its attacker's peer and empties `pending`. `events` is the FcEvents script.
    #[func]
    fn flush_hits(
        &self,
        mut bridge: Gd<Object>,
        mut pending: VarDictionary,
        mut events: Gd<Object>,
        kind: i64,
    ) {
        crate::calls::hit("GSSimFcTickNet.flush_hits");
        if pending.is_empty() {
            return;
        }
        let peers = bridge
            .get("_players_by_peer")
            .try_to::<VarDictionary>()
            .unwrap_or_default();
        for (attacker, mine) in pending.iter_shared() {
            let session = int(&attacker);
            let peer = peers
                .iter_shared()
                .find(|(_, held)| int(held) == session)
                .map_or(0, |(peer, _)| int(&peer));
            if peer == 0 {
                continue;
            }
            let Ok(mine) = mine.try_to::<VarDictionary>() else {
                continue;
            };
            for (victim, hit) in mine.iter_shared() {
                let Ok(hit) = hit.try_to::<AnyArray>() else {
                    continue;
                };
                if hit.len() < 5 {
                    continue;
                }
                let at = |i: usize| hit.at(i);
                let body = events.call(
                    "write_hit",
                    &[
                        int(&victim).to_variant(),
                        at(0),
                        at(1),
                        at(2).booleanize().to_variant(),
                        at(3).booleanize().to_variant(),
                        at(4),
                    ],
                );
                bridge.call("send_event", &[peer.to_variant(), kind.to_variant(), body]);
            }
        }
        pending.clear();
    }

    /// Answers the asks held for this tick. A respawn is never granted; a victim watching their kill view may skip it.
    #[func]
    fn answer_asks(&self, mut bridge: Gd<Object>, ready: i64, respawn: i64) {
        crate::calls::hit("GSSimFcTickNet.answer_asks");
        let Ok(asks) = bridge.get("_tick_asks").try_to::<VarArray>() else {
            return;
        };
        if asks.is_empty() {
            return;
        }
        bridge.set("_tick_asks", &VarArray::new().to_variant());
        for ask in asks.iter_shared() {
            let Ok(ask) = ask.try_to::<AnyArray>() else {
                continue;
            };
            if ask.len() < 2 {
                continue;
            }
            let (peer, kind) = (int(&ask.at(0)), int(&ask.at(1)));
            if kind == ready {
                bridge.call("mark_ready", &[peer.to_variant()]);
            } else if kind == respawn {
                let (Some(mut killview), Some(mut game)) =
                    (object(&bridge, "killview"), object(&bridge, "game"))
                else {
                    continue;
                };
                let session = bridge.call("session_for_peer", &[peer.to_variant()]);
                let tick = game.call("current_tick", &[]);
                killview.call("skip", &[session, tick]);
            }
        }
    }

    /// Pulls every player in `nets`: the plain ones in the roster's one call, the rest through their own `pull`.
    /// Returns how many pulled. `roster` is a FcNetPullRoster, `roles` and `phases` the scripts whose statics are read.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn pull_all(
        &mut self,
        mut roster: Gd<Object>,
        batch: Variant,
        nets: AnyArray,
        tick: i64,
        timer_scale: f64,
        mut roles: Gd<Object>,
        mut phases: Gd<Object>,
        us_pull: i64,
        snapshots: i64,
    ) -> i64 {
        crate::calls::hit("GSSimFcTickNet.pull_all");
        let mut taken = 0;
        let mut left: Option<PackedInt32Array> = None;
        if let Some(mut batch) = as_object(&batch) {
            let timing = phases.get("timing").booleanize();
            let start = if timing { now_us() } else { 0 };
            let ids = roles.call("wire_ids", &[]);
            if ids != self.wire {
                batch.call("set_wire_ids", std::slice::from_ref(&ids));
                self.wire = ids.clone();
            }
            (left, taken) = self.pull_rows(&mut roster, &batch, &nets, tick, timer_scale, ids);
            if timing {
                if let Ok(mut spent) = phases.get("native_us").try_to::<PackedInt64Array>() {
                    let i = us_pull as usize;
                    if let Some(before) = spent.get(i) {
                        spent[i] = before + now_us() - start;
                        phases.set("native_us", &spent.to_variant());
                    }
                }
            }
        }
        roster.set("taken", &taken.to_variant());
        if taken > 0 {
            if let Some(script) = roster.get_script() {
                let mut script = script.upcast::<Object>();
                let pulls = int(&script.get("pulls"));
                script.set("pulls", &(pulls + taken).to_variant());
            }
        }
        let mut alone = 0;
        // One answer per bridge: every player on it asks about the same snapshot.
        let mut bridge = Variant::nil();
        let mut due = true;
        let count = left.as_ref().map_or(nets.len(), |left| left.len());
        for k in 0..count {
            let i = left.as_ref().map_or(k, |left| left[k] as usize);
            let Some(mut net) = as_object(&nets.at(i)) else {
                continue;
            };
            let own = net.get("bridge");
            if own != bridge {
                due =
                    as_object(&own).map_or(true, |mut b| b.call("snapshot_due", &[]).booleanize());
                bridge = own;
            }
            if net
                .call("batch_wants", &[tick.to_variant(), due.to_variant()])
                .booleanize()
            {
                net.call("pull", &[]);
                net.set("_batched_tick", &tick.to_variant());
                alone += 1;
            }
        }
        if taken > 0 {
            phases.call("tally", &[snapshots.to_variant(), true.to_variant()]);
        }
        taken + alone
    }
}

impl GSSimFcTickNet {
    /// The roster's native pull: the indices of the nets it left (`None`: all of them) and how many it took.
    fn pull_rows(
        &mut self,
        roster: &mut Gd<Object>,
        batch: &Gd<Object>,
        nets: &AnyArray,
        tick: i64,
        timer_scale: f64,
        wire: Variant,
    ) -> (Option<PackedInt32Array>, i64) {
        let Some(mut native) = as_object(&roster.call("ready", &[])) else {
            return (None, 0);
        };
        if nets.is_empty() {
            return (None, 0);
        }
        let Some(first) = as_object(&nets.at(0)) else {
            return (None, 0);
        };
        let table = object(&first, "player")
            .and_then(|player| object(&player, "state_row"))
            .and_then(|row| object(&row, "_table"));
        let Some(table) = table else {
            return (None, 0);
        };
        let hold = first.get("hold_subquantum").booleanize();
        if hold != self.hold {
            // Every row was written with the other widths.
            native.call("clear", &[]);
            self.hold = hold;
        }
        let bridge = first.get("bridge");
        let due = as_object(&bridge).map_or(true, |mut b| b.call("snapshot_due", &[]).booleanize());
        let gates = i64::from(hold) * HOLD
            + i64::from(first.get("skip_idle_pull").booleanize()) * SKIP_IDLE
            + DUE * i64::from(due);
        native.call("carry_table", &[wire]);
        let left = native.call(
            "pull",
            &[
                nets.to_variant(),
                tick.to_variant(),
                bridge,
                batch.to_variant(),
                table.to_variant(),
                gates.to_variant(),
                timer_scale.to_variant(),
            ],
        );
        let taken = int(&native.call("pulled", &[]));
        (left.try_to::<PackedInt32Array>().ok(), taken)
    }
}

fn now_us() -> i64 {
    godot::classes::Time::singleton().get_ticks_usec() as i64
}
