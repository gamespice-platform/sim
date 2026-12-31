//! The event stream of the sandbox, including per-player notices, hit confirmations,
//! projectiles and the match clock. Dynamic scene creation stays with the receiving game.
use super::{GSSimPlaylotNet, Obj, broadcast, flag, obj, tell, whole};
use crate::gs_net::death::{read_death, write_death};
use crate::net_bits::stream::write_text;
use crate::net_glue::int;
use godot::classes::Time;
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};

pub(super) fn text(r: &mut Reader, limit: i64) -> GString {
    PackedByteArray::from(r.read_bytes(limit)).get_string_from_utf8()
}

pub(super) fn pos(r: &mut Reader) -> Vector3 {
    let [x, y, z] = r.read_vec3_range(-8192., 8192., 26);
    Vector3::new(x, y, z)
}

pub(super) fn put(w: &mut Writer, p: Vector3) {
    w.write_vec3_range([p.x, p.y, p.z], -8192., 8192., 26);
}

pub(super) fn peer(bridge: &Obj, id: i64) -> i64 {
    int(&bridge
        .get("_peer_of_player")
        .call("get", &[id.to_variant()]))
}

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

pub(super) fn launch(serial: i64, spawn: &Obj, owner: &Variant, sticks: bool) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_bits(0, 2);
    w.write_varint(serial);
    write_text(&mut w, &spawn.get("id").stringify().to_string(), 64);
    write_text(&mut w, &owner.stringify().to_string(), 64);
    put(&mut w, spawn.get("origin").try_to().unwrap_or_default());
    let velocity = spawn
        .get("velocity")
        .try_to::<Vector3>()
        .unwrap_or_default();
    for value in [velocity.x, velocity.y, velocity.z] {
        w.write_float32(f64::from(value));
    }
    for field in ["gravity_scale", "radius", "splash_radius"] {
        w.write_float32(crate::game_frame::num(spawn, field));
    }
    for field in ["fuse_ticks", "life_ticks"] {
        w.write_varint(whole(spawn, field).max(0));
    }
    w.write_bits(i64::from(sticks), 1);
    PackedByteArray::from(w.bytes)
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
fn projectile(bridge: &Obj, game: &Obj, r: &mut Reader) {
    let Some(mut shots) = obj(game, "projectiles") else {
        return;
    };
    match r.read_bits(2) {
        0 => {
            let serial = r.read_varint();
            let id = StringName::from(&text(r, 64));
            let owner = StringName::from(&text(r, 64));
            let origin = pos(r);
            let velocity = Vector3::new(
                r.read_float32() as f32,
                r.read_float32() as f32,
                r.read_float32() as f32,
            );
            let gravity = r.read_float32();
            let radius = r.read_float32();
            let splash = r.read_float32();
            let fuse = r.read_varint();
            let life = r.read_varint();
            let sticks = r.read_bits(1) != 0;
            if r.exhausted {
                return;
            }
            let Some(mut factory) = obj(bridge, "Spawn") else {
                return;
            };
            let Ok(mut spawn) = factory.call("new", &[]).try_to::<Obj>() else {
                return;
            };
            for (field, value) in [
                ("id", id.to_variant()),
                ("origin", origin.to_variant()),
                ("velocity", velocity.to_variant()),
                ("gravity_scale", gravity.to_variant()),
                ("radius", radius.to_variant()),
                ("splash_radius", splash.to_variant()),
                ("fuse_ticks", fuse.to_variant()),
                ("life_ticks", life.to_variant()),
            ] {
                spawn.set(field, &value);
            }
            spawn.get("meta").call(
                "set",
                &[StringName::from("sticks").to_variant(), sticks.to_variant()],
            );
            let mine = owner.to_variant() == key(whole(bridge, "local_player_id"));
            shots.call(
                "launch_told",
                &[
                    spawn.to_variant(),
                    owner.to_variant(),
                    serial.to_variant(),
                    mine.to_variant(),
                ],
            );
        }
        1 => {
            let serial = r.read_varint();
            let at = pos(r);
            let radius = r.read_float32();
            let fx = r.read_bits(2);
            let seconds = if fx > 0 { r.read_float32() } else { 0. };
            if !r.exhausted {
                shots.call(
                    "detonate_remote",
                    &[
                        serial.to_variant(),
                        at.to_variant(),
                        radius.to_variant(),
                        fx.to_variant(),
                        seconds.to_variant(),
                    ],
                );
            }
        }
        2 => {
            let seconds = r.read_float32();
            let strength = r.read_float_range(0., 1., 5);
            if !r.exhausted {
                shots.call(
                    "blind_remote",
                    &[seconds.to_variant(), strength.to_variant()],
                );
            }
        }
        _ => {}
    }
}

