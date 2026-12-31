//! Wipeout's drop packets include a named weapon and a 512 metre pose.
use super::{Obj, broadcast, child as obj, events::id as session, tell};
use crate::net_bits::stream::{GSSimNetReader, write_text};
use crate::net_glue::int;
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};

const DROP: i64 = 23;
const SETTLED: i64 = 24;
const GONE: i64 = 25;
const LOST: i64 = 26;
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
    if let Some(mut bridge) = obj(wire, "_bridge") {
        broadcast(&mut bridge, kind, bytes);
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
            let state = vdict! {"id"=>&name,"magazine"=>r.read_varint(),"reserve"=>r.read_varint()};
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
pub struct GSSimWoWeaponNet {}
#[godot_api]
impl GSSimWoWeaponNet {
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
        if let Some(mut bridge) = obj(&this.upcast(), "_bridge") {
            super::events::armed(&mut bridge, player_id, weapon_id)
        }
    }
    #[func(gd_self)]
    fn send_snapshot(this: Gd<Self>, peer_id: i64, layer: Option<Obj>) {
        let Some(mut bridge) = obj(&this.upcast(), "_bridge") else {
            return;
        };
        let Some(mut drops) = layer.and_then(|layer| obj(&layer, "drops")) else {
            return;
        };
        let rows = drops.call("snapshot", &[]).to::<godot::builtin::AnyArray>();
        for row in rows.iter_shared() {
            let data = row.to::<VarDictionary>();
            let bytes = body(
                &data.at("state").to(),
                data.at("id").to(),
                data.at("at").to(),
                Vector3::ZERO,
                data.at("life").to(),
                data.at("rest").to(),
            );
            tell(&mut bridge, peer_id, DROP, &bytes);
        }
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
