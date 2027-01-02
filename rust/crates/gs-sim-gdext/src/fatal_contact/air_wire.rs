//! Weather snapshots late-join the current sky at its actual age. Disaster payloads are
//! bounded, object-free Godot dictionaries carried by the same reliable MORE envelope.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use crate::game_frame::{num, obj};
use crate::net_bits::stream::{GSSimNetReader, GSSimNetWriter, write_text};
use crate::net_glue::{at, flag, int, whole};
use crate::stock::Stock;
use godot::classes::{Node, Time};
use godot::global::{bytes_to_var, var_to_bytes};
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};
type Obj = Gd<Object>;
static AIR: Stock = Stock::new(
    "fc_air.gd",
    &["write", "adopt", "hour_now", "age", "snow_depth"],
);
static SIDE: Stock = Stock::new(
    "fc_net_air.gd",
    &["_tell", "_tell_disaster", "apply_weather", "apply_disaster"],
);
fn hour(air: &mut Obj) -> f64 {
    if AIR.own(air) & 4 != 0 {
        return air.call("hour_now", &[]).to();
    }
    let hour = num(air, "_hour");
    let cycle = num(air, "time_cycle_sec");
    if hour < 0. || cycle <= 0. {
        return hour;
    }
    let age = Time::singleton().get_ticks_msec() as i64 - whole(air, "_hour_at");
    (hour + age as f64 * 0.024 / cycle).rem_euclid(24.)
}
fn clock(air: &mut Obj) -> (f64, f64) {
    let Some(mut clock) = obj(air, "clock") else {
        return (0., 0.);
    };
    let hooks = AIR.own(air);
    #[cfg(feature = "weather")]
    if hooks & 24 == 0
        && let Ok(native) = clock.clone().try_cast::<crate::match_air::GSSimMatchAir>()
    {
        let clock = native.bind();
        return (clock.age(), clock.snow_depth());
    }
    let age = if hooks & 8 != 0 {
        air.call("age", &[])
    } else {
        clock.call("age", &[])
    };
    let depth = if hooks & 16 != 0 {
        air.call("snow_depth", &[])
    } else {
        clock.call("snow_depth", &[])
    };
    (age.to(), depth.to())
}
fn write(air: &mut Obj, writer: &mut Writer) {
    let told = air.get("_told");
    writer.write_bits(int(&at(&told, 0)), 32);
    write_text(writer, &at(&told, 1).stringify().to_string(), 1024);
    for i in 2..6 {
        writer.write_float32(at(&told, i).try_to_relaxed::<f64>().unwrap_or_default());
    }
    let (age, depth) = clock(air);
    for value in [
        age,
        depth,
        hour(air),
        num(air, "time_cycle_sec"),
        num(air, "light_level"),
    ] {
        writer.write_float32(value);
    }
}
fn adopt(air: &mut Obj, reader: &mut Reader) {
    let seed = reader.read_bits(32);
    let name = PackedByteArray::from(reader.read_bytes(32)).get_string_from_utf8();
    let [power, speed, dir, gust, age, depth, hour, cycle, level] =
        std::array::from_fn(|_| reader.read_float32());
    if reader.exhausted || obj(air, "clock").is_none() {
        return;
    }
    air.set("_hour", &hour.to_variant());
    air.set(
        "_hour_at",
        &(Time::singleton().get_ticks_msec() as i64).to_variant(),
    );
    air.set("time_cycle_sec", &cycle.to_variant());
    air.set("light_level", &level.to_variant());
    air.call(
        "_take",
        vslice![seed, StringName::from(&name), power, speed, dir, gust, age],
    );
    if let Some(mut clock) = obj(air, "clock") {
        clock.set(
            "depth_at_start",
            &(depth - num(air, "_rate") * age / 180.).to_variant(),
        );
    }
    air.emit_signal("changed", &[]);
}
fn sky(bridge: &Obj) -> Option<Obj> {
    obj(bridge, "game").and_then(|game| obj(&game, "air"))
}
fn send(side: &mut Obj, peer: i64) {
    let Some(mut bridge) = obj(side, "bridge") else {
        return;
    };
    let Some(mut air) = sky(&bridge) else { return };
    let mut writer = Writer::new();
    writer.write_varint(5);
    if AIR.own(&air) & 1 != 0 {
        let mut stream = GSSimNetWriter::new_gd();
        stream.bind_mut().bits = writer;
        air.call("write", vslice![stream]);
        writer = std::mem::take(&mut stream.bind_mut().bits);
    } else {
        write(&mut air, &mut writer);
    }
    crate::fatal_contact::send::event(&mut bridge, peer, 31, PackedByteArray::from(writer.bytes));
}
fn tell(side: &mut Obj, peer: i64) {
    if SIDE.own(side) & 1 != 0 {
        side.call("_tell", &[peer.to_variant()]);
    } else {
        send(side, peer);
    }
}
fn disaster(side: &Obj, peer: i64, message: VarDictionary) {
    let Some(mut bridge) = obj(side, "bridge") else {
        return;
    };
    let mut writer = Writer::new();
    writer.write_varint(6);
    writer.write_bytes(var_to_bytes(&message.to_variant()).as_slice());
    crate::fatal_contact::send::event(&mut bridge, peer, 31, PackedByteArray::from(writer.bytes));
}
fn apply(side: &Obj, mut reader: Gd<GSSimNetReader>, code: i64) {
    let Some(mut game) = obj(side, "bridge").and_then(|bridge| obj(&bridge, "game")) else {
        return;
    };
    let Some(mut air) = game
        .call("make_air", &[false.to_variant()])
        .try_to::<Obj>()
        .ok()
    else {
        return;
    };
    if code == 5 {
        if AIR.own(&air) & 2 != 0 {
            air.call("adopt", vslice![reader]);
        } else {
            reader.bind_mut().cursor(|r| adopt(&mut air, r));
        }
        return;
    }
    let data = reader
        .bind_mut()
        .cursor(|r| PackedByteArray::from(r.read_bytes(4096)));
    if reader.bind().exhausted {
        return;
    }
    let msg = bytes_to_var(&data);
    if msg.try_to::<VarDictionary>().is_ok()
        // The script makes the node once, for the first disaster packet.
        && (obj(&air, "disasters").is_some() || air.call("need_disasters", &[]).booleanize())
        && let Some(mut manager) = obj(&air, "disasters").and_then(|d| obj(&d, "manager"))
    {
        manager.call("receive", &[msg]);
    }
}
pub(crate) fn receive(bridge: &mut Obj, code: i64, reader: Gd<GSSimNetReader>) {
    if !obj(bridge, "net").is_some_and(|net| !flag(&net, "is_server"))
        || obj(bridge, "game").is_none()
    {
        return;
    }
    let Some(mut side) =
        obj(bridge, "_air_net").or_else(|| bridge.call("air_net", &[]).try_to().ok())
    else {
        return;
    };
    let (method, bit) = if code == 5 {
        ("apply_weather", 4)
    } else {
        ("apply_disaster", 8)
    };
    if !SIDE.extends(&side) || SIDE.own(&side) & bit != 0 {
        side.call(method, vslice![reader]);
    } else {
        apply(&side, reader, code);
    }
}
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimFcWeatherNode {
    base: Base<Node>,
}
#[godot_api]
impl GSSimFcWeatherNode {
    #[func(gd_self)]
    fn write(this: Gd<Self>, mut w: Gd<GSSimNetWriter>) {
        write(&mut this.upcast(), &mut w.bind_mut().bits);
    }
    #[func(gd_self)]
    fn adopt(this: Gd<Self>, mut reader: Gd<GSSimNetReader>) {
        reader.bind_mut().cursor(|r| adopt(&mut this.upcast(), r));
    }
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimFcAirWire {}
#[godot_api]
impl GSSimFcAirWire {
    #[func(gd_self)]
    fn watch(this: Gd<Self>) {
        let mut side = this.upcast::<Object>();
        if flag(&side, "_hooked") {
            return;
        }
        let Some(mut air) = obj(&side, "bridge").and_then(|bridge| sky(&bridge)) else {
            return;
        };
        side.set("_hooked", &true.to_variant());
        air.connect(
            "changed",
            &Callable::from_object_method(&side, "_tell").bind(vslice![0i64]),
        );
        air.connect(
            "disaster_said",
            &Callable::from_object_method(&side, "_disaster_said").bind(vslice![0i64]),
        );
        tell(&mut side, 0);
    }
    #[func(gd_self)]
    fn signon(this: Gd<Self>, peer_id: i64) {
        let mut side = this.upcast::<Object>();
        let Some(air) = obj(&side, "bridge").and_then(|bridge| sky(&bridge)) else {
            return;
        };
        tell(&mut side, peer_id);
        if let Some(mut manager) = obj(&air, "disasters").and_then(|d| obj(&d, "manager")) {
            let receive =
                Callable::from_object_method(&side, "_disaster_said").bind(vslice![peer_id]);
            manager.call("send_snapshot", &[receive.to_variant()]);
        }
    }
    #[func(gd_self)]
    fn _tell(this: Gd<Self>, peer_id: i64) {
        send(&mut this.upcast(), peer_id);
    }
    #[func(gd_self)]
    fn _tell_disaster(this: Gd<Self>, peer_id: i64, msg: VarDictionary) {
        disaster(&this.upcast(), peer_id, msg);
    }
    #[func(gd_self)]
    fn _disaster_said(this: Gd<Self>, msg: VarDictionary, peer: i64) {
        let mut side = this.upcast::<Object>();
        if SIDE.own(&side) & 2 != 0 {
            side.call("_tell_disaster", vslice![peer, msg]);
        } else {
            disaster(&side, peer, msg);
        }
    }
    #[func(gd_self)]
    fn apply_weather(this: Gd<Self>, reader: Gd<GSSimNetReader>) {
        apply(&this.upcast(), reader, 5);
    }
    #[func(gd_self)]
    fn apply_disaster(this: Gd<Self>, reader: Gd<GSSimNetReader>) {
        apply(&this.upcast(), reader, 6);
    }
}
