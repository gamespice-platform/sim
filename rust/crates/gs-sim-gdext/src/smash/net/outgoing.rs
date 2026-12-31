//! Reliable world effects, private hits and views.
use super::{BRIDGE, Obj};
use crate::{
    copter::GSSimCopter,
    game_frame::obj,
    gs_net::{game_io as io, match_link::Channel},
    net_bits::stream::write_text,
};
use godot::builtin::AnyDictionary;
use godot::prelude::*;
use gs_sim_snapshot::Writer;

static CHANNEL: Channel = Channel {
    event: "_event_type",
    request: "_request_type",
    event_name: "sc.event",
    request_name: "sc.request",
    request_bits: 4,
};
pub(super) fn send(bridge: &mut Obj, kind: i64, body: PackedByteArray) {
    if BRIDGE.own(bridge) & 48 != 0 {
        bridge.call("_broadcast", vslice![kind, body]);
    } else {
        CHANNEL.broadcast(bridge, kind, &body)
    }
}

fn private(mut bridge: Obj, peer: i64, kind: i64, w: Writer) {
    if peer <= 0 {
        return;
    }
    let body = PackedByteArray::from(w.bytes);
    if BRIDGE.own(&bridge) & 32 != 0 {
        bridge.call("_tell", vslice![peer, kind, body]);
    } else {
        CHANNEL.tell(&bridge, peer, kind, &body)
    }
}

fn peer(bridge: &Obj, id: i64) -> i64 {
    bridge
        .get("_peer_of_player")
        .to::<AnyDictionary>()
        .get(id)
        .map_or(0, |v| v.to())
}

fn round(mut bridge: Obj, number: i64, began: bool, winner: i64) {
    let mut w = Writer::new();
    w.write_varint(number);
    w.write_bits(i64::from(began), 1);
    w.write_varint(winner.max(0));
    send(&mut bridge, 10, PackedByteArray::from(w.bytes));
}