fn row(bridge: &mut Obj, kind: i64, r: &mut Reader) {
    let mut value = VarDictionary::new();
    let signal = match kind {
        13 => {
            value.set("player_id", r.read_varint());
            value.set("health", r.read_bits(8));
            value.set("armour", r.read_bits(8));
            value.set("attacker_id", r.read_varint());
            let died = r.read_bits(1) != 0;
            value.set("died", died);
            if died && r.end - r.bit_pos >= 8 {
                value.set("death", read_death(bridge, r));
            }
            "combat_received"
        }
        14 => {
            value.set("state", r.read_bits(4));
            value.set("seconds_left", r.read_bits(16) as f64);
            value.set("round", r.read_bits(8));
            value.set("label", text(r, 48));
            "match_received"
        }
        15 => {
            value.set("player_id", r.read_varint());
            value.set("id", text(r, 40));
            value.set("title", text(r, 96));
            value.set("value", r.read_varint());
            "progress_received"
        }
        16 => {
            value.set("cue", text(r, 32));
            value.set("seconds_left", r.read_bits(8));
            value.set("runoff", r.read_bits(1) != 0);
            "vote_cue_received"
        }
        _ => {
            value.set("has_clock", r.read_bits(1) != 0);
            value.set("seconds_left", r.read_varint());
            value.set("running", r.read_bits(1) != 0);
            "clock_received"
        }
    };
    if r.exhausted {
        return;
    }
    value.set("ok", true);
    if kind == 17
        && let Some(mut clock) = obj(bridge, "clock_view")
    {
        let now = Time::singleton().get_ticks_msec() as f64 / 1000.;
        clock.call("adopt", &[value.to_variant(), now.to_variant()]);
    }
    bridge.emit_signal(signal, &[value.to_variant()]);
}

pub(super) fn receive(mut bridge: Obj, kind: i64, r: &mut Reader) -> bool {
    let Some(mut game) = obj(&bridge, "game") else {
        return true;
    };
    match kind {
        0 | 1 | 2 | 3 | 7 | 20 | 21 | 24 | 25 => {
            super::joins::event(&mut bridge, &mut game, kind, r)
        }
        4 | 5 => super::props::receive(&mut bridge, kind, r),
        6 => {
            let id = r.read_varint();
            let held = r.read_varint();
            r.read_bits(1);
            if !r.exhausted {
                let props = bridge.get("held_props");
                if held > 0 {
                    props.call("set", &[id.to_variant(), held.to_variant()]);
                } else {
                    props.call("erase", &[id.to_variant()]);
                }
            }
        }
        10 => {
            let id = r.read_varint();
            let notice = text(r, 256);
            if !r.exhausted {
                bridge.emit_signal("notice_received", &[id.to_variant(), notice.to_variant()]);
            }
        }
        11 => {
            let id = r.read_varint();
            let net_id = r.read_varint();
            r.read_bits(8);
            let seated = r.read_bits(1) != 0;
            if r.exhausted {
                return true;
            }
            let Some(mut player) = obj_from(&bridge, "_behaviours", id)
                .and_then(|behaviour| obj(&behaviour, "player"))
            else {
                return true;
            };
            if net_id == 0 {
                player.call("set_held", &[seated.to_variant()]);
            } else {
                let node = obj_from(&bridge, "_prop_nets", net_id)
                    .and_then(|behaviour| obj(&behaviour, "prop"));
                player.call("set_riding", &[seated.to_variant(), node.to_variant()]);
                bridge.emit_signal("seat_changed", &[id.to_variant(), seated.to_variant()]);
            }
        }
        12 => {
            let line = crate::gs_net::chat::read(&bridge, r);
            if !r.exhausted {
                bridge.emit_signal("chat_received", &[line.to_variant()]);
            }
        }
        13..=17 => row(&mut bridge, kind, r),
        19 => projectile(&bridge, &game, r),
        22 => {
            let pane = r.read_varint();
            if !r.exhausted {
                game.call("break_pane", &[pane.to_variant()]);
            }
        }
        23 => {
            let id = r.read_bits(4) * 1_000_000_000_000 + r.read_bits(32);
            let amount = r.read_float_range(0., 1000., 14);
            let point = pos(r);
            let flags = r.read_bits(2);
            if !r.exhausted {
                bridge.emit_signal(
                    "hit_received",
                    &[
                        id.to_variant(),
                        amount.to_variant(),
                        point.to_variant(),
                        (flags & 1 != 0).to_variant(),
                        (flags & 2 != 0).to_variant(),
                    ],
                );
            }
        }
        26..=28 => super::weapons::receive(kind, r, &game),
        29 => {
            let at = pos(r);
            let material = r.read_bits(3);
            if !r.exhausted {
                game.emit_signal("prop_shattered", &[at.to_variant(), material.to_variant()]);
            }
        }
        30 => super::joins::movement(&mut bridge, &mut game, r),
        _ => return false,
    }
    true
}

