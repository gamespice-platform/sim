//! Kill view clips, holds and early release for a local player or a remote peer.
use crate::game_frame::{float, num, obj};
use crate::net_glue::{flag, int, whole};
use crate::stock::Stock;
use godot::prelude::*;

use super::who;
type Obj = Gd<Object>;
static SERVER: Stock = Stock::new("gs_killview_server.gd", &["skip", "collect", "_hold"]);
static FC: Stock = Stock::new("fc_killview_server.gd", &["collect", "_hold", "watch_body"]);
static GAME: Stock = Stock::new(
    "fc_game.gd",
    &[
        "respawn_time_set",
        "_release_held_respawn",
        "respawn_player",
    ],
);
static QUEUE: Stock = Stock::new(
    "gs_respawn_queue.gd",
    &["is_waiting", "ready_tick", "enqueue_at", "cancel"],
);

fn queue(game: &Obj) -> Option<Obj> {
    obj(game, "match_node")
        .and_then(|m| obj(&m, "respawns"))
        .filter(|q| QUEUE.extends(q) && QUEUE.own(q) == 0)
}

fn chosen(game: &mut Obj, id: i64) -> bool {
    if GAME.own(game) & 1 != 0 || !GAME.extends(game) {
        return game.call("respawn_time_set", vslice![id]).booleanize();
    }
    if obj(game, "config").is_some_and(|cfg| num(&cfg, "respawn_delay_sec") > 0.0) {
        return true;
    }
    let Some(mut delay) = obj(game, "respawn_delay") else {
        return false;
    };
    let team = who::side(game, id);
    static DELAY: Stock = Stock::new("fc_respawn_delay.gd", &["range_for"]);
    if !DELAY.extends(&delay) || DELAY.own(&delay) != 0 {
        let r = delay.call("range_for", vslice![team]).to::<Vector2>();
        return r.x > 0.0 || r.y > 0.0;
    }
    [("team_min", "min_sec"), ("team_max", "max_sec")]
        .iter()
        .any(|(field, global)| {
            let entry = delay.get(*field).to::<VarDictionary>().get(team);
            entry.is_some_and(|v| float(&v) > 0.0) || num(&delay, global) > 0.0
        })
}

fn hold(server: &mut Obj, victim: &Variant, mut until: i64) {
    if SERVER.own(server) & 4 != 0 || FC.own(server) & 2 != 0 {
        server.call("_hold", &[victim.clone(), until.to_variant()]);
        return;
    }
    let Some(mut game) = obj(server, "game") else {
        return;
    };
    if chosen(&mut game, int(victim)) {
        return;
    }
    let delay = obj(server, "FcSpectate").map_or(2.0, |s| num(&s, "killview_delay"));
    let post = obj(server, "rules").map_or(0.0, |r| num(&r, "post_seconds"));
    until += ((delay - post).max(0.0) * num(server, "tick_rate")).ceil() as i64;
    extend(server, &game, victim, until);
}

fn extend(server: &mut Obj, game: &Obj, victim: &Variant, until: i64) {
    let hook = server.get("hold_fn").to::<Callable>();
    if !hook.is_valid() {
        return;
    }
    let target = if let Some(q) = queue(game) {
        let mut waiting = q.get("_waiting").to::<VarDictionary>();
        let key = victim.stringify();
        let Some(due) = waiting.get(&key) else {
            return;
        };
        let target = until.max(int(&due));
        waiting.set(&key, target);
        target
    } else {
        int(&hook.call(&[victim.clone(), until.to_variant()]))
    };
    if target >= 0 {
        server
            .get("_held")
            .to::<VarDictionary>()
            .set(victim, target);
    }
}

pub(crate) fn watch(server: &mut Obj, victim: i64, delay: f64) {
    let Some(mut game) = obj(server, "game") else {
        return;
    };
    if !obj(server, "rules").is_some_and(|r| flag(&r, "enabled"))
        || chosen(&mut game, victim)
        || victim >= whole(&game, "BOT_SESSION_BASE")
        || who::player_of(&mut game, victim)
            .is_some_and(|p| p.has_meta("bot") || p.has_meta("offline_bot"))
    {
        return;
    }
    let until = who::tick(&mut game) + (delay * num(server, "tick_rate")).ceil() as i64;
    extend(server, &game, &victim.to_variant(), until);
}

