//! The net bridge's per-tick walks: the hits owed to each attacker, the asks held for this tick and the pull of
//! every player's row.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;

use super::asks::{snapshot_due, wants_pull};
use super::bot_commands::count_at;
use super::{as_object, int, object};

const DUE: i64 = 1;
const SKIP_IDLE: i64 = 2;
const HOLD: i64 = 4;

/// The roster's native pull, made on the first tick; `None` when gs-sim lacks it.
fn pull_native(roster: &mut Gd<Object>) -> Option<Gd<Object>> {
    object(roster, "_native").or_else(|| {
        let missing = roster.get("_missing").booleanize();
        if missing {
            return None;
        }
        #[cfg(all(feature = "net_pull_batch", feature = "players", feature = "events"))]
        {
            static ROSTER: crate::stock::Stock =
                crate::stock::Stock::new("fc_net_pull_roster.gd", &["make_native"]);
            if ROSTER.extends(roster) && ROSTER.own(roster) == 0 {
                let native = crate::net_pull_roster::GSSimNetPullRoster::new_gd();
                roster.set("_native", &native.to_variant());
                return Some(native.upcast());
            }
        }
        as_object(&roster.call("make_native", &[]))
    })
}

/// The peer that plays as `session`, 0 for a bot.
pub(super) fn peer_of(bridge: &Gd<Object>, session: i64) -> i64 {
    let Ok(peers) = bridge.get("_players_by_peer").try_to::<AnyDictionary>() else {
        return 0;
    };
    peers
        .iter_shared()
        .find(|(_, held)| int(held) == session)
        .map_or(0, |(peer, _)| int(&peer))
}

/// Fatal Contact's net bridge tick.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcTickNet {
    hold: bool,
    wire: Variant,
}