#[godot_api(secondary)]
impl GSSimCopter {
    #[func(gd_self)]
    fn connect_world(this: Gd<Self>, bridge: Obj) {
        let Some(mut game) = obj(&bridge, "game") else {
            return;
        };
        let bound = varray![&bridge];
        for (signal, method) in [
            ("round_began", "round_began"),
            ("round_over", "round_over"),
            ("phase_changed", "phase_changed"),
            ("special_changed", "special_changed"),
            ("player_died", "player_died"),
            ("hit_landed", "hit_landed"),
            ("platform_collapsed", "collapsed"),
            ("platform_struck", "struck"),
            ("blast", "blast"),
            ("shattered", "shatter"),
        ] {
            game.connect(signal, &this.callable(method).bindv(&bound));
        }
        if let Some(mut ride) = obj(&game, "ride") {
            ride.connect("entered", &this.callable("entered").bindv(&bound));
            ride.connect("exited", &this.callable("exited").bindv(&bound));
        }
        super::bodies::connect(&this, &bridge, &game);
        if let Some(mut host) = obj(&game, "spectate") {
            host.connect("view_changed", &this.callable("view_changed").bindv(&bound));
        }
    }
    #[func]
    fn entered(&self, vehicle: Obj, id: StringName, _seat: Obj, mut bridge: Obj) {
        if let Some(w) = io::seat(&bridge, &vehicle, &id, true) {
            send(&mut bridge, 8, PackedByteArray::from(w.bytes))
        }
    }
    #[func]
    fn exited(&self, vehicle: Obj, id: StringName, _seat: Obj, _at: Vector3, mut bridge: Obj) {
        if let Some(w) = io::seat(&bridge, &vehicle, &id, false) {
            send(&mut bridge, 8, PackedByteArray::from(w.bytes))
        }
    }
    #[func]
    fn round_began(&self, number: i64, _layout: StringName, bridge: Obj) {
        round(bridge, number, true, 0)
    }
    #[func]
    fn round_over(&self, number: i64, winner: i64, bridge: Obj) {
        round(bridge, number, false, winner)
    }
    #[func]
    fn phase_changed(&self, phase: i64, mut bridge: Obj) {
        let mut w = Writer::new();
        w.write_bits(phase.clamp(0, 3), 2);
        send(&mut bridge, 11, PackedByteArray::from(w.bytes));
    }
    #[func]
    fn special_changed(&self, id: StringName, starting: bool, blurb: GString, mut bridge: Obj) {
        let mut w = Writer::new();
        write_text(&mut w, &id.to_string(), 64);
        w.write_bits(i64::from(starting), 1);
        write_text(&mut w, &blurb.to_string(), 256);
        send(&mut bridge, 12, PackedByteArray::from(w.bytes));
    }
    #[func]
    fn player_died(
        &self,
        id: StringName,
        by: StringName,
        why: StringName,
        weapon: StringName,
        mut bridge: Obj,
    ) {
        let mut w = Writer::new();
        w.write_varint(io::id(&GString::from(&id)));
        w.write_varint(io::id(&GString::from(&by)));
        write_text(&mut w, &why.to_string(), 64);
        write_text(&mut w, &weapon.to_string(), 64);
        if let Some(death) = io::death(&bridge, &id) {
            crate::gs_net::death::write_death(&mut w, &death);
        }
        send(&mut bridge, 13, PackedByteArray::from(w.bytes));
    }
    #[func]
    fn blast(&self, at: Vector3, radius: f64, mut bridge: Obj) {
        let mut w = Writer::new();
        w.write_vec3_range([at.x, at.y, at.z], -256., 256., 24);
        w.write_float_range(radius, 0., 64., 12);
        send(&mut bridge, 14, PackedByteArray::from(w.bytes));
    }
    #[func]
    fn collapsed(&self, index: i64, why: StringName, mut bridge: Obj) {
        let mut w = Writer::new();
        w.write_bits(index.clamp(0, 255), 8);
        write_text(&mut w, &why.to_string(), 64);
        send(&mut bridge, 15, PackedByteArray::from(w.bytes));
    }
    #[func]
    fn announce_armed(&self, mut bridge: Obj, id: StringName, weapon: StringName) {
        let mut w = Writer::new();
        w.write_varint(io::id(&GString::from(&id)));
        write_text(&mut w, &weapon.to_string(), 64);
        send(&mut bridge, 16, PackedByteArray::from(w.bytes));
    }
    #[func]
    fn view_changed(&self, key: GString, bridge: Obj) {
        let id = io::id(&key);
        let peer = peer(&bridge, id);
        if peer <= 0
            || !bridge
                .get("_ready_peers")
                .to::<AnyDictionary>()
                .contains_key(peer)
        {
            return;
        }
        let Some(manager) = obj(&bridge, "game")
            .and_then(|g| obj(&g, "spectate"))
            .and_then(|s| obj(&s, "manager"))
        else {
            return;
        };
        let Some(view) = manager
            .get("_views")
            .to::<AnyDictionary>()
            .get(&key)
            .and_then(|v| v.try_to::<Obj>().ok())
        else {
            return;
        };
        let mut w = Writer::new();
        w.write_varint(id);
        w.write_bits(view.get("mode").to::<i64>().clamp(0, 7), 3);
        for field in ["target", "killer"] {
            w.write_varint(io::id(&view.get(field).stringify()).max(0));
        }
        let at = view.get("death_position").to::<Vector3>();
        w.write_vec3_range([at.x, at.y, at.z], -256., 256., 24);
        private(bridge, peer, 19, w);
    }
    #[func]
    fn struck(&self, _index: i64, at: Vector3, impulse: f64, outcome: i64, mut bridge: Obj) {
        if outcome == 0 {
            return;
        }
        let mut w = Writer::new();
        w.write_vec3_range([at.x, at.y, at.z], -256., 256., 24);
        w.write_bits(outcome.clamp(0, 3), 2);
        w.write_float_range(impulse.clamp(0., 40000.), 0., 40000., 12);
        send(&mut bridge, 20, PackedByteArray::from(w.bytes));
    }
    #[func]
    fn hit_landed(&self, id: StringName, at: Vector3, killed: bool, headshot: bool, bridge: Obj) {
        let peer = peer(&bridge, io::id(&GString::from(&id)));
        let mut w = Writer::new();
        for axis in [at.x, at.y, at.z] {
            w.write_float32(f64::from(axis));
        }
        w.write_bits(i64::from(killed), 1);
        w.write_bits(i64::from(headshot), 1);
        private(bridge, peer, 21, w);
    }
    #[func]
    fn shatter(&self, at: Vector3, material: i64, mut bridge: Obj) {
        let mut w = Writer::new();
        w.write_vec3_range([at.x, at.y, at.z], -256., 256., 24);
        w.write_bits(material.clamp(0, 7), 3);
        send(&mut bridge, 23, PackedByteArray::from(w.bytes));
    }
}
