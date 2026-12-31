//! The two weapon ids are sent by index, then the ammunition and drop pose.
use super::{Obj, broadcast, obj, tell};
use crate::net_glue::int;
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimAirdriftWeaponNet {}

fn pose(r: &mut Reader) -> Transform3D {
    let [x, y, z] = r.read_vec3_range(-65536., 65536., 20);
    let [a, b, c, d] = r.read_quaternion(9);
    Transform3D::new(
        Basis::from_quaternion(Quaternion::new(a, b, c, d)),
        Vector3::new(x, y, z),
    )
}

fn put(w: &mut Writer, at: Transform3D) {
    let p = at.origin;
    w.write_vec3_range([p.x, p.y, p.z], -65536., 65536., 20);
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
    let weapon = state.get("id").unwrap_or_default().stringify().to_string();
    w.write_varint(match weapon.as_str() {
        "knife" => 1,
        "deagle" => 2,
        _ => 0,
    });
    for field in ["magazine", "reserve"] {
        w.write_varint(int(&state.get(field).unwrap_or_default()).max(0));
    }
    put(&mut w, at);
    w.write_vec3_range([velocity.x, velocity.y, velocity.z], -64., 64., 12);
    w.write_varint(seconds.max(0.).ceil() as i64);
    w.write_bits(i64::from(rest), 1);
    PackedByteArray::from(w.bytes)
}

pub(super) fn receive(kind: i64, r: &mut Reader, game: &Obj) {
    let Some(mut drops) = obj(game, "weapon_layer").and_then(|layer| obj(&layer, "drops")) else {
        return;
    };
    apply_drop(kind, r, &mut drops);
}

fn apply_drop(kind: i64, r: &mut Reader, drops: &mut Obj) {
    let id = r.read_varint();
    match kind {
        26 => {
            let weapon = StringName::from(match r.read_varint() {
                1 => "knife",
                2 => "deagle",
                _ => "",
            });
            let mut state = VarDictionary::new();
            state.set("id", &weapon);
            state.set("magazine", r.read_varint());
            state.set("reserve", r.read_varint());
            let at = pose(r);
            let [x, y, z] = r.read_vec3_range(-64., 64., 12);
            let seconds = r.read_varint() as f64;
            let rest = r.read_bits(1) != 0;
            if !r.exhausted {
                crate::gs_net::drop_mirror::dropped(
                    drops,
                    id,
                    state,
                    at,
                    Vector3::new(x, y, z),
                    seconds,
                    rest,
                );
            }
        }
        27 => {
            let at = pose(r);
            if !r.exhausted {
                crate::gs_net::drop_mirror::settled(drops, id, at);
            }
        }
        28 => {
            if !r.exhausted {
                crate::gs_net::drop_mirror::removed(drops, id);
            }
        }
        _ => {}
    }
}

fn sink(host: &Obj, peer: i64, kind: i64, body: PackedByteArray) {
    let Ok(sink) = host.get("sink").try_to::<Callable>() else {
        return;
    };
    if let Some(bridge) = sink.object()
        && sink
            .method_name()
            .is_some_and(|name| name == "_weapon_sink")
        && super::BRIDGE.extends(&bridge)
    {
        if peer == 0 {
            broadcast(&bridge, kind, &body)
        } else {
            tell(&bridge, peer, kind, &body)
        }
    } else {
        sink.call(&[peer.to_variant(), kind.to_variant(), body.to_variant()]);
    }
}

pub(super) fn snapshot(host: &Obj, peer: i64, layer: Option<Obj>) {
    let Some(mut drops) = layer.and_then(|layer| obj(&layer, "drops")) else {
        return;
    };
    static STOCK: crate::stock::Stock =
        crate::stock::Stock::new("gs_weapon_drops.gd", &["snapshot"]);
    let rows = if STOCK.extends(&drops) && STOCK.own(&drops) == 0 {
        crate::weapon_ticks::mirror::snapshot(&mut drops)
    } else {
        drops.call("snapshot", &[]).to::<Array<VarDictionary>>()
    };
    for row in rows.iter_shared() {
        sink(
            host,
            peer,
            26,
            body(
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
impl GSSimAirdriftWeaponNet {
    #[func(gd_self)]
    fn send_snapshot(this: Gd<Self>, peer_id: i64, layer: Option<Obj>) {
        snapshot(&this.upcast(), peer_id, layer)
    }

    #[func]
    fn apply(
        &self,
        kind: i64,
        mut reader: Gd<crate::net_bits::stream::GSSimNetReader>,
        layer: Option<Obj>,
    ) -> bool {
        if !(26..=28).contains(&kind) {
            return false;
        }
        if let Some(mut drops) = layer.and_then(|layer| obj(&layer, "drops")) {
            reader
                .bind_mut()
                .cursor(|r| apply_drop(kind, r, &mut drops));
        }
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
        let host = this.upcast::<Object>();
        let seconds = obj(&host, "_watched")
            .and_then(|watched| obj(&watched, "rules"))
            .map_or(0., |rules| crate::game_frame::num(&rules, "lifetime"));
        sink(&host, 0, 26, body(&state, id, at, velocity, seconds, false));
    }
    #[func(gd_self)]
    fn _on_settled(this: Gd<Self>, id: i64, at: Transform3D) {
        let mut w = Writer::new();
        w.write_varint(id);
        put(&mut w, at);
        sink(&this.upcast(), 0, 27, PackedByteArray::from(w.bytes));
    }
    #[func(gd_self)]
    fn _on_removed(this: Gd<Self>, id: i64, _taker: i64) {
        let mut w = Writer::new();
        w.write_varint(id);
        sink(&this.upcast(), 0, 28, PackedByteArray::from(w.bytes));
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