pub(super) fn obj_from(bridge: &Obj, field: &str, id: i64) -> Option<Obj> {
    bridge
        .get(field)
        .call("get", &[id.to_variant()])
        .try_to::<Obj>()
        .ok()
        .filter(Gd::is_instance_valid)
}

pub(super) fn net_id(bridge: &Obj, node: &Variant) -> i64 {
    let Ok(nets) = bridge.get("_prop_nets").try_to::<AnyDictionary>() else {
        return 0;
    };
    for (_, row) in nets.iter_shared() {
        if let Ok(net) = row.try_to::<Obj>()
            && net.get("prop") == *node
        {
            return obj(&net, "identity").map_or(0, |identity| whole(&identity, "net_id"));
        }
    }
    0
}

fn seat(bridge: Obj, id: i64, vehicle: i64, index: i64, seated: bool) {
    let mut w = Writer::new();
    w.write_varint(id);
    w.write_varint(vehicle);
    w.write_bits(index.clamp(0, 255), 8);
    w.write_bits(i64::from(seated), 1);
    broadcast(&bridge, 11, &PackedByteArray::from(w.bytes));
}

#[godot_api(secondary)]
impl GSSimPlaylotNet {
    #[func(gd_self)]
    fn send_chat(this: Gd<Self>, peer_id: i64, wire: VarDictionary) {
        let bridge = this.upcast::<Object>();
        let body = crate::gs_net::chat::write(&bridge, &wire);
        tell(&bridge, peer_id, 12, &body);
    }

    #[func(gd_self)]
    fn _on_projectile_launched(this: Gd<Self>, flying: Obj) {
        let Some(spawn) = obj(&flying, "spawn") else {
            return;
        };
        let body = launch(
            whole(&flying, "serial"),
            &spawn,
            &flying.get("owner_id"),
            flag(&flying, "sticks"),
        );
        broadcast(&this.upcast(), 19, &body);
    }

    #[func(gd_self)]
    fn _on_projectile_detonated(this: Gd<Self>, serial: i64, at: Vector3, radius: f64) {
        let bridge = this.upcast::<Object>();
        let Some(mut shots) = obj(&bridge, "game").and_then(|game| obj(&game, "projectiles"))
        else {
            return;
        };
        let told = shots.call("take_told", &[serial.to_variant()]);
        let fx = int(&told.call("get", &["fx".to_variant()]));
        let mut w = Writer::new();
        w.write_bits(1, 2);
        w.write_varint(serial);
        put(&mut w, at);
        w.write_float32(radius);
        w.write_bits(fx, 2);
        if fx > 0 {
            w.write_float32(
                told.call("get", &["seconds".to_variant()])
                    .try_to()
                    .unwrap_or_default(),
            );
        }
        broadcast(&bridge, 19, &PackedByteArray::from(w.bytes));
    }

