//! AirDrift's combat, spectator and match announcements. The victim's optional
//! fall follows the same trailing reaction used by the other games.
use super::{GSSimAirdriftNet, Obj, broadcast, flag, obj, tell, whole};
use crate::gs_net::death::{read_death, write_death};
use crate::net_bits::stream::write_text;
use crate::net_glue::int;
use crate::stock::Stock;
use godot::classes::Time;
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};

pub(super) fn session(id: &StringName) -> i64 {
    let id = id.to_string();
    id.strip_prefix('u')
        .unwrap_or(&id)
        .parse()
        .unwrap_or_default()
}

pub(super) fn key(id: i64) -> Variant {
    StringName::from(format!("u{id}").as_str()).to_variant()
}

pub(super) fn text(r: &mut Reader, limit: i64) -> GString {
    PackedByteArray::from(r.read_bytes(limit)).get_string_from_utf8()
}

fn point(r: &mut Reader) -> Vector3 {
    Vector3::new(
        r.read_float32() as f32,
        r.read_float32() as f32,
        r.read_float32() as f32,
    )
}

fn put(w: &mut Writer, p: Vector3) {
    for value in [p.x, p.y, p.z] {
        w.write_float32(f64::from(value));
    }
}

pub(crate) fn dispatch(handler: &Callable, message: &Variant) -> bool {
    static BRIDGE: Stock = Stock::new("airdrift_net_bridge.gd", &["_on_event"]);
    let Some(bridge) = handler.object() else {
        return false;
    };
    if !BRIDGE.extends(&bridge)
        || BRIDGE.own(&bridge) != 0
        || handler.method_name().is_none_or(|name| name != "_on_event")
    {
        return false;
    }
    let Ok(message) = message.try_to::<Obj>() else {
        return false;
    };
    if crate::net_packets::stock_name(&message).is_none_or(|name| name.stringify() != "g2g.event") {
        return false;
    }
    if !obj(&bridge, "net").is_some_and(|net| !flag(&net, "is_server")) {
        return true;
    }
    let Ok(body) = message.get("body").try_to::<PackedByteArray>() else {
        return false;
    };
    receive(
        bridge,
        whole(&message, "kind"),
        &mut Reader::new(body.as_slice()),
    )
}

