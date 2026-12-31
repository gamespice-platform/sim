//! The kill view's server tick: every due player's row from the resident table, the rows gs-sim cannot read built from
//! the player's own objects, and the clips that are ready, each to its victim.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use godot::builtin::AnyDictionary;
use godot::prelude::*;

use super::bot_commands::{count, count_at};
use super::killview::GSSimFcKillviewRows;
use super::probe::Probe;
use super::{as_object, float, global, int, object, path, player, table};
use crate::killview::GSSimKillViewEyes;
use crate::killview_batch::GSSimKillViewBatch;
use crate::stock::Stock;

/// FcNativePhases.SNAPSHOTS.
const SNAPSHOTS: i64 = 5;
/// GSFpsState.Mode.GROUND.
const GROUND: i64 = 0;
/// Slack of `GSKillViewRing.is_due`, so a player's turn is never refused as too soon.
const SLACK: f64 = 0.0001;
const TRACK: &str = "GSSimKillViewTrack";

const RECORD_TICK: u32 = 1;
const RECORD: u32 = 2;
static SERVER: Stock = Stock::new("fc_killview_server.gd", &["record_tick", "record"]);
/// gs-replay's own server, whose `eyes_fn` gives the eyes.
static PLAIN: Stock = Stock::new("gs_killview_server.gd", &["record"]);

/// One player's row in the batch and the objects it is read from; dropping it untracks.
struct Row {
    batch: Gd<GSSimKillViewBatch>,
    handle: i64,
    slot: i64,
    /// The track, the rig, the arsenal and the tunables.
    of: [Gd<Object>; 4],
}

impl Drop for Row {
    fn drop(&mut self) {
        if self.handle >= 0 {
            self.batch.bind_mut().untrack(self.handle);
        }
    }
}

/// Fatal Contact's kill view recorder: one per kill view server.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcKillviewTick {
    table: RefCell<Option<Gd<Object>>>,
    batch: RefCell<Option<Gd<GSSimKillViewBatch>>>,
    rows: RefCell<HashMap<i64, Row>>,
    /// Whether the library has the kill view's classes at the script's level, asked once.
    ready: Cell<Option<bool>>,
}

/// Which players this tick's rows are for, and when.
#[derive(Clone, Copy)]
struct Turn {
    turns: i64,
    turn: i64,
    time: f64,
}

#[godot_api]
impl GSSimFcKillviewTick {
    /// fc_killview_server.gd record_tick: one tick's rows. Each player keeps one every 1/record_hz on its own tick, so
    /// 64 eyes are never built at once.
    #[func]
    pub(super) fn record_tick(&self, server: Gd<Object>, tick: i64, rate: i64, time: f64) {
        crate::calls::hit("GSSimFcKillviewTick.record_tick");
        let Some(rules) = object(&server, "rules") else {
            return;
        };
        let gap = 1.0 / float(&rules.get("record_hz")) - SLACK;
        let turns = ((rate as f64 * gap).ceil() as i64).max(1);
        let mut at = Turn {
            turns: 1,
            turn: 0,
            time,
        };
        if server.get("stagger").booleanize() {
            at.turns = turns;
            at.turn = tick.rem_euclid(turns);
        } else if tick.rem_euclid(turns) != 0 {
            return;
        }
        if SERVER.own(&server) & RECORD != 0 {
            server.clone().call("record", &[time.to_variant()]);
        } else {
            self.rows_at(server, at);
        }
    }

    /// fc_killview_server.gd record: a row of every living player whose newest sample is old enough.
    #[func]
    fn record(&self, server: Gd<Object>, time: f64) {
        crate::calls::hit("GSSimFcKillviewTick.record");
        let at = Turn {
            turns: 1,
            turn: 0,
            time,
        };
        self.rows_at(server, at);
    }

    /// Forgets the row of a player who left.
    #[func]
    fn forget(&self, id: i64) {
        crate::calls::hit("GSSimFcKillviewTick.forget");
        let row = self.rows.borrow_mut().remove(&id);
        drop(row);
    }
}

impl GSSimFcKillviewTick {
    fn rows_at(&self, server: Gd<Object>, at: Turn) {
        let enabled = path(&server, &["rules"]).is_some_and(|r| r.get("enabled").booleanize());
        let game = object(&server, "game");
        let (true, Some(mut game)) = (enabled, game) else {
            // A server without a game records what its `eyes_fn` gives.
            let eyes =
                object(&server, "_eyes").and_then(|eyes| eyes.try_cast::<GSSimKillViewEyes>().ok());
            if let (Some(eyes), Ok(plain)) = (eyes, server.try_cast::<RefCounted>()) {
                eyes.bind().tick(plain, at.time);
            }
            return;
        };
        let (Some(ring), Some(pov), Some(mut native)) = (
            object(&server, "ring"),
            object(&server, "KillPov"),
            object(&server, "FcKillViewNative"),
        ) else {
            return;
        };
        let cursor = Vector2::new(0.5, 0.5);
        let due_only = server.get("ask_due_only").booleanize();
        let mut left = None;
        if due_only && self.available(&mut native) {
            left = self.take(&game, &ring, &pov, &mut native, at, cursor);
        }
        let left = left.unwrap_or_else(|| super::who::players(&mut game));
        GSSimFcKillviewRows {}.record(
            server, pov, left, at.turns, at.turn, due_only, ring, at.time, cursor,
        );
    }

