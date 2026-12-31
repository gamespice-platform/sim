//! The bridge owns the wire. Drive and walking are byte-aligned records
//! following the acknowledgement, just as the DD decoder expects.
use super::game::dict;
use super::tick::GSSimDeliveryTick;
use crate::game_frame::{float, num, obj};
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::prelude::*;
use gs_sim_snapshot::Writer;
type Obj = Gd<Object>;

static BRIDGE: Stock = Stock::new(
    "dd_net_bridge.gd",
    &[
        "server_tick",
        "client_tick",
        "_send_trip",
        "trip_view_of",
        "peer_of",
    ],
);

fn trip_view(bridge: &mut Obj, key: &Variant) -> VarDictionary {
    let Some(game) = obj(bridge, "game") else {
        return vdict! {"on_road"=>false};
    };
    let Some(driver) = dict(&game, "drivers")
        .get(key)
        .and_then(|v| v.try_to::<Obj>().ok())
    else {
        return vdict! {"on_road"=>false};
    };
    let Some(trip) = obj(&driver, "trip") else {
        return vdict! {"on_road"=>false};
    };
    let mut out = super::frame::trip_facts_of(&game, &driver);
    out.set("on_road", !out.is_empty());
    out.set("falls", trip.get("falls"));
    out.set("paid", trip.get("paid"));
    out.set("solo", driver.get("solo"));
    out
}

fn send_trip(bridge: &mut Obj, key: &Variant) {
    if BRIDGE.own(bridge) & 4 != 0 {
        bridge.call("_send_trip", std::slice::from_ref(key));
        return;
    }
    let peer = if BRIDGE.own(bridge) & 16 != 0 {
        bridge
            .call("peer_of", std::slice::from_ref(key))
            .to::<i64>()
    } else {
        dict(bridge, "_peer_of_key")
            .get(key)
            .map_or(0, |v| v.to::<i64>())
    };
    if peer <= 0 || !dict(bridge, "_ready_peers").contains_key(peer) {
        return;
    }
    let view = if BRIDGE.own(bridge) & 8 != 0 {
        bridge.call("trip_view_of", std::slice::from_ref(key))
    } else {
        trip_view(bridge, key).to_variant()
    };
    bridge.call("_tell", vslice![peer, 3_i64, view]);
}

fn duration(net: &Obj) -> f64 {
    obj(net, "clock").map_or(1. / 60., |clock| {
        crate::net_clock_frame::tick_duration(&clock)
    })
}

pub(crate) fn server_tick(bridge: &mut Obj, tick: i64) {
    if !BRIDGE.extends(bridge) || BRIDGE.own(bridge) & 1 != 0 {
        bridge.call("server_tick", vslice![tick]);
        return;
    }
    bridge.set("_tick", &tick.to_variant());
    let Some(mut game) = obj(bridge, "game") else {
        return;
    };
    let net = obj(bridge, "net");
    super::game::step(&mut game, net.as_ref().map_or(1. / 60., duration));
    if let Some(net) = net {
        let mirror = crate::body_mirror::GSSimBodyMirror::new_gd();
        mirror.bind().pull_all(dict(bridge, "_entities"));
        if let Ok(toys) = bridge.get("_toy_nets").try_to::<AnyArray>() {
            mirror.bind().pull_list(toys);
        }
        crate::net_frame::server_tick(net, tick);
    }
    if tick % 10 == 0
        && let Ok(native) = game.get("_native_tick").try_to::<Gd<GSSimDeliveryTick>>()
    {
        let due = native
            .bind()
            .trips_due(dict(&game, "drivers"), dict(bridge, "_peer_of_key"));
        for key in due.iter_shared() {
            send_trip(bridge, &key);
        }
    }
}

fn drive(cmd: &Obj) -> PackedByteArray {
    let mut out = Writer::new();
    for name in ["throttle", "steer"] {
        out.write_bits((num(cmd, name).clamp(-1., 1.) * 127.).round() as i64, 8);
    }
    out.write_bits((num(cmd, "brake").clamp(0., 1.) * 255.).round() as i64, 8);
    out.write_bits(i64::from(cmd.get("handbrake").booleanize()), 1);
    PackedByteArray::from(out.bytes.as_slice())
}

fn walk(report: &AnyArray) -> PackedByteArray {
    let mut out = Writer::new();
    let walking = report.len() == 2;
    out.write_bits(i64::from(walking), 1);
    if walking {
        let at = report.at(0).to::<Vector3>();
        for component in [at.x, at.y, at.z] {
            out.write_float32(f64::from(component));
        }
        out.write_angle(float(&report.at(1)).to_degrees(), 10);
    }
    PackedByteArray::from(out.bytes.as_slice())
}

pub(crate) fn client_tick(bridge: &mut Obj, tick: i64, command: Option<Obj>) {
    if !BRIDGE.extends(bridge) || BRIDGE.own(bridge) & 2 != 0 {
        bridge.call("client_tick", vslice![tick, command]);
        return;
    }
    let (Some(mut net), Some(mut game)) = (obj(bridge, "net"), obj(bridge, "game")) else {
        return;
    };
    if net.get("is_server").booleanize() {
        return;
    }
    bridge.set("_tick", &tick.to_variant());
    game.set("tick", &tick.to_variant());
    crate::net_frame::predict_tick(&mut net, tick, &Variant::nil());
    super::game::step(&mut game, duration(&net));
    let (Some(mut link), Some(cmd)) = (obj(bridge, "link"), command) else {
        return;
    };
    if bridge.get("local_key").stringify().is_empty() {
        return;
    }
    let mut payload = crate::gs_net::input_path::encode_ack(&net);
    payload.extend_array(&drive(&cmd));
    if let Ok(report) = bridge.get("walk_report").try_to::<AnyArray>() {
        payload.extend_array(&walk(&report));
    }
    crate::gs_net::game_link::send(
        &mut link,
        crate::gs_net::game_link::Route::Input,
        1,
        payload,
    );
}

#[godot_api]
impl GSSimDeliveryTick {
    #[func]
    fn send_trip(mut bridge: Obj, key: StringName) {
        send_trip(&mut bridge, &key.to_variant());
    }
    #[func]
    fn trip_view(mut bridge: Obj, key: StringName) -> VarDictionary {
        trip_view(&mut bridge, &key.to_variant())
    }

    #[func]
    fn server_tick(mut bridge: Obj, tick: i64) {
        server_tick(&mut bridge, tick);
    }
    #[func]
    fn client_tick(mut bridge: Obj, tick: i64, command: Option<Obj>) {
        client_tick(&mut bridge, tick, command);
    }
    #[func]
    fn write_drive(command: Obj) -> PackedByteArray {
        drive(&command)
    }
}
