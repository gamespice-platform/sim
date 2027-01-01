//! A drop travels once with the ammunition that was left in it. A settling
//! event carries just the id and its new pose.
use super::{Obj, broadcast, obj};
use crate::net_bits::stream::write_text;
use crate::net_glue::int;
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimPlaylotWeaponNet {}

pub(super) fn watch(mut weapon: Obj, layer: Option<Obj>) {
    static WATCH: crate::stock::Stock =
        crate::stock::Stock::new("playlot_weapon_net.gd", &["watch"]);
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
    for (signal, method) in [("thrown", "_on_thrown"), ("picked", "_on_picked")] {
        layer.connect(signal, &Callable::from_object_method(&weapon, method));
    }
}

fn pose(r: &mut Reader) -> Transform3D {
    let [x, y, z] = r.read_vec3_range(-8192., 8192., 20);
    let [a, b, c, d] = r.read_quaternion(9);
    Transform3D::new(
        Basis::from_quaternion(Quaternion::new(a, b, c, d)),
        Vector3::new(x, y, z),
    )
}

fn put(w: &mut Writer, at: Transform3D) {
    let p = at.origin;
    w.write_vec3_range([p.x, p.y, p.z], -8192., 8192., 20);
    let q = at.basis.get_quaternion();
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
    write_text(
        &mut w,
        &state.get("id").unwrap_or_default().stringify().to_string(),
        64,
    );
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
    let id = r.read_varint();
    match kind {
        26 => {
            let weapon = StringName::from(&super::events::text(r, 64));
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
        27 => {
            let at = pose(r);
            if !r.exhausted {
                crate::gs_net::drop_mirror::settled(&mut drops, id, at);
            }
        }
        28 => {
            if !r.exhausted {
                crate::gs_net::drop_mirror::removed(&mut drops, id);
            }
        }
        _ => {}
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
            26,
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
impl GSSimPlaylotWeaponNet {
    /// Applies one drop event's body to `game`'s mirror; any other kind is left alone.
    #[func]
    fn apply_event(kind: i64, body: PackedByteArray, game: Obj) {
        if (26..=28).contains(&kind) {
            receive(kind, &mut Reader::new(body.as_slice()), &game);
        }
    }
    #[func(gd_self)]
    fn watch(this: Gd<Self>, layer: Option<Obj>) {
        let _entered = crate::stock::entered(&this, "watch");
        watch(this.upcast(), layer)
    }
    #[func(gd_self)]
    fn send_snapshot(this: Gd<Self>, peer_id: i64, layer: Option<Obj>) {
        snapshot(&this.upcast(), peer_id, layer)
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
        let Some(bridge) = obj(&host, "_bridge") else {
            return;
        };
        let seconds = obj(&host, "_watched")
            .and_then(|watched| obj(&watched, "rules"))
            .map_or(0., |rules| crate::game_frame::num(&rules, "lifetime"));
        broadcast(&bridge, 26, &body(&state, id, at, velocity, seconds, false));
    }
    #[func(gd_self)]
    fn _on_thrown(this: Gd<Self>, player_id: StringName) {
        let Some(mut bridge) = obj(&this.upcast(), "_bridge") else {
            return;
        };
        let Some(game) = obj(&bridge, "game") else {
            return;
        };
        super::gear::select(
            &mut bridge,
            &game,
            super::events::session(&player_id),
            &player_id.to_variant(),
            &StringName::from("phys"),
        );
    }
    #[func(gd_self)]
    fn _on_picked(this: Gd<Self>, player_id: StringName, state: VarDictionary) {
        if let Some(mut bridge) = obj(&this.upcast(), "_bridge") {
            super::gear::picked(&mut bridge, player_id, state);
        }
    }
    #[func(gd_self)]
    fn _on_settled(this: Gd<Self>, id: i64, at: Transform3D) {
        let Some(bridge) = obj(&this.upcast(), "_bridge") else {
            return;
        };
        let mut w = Writer::new();
        w.write_varint(id);
        put(&mut w, at);
        broadcast(&bridge, 27, &PackedByteArray::from(w.bytes));
    }
    #[func(gd_self)]
    fn _on_removed(this: Gd<Self>, id: i64, _taker: i64) {
        let Some(bridge) = obj(&this.upcast(), "_bridge") else {
            return;
        };
        let mut w = Writer::new();
        w.write_varint(id);
        broadcast(&bridge, 28, &PackedByteArray::from(w.bytes));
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