    fn available(&self, native: &mut Gd<Object>) -> bool {
        if let Some(known) = self.ready.get() {
            return known;
        }
        let ready = native.call("available", &[]).booleanize();
        self.ready.set(Some(ready));
        ready
    }

    /// Records the players the batch can read and returns the ones the script's objects must give: no track or resident
    /// row yet, a state a script wrote since the last tick, a camera whose lens is drawn here, or a mirror. None when
    /// the game has no table of its players.
    fn take(
        &self,
        game: &Gd<Object>,
        ring: &Gd<Object>,
        pov: &Gd<Object>,
        native: &mut Gd<Object>,
        at: Turn,
        cursor: Vector2,
    ) -> Option<Variant> {
        let state = as_object(&table(game))?;
        let batch = self.bound(&state)?;
        let rules = object(ring, "rules")?;
        let cursor = if rules.get("include_cursor").booleanize() {
            cursor
        } else {
            Vector2::ZERO
        };
        let gap = 1.0 / float(&rules.get("record_hz")) - SLACK;
        let loans = native.get("_loans").booleanize();
        let mut stored = 0;
        let mut ask = || {
            let tracks = ring.get("_tracks").try_to().unwrap_or_default();
            let newest = ring.get("_newest").try_to().unwrap_or_default();
            let mut batch = batch.clone();
            let mut batch = batch.bind_mut();
            let ids = batch.take(
                at.turns, at.turn, at.time, gap, cursor, -1, loans, tracks, newest,
            );
            let took = i64::from(batch.took().x);
            if took > 0 {
                stored += took;
            }
            ids
        };
        let players = game.get("_players");
        let mut left = ask();
        // A player it did not know: watched from here on, and asked for again, once.
        if self.watch(&players, &left, ring, pov, &batch) {
            left = ask();
        }
        if stored > 0 {
            count(native, "taken", stored);
            if let Some(mut phases) = object(native, "FcNativePhases") {
                count_at(&mut phases, "native_calls", SNAPSHOTS, 1);
            }
        }
        let mut out = VarArray::new();
        for id in left.as_slice() {
            if let Some(p) = player(&players, *id) {
                out.push(&p.to_variant());
            }
        }
        Some(out.to_variant())
    }

    /// The batch that reads `state`, a new one with no rows when the game's table is another.
    fn bound(&self, state: &Gd<Object>) -> Option<Gd<GSSimKillViewBatch>> {
        let same = self.table.borrow().as_ref() == Some(state);
        if !same {
            let rows = std::mem::take(&mut *self.rows.borrow_mut());
            drop(rows);
            let mut made = GSSimKillViewBatch::new_gd();
            made.bind_mut()
                .setup(state.clone().try_cast().ok()?, GROUND);
            *self.table.borrow_mut() = Some(state.clone());
            *self.batch.borrow_mut() = Some(made);
        }
        self.batch.borrow().clone()
    }

    /// Watches those of `ids` whose objects are not the ones watched; whether there was any.
    fn watch(
        &self,
        players: &Variant,
        ids: &PackedInt64Array,
        ring: &Gd<Object>,
        pov: &Gd<Object>,
        batch: &Gd<GSSimKillViewBatch>,
    ) -> bool {
        if ids.is_empty() {
            return false;
        }
        let Ok(tracks) = ring.get("_tracks").try_to::<AnyDictionary>() else {
            return false;
        };
        let mut any = false;
        for &id in ids.as_slice() {
            let Some(p) = player(players, id) else {
                continue;
            };
            let track = tracks.get(id).as_ref().and_then(as_object);
            let Some((slot, of)) = objects_of(&p, track) else {
                continue;
            };
            let same =
                (self.rows.borrow().get(&id)).is_some_and(|row| row.slot == slot && row.of == of);
            if same {
                continue;
            }
            if let Some(row) = made_row(batch, pov, &p, slot, of) {
                let old = self.rows.borrow_mut().insert(id, row);
                drop(old);
                any = true;
            }
        }
        any
    }
}

/// The slot of `p` and what its row reads, None when something of it is missing.
fn objects_of(p: &Gd<Object>, track: Option<Gd<Object>>) -> Option<(i64, [Gd<Object>; 4])> {
    let track = track.filter(|t| t.is_class(TRACK))?;
    let slot = int(&object(p, "state_row")?.get("slot"));
    let tunables = path(p, &["controller", "motor", "tunables"])?;
    let of = [
        track,
        object(p, "weapons")?,
        object(p, "arsenal")?,
        tunables,
    ];
    (slot >= 0).then_some((slot, of))
}