pub(super) fn receive(mut bridge: Obj, kind: i64, r: &mut Reader) -> bool {
    let Some(mut game) = obj(&bridge, "game") else {
        return true;
    };
    match kind {
        0 | 1 | 2 | 3 | 4 | 14 | 15 | 25 | 29 => {
            super::joins::event(&mut bridge, &mut game, kind, r)
        }
        5 | 6 | 13 | 21 => super::timers::receive(&mut bridge, &game, kind, r),
        7 | 8 => {
            let player = r.read_varint();
            let message = text(r, 256);
            bridge.emit_signal(
                "notice_received",
                &[player.to_variant(), message.to_variant()],
            );
        }
        9 | 10 => {
            let mut state = VarDictionary::new();
            if kind == 9 {
                state.set("cue", text(r, 32));
                state.set("seconds_left", r.read_bits(8));
                state.set("runoff", r.read_bits(1) != 0);
            } else {
                state.set("has_clock", r.read_bits(1) != 0);
                state.set("seconds_left", r.read_varint());
                state.set("running", r.read_bits(1) != 0);
            }
            if r.exhausted {
                return true;
            }
            state.set("ok", true);
            if kind == 10
                && let Some(mut clock) = obj(&bridge, "clock_view")
            {
                let now = Time::singleton().get_ticks_msec() as f64 / 1000.0;
                clock.call("adopt", &[state.to_variant(), now.to_variant()]);
            }
            bridge.emit_signal(
                if kind == 9 {
                    "vote_received"
                } else {
                    "clock_received"
                },
                &[state.to_variant()],
            );
        }
        11 => {
            let mut info = VarDictionary::new();
            info.set("net_id", r.read_varint());
            info.set("kind_id", StringName::from(&text(r, 64)));
            let [x, y, z] = r.read_vec3_range(-65536., 65536., 28);
            info.set("position", Vector3::new(x, y, z));
            info.set("ok", !r.exhausted);
            if !r.exhausted {
                bridge.call("_mirror_hunter", &[info.to_variant()]);
            }
        }
        12 => {
            let id = r.read_varint();
            if !r.exhausted {
                bridge.call("_drop_hunter_mirror", &[id.to_variant()]);
            }
        }
        16 => {
            let target = text(r, 64);
            let mode = r.read_bits(8);
            let name = text(r, 64);
            if !r.exhausted {
                bridge.call(
                    "_apply_spectate",
                    &[target.to_variant(), mode.to_variant(), name.to_variant()],
                );
            }
        }
        17 => {
            let target = StringName::from(&text(r, 64));
            let n = r.read_varint().min(32);
            let mut names = PackedStringArray::new();
            for _ in 0..n {
                names.push(text(r, 64));
            }
            if !r.exhausted {
                bridge.emit_signal(
                    "spectators_received",
                    &[target.to_variant(), names.to_variant()],
                );
            }
        }
        18 => {
            let victim = r.read_varint();
            let amount = r.read_float_range(0., 1000., 14);
            let at = point(r);
            let flags = r.read_bits(2);
            if !r.exhausted {
                bridge.emit_signal(
                    "hit_received",
                    &[
                        victim.to_variant(),
                        amount.to_variant(),
                        at.to_variant(),
                        (flags & 1 != 0).to_variant(),
                        (flags & 2 != 0).to_variant(),
                    ],
                );
            }
        }
        19 => {
            let victim = r.read_varint();
            let death = if r.end - r.bit_pos >= 8 {
                read_death(&bridge, r)
            } else {
                Variant::nil()
            };
            if !r.exhausted {
                bridge.emit_signal("death_received", &[key(victim), death]);
            }
        }
        20 => {
            let id = r.read_varint();
            if !r.exhausted {
                bridge.emit_signal("alive_received", &[key(id)]);
            }
        }
        22 => {
            let killer = r.read_varint();
            let victim = r.read_varint();
            let weapon = text(r, 32);
            let head = r.read_bits(1) != 0;
            if !r.exhausted {
                let killer = if killer > 0 {
                    key(killer)
                } else {
                    StringName::new().to_variant()
                };
                bridge.emit_signal(
                    "kill_received",
                    &[killer, key(victim), weapon.to_variant(), head.to_variant()],
                );
            }
        }
        23 => {
            let seconds = r.read_varint() as f64 / 10.;
            let count = r.read_bits(2);
            let mut rows = VarArray::new();
            for _ in 0..count {
                let mut row = VarDictionary::new();
                row.set("name", text(r, 64));
                row.set("kills", r.read_varint());
                row.set("deaths", r.read_varint());
                rows.push(&row.to_variant());
            }
            if !r.exhausted {
                bridge.emit_signal(
                    "match_end_received",
                    &[seconds.to_variant(), rows.to_variant()],
                );
            }
        }
        24 => {
            let shooter = r.read_varint();
            let weapon = StringName::from(&text(r, 32));
            let at = point(r);
            if !r.exhausted {
                bridge.emit_signal(
                    "shot_received",
                    &[key(shooter), weapon.to_variant(), at.to_variant()],
                );
            }
        }
        26..=28 => super::weapons::receive(kind, r, &game),
        _ => return false,
    }
    true
}

pub(super) fn clock(state: &VarDictionary) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_bits(
        i64::from(state.get("has_clock").is_some_and(|v| v.booleanize())),
        1,
    );
    w.write_varint(int(&state.get("seconds_left").unwrap_or_default()).max(0));
    w.write_bits(
        i64::from(state.get("running").is_some_and(|v| v.booleanize())),
        1,
    );
    PackedByteArray::from(w.bytes)
}
#[godot_api(secondary)]
impl GSSimAirdriftNet {
    #[func(gd_self)]
    fn _on_hit_landed(
        this: Gd<Self>,
        by: StringName,
        victim: i64,
        amount: f64,
        point: Vector3,
        killed: bool,
        headshot: bool,
    ) {
        let bridge = this.upcast::<Object>();
        let peer = int(&bridge
            .get("_peer_of_player")
            .call("get", &[session(&by).to_variant()]));
        if peer <= 0 {
            return;
        }
        let mut w = Writer::new();
        w.write_varint(victim.max(0));
        w.write_float_range(amount.clamp(0., 1000.), 0., 1000., 14);
        put(&mut w, point);
        w.write_bits(i64::from(killed) | (i64::from(headshot) << 1), 2);
        tell(&bridge, peer, 18, &PackedByteArray::from(w.bytes));
    }

