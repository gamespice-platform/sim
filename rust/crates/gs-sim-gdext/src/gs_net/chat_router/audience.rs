use super::{Obj, Stock, callable, callback, field};
use crate::game_frame::num;
use godot::prelude::*;
static AUDIENCE: Stock = Stock::new(
    "gs_chat_router_audience.gd",
    &[
        "_peers",
        "_name_of",
        "_key_of",
        "_team_of",
        "_is_admin",
        "_receives",
        "_same_group",
        "_group_of",
        "_recipients_for",
    ],
);
pub(super) fn peers(host: &mut Obj) -> PackedInt32Array {
    if AUDIENCE.own(host) & 1 != 0 {
        return host.call("_peers", &[]).to();
    }
    let mut peers = PackedInt32Array::new();
    let Some(cb) = callable(host, "peers_fn") else {
        return peers;
    };
    let got = callback(&cb, &[]);
    if let Ok(packed) = got.try_to::<PackedInt32Array>() {
        return packed;
    }
    if let Ok(ids) = got.try_to::<godot::builtin::AnyArray>() {
        for value in ids.iter_shared() {
            if let Ok(id) = value.try_to::<i64>() {
                peers.push(id as i32)
            }
        }
    }
    peers
}
pub(super) fn name(host: &mut Obj, peer: i64) -> GString {
    if AUDIENCE.own(host) & 2 != 0 {
        return host.call("_name_of", vslice![peer]).stringify();
    }
    callable(host, "name_fn").map_or_else(
        || GString::from(&format!("player {peer}")),
        |cb| callback(&cb, vslice![peer]).stringify(),
    )
}
pub(super) fn key(host: &mut Obj, peer: i64) -> GString {
    if AUDIENCE.own(host) & 4 != 0 {
        return host.call("_key_of", vslice![peer]).stringify();
    }
    callable(host, "key_fn")
        .map_or_else(GString::new, |cb| callback(&cb, vslice![peer]).stringify())
}
fn team(host: &mut Obj, peer: i64) -> StringName {
    if AUDIENCE.own(host) & 8 != 0 {
        return host.call("_team_of", vslice![peer]).to();
    }
    callable(host, "team_fn").map_or_else(StringName::default, |cb| {
        StringName::from(&callback(&cb, vslice![peer]).stringify())
    })
}
pub(super) fn admin(host: &mut Obj, peer: i64) -> bool {
    if AUDIENCE.own(host) & 16 != 0 {
        return host.call("_is_admin", vslice![peer]).booleanize();
    }
    callable(host, "is_admin_fn").is_some_and(|cb| callback(&cb, vslice![peer]).booleanize())
}
fn group(host: &mut Obj, peer: i64, channel: &StringName) -> StringName {
    if AUDIENCE.own(host) & 128 != 0 {
        return host.call("_group_of", vslice![peer, *channel]).to();
    }
    callable(host, "group_fn").map_or_else(StringName::default, |cb| {
        StringName::from(&callback(&cb, vslice![peer, *channel]).stringify())
    })
}
fn same_group(host: &mut Obj, peer: i64, message: &Obj, channel: &Obj) -> bool {
    if AUDIENCE.own(host) & 64 != 0 {
        return host
            .call("_same_group", vslice![peer, *message, *channel])
            .booleanize();
    }
    if callable(host, "group_fn").is_none() {
        return false;
    }
    let id = channel.get("id").to::<StringName>();
    if callable(host, "membership_fn")
        .is_some_and(|cb| !callback(&cb, vslice![peer, id]).booleanize())
    {
        return false;
    }
    let target = group(host, peer, &id);
    !target.is_empty()
        && (field(message, "kind") >= 3
            || group(host, field(message, "sender_peer"), &id) == target)
}
pub(super) fn receives(host: &mut Obj, peer: i64, message: &Obj, channel: &Obj) -> bool {
    if AUDIENCE.own(host) & 32 != 0 {
        return host
            .call("_receives", vslice![peer, *message, *channel])
            .booleanize();
    }
    let sender = field(message, "sender_peer");
    if peer == sender && sender != 0 {
        return channel.get("echo_to_sender").booleanize();
    }
    let system = field(message, "kind") >= 3;
    match field(channel, "scope") {
        0 => true,
        1 if system => true,
        1 => {
            let source = team(host, sender);
            !source.is_empty() && source == team(host, peer)
        }
        2 if system => true,
        2 => {
            let Some(position) = callable(host, "position_fn") else {
                return false;
            };
            let here = callback(&position, vslice![peer]).to::<Vector3>();
            let there = callback(&position, vslice![sender]).to::<Vector3>();
            f64::from(here.distance_to(there)) <= num(channel, "radius")
                && callable(host, "can_hear_fn").is_none_or(|hear| {
                    callback(&hear, vslice![peer, sender, here, there]).booleanize()
                })
        }
        3 => peer == field(message, "target_peer"),
        4 if channel.get("grouped").booleanize() => same_group(host, peer, message, channel),
        4 => callable(host, "membership_fn")
            .is_some_and(|member| callback(&member, vslice![peer, channel.get("id")]).booleanize()),
        _ => false,
    }
}
pub(super) fn recipients(host: &mut Obj, message: &Obj, channel: &Obj) -> PackedInt32Array {
    if AUDIENCE.own(host) & 256 != 0 {
        return host
            .call("_recipients_for", vslice![*message, *channel])
            .to();
    }
    let mut out = PackedInt32Array::new();
    if field(channel, "scope") == 3 {
        let target = field(message, "target_peer");
        let sender = field(message, "sender_peer");
        if target != 0 {
            out.push(target as i32)
        }
        if sender != 0 && channel.get("echo_to_sender").booleanize() {
            out.push(sender as i32)
        }
        return out;
    }
    for peer in peers(host).as_slice() {
        if receives(host, i64::from(*peer), message, channel) {
            out.push(*peer)
        }
    }
    out
}
use super::GSSimChatRouter;
#[godot_api(secondary)]
impl GSSimChatRouter {
    #[func(gd_self)]
    fn _peers(this: Gd<Self>) -> PackedInt32Array {
        let _entered = crate::stock::entered(&this, "_peers");
        peers(&mut this.upcast())
    }
    #[func(gd_self)]
    fn _name_of(this: Gd<Self>, peer: i64) -> GString {
        let _entered = crate::stock::entered(&this, "_name_of");
        name(&mut this.upcast(), peer)
    }
    #[func(gd_self)]
    fn _key_of(this: Gd<Self>, peer: i64) -> GString {
        let _entered = crate::stock::entered(&this, "_key_of");
        key(&mut this.upcast(), peer)
    }
    #[func(gd_self)]
    fn _team_of(this: Gd<Self>, peer: i64) -> StringName {
        let _entered = crate::stock::entered(&this, "_team_of");
        team(&mut this.upcast(), peer)
    }
    #[func(gd_self)]
    fn _is_admin(this: Gd<Self>, peer: i64) -> bool {
        let _entered = crate::stock::entered(&this, "_is_admin");
        admin(&mut this.upcast(), peer)
    }
    #[func(gd_self)]
    fn _receives(this: Gd<Self>, peer: i64, message: Obj, chan: Obj) -> bool {
        let _entered = crate::stock::entered(&this, "_receives");
        receives(&mut this.upcast(), peer, &message, &chan)
    }
    #[func(gd_self)]
    fn _same_group(this: Gd<Self>, peer: i64, message: Obj, chan: Obj) -> bool {
        let _entered = crate::stock::entered(&this, "_same_group");
        same_group(&mut this.upcast(), peer, &message, &chan)
    }
    #[func(gd_self)]
    fn _group_of(this: Gd<Self>, peer: i64, channel_id: StringName) -> StringName {
        let _entered = crate::stock::entered(&this, "_group_of");
        group(&mut this.upcast(), peer, &channel_id)
    }
    #[func(gd_self)]
    fn _recipients_for(this: Gd<Self>, message: Obj, chan: Obj) -> PackedInt32Array {
        let _entered = crate::stock::entered(&this, "_recipients_for");
        recipients(&mut this.upcast(), &message, &chan)
    }
}
