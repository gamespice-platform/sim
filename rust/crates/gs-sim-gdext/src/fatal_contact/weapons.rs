//! Fatal Contact's numbered weapons and team-aware drops.
use super::{GSSimFcTransportNode, Obj, Wire, field, ok, outgoing::weapon, weapon_at};
use crate::game_frame::{num, obj};
use crate::net_bits::stream::GSSimNetReader;
use crate::net_glue::int;
use crate::stock::Stock;
use godot::prelude::*;
static BRIDGE: Stock = Stock::new(
    "fc_net_bridge.gd",
    &[
        "_apply_weapon_drop_event",
        "_weapon_drop_body",
        "_on_weapon_changed",
    ],
);
pub(super) fn stock(bridge: &Obj) -> bool {
    BRIDGE.own(bridge) & 1 == 0
}
fn layer(bridge: &Obj) -> Option<Obj> {
    obj(bridge, "game").and_then(|game| obj(&game, "weapon_drops"))
}
pub(super) fn receive(bridge: &Obj, kind: i64, reader: Gd<GSSimNetReader>) {
    let Some(mut drops) = layer(bridge) else {
        return;
    };
    match kind {
        23 => {
            let row = Wire::read_weapon_drop(reader);
            if !ok(&row) {
                return;
            }
            let id = int(&field(&row, "id"));
            let state = vdict! {"id"=>&weapon_at(bridge,int(&field(&row,"weapon"))),"magazine"=>&field(&row,"magazine"),"reserve"=>&field(&row,"reserve")};
            let at: Transform3D = field(&row, "at").to();
            let velocity: Vector3 = field(&row, "velocity").to();
            let life = int(&field(&row, "seconds")) as f64;
            let rest = field(&row, "rest").booleanize();
            let team = int(&field(&row, "team"));
            #[cfg(feature = "weapon")]
            if !crate::weapon_ticks::mirror::overridden(&drops, 1) {
                crate::weapon_ticks::mirror::apply(
                    &mut drops, id, state, at, velocity, life, rest, team,
                );
                return;
            }
            drops.call(
                "mirror_drop",
                vslice![id, state, at, velocity, life, rest, team],
            );
        }
        24 => {
            let row = Wire::read_weapon_settled(reader);
            if ok(&row) {
                crate::gs_net::drop_mirror::settled(
                    &mut drops,
                    int(&field(&row, "id")),
                    field(&row, "at").to(),
                );
            }
        }
        25 => {
            let row = Wire::read_taken(reader);
            if ok(&row) {
                crate::gs_net::drop_mirror::removed(&mut drops, int(&field(&row, "id")));
            }
        }
        _ => {}
    }
}
#[allow(clippy::too_many_arguments)] // Takes the values its script callers hold.
pub(crate) fn pack(
    bridge: &Obj,
    id: i64,
    state: &VarDictionary,
    at: Transform3D,
    velocity: Vector3,
    seconds: f64,
    rest: bool,
    team: i64,
) -> PackedByteArray {
    let ammo = |key: &str| int(&state.get(key).unwrap_or_default());
    let name = StringName::from(&state.at("id").stringify());
    Wire::write_weapon_drop(
        id,
        weapon(bridge, name),
        ammo("magazine"),
        ammo("reserve"),
        at,
        velocity,
        seconds,
        rest,
        team,
    )
}
fn publish(
    bridge: &mut Obj,
    id: i64,
    state: VarDictionary,
    at: Transform3D,
    velocity: Vector3,
    rest: bool,
) {
    let Some(drops) = layer(bridge) else { return };
    let seconds = obj(&drops, "rules").map_or(0., |rules| num(&rules, "lifetime"));
    let team = drops
        .get("_entries")
        .to::<VarDictionary>()
        .get(id)
        .map_or(0, |row| int(&field(&row.to(), "team")));
    let body = if BRIDGE.own(bridge) & 2 != 0 {
        bridge
            .call(
                "_weapon_drop_body",
                vslice![id, state, at, velocity, seconds, rest, team],
            )
            .to()
    } else {
        pack(bridge, id, &state, at, velocity, seconds, rest, team)
    };
    crate::fatal_contact::send::event(bridge, 0, 23, body);
}
fn changed(bridge: &mut Obj, id: i64) {
    let Some(drops) = layer(bridge) else { return };
    let Some(row) = drops.get("_entries").to::<VarDictionary>().get(id) else {
        return;
    };
    let row = row.to::<VarDictionary>();
    // A body freed since the last tick, or none at all: nothing to tell.
    let Some(body) = row
        .get("body")
        .and_then(|body| body.try_to::<Gd<godot::classes::RigidBody3D>>().ok())
    else {
        return;
    };
    publish(
        bridge,
        id,
        row.at("state").to(),
        body.get_global_transform(),
        body.get_linear_velocity(),
        row.at("rest").booleanize(),
    );
}
fn update(bridge: &mut Obj, id: i64) {
    if BRIDGE.own(bridge) & 4 != 0 {
        bridge.call("_on_weapon_changed", vslice![id]);
    } else {
        changed(bridge, id);
    }
}
#[godot_api(secondary)]
impl GSSimFcTransportNode {
    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)] // The arguments are the script API.
    fn _weapon_drop_body(
        this: Gd<Self>,
        id: i64,
        state: VarDictionary,
        at: Transform3D,
        velocity: Vector3,
        seconds: f64,
        rest: bool,
        #[opt(default = 0)] team: i64,
    ) -> PackedByteArray {
        pack(
            &this.upcast(),
            id,
            &state,
            at,
            velocity,
            seconds,
            rest,
            team,
        )
    }
    #[func(gd_self)]
    fn _on_weapon_dropped(
        this: Gd<Self>,
        id: i64,
        state: VarDictionary,
        at: Transform3D,
        velocity: Vector3,
        _owner: i64,
    ) {
        publish(&mut this.upcast(), id, state, at, velocity, false);
    }
    #[func(gd_self)]
    fn _on_weapon_changed(this: Gd<Self>, id: i64) {
        changed(&mut this.upcast(), id);
    }
    #[func(gd_self)]
    fn _on_weapon_pushed(this: Gd<Self>, id: i64, _at: Transform3D, _v: Vector3, _spin: Vector3) {
        update(&mut this.upcast(), id);
    }
    #[func(gd_self)]
    fn _on_weapon_ammo(this: Gd<Self>, id: i64, _state: VarDictionary) {
        update(&mut this.upcast(), id);
    }
    #[func(gd_self)]
    fn _on_weapon_settled(this: Gd<Self>, id: i64, at: Transform3D) {
        crate::fatal_contact::send::event(
            &mut this.upcast(),
            0,
            24,
            Wire::write_weapon_settled(id, at),
        );
    }
    #[func(gd_self)]
    fn _on_weapon_gone(this: Gd<Self>, id: i64, taker: i64) {
        crate::fatal_contact::send::event(&mut this.upcast(), 0, 25, Wire::write_taken(id, taker));
    }
    #[func(gd_self)]
    fn _apply_weapon_drop_event(this: Gd<Self>, kind: i64, reader: Gd<GSSimNetReader>) {
        receive(&this.upcast(), kind, reader);
    }
    #[func(gd_self)]
    fn _on_dropped(this: Gd<Self>, id: i64, kind: i64, at: Vector3, from: Vector3, value: i64) {
        crate::fatal_contact::send::event(
            &mut this.upcast(),
            0,
            12,
            Wire::write_drop(id, kind, value, from, at),
        );
    }
    #[func(gd_self)]
    fn _on_taken(this: Gd<Self>, id: i64, taker: i64) {
        crate::fatal_contact::send::event(&mut this.upcast(), 0, 13, Wire::write_taken(id, taker));
    }
}
