//! Timer changes, finishes, standings and split comparisons use the reliable event channel.
use super::events::{key, session, text};
use super::{GSSimAirdriftNet, Obj, broadcast, obj, tell, whole};
use crate::game_frame::num;
use crate::net_bits::stream::write_text;
use crate::net_glue::int;
use godot::builtin::AnyDictionary;
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};

fn open(w: &mut Writer, value: i64, bits: i64) {
    let escape = (1 << bits) - 1;
    if !(0..1 << 31).contains(&value) {
        godot_error!("Timer wire count out of range: {value}");
        w.write_bits(0, bits);
    } else if value < escape {
        w.write_bits(value, bits);
    } else {
        w.write_bits(escape, bits);
        w.write_bits(value, 31);
    }
}
fn read_open(r: &mut Reader, bits: i64) -> i64 {
    let value = r.read_bits(bits);
    if value == (1 << bits) - 1 {
        r.read_bits(31)
    } else {
        value
    }
}
fn player(game: &Obj, id: i64) -> Option<Obj> {
    game.get("players")
        .to::<AnyDictionary>()
        .get(&key(id))?
        .try_to()
        .ok()
}
fn peer(bridge: &Obj, id: i64) -> i64 {
    bridge
        .get("_peer_of_player")
        .to::<AnyDictionary>()
        .get(id)
        .map_or(0, |v| int(&v))
}
fn match_session(bridge: &Obj, id: &StringName) -> i64 {
    let Some(game) = obj(bridge, "game") else {
        return 0;
    };
    let ids = game.get("_match_ids").to::<AnyDictionary>();
    session(
        &ids.get(id)
            .map_or_else(|| id.clone(), |v| v.to::<StringName>()),
    )
}
fn style(bridge: &Obj, id: &StringName) -> i64 {
    let ids = bridge.get("_style_ids").to::<Array<StringName>>();
    ids.iter_shared().position(|name| name == *id).unwrap_or(0) as i64
}
pub(super) fn timer(bridge: &Obj, id: i64, to: i64) {
    let Some(game) = obj(bridge, "game") else {
        return;
    };
    let Some(timer) = player(&game, id).and_then(|p| obj(&p, "timer")) else {
        return;
    };
    let Some(run) = obj(&timer, "run") else {
        return;
    };
    let name = obj(&timer, "style").map_or_else(
        || StringName::from("normal"),
        |s| s.get("id").to::<StringName>(),
    );
    let mut w = Writer::new();
    w.write_varint(id);
    w.write_bits(whole(&run, "status"), 2);
    open(&mut w, whole(&run, "track"), 4);
    w.write_bits(style(bridge, &name), 5);
    w.write_bits((whole(bridge, "_tick") - whole(&run, "ticks")).max(0), 22);
    w.write_float_range(num(&run, "start_offset"), 0., 1., 10);
    open(&mut w, whole(&run, "stage").min(63), 6);
    let body = PackedByteArray::from(w.bytes.as_slice());
    if to > 0 {
        tell(bridge, to, 5, &body);
    } else {
        broadcast(bridge, 5, &body);
    }
}
fn notice(bridge: &Obj, id: i64, message: &str, everyone: bool) {
    let mut w = Writer::new();
    w.write_varint(id);
    write_text(&mut w, message, 256);
    let body = PackedByteArray::from(w.bytes.as_slice());
    if everyone {
        broadcast(bridge, 7, &body);
    } else {
        tell(bridge, peer(bridge, id), 8, &body);
    }
}
fn micros(v: Option<Variant>) -> i64 {
    (v.and_then(|v| v.try_to_relaxed::<f64>().ok()).unwrap_or(0.) * 1_000_000.)
        .round()
        .max(0.) as i64
}
fn value(dict: &AnyDictionary, name: &str) -> i64 {
    dict.get(name).map_or(0, |v| int(&v)).max(0)
}
fn section(dict: &AnyDictionary, name: &str) -> AnyDictionary {
    dict.get(name)
        .and_then(|v| v.try_to().ok())
        .unwrap_or_else(crate::any_dict::no_dict)
}
fn splits(r: &mut Reader, count: i64) -> VarDictionary {
    let mut out = VarDictionary::new();
    for n in 1..=count {
        let t = r.read_varint();
        if t > 0 {
            out.set(n, t as f64 / 1_000_000.);
        }
    }
    out
}
fn reference(w: &mut Writer, data: &AnyDictionary) {
    let stages = value(data, "stages").min(128);
    w.write_varint(value(data, "track"));
    write_text(
        w,
        &data
            .get("style")
            .map_or_else(String::new, |v| v.to_string()),
        32,
    );
    w.write_varint(stages);
    for which in ["pb", "wr"] {
        let set = section(data, which);
        w.write_varint(micros(set.get("total")));
        let splits = section(&set, "splits");
        for n in 1..=stages {
            w.write_varint(micros(
                splits.get(n).or_else(|| splits.get(n.to_string().as_str())),
            ));
        }
    }
    let bests = section(data, "bests");
    for n in 1..=stages + 1 {
        w.write_varint(micros(bests.get(n)));
    }
    write_text(
        w,
        &data.get("map").map_or_else(String::new, |v| v.to_string()),
        64,
    );
}
pub(super) fn standing(id: i64, data: &AnyDictionary) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_varint(id);
    for which in ["pb", "wr"] {
        w.write_varint(micros(data.get(which)));
    }
    w.write_varint(value(data, "rank"));
    w.write_varint(value(data, "total"));
    PackedByteArray::from(w.bytes)
}
pub(super) fn stage(id: i64, data: &AnyDictionary) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_varint(id);
    reference(&mut w, data);
    PackedByteArray::from(w.bytes)
}
fn apply(bridge: &mut Obj, game: &Obj, id: i64, state: &Obj) {
    static BRIDGE: crate::stock::Stock =
        crate::stock::Stock::new("airdrift_net_bridge.gd", &["_apply_timer"]);
    if BRIDGE.own(bridge) != 0 {
        bridge.call("_apply_timer", vslice![id, *state]);
        return;
    }
    let Some(mut timer) = player(game, id).and_then(|p| obj(&p, "timer")) else {
        return;
    };
    let Some(clock) = obj(bridge, "net").and_then(|n| obj(&n, "clock")) else {
        return;
    };
    let tick = crate::net_clock_frame::received(&clock) + crate::net_clock_frame::one_way(&clock);
    let Some(mut factory) = obj(bridge, "_timer_run_type") else {
        return;
    };
    let Ok(mut run) = factory.call("new", &[]).try_to::<Obj>() else {
        return;
    };
    let style = crate::gs_net::arena_join::style(bridge, whole(state, "style_index"));
    run.set("style_id", &style.to_variant());
    run.set("tick_interval", &(1. / num(game, "tick_rate")).to_variant());
    run.set(
        "ticks",
        &(tick - whole(state, "start_tick")).max(0).to_variant(),
    );
    for name in ["status", "track", "start_offset", "stage"] {
        run.set(name, &state.get(name));
    }
    timer.set("run", &run.to_variant());
}
pub(super) fn receive(bridge: &mut Obj, game: &Obj, kind: i64, r: &mut Reader) {
    let id = r.read_varint();
    match kind {
        5 => {
            let status = r.read_bits(2);
            let track = read_open(r, 4);
            let style = r.read_bits(5);
            let start = r.read_bits(22);
            let offset = r.read_float_range(0., 1., 10);
            let stage = read_open(r, 6);
            if r.exhausted {
                return;
            }
            let Some(mut factory) = obj(bridge, "TimerState") else {
                return;
            };
            let Ok(mut state) = factory.call("new", &[]).try_to::<Obj>() else {
                return;
            };
            for (name, value) in [
                ("status", status),
                ("track", track),
                ("style_index", style),
                ("start_tick", start),
                ("stage", stage),
            ] {
                state.set(name, &value.to_variant());
            }
            state.set("start_offset", &offset.to_variant());
            apply(bridge, game, id, &state);
        }
        6 => {
            read_open(r, 4);
            r.read_bits(5);
            let ticks = r.read_bits(22);
            let start = r.read_float_range(0., 1., 10);
            let end = r.read_float_range(0., 1., 10);
            let rank = read_open(r, 12);
            if !r.exhausted {
                let time = ((ticks as f64 - start + end) / num(game, "tick_rate")).max(0.);
                bridge.emit_signal(
                    "finish_received",
                    &[id.to_variant(), time.to_variant(), rank.to_variant()],
                );
            }
        }
        13 | 21 => {
            let mut out = VarDictionary::new();
            out.set("player_id", id);
            if kind == 13 {
                for key in ["pb", "wr"] {
                    out.set(key, r.read_varint() as f64 / 1_000_000.);
                }
                out.set("rank", r.read_varint());
                out.set("total", r.read_varint());
            } else {
                out.set("track", r.read_varint());
                out.set("style", &text(r, 32));
                let count = r.read_varint();
                if count > 128 {
                    return;
                }
                out.set("stages", count);
                for key in ["pb", "wr"] {
                    let mut set = VarDictionary::new();
                    set.set("total", r.read_varint() as f64 / 1_000_000.);
                    set.set("splits", &splits(r, count));
                    out.set(key, &set);
                }
                out.set("bests", &splits(r, count + 1));
                out.set("map", &text(r, 64));
            }
            if !r.exhausted {
                out.set("ok", true);
                bridge.emit_signal(
                    if kind == 13 {
                        "standing_received"
                    } else {
                        "stage_reference_received"
                    },
                    &[id.to_variant(), out.to_variant()],
                );
            }
        }
        _ => {}
    }
}