#[godot_api]
impl GSSimFcTickNet {
    /// Pulls every player in `nets`: the plain ones in the roster's one call, the rest through their own `pull`.
    /// Returns how many pulled. `roster` is a FcNetPullRoster, `roles` and `phases` the scripts whose statics are read.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn pull_all(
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
            let ids = super::player_net::wire_ids(&mut roles).to_variant();
            if ids != self.wire {
                #[cfg(feature = "net_pull_batch")]
                if let Ok(mut native) = batch
                    .clone()
                    .try_cast::<crate::net_pull_batch::GSSimFpsNetPullBatch>()
                {
                    native.bind_mut().set_wire_ids(ids.to());
                } else {
                    batch.call("set_wire_ids", vslice![ids]);
                }
                #[cfg(not(feature = "net_pull_batch"))]
                batch.call("set_wire_ids", vslice![ids]);
                self.wire = ids.clone();
            }
            (left, taken) = self.pull_rows(&mut roster, &batch, &nets, tick, timer_scale, ids);
            if timing && let Ok(mut spent) = phases.get("native_us").try_to::<PackedInt64Array>() {
                let i = us_pull as usize;
                if let Some(before) = spent.get(i) {
                    spent[i] = before + now_us() - start;
                    phases.set("native_us", &spent.to_variant());
                }
            }
        }
        roster.set("taken", &taken.to_variant());
        if taken > 0
            && let Some(script) = roster.get_script()
        {
            let mut script = script.upcast::<Object>();
            let pulls = int(&script.get("pulls"));
            script.set("pulls", &(pulls + taken).to_variant());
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
                due = snapshot_due(&own);
                bridge = own;
            }
            if wants_pull(&net, tick, due) {
                super::player_net::pull(&mut net);
                net.set("_batched_tick", &tick.to_variant());
                alone += 1;
            }
        }
        if taken > 0 {
            count_at(&mut phases, "native_calls", snapshots, 1);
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
        let Some(mut native) = pull_native(roster) else {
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
        #[cfg(all(feature = "net_pull_batch", feature = "players", feature = "events"))]
        if let (Ok(mut stock), Ok(batch), Ok(table)) = (
            native
                .clone()
                .try_cast::<crate::net_pull_roster::GSSimNetPullRoster>(),
            batch
                .clone()
                .try_cast::<crate::net_pull_batch::GSSimFpsNetPullBatch>(),
            table
                .clone()
                .try_cast::<crate::player_state::GSSimPlayerState>(),
        ) {
            let mut stock = stock.bind_mut();
            if hold != self.hold {
                stock.clear();
                self.hold = hold;
            }
            let bridge = first.get("bridge");
            let gates = i64::from(hold) * HOLD
                + i64::from(first.get("skip_idle_pull").booleanize()) * SKIP_IDLE
                + DUE * i64::from(snapshot_due(&bridge));
            stock.carry_table(wire.to());
            let left = stock.pull(
                nets.clone(),
                tick,
                as_object(&bridge),
                batch,
                table,
                gates,
                timer_scale,
            );
            return (Some(left), stock.pulled());
        }
        if hold != self.hold {
            // Every row was written with the other widths.
            native.call("clear", &[]);
            self.hold = hold;
        }
        let bridge = first.get("bridge");
        let due = snapshot_due(&bridge);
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

/// Sends every held hit to its attacker's peer and empties `_pending_hits`. `events` is the FcEvents script.
pub(super) fn flush_hits(bridge: &mut Gd<Object>, _events: &mut Gd<Object>, kind: i64) {
    let Ok(mut pending) = bridge.get("_pending_hits").try_to::<AnyDictionary>() else {
        return;
    };
    if pending.is_empty() {
        return;
    }
    for (attacker, mine) in pending.iter_shared() {
        let peer = peer_of(bridge, int(&attacker));
        let Some(mine) = mine.try_to::<AnyDictionary>().ok().filter(|_| peer != 0) else {
            continue;
        };
        for (victim, hit) in mine.iter_shared() {
            let Some(hit) = hit.try_to::<AnyArray>().ok().filter(|hit| hit.len() >= 5) else {
                continue;
            };
            #[cfg(all(feature = "present", feature = "net_core"))]
            {
                let body = crate::fatal_contact::event_wire::GSSimFcEventWire::write_hit(
                    int(&victim),
                    super::float(&hit.at(0)),
                    hit.at(1).try_to().unwrap_or(Vector3::ZERO),
                    hit.at(2).booleanize(),
                    hit.at(3).booleanize(),
                    int(&hit.at(4)),
                );
                crate::fatal_contact::send::event(bridge, peer, kind, body);
            }
            #[cfg(not(all(feature = "present", feature = "net_core")))]
            {
                let args = [
                    int(&victim).to_variant(),
                    hit.at(0),
                    hit.at(1),
                    hit.at(2).booleanize().to_variant(),
                    hit.at(3).booleanize().to_variant(),
                    hit.at(4),
                ];
                if let Ok(body) = _events.call("write_hit", &args).try_to::<PackedByteArray>() {
                    crate::fatal_contact::send::event(bridge, peer, kind, body);
                }
            }
        }
    }
    pending.clear();
}

/// Answers the asks held for this tick, in arrival order. A respawn is never granted; a victim watching their kill view
/// may skip it.
pub(super) fn answer_asks(bridge: &mut Gd<Object>, ready: i64, respawn: i64) {
    let Ok(asks) = bridge.get("_tick_asks").try_to::<VarArray>() else {
        return;
    };
    if asks.is_empty() {
        return;
    }
    bridge.set("_tick_asks", &VarArray::new().to_variant());
    for ask in asks.iter_shared() {
        let Some(ask) = ask.try_to::<AnyArray>().ok().filter(|ask| ask.len() >= 2) else {
            continue;
        };
        let (peer, kind) = (int(&ask.at(0)), int(&ask.at(1)));
        if kind == ready {
            #[cfg(all(feature = "net_core", feature = "present"))]
            crate::fatal_contact::event_wire::signon::ready(bridge, peer);
            #[cfg(not(all(feature = "net_core", feature = "present")))]
            bridge.call("mark_ready", &[peer.to_variant()]);
        } else if kind == respawn {
            let (Some(mut killview), Some(game)) =
                (object(bridge, "killview"), object(bridge, "game"))
            else {
                continue;
            };
            #[cfg(all(feature = "net_core", feature = "present"))]
            let session =
                crate::fatal_contact::event_wire::signon::session(bridge, peer).to_variant();
            #[cfg(not(all(feature = "net_core", feature = "present")))]
            let session = bridge.call("session_for_peer", &[peer.to_variant()]);
            super::killview_clips::skip(&mut killview, session, int(&game.get("_tick")));
        }
    }
}

fn now_us() -> i64 {
    godot::classes::Time::singleton().get_ticks_usec() as i64
}