fn made_row(
    batch: &Gd<GSSimKillViewBatch>,
    pov: &Gd<Object>,
    p: &Gd<Object>,
    slot: i64,
    of: [Gd<Object>; 4],
) -> Option<Row> {
    let mut pov = pov.clone();
    let mine = as_object(&pov.call("marks_of", &[p.to_variant()]))?;
    let rig = as_object(&pov.call("watch_recoil", &[of[1].to_variant()]))?;
    let mut batch = batch.clone();
    let handle = {
        let mut on = batch.bind_mut();
        let handle = on.track(of[0].clone().try_cast().ok()?, slot);
        let [_, weapons, arsenal, tunables] = of.clone();
        on.watch(handle, p.clone(), weapons, arsenal, tunables, mine, rig);
        handle
    };
    Some(Row {
        batch,
        handle,
        slot,
        of,
    })
}

/// fc_net_bridge_players.gd: records this tick's views and sends the clips that are ready. `kind` is the event's number,
/// `most` its largest body.
pub(super) fn run(
    bridge: &mut Gd<Object>,
    game: &mut Gd<Object>,
    probe: &mut Probe,
    kind: i64,
    most: i64,
) {
    let serves = object(bridge, "net").is_some_and(|net| net.get("is_server").booleanize());
    let on = object(game, "killview_rules").is_some_and(|r| r.get("enabled").booleanize());
    if !serves || !on {
        return;
    }
    if object(bridge, "killview").is_none() {
        let made = game.call("make_killview_server", &[]);
        bridge.set("killview", &made);
    }
    let Some(mut server) = object(bridge, "killview") else {
        return;
    };
    let (tick, rate) = (int(&game.get("_tick")), int(&game.get("tick_rate")));
    let now = tick as f64 / rate.max(1) as f64 + float(&game.get("clock_shift"));
    let lap = probe.lap_start();
    let stock = SERVER.own(&server) & RECORD_TICK == 0;
    let native = object(&server, "_native")
        .and_then(|native| native.try_cast::<GSSimFcKillviewTick>().ok())
        .filter(|_| stock);
    if let Some(native) = native {
        native.bind().record_tick(server.clone(), tick, rate, now);
    } else {
        let args = [tick.to_variant(), rate.to_variant(), now.to_variant()];
        server.call("record_tick", &args);
    }
    let lap = probe.lap("kv_record", lap);
    if clip_due(&server, now) {
        send_clips(bridge, &mut server, (tick, now), kind, most);
    }
    probe.lap("kv_collect", lap);
}

/// `server.record(time)`: every due eye now, whichever tick it is; only a server with a `record` of its own is asked.
pub(super) fn record_now(server: &Gd<Object>, time: f64) {
    let native = object(server, "_native")
        .and_then(|native| native.try_cast::<GSSimFcKillviewTick>().ok())
        .filter(|_| SERVER.own(server) & RECORD == 0);
    if let Some(native) = native {
        native.bind().record(server.clone(), time);
        return;
    }
    let eyes = object(server, "_eyes")
        .and_then(|eyes| eyes.try_cast::<GSSimKillViewEyes>().ok())
        .filter(|_| PLAIN.own(server) == 0);
    if let (Some(eyes), Ok(plain)) = (eyes, server.clone().try_cast::<RefCounted>()) {
        eyes.bind().tick(plain, time);
    } else {
        server.clone().call("record", &[time.to_variant()]);
    }
}

/// Whether a kill's view has run its seconds after the kill, so a clip can be cut.
pub(super) fn clip_due(server: &Gd<Object>, now: f64) -> bool {
    let Some(ring) = object(server, "ring") else {
        return true;
    };
    let Ok(pending) = ring.get("_pending").try_to::<godot::builtin::AnyArray>() else {
        return true;
    };
    if pending.is_empty() {
        return false;
    }
    let post = object(&ring, "rules").map_or(0.0, |r| float(&r.get("post_seconds")));
    pending.iter_shared().any(|kill| {
        kill.try_to::<AnyDictionary>()
            .ok()
            .and_then(|kill| kill.get("time"))
            .is_none_or(|time| now >= float(&time) + post)
    })
}

fn send_clips(
    bridge: &mut Gd<Object>,
    server: &mut Gd<Object>,
    (tick, now): (i64, f64),
    kind: i64,
    most: i64,
) {
    let ready = server.call("collect", &[now.to_variant(), tick.to_variant()]);
    let Ok(ready) = ready.try_to::<godot::builtin::AnyArray>() else {
        return;
    };
    for clip in ready.iter_shared() {
        let Ok(clip) = clip.try_to::<AnyDictionary>() else {
            continue;
        };
        let victim = clip.get("victim").map_or(0, |v| int(&v));
        let peer = super::net::peer_of(bridge, victim);
        let Some(mut packer) = global("GSKillViewClip").filter(|_| peer != 0) else {
            continue;
        };
        let part = |name: &str| clip.get(name).unwrap_or_default();
        let body = packer.call("pack", &[part("clip"), part("info"), most.to_variant()]);
        if let Ok(body) = body.try_to::<PackedByteArray>() {
            crate::fatal_contact::send::event(bridge, peer, kind, body);
        }
    }
}