pub(crate) fn skip(server: &mut Obj, victim: Variant, tick: i64) {
    if !SERVER.extends(server) || SERVER.own(server) & 1 != 0 {
        server.call("skip", &[victim, tick.to_variant()]);
        return;
    }
    let mut held = server.get("_held").to::<VarDictionary>();
    if !obj(server, "rules").is_some_and(|r| flag(&r, "skip_allowed"))
        || held.get(&victim).is_none_or(|until| tick >= int(&until))
    {
        return;
    }
    held.remove(&victim);
    let release = server.get("release_fn").to::<Callable>();
    if !release.is_valid() {
        return;
    }
    if !FC.extends(server)
        || !obj(server, "game").is_some_and(|mut game| {
            let Some(q) = queue(&game) else {
                return false;
            };
            if GAME.own(&game) & 6 != 0 || !GAME.extends(&game) {
                return false;
            }
            let mut waiting = q.get("_waiting").to::<VarDictionary>();
            let key = victim.stringify();
            if !waiting.contains_key(&key) {
                return true;
            }
            let floor = obj(&game, "respawn_delay")
                .and_then(|d| d.get("floors").to::<VarDictionary>().get(&victim))
                .map_or(0, |v| int(&v));
            if who::tick(&mut game) < floor {
                waiting.set(&key, floor);
            } else {
                super::respawn::player(&mut game, int(&victim));
            }
            true
        })
    {
        release.call(&[victim]);
    }
}

pub(crate) fn collect(server: &mut Obj, now: f64, tick: i64) -> VarArray {
    static RING: Stock = Stock::new("gs_killview_ring.gd", &["collect", "clip_for"]);
    let Some(mut ring) = obj(server, "ring") else {
        return VarArray::new();
    };
    if !FC.extends(server)
        || FC.own(server) & 1 != 0
        || SERVER.own(server) & 2 != 0
        || !RING.extends(&ring)
        || RING.own(&ring) != 0
    {
        return server
            .call("collect", vslice![now, tick])
            .try_to::<godot::builtin::AnyArray>()
            .map(crate::any_dict::array)
            .unwrap_or_default();
    }
    let Some(rules) = obj(&ring, "rules") else {
        return VarArray::new();
    };
    let post = num(&rules, "post_seconds");
    let lead = num(&rules, "lead_seconds");
    let tracks = ring.get("_tracks").to::<VarDictionary>();
    let pending = ring.get("_pending").to::<Array<VarDictionary>>();
    let mut keep = Array::<VarDictionary>::new();
    let mut clips = Vec::new();
    for death in pending.iter_shared() {
        let time = float(&death.at("time"));
        if now < time + post {
            keep.push(&death);
            continue;
        }
        let killer = death.at("killer");
        let Some(track) = tracks
            .get(&killer)
            .and_then(|v| v.try_to::<Gd<crate::killview::GSSimKillViewTrack>>().ok())
        else {
            continue;
        };
        let flat = track.bind().clip(time - lead, time + post, time);
        if flat.is_empty() {
            continue;
        }
        let info = death.at("info");
        let victim = death.at("victim");
        let span = flat[flat.len() - 23] - flat[0];
        let hold = num(&rules, "seconds").min(span as f64 + num(server, "slowmo_margin"));
        clips.push((victim, tick+(hold*num(server,"tick_rate")).ceil() as i64,
            vdict!{"v":3i64,"killer":killer,"cursor":flag(&rules,"include_cursor"),"f":flat,"info":info.clone()},info));
    }
    ring.set("_pending", &keep.to_variant());
    let mut ready = VarArray::new();
    for (victim, until, clip, info) in clips {
        hold(server, &victim, until);
        ready.push(&vdict! {"victim":victim,"clip":clip,"info":info}.to_variant());
    }
    let Some(mut game) = obj(server, "game") else {
        return ready;
    };
    ready
        .iter_shared()
        .filter(|row| {
            let id = int(&row.to::<VarDictionary>().at("victim"));
            !who::player_of(&mut game, id).is_some_and(|mut p| who::living(&mut p))
                || !chosen(&mut game, id)
        })
        .collect()
}

pub(super) fn pack(clip: Variant, info: Variant, limit: i64) -> PackedByteArray {
    let mut thin = clip.to::<VarDictionary>().duplicate_shallow();
    let mut flat = thin.at("f").to::<PackedFloat32Array>();
    loop {
        let bytes = godot::global::var_to_bytes(
            &vdict! {"clip":thin.clone(),"info":info.clone()}.to_variant(),
        );
        if bytes.len() as i64 <= limit || flat.len() / 23 <= 4 {
            return bytes;
        }
        let mut kept = PackedFloat32Array::new();
        for row in flat.as_slice().chunks_exact(23).step_by(2) {
            kept.extend(row.iter().copied());
        }
        flat = kept;
        thin.set("f", &flat);
    }
}
