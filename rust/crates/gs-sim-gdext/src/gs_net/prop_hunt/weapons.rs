//! Prop Hunt's drop packets include a named weapon and a 512 metre pose.
use super::{Obj, broadcast, events::session, obj};
use crate::net_bits::stream::{GSSimNetReader, write_text};
use crate::net_glue::int;
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};

const DROP: i64 = 20;
const SETTLED: i64 = 21;
const GONE: i64 = 22;
const LOST: i64 = 23;
fn pose(r: &mut Reader) -> Transform3D {
    let [x, y, z] = r.read_vec3_range(-512., 512., 20);
    let [a, b, c, d] = r.read_quaternion(9);
    Transform3D::new(
        Basis::from_quaternion(Quaternion::new(a, b, c, d)),
        Vector3::new(x, y, z),
    )
}
fn put(w: &mut Writer, at: Transform3D) {
    let p = at.origin;
    w.write_vec3_range([p.x, p.y, p.z], -512., 512., 20);
    let q = at.basis.get_rotation_quaternion();
    w.write_quaternion([q.x, q.y, q.z, q.w], 9);
}
fn body(
    state: &VarDictionary,
    id: i64,
    at: Transform3D,
    velocity: Vector3,
    seconds: f64,
    rest: bool,
) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_varint(id);
    write_text(&mut w, &state.get("id").unwrap_or_default().to_string(), 64);
    for field in ["magazine", "reserve"] {
        w.write_varint(int(&state.get(field).unwrap_or_default()).max(0));
    }
    put(&mut w, at);
    w.write_vec3_range([velocity.x, velocity.y, velocity.z], -64., 64., 12);
    w.write_varint(seconds.max(0.).ceil() as i64);
    w.write_bits(i64::from(rest), 1);
    PackedByteArray::from(w.bytes)
}
fn send(wire: &Obj, kind: i64, bytes: PackedByteArray) {
    if let Some(bridge) = obj(wire, "_bridge") {
        broadcast(&bridge, kind, &bytes);
    }
}
pub(super) fn receive(wire: &mut Obj, kind: i64, r: &mut Reader, layer: Option<Obj>) {
    let id = r.read_varint();
    if kind == LOST {
        let weapon =
            StringName::from(&PackedByteArray::from(r.read_bytes(64)).get_string_from_utf8());
        if !r.exhausted {
            wire.emit_signal("lost_received", &vslice![id, weapon]);
        }
        return;
    }
    let Some(mut drops) = layer.and_then(|layer| obj(&layer, "drops")) else {
        return;
    };
    match kind {
        DROP => {
            let name =
                StringName::from(&PackedByteArray::from(r.read_bytes(64)).get_string_from_utf8());
            let state = vdict! {"id"=>name,"magazine"=>r.read_varint(),"reserve"=>r.read_varint()};
            let at = pose(r);
            let [x, y, z] = r.read_vec3_range(-64., 64., 12);
            let seconds = r.read_varint() as f64;
            let rest = r.read_bits(1) != 0;
            if !r.exhausted {
                crate::gs_net::drop_mirror::dropped(
                    &mut drops,
                    id,
                    state,
                    at,
                    Vector3::new(x, y, z),
                    seconds,
                    rest,
                );
            }
        }
        SETTLED => {
            let at = pose(r);
            if !r.exhausted {
                crate::gs_net::drop_mirror::settled(&mut drops, id, at);
            }
        }
        GONE => {
            if !r.exhausted {
                crate::gs_net::drop_mirror::removed(&mut drops, id);
            }
        }
        _ => {}
    }
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimPhWeaponNet {}
pub(super) fn watch(mut weapon: Obj, layer: Option<Obj>) {
    static WATCH: crate::stock::Stock = crate::stock::Stock::new("ph_weapon_net.gd", &["watch"]);
    if WATCH.own(&weapon) != 0 {
        weapon.call("watch", vslice![layer]);
        return;
    }
    let drops = layer.as_ref().and_then(|layer| obj(layer, "drops"));
    if weapon.get("_watched") == drops.to_variant() {
        return;
    }
    weapon.set("_watched", &drops.to_variant());
    let (Some(mut layer), Some(mut drops)) = (layer, drops) else {
        return;
    };
    for (signal, method) in [
        ("dropped", "_on_dropped"),
        ("settled", "_on_settled"),
        ("removed", "_on_removed"),
    ] {
        drops.connect(signal, &Callable::from_object_method(&weapon, method));
    }
    for (signal, method) in [("lost", "_on_lost"), ("picked", "_on_picked")] {
        layer.connect(signal, &Callable::from_object_method(&weapon, method));
    }
}

pub(super) fn snapshot(host: &Obj, peer: i64, layer: Option<Obj>) {
    let Some(mut drops) = layer.and_then(|layer| obj(&layer, "drops")) else {
        return;
    };
    let Some(bridge) = obj(host, "_bridge") else {
        return;
    };
    static DROPS: crate::stock::Stock =
        crate::stock::Stock::new("gs_weapon_drops.gd", &["snapshot"]);
    let rows = if DROPS.extends(&drops) && DROPS.own(&drops) == 0 {
        crate::weapon_ticks::mirror::snapshot(&mut drops)
    } else {
        drops.call("snapshot", &[]).to::<Array<VarDictionary>>()
    };
    for row in rows.iter_shared() {
        super::tell(
            &bridge,
            peer,
            DROP,
            &body(
                &row.at("state").to(),
                row.at("id").to(),
                row.at("at").to(),
                Vector3::ZERO,
                row.at("life").to(),
                row.at("rest").booleanize(),
            ),
        );
    }
}
#[godot_api]
impl GSSimPhWeaponNet {
    #[func(gd_self)]
    fn watch(this: Gd<Self>, layer: Option<Obj>) {
        watch(this.upcast(), layer)
    }
    #[func(gd_self)]
    fn send_snapshot(this: Gd<Self>, peer_id: i64, layer: Option<Obj>) {
        snapshot(&this.upcast(), peer_id, layer)
    }

    #[func(gd_self)]
    fn apply(
        this: Gd<Self>,
        kind: i64,
        mut reader: Gd<GSSimNetReader>,
        layer: Option<Obj>,
    ) -> bool {
        if !(DROP..=LOST).contains(&kind) {
            return false;
        }
        reader
            .bind_mut()
            .cursor(|r| receive(&mut this.upcast(), kind, r, layer));
        true
    }
    #[func(gd_self)]
    fn _on_dropped(
        this: Gd<Self>,
        id: i64,
        state: VarDictionary,
        at: Transform3D,
        velocity: Vector3,
        _owner: i64,
    ) {
        let wire = this.upcast::<Object>();
        let seconds = obj(&wire, "_watched")
            .and_then(|drops| obj(&drops, "rules"))
            .map_or(0., |rules| crate::game_frame::num(&rules, "lifetime"));
        send(&wire, DROP, body(&state, id, at, velocity, seconds, false));
    }
    #[func(gd_self)]
    fn _on_settled(this: Gd<Self>, id: i64, at: Transform3D) {
        let mut w = Writer::new();
        w.write_varint(id);
        put(&mut w, at);
        send(&this.upcast(), SETTLED, PackedByteArray::from(w.bytes));
    }
    #[func(gd_self)]
    fn _on_removed(this: Gd<Self>, id: i64, _taker: i64) {
        let mut w = Writer::new();
        w.write_varint(id);
        send(&this.upcast(), GONE, PackedByteArray::from(w.bytes));
    }
    #[func(gd_self)]
    fn _on_lost(this: Gd<Self>, player_id: StringName, weapon_id: StringName) {
        let mut w = Writer::new();
        w.write_varint(session(&player_id));
        write_text(&mut w, &weapon_id.to_string(), 64);
        send(&this.upcast(), LOST, PackedByteArray::from(w.bytes));
    }
    #[func(gd_self)]
    fn _on_picked(this: Gd<Self>, player_id: StringName, weapon_id: StringName) {
        let mut w = Writer::new();
        w.write_varint(session(&player_id));
        write_text(&mut w, &weapon_id.to_string(), 64);
        send(&this.upcast(), 9, PackedByteArray::from(w.bytes));
    }
    #[func]
    fn _drop_body(
        &self,
        state: VarDictionary,
        id: i64,
        at: Transform3D,
        velocity: Vector3,
        seconds: f64,
        rest: bool,
    ) -> PackedByteArray {
        body(&state, id, at, velocity, seconds, rest)
    }
}