    #[func(gd_self)]
    fn _on_flash_blinded(this: Gd<Self>, player_id: StringName, seconds: f64, strength: f64) {
        let bridge = this.upcast::<Object>();
        let mut w = Writer::new();
        w.write_bits(2, 2);
        w.write_float32(seconds);
        w.write_float_range(strength, 0., 1., 5);
        tell(
            &bridge,
            peer(&bridge, session(&player_id)),
            19,
            &PackedByteArray::from(w.bytes),
        );
    }

    #[func(gd_self)]
    fn _on_hit_landed(
        this: Gd<Self>,
        id: StringName,
        victim: i64,
        amount: f64,
        point: Vector3,
        killed: bool,
        headshot: bool,
    ) {
        let bridge = this.upcast::<Object>();
        let mut w = Writer::new();
        w.write_bits((victim / 1_000_000_000_000).clamp(0, 15), 4);
        w.write_bits(victim.rem_euclid(1_000_000_000_000) & 0xffff_ffff, 32);
        w.write_float_range(amount.clamp(0., 1000.), 0., 1000., 14);
        put(&mut w, point);
        w.write_bits(i64::from(killed) | i64::from(headshot) << 1, 2);
        tell(
            &bridge,
            peer(&bridge, session(&id)),
            23,
            &PackedByteArray::from(w.bytes),
        );
    }

    #[func(gd_self)]
    fn _on_pane_broken(this: Gd<Self>, index: i64, _at: Vector3, _material: StringName) {
        let mut w = Writer::new();
        w.write_varint(index.max(0));
        broadcast(&this.upcast(), 22, &PackedByteArray::from(w.bytes));
    }

    #[func(gd_self)]
    fn _on_shattered(this: Gd<Self>, at: Vector3, material: i64) {
        let mut w = Writer::new();
        put(&mut w, at);
        w.write_bits(material.clamp(0, 7), 3);
        broadcast(&this.upcast(), 29, &PackedByteArray::from(w.bytes));
    }

    #[func(gd_self)]
    fn _on_movement_changed(this: Gd<Self>) {
        let bridge = this.upcast::<Object>();
        let config = obj(&bridge, "game").and_then(|game| obj(&game, "config"));
        let mut w = Writer::new();
        for (field, default) in [
            ("move_speed", 7.0),
            ("jump_height", 1.15),
            ("move_gravity", 20.),
        ] {
            w.write_float32(
                config
                    .as_ref()
                    .map_or(default, |config| crate::game_frame::num(config, field)),
            );
        }
        broadcast(&bridge, 30, &PackedByteArray::from(w.bytes));
    }

    #[func(gd_self)]
    fn _on_held_changed(this: Gd<Self>, id: StringName, prop: Option<Obj>, held: bool) {
        let bridge = this.upcast::<Object>();
        let id = session(&id);
        let net = if held {
            prop.as_ref()
                .map_or(0, |prop| net_id(&bridge, &prop.get("node")))
        } else {
            0
        };
        let props = bridge.get("held_props");
        if net > 0 {
            props.call("set", &[id.to_variant(), net.to_variant()]);
        } else {
            props.call("erase", &[id.to_variant()]);
        }
        let mut w = Writer::new();
        w.write_varint(id);
        w.write_varint(net);
        w.write_bits(i64::from(prop.is_some_and(|prop| flag(&prop, "frozen"))), 1);
        broadcast(&bridge, 6, &PackedByteArray::from(w.bytes));
    }

    #[func(gd_self)]
    fn _on_pickup_changed(
        this: Gd<Self>,
        _holder_id: StringName,
        target_id: StringName,
        held: bool,
    ) {
        seat(this.upcast(), session(&target_id), 0, 0, held);
    }