#[godot_api(secondary)]
impl GSSimAirdriftNet {
    #[func(gd_self)]
    fn _apply_timer(this: Gd<Self>, session_id: i64, state: Obj) {
        let _entered = crate::stock::entered(&this, "_apply_timer");
        let mut bridge = this.upcast::<Object>();
        if let Some(game) = obj(&bridge, "game") {
            apply(&mut bridge, &game, session_id, &state);
        }
    }
    #[func(gd_self)]
    fn _send_timer(this: Gd<Self>, session_id: i64, #[opt(default = 0)] to_peer: i64) {
        timer(&this.upcast(), session_id, to_peer);
    }
    #[func(gd_self)]
    fn _on_run_started(this: Gd<Self>, id: StringName, _run: Obj) {
        let bridge = this.upcast::<Object>();
        timer(&bridge, match_session(&bridge, &id), 0);
    }
    #[func(gd_self)]
    fn _on_run_stopped(this: Gd<Self>, id: StringName, _run: Obj, _reason: StringName) {
        let bridge = this.upcast::<Object>();
        timer(&bridge, match_session(&bridge, &id), 0);
    }
    #[func(gd_self)]
    fn _on_staged(this: Gd<Self>, id: StringName, number: i64, split: f64) {
        let bridge = this.upcast::<Object>();
        let seconds = split.abs();
        let hours = (seconds / 3600.) as i64;
        let minutes = (seconds / 60.) as i64 % 60;
        let rest = seconds % 60.;
        let time = if hours > 0 {
            format!("{hours}:{minutes:02}:{rest:06.3}")
        } else {
            format!("{minutes}:{rest:06.3}")
        };
        let sign = if split < 0. { "-" } else { "" };
        notice(
            &bridge,
            match_session(&bridge, &id),
            &format!("Stage {number} — {sign}{time}"),
            false,
        );
    }
    #[func(gd_self)]
    fn _on_stage_reference_changed(this: Gd<Self>, id: StringName, data: AnyDictionary) {
        let bridge = this.upcast::<Object>();
        let id = session(&id);
        tell(&bridge, peer(&bridge, id), 21, &stage(id, &data));
    }
    #[func(gd_self)]
    fn _on_standing_changed(this: Gd<Self>, id: StringName, data: AnyDictionary) {
        let bridge = this.upcast::<Object>();
        let id = session(&id);
        tell(&bridge, peer(&bridge, id), 13, &standing(id, &data));
    }
    #[func(gd_self)]
    fn _on_announced(this: Gd<Self>, id: StringName, text: GString, everyone: bool) {
        notice(&this.upcast(), session(&id), &text.to_string(), everyone);
    }
    #[func(gd_self)]
    fn _on_run_filed(this: Gd<Self>, id: StringName, run: Option<Obj>, rank: i64, reason: GString) {
        let bridge = this.upcast::<Object>();
        let (Some(game), Some(run)) = (obj(&bridge, "game"), run) else {
            return;
        };
        if !game.get("players").to::<AnyDictionary>().contains_key(&id) {
            return;
        }
        let id = session(&id);
        let mut w = Writer::new();
        w.write_varint(id);
        open(&mut w, whole(&run, "track"), 4);
        w.write_bits(style(&bridge, &run.get("style_id").to::<StringName>()), 5);
        w.write_bits(whole(&run, "ticks"), 22);
        w.write_float_range(num(&run, "start_offset"), 0., 1., 10);
        w.write_float_range(num(&run, "end_offset"), 0., 1., 10);
        open(&mut w, rank, 12);
        broadcast(&bridge, 6, &PackedByteArray::from(w.bytes.as_slice()));
        if !reason.is_empty() && obj(&game, "timers").is_none_or(|t| t.get("store").is_nil()) {
            notice(&bridge, id, &format!("Not recorded: {reason}"), false);
        }
    }
}
