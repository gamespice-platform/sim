//! The bowl's reliable signals. Bind at setup so a tick never calls through a GDScript handler.
use super::{BRIDGE, CHANNEL, GSSimBusesNet, clock, events::NOISES};
use crate::{game_frame::obj, gs_net::game_io as io};
use godot::builtin::AnyDictionary;
use godot::prelude::*;
use gs_sim_snapshot::Writer;
type Obj = Gd<Object>;

fn send(mut bridge: Obj, kind: i64, writer: Writer) {
    let body = PackedByteArray::from(writer.bytes);
    if BRIDGE.own(&bridge) & 24 != 0 {
        bridge.call("_broadcast", vslice![kind, body]);
    } else {
        CHANNEL.broadcast(&bridge, kind, &body);
    }
}

fn round(mut bridge: Obj, number: i64, began: bool, winner: i64) {
    if !began && let Some(mut game) = obj(&bridge, "game") {
        let body = if BRIDGE.own(&bridge) & 4 == 0 {
            clock(&mut game)
        } else {
            bridge.call("_clock_bytes", &[]).to()
        };
        if BRIDGE.own(&bridge) & 24 != 0 {
            bridge.call("_broadcast", vslice![7i64, body]);
        } else {
            CHANNEL.broadcast(&bridge, 7, &body);
        }
    }
    let mut w = Writer::new();
    w.write_varint(number);
    w.write_bits(i64::from(began), 1);
    w.write_bits(winner.clamp(0, 3), 2);
    send(bridge, 8, w);
}

#[godot_api(secondary)]
impl GSSimBusesNet {
    #[func(gd_self)]
    fn connect_world(this: Gd<Self>, bridge: Obj) {
        let Some(mut game) = obj(&bridge, "game") else {
            return;
        };
        let bound = varray![&bridge];
        for (signal, method) in [
            ("round_began", "round_began"),
            ("round_over", "round_over"),
            ("sides_swapped", "sides_swapped"),
            ("player_died", "player_died"),
            ("barrel_exploded", "blast"),
            ("noise", "noise"),
        ] {
            game.connect(signal, &this.callable(method).bindv(&bound));
        }
        if let Some(mut ride) = obj(&game, "ride") {
            ride.connect("entered", &this.callable("entered").bindv(&bound));
            ride.connect("exited", &this.callable("exited").bindv(&bound));
        }
    }
    #[func]
    fn entered(&self, vehicle: Obj, id: StringName, _seat: Obj, bridge: Obj) {
        if let Some(w) = io::seat(&bridge, &vehicle, &id, true) {
            send(bridge, 6, w)
        }
    }
    #[func]
    fn exited(&self, vehicle: Obj, id: StringName, _seat: Obj, _at: Vector3, bridge: Obj) {
        if let Some(w) = io::seat(&bridge, &vehicle, &id, false) {
            send(bridge, 6, w)
        }
    }
    #[func]
    fn round_began(&self, number: i64, bridge: Obj) {
        round(bridge, number, true, 0)
    }
    #[func]
    fn round_over(&self, number: i64, winner: i64, bridge: Obj) {
        round(bridge, number, false, winner)
    }
    #[func]
    fn sides_swapped(&self, _number: i64, bridge: Obj) {
        let Some(game) = obj(&bridge, "game") else {
            return;
        };
        for (id, side) in game.get("sides").to::<AnyDictionary>().iter_shared() {
            let mut w = Writer::new();
            w.write_varint(io::id(&id.stringify()));
            w.write_bits(side.to::<i64>().clamp(0, 3), 2);
            send(bridge.clone(), 3, w);
        }
    }
    #[func]
    fn player_died(&self, id: StringName, by: StringName, bridge: Obj) {
        let mut w = Writer::new();
        w.write_varint(io::id(&GString::from(&id)));
        w.write_varint(io::id(&GString::from(&by)));
        if let Some(death) = io::death(&bridge, &id) {
            crate::gs_net::death::write_death(&mut w, &death);
        }
        send(bridge, 9, w);
    }
    #[func]
    fn blast(&self, at: Vector3, radius: f64, bridge: Obj) {
        let mut w = Writer::new();
        w.write_vec3_range([at.x, at.y, at.z], -256., 256., 24);
        w.write_float_range(radius, 0., 64., 12);
        send(bridge, 10, w);
    }
    #[func]
    fn noise(&self, id: StringName, at: Vector3, bridge: Obj) {
        let Some(index) = NOISES.iter().position(|name| id == *name) else {
            return;
        };
        let mut w = Writer::new();
        w.write_bits(index as i64, 5);
        w.write_vec3_range([at.x, at.y, at.z], -256., 256., 24);
        send(bridge, 13, w);
    }
}