    #[func(gd_self)]
    fn broadcast_death(this: Gd<Self>, id: StringName) {
        let bridge = this.upcast::<Object>();
        let Some(game) = obj(&bridge, "game") else {
            return;
        };
        let Ok(victim) = game
            .get("players")
            .call("get", &[id.to_variant()])
            .try_to::<Obj>()
        else {
            return;
        };
        let mut w = Writer::new();
        w.write_varint(session(&id).max(0));
        if let Some(death) = obj(&victim, "death") {
            write_death(&mut w, &death);
        }
        broadcast(&bridge, 19, &PackedByteArray::from(w.bytes));
    }

    #[func(gd_self)]
    fn broadcast_alive(this: Gd<Self>, id: StringName) {
        let mut w = Writer::new();
        w.write_varint(session(&id));
        broadcast(&this.upcast(), 20, &PackedByteArray::from(w.bytes));
    }

    #[func(gd_self)]
    fn broadcast_shot(this: Gd<Self>, id: StringName, weapon: StringName, at: Vector3) {
        let mut w = Writer::new();
        w.write_varint(session(&id).max(0));
        write_text(&mut w, &weapon.to_string(), 32);
        put(&mut w, at);
        broadcast(&this.upcast(), 24, &PackedByteArray::from(w.bytes));
    }

    #[func(gd_self)]
    fn broadcast_kill(this: Gd<Self>, entry: Obj) {
        let bridge = this.upcast::<Object>();
        let Some(mut combat) = obj(&bridge, "game").and_then(|game| obj(&game, "combat")) else {
            return;
        };
        let mut w = Writer::new();
        for field in ["killer_key", "victim_key"] {
            let entity = entry
                .get(field)
                .stringify()
                .to_string()
                .parse::<i64>()
                .unwrap_or_default();
            let id = combat
                .call("player_id_for", &[entity.to_variant()])
                .stringify();
            w.write_varint(session(&StringName::from(&id)).max(0));
        }
        write_text(&mut w, &entry.get("cause").stringify().to_string(), 32);
        w.write_bits(i64::from(flag(&entry, "headshot")), 1);
        broadcast(&bridge, 22, &PackedByteArray::from(w.bytes));
    }

    #[func(gd_self)]
    fn broadcast_match_end(this: Gd<Self>) {
        let bridge = this.upcast::<Object>();
        let Some(game) = obj(&bridge, "game") else {
            return;
        };
        let Some(mut combat) = obj(&game, "combat") else {
            return;
        };
        let seconds = obj(&game, "config").map_or(0.0, |config| {
            crate::game_frame::num(&config, "killcam_seconds")
        });
        let Ok(rows) = combat.call("podium_rows", &[]).try_to::<AnyArray>() else {
            return;
        };
        let mut w = Writer::new();
        w.write_varint(((seconds * 10.).round() as i64).clamp(0, 300));
        let n = rows.len().min(3);
        w.write_bits(n as i64, 2);
        for i in 0..n {
            let row = rows.at(i);
            write_text(
                &mut w,
                &row.call("get", &["name".to_variant()])
                    .stringify()
                    .to_string(),
                64,
            );
            for field in ["kills", "deaths"] {
                w.write_varint(int(&row.call("get", &[field.to_variant()])).max(0));
            }
        }
        broadcast(&bridge, 23, &PackedByteArray::from(w.bytes));
    }

    #[func(gd_self)]
    fn broadcast_vote(this: Gd<Self>, cue: StringName, seconds_left: i64, runoff: bool) {
        let mut w = Writer::new();
        write_text(&mut w, &cue.to_string(), 32);
        w.write_bits(seconds_left.clamp(0, 255), 8);
        w.write_bits(i64::from(runoff), 1);
        broadcast(&this.upcast(), 9, &PackedByteArray::from(w.bytes));
    }

    #[func(gd_self)]
    fn broadcast_clock(this: Gd<Self>, state: VarDictionary) {
        broadcast(&this.upcast(), 10, &clock(&state));
    }

    #[func(gd_self)]
    fn _weapon_sink(this: Gd<Self>, peer_id: i64, kind: i64, body: PackedByteArray) {
        let bridge = this.upcast::<Object>();
        if peer_id == 0 {
            broadcast(&bridge, kind, &body)
        } else {
            tell(&bridge, peer_id, kind, &body)
        }
    }
}