    #[func(gd_self)]
    fn _on_ride_entered(this: Gd<Self>, vehicle: Obj, rider_id: StringName, seat: Obj) {
        Self::announce_seat(this, Some(vehicle), rider_id, seat, true);
    }
    #[func(gd_self)]
    fn _on_ride_exited(
        this: Gd<Self>,
        vehicle: Obj,
        rider_id: StringName,
        seat: Obj,
        _at: Vector3,
    ) {
        Self::announce_seat(this, Some(vehicle), rider_id, seat, false);
    }
    #[func(gd_self)]
    fn announce_seat(
        this: Gd<Self>,
        vehicle: Option<Obj>,
        rider_id: StringName,
        seat_def: Obj,
        seated: bool,
    ) {
        let Some(vehicle) = vehicle else { return };
        let bridge = this.upcast::<Object>();
        let index = obj(&vehicle, "def")
            .and_then(|def| def.get("seats").try_to::<AnyArray>().ok())
            .and_then(|seats| {
                seats
                    .iter_shared()
                    .position(|row| row.call("get", &["id".to_variant()]) == seat_def.get("id"))
            })
            .unwrap_or_default();
        seat(
            bridge.clone(),
            session(&rider_id),
            net_id(&bridge, &vehicle.get("node")),
            index as i64,
            seated,
        );
    }

    #[func(gd_self)]
    fn tell_notice(this: Gd<Self>, peer_id: i64, text: GString) {
        let bridge = this.upcast::<Object>();
        let id = int(&bridge
            .get("_player_of_peer")
            .call("get", &[peer_id.to_variant()]));
        let mut w = Writer::new();
        w.write_varint(id);
        write_text(&mut w, &text.to_string(), 256);
        tell(&bridge, peer_id, 10, &PackedByteArray::from(w.bytes));
    }

    #[func(gd_self)]
    fn broadcast_combat(
        this: Gd<Self>,
        player_id: i64,
        health: i64,
        armour: i64,
        attacker_id: i64,
        died: bool,
        #[opt(default=Variant::nil())] death: Variant,
    ) {
        let mut w = Writer::new();
        w.write_varint(player_id);
        w.write_bits(health.clamp(0, 255), 8);
        w.write_bits(armour.clamp(0, 255), 8);
        w.write_varint(attacker_id.max(0));
        w.write_bits(i64::from(died), 1);
        if died && let Ok(death) = death.try_to::<Obj>() {
            write_death(&mut w, &death);
        }
        broadcast(&this.upcast(), 13, &PackedByteArray::from(w.bytes));
    }

    #[func(gd_self)]
    fn broadcast_match(
        this: Gd<Self>,
        state: i64,
        seconds_left: f64,
        round_number: i64,
        label: GString,
    ) {
        let mut w = Writer::new();
        w.write_bits(state.clamp(0, 15), 4);
        w.write_bits((seconds_left as i64).clamp(0, 65535), 16);
        w.write_bits(round_number.clamp(0, 255), 8);
        write_text(&mut w, &label.to_string(), 48);
        broadcast(&this.upcast(), 14, &PackedByteArray::from(w.bytes));
    }

    #[func(gd_self)]
    fn broadcast_progress(
        this: Gd<Self>,
        player_id: i64,
        id: StringName,
        title: GString,
        value: i64,
    ) {
        let mut w = Writer::new();
        w.write_varint(player_id);
        write_text(&mut w, &id.to_string(), 40);
        write_text(&mut w, &title.to_string(), 96);
        w.write_varint(value.max(0));
        broadcast(&this.upcast(), 15, &PackedByteArray::from(w.bytes));
    }

    #[func(gd_self)]
    fn broadcast_vote_cue(this: Gd<Self>, cue: StringName, seconds_left: i64, runoff: bool) {
        let mut w = Writer::new();
        write_text(&mut w, &cue.to_string(), 32);
        w.write_bits(seconds_left.clamp(0, 255), 8);
        w.write_bits(i64::from(runoff), 1);
        broadcast(&this.upcast(), 16, &PackedByteArray::from(w.bytes));
    }

    #[func(gd_self)]
    fn broadcast_clock(this: Gd<Self>, state: VarDictionary) {
        broadcast(&this.upcast(), 17, &clock(&state));
    }
}
