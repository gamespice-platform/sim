//! Hungario's bridge owns one world turn across all pieces and the match clock.
//! Commands are shared by a monster's pieces, with five ticks of input redundancy.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{
    game_io,
    game_link::{Route, send},
    input_path,
};
use crate::game_frame::{num, obj};
use crate::hunger::GSSimHunger;
use crate::net_glue::{fail, flag, int, success, whole};
use crate::stock::Stock;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;
use gs_sim_snapshot::Writer;
type Obj = Gd<Object>;
mod actions;
mod adopt;
mod asks;
#[cfg(feature = "npc_ai_think")]
mod brain;
pub(crate) mod camera;
mod client;
mod combat;
mod creatures;
mod cues;
mod dress;
pub(crate) mod events;
mod field;
mod hazards;
pub(crate) mod hud;
mod hunters;
mod input;
pub(crate) mod interest;
mod maps;
pub(crate) mod meals;
pub(crate) mod module;
mod pieces;
mod render;
mod roster;
mod services;
mod snapshots;
mod spectate;
mod wires;
mod world;
pub(crate) use field::food_mass;
pub(crate) use snapshots::{listens, match_tick, pull_piece, update};

pub(crate) static BRIDGE: Stock = Stock::new(
    "hungry_net_bridge_state.gd",
    &[
        "_send",
        "receive_event",
        "receive_request",
        "receive_snapshot",
        "receive_input",
        "receive_voice",
        "server_tick",
        "ensure_world_ticked",
        "client_tick",
        "_broadcast",
        "_tell",
        "_flush_field",
        "_flush_board",
        "predict_piece",
    ],
);
static WORLD: Stock = Stock::new(
    "hungry_world.gd",
    &[
        "tick",
        "client_tick",
        "separate_local",
        "simulate_piece",
        "leaderboard",
    ],
);
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimHungryNet {
    base: Base<Node>,
}

fn lookup(owner: &Obj, field: &str, id: i64) -> i64 {
    owner
        .get(field)
        .to::<AnyDictionary>()
        .get(id)
        .map_or(0, |v| int(&v))
}
fn monster(world: &Obj, id: i64) -> Option<Obj> {
    world
        .get("_monsters")
        .to::<AnyDictionary>()
        .get(id)?
        .try_to()
        .ok()
}
pub(crate) fn voice_position(world: &Obj, id: i64) -> Vector3 {
    let Some(monster) = monster(world, id).filter(|m| flag(m, "alive")) else {
        return Vector3::ZERO;
    };
    let point = client::centre(&monster);
    Vector3::new(point.x, point.y, 0.)
}
fn local(bridge: &Obj) -> Option<Obj> {
    monster(&obj(bridge, "world")?, whole(bridge, "local_player_id"))
}
fn command(bridge: &Obj) -> Option<Obj> {
    obj(bridge, "HungryNetCommand")?
        .call("new", &[])
        .try_to()
        .ok()
}
fn voice(bridge: &Obj, peer: i64, payload: PackedByteArray) -> Variant {
    let Some(mut result) = obj(bridge, "_io_result") else {
        return Variant::nil();
    };
    if payload.is_empty() {
        return fail(
            &mut result,
            &"invalid".to_variant(),
            "An empty voice frame.",
        );
    }
    let mut bridge = bridge.clone();
    if obj(&bridge, "net").is_some_and(|net| flag(&net, "is_server")) {
        if peer <= 0
            || !bridge
                .get("_player_of_peer")
                .to::<AnyDictionary>()
                .contains_key(peer)
        {
            return fail(
                &mut result,
                &"forbidden".to_variant(),
                "That peer has nobody in the game.",
            );
        }
        bridge.emit_signal(
            "voice_requested",
            &[peer.to_variant(), payload.to_variant()],
        );
    } else {
        bridge.emit_signal("voice_arrived", &[payload.to_variant()]);
    }
    success(&mut result, &Variant::nil())
}
pub(crate) fn incoming(bridge: &Obj, route: Route, peer: i64, payload: PackedByteArray) -> bool {
    match route {
        Route::Input if BRIDGE.own(bridge) & 16 == 0 => {
            game_io::input(bridge.clone(), peer, payload);
        }
        Route::Voice if BRIDGE.own(bridge) & 32 == 0 => {
            voice(bridge, peer, payload);
        }
        _ => return false,
    }
    true
}

fn tell(bridge: &Obj, peer: i64, kind: i64, body: &PackedByteArray) {
    if peer <= 0 {
        return;
    }
    if BRIDGE.own(bridge) & 1024 != 0 {
        bridge.clone().call(
            "_tell",
            &[peer.to_variant(), kind.to_variant(), body.to_variant()],
        );
        return;
    }
    let Some(mut net) = obj(bridge, "net").filter(|net| flag(net, "is_server")) else {
        return;
    };
    if let Some(mut factory) = obj(bridge, "HungryEvent") {
        crate::net_packets::send_body(&mut net, &mut factory, "hungry.event", peer, kind, body, 5);
    }
}
fn broadcast(bridge: &Obj, kind: i64, body: &PackedByteArray) {
    if BRIDGE.own(bridge) & 512 != 0 {
        bridge
            .clone()
            .call("_broadcast", &[kind.to_variant(), body.to_variant()]);
        return;
    }
    let peers = bridge.get("_ready_peers").to::<AnyDictionary>();
    for peer in peers.keys_array().iter_shared() {
        tell(bridge, int(&peer), kind, body);
    }
}

fn field(bridge: &mut Obj) {
    if !flag(bridge, "_field_dirty") {
        return;
    }
    bridge.set("_field_dirty", &false.to_variant());
    let Some(field) = obj(bridge, "world").and_then(|world| obj(&world, "field")) else {
        return;
    };
    let mut added = field.get("_added").to::<AnyDictionary>();
    let mut removed = field.get("_removed").to::<AnyDictionary>();
    if added.is_empty() && removed.is_empty() {
        return;
    }
    let mut ids = added
        .keys_array()
        .iter_shared()
        .map(|v| int(&v))
        .collect::<Vec<_>>();
    let mut gone = removed
        .keys_array()
        .iter_shared()
        .map(|v| int(&v))
        .collect::<Vec<_>>();
    ids.sort_unstable();
    gone.sort_unstable();
    added.clear();
    removed.clear();
    send_field(bridge, &field, &ids, &gone, None);
}
fn send_field(bridge: &Obj, field: &Obj, ids: &[i64], gone: &[i64], peer: Option<i64>) {
    let planted = field.get("_planted").to::<AnyDictionary>();
    for chunk in 0..ids.len().div_ceil(300).max(1) {
        let start = chunk * 300;
        let rows = &ids[start..(start + 300).min(ids.len())];
        let mut w = Writer::new();
        w.write_varint(rows.len() as i64);
        for &id in rows {
            w.write_varint(id);
            if id >= 4_000_000 {
                let data = planted
                    .get(id % 1_000_000)
                    .map_or_else(VarDictionary::new, |v| crate::any_dict::element(&v));
                let point = data
                    .get("position")
                    .and_then(|v| v.try_to::<Vector2>().ok())
                    .unwrap_or_default();
                for axis in [point.x, point.y] {
                    w.write_float_range(f64::from(axis), -8192., 8192., 20);
                }
                w.write_bits(data.get("tier").map_or(1, |v| int(&v)), 3);
            }
        }
        w.write_varint(if chunk == 0 { gone.len() as i64 } else { 0 });
        if chunk == 0 {
            for &id in gone {
                w.write_varint(id);
            }
        }
        let data = PackedByteArray::from(w.bytes);
        if let Some(peer) = peer {
            tell(bridge, peer, 5, &data);
        } else {
            broadcast(bridge, 5, &data);
        }
    }
}

fn body(world: &Obj) -> Option<(Obj, Gd<GSSimHunger>)> {
    let wrapper = obj(world, "_native_tick")?;
    let native = wrapper.get("_native").try_to::<Gd<GSSimHunger>>().ok()?;
    Some((wrapper, native))
}
fn monsters(world: &Obj) -> AnyArray {
    world.get("_monsters").to::<AnyDictionary>().values_array()
}
fn mass(monster: &Obj) -> f64 {
    monster
        .get("pieces")
        .to::<AnyArray>()
        .iter_shared()
        .filter_map(|v| obj(&v.try_to::<Obj>().ok()?, "state"))
        .map(|state| num(&state, "mass"))
        .sum()
}
fn board(bridge: &mut Obj, tick: i64) {
    let countdown = whole(bridge, "_board_countdown") - 1;
    if countdown > 0 {
        bridge.set("_board_countdown", &countdown.to_variant());
        return;
    }
    bridge.set("_board_countdown", &30i64.to_variant());
    bridge.set("_tick", &tick.to_variant());
    let Some(mut world) = obj(bridge, "world") else {
        return;
    };
    let rows = if WORLD.own(&world) & 16 != 0 {
        world
            .call("leaderboard", &[10i64.to_variant()])
            .to::<AnyArray>()
    } else if let Some((_, mut native)) = body(&world) {
        let all = monsters(&world);
        let order = native.bind_mut().leaders(all.clone(), 10);
        let mut rows = VarArray::new();
        for &at in order.as_slice() {
            rows.push(&all.at(at as usize));
        }
        rows.upcast_any_array()
    } else {
        return;
    };
    let mut w = Writer::new();
    w.write_bits(rows.len().min(16) as i64, 5);
    for row in rows.iter_shared().take(16) {
        let monster = row.to::<Obj>();
        w.write_varint(whole(&monster, "id"));
        w.write_bits((mass(&monster) as i64).clamp(0, (1 << 20) - 1), 20);
    }
    broadcast(bridge, 11, &PackedByteArray::from(w.bytes));
}

pub(crate) fn server_tick(bridge: &Obj, tick: i64) -> bool {
    if !BRIDGE.extends(bridge) || BRIDGE.own(bridge) & 64 != 0 {
        return false;
    }
    run(bridge.clone(), tick);
    true
}
fn run(mut bridge: Obj, tick: i64) {
    bridge.set("_tick", &tick.to_variant());
    bridge.set("_world_ticked_for", &(-1i64).to_variant());
    if let Some(net) = obj(&bridge, "net") {
        crate::net_frame::server_tick(net, tick);
    }
    if BRIDGE.own(&bridge) & 128 != 0 {
        bridge.call("ensure_world_ticked", &[tick.to_variant()]);
    } else {
        ensure(&mut bridge, tick);
    }
    if BRIDGE.own(&bridge) & 2048 != 0 {
        bridge.call("_flush_field", &[]);
    } else {
        field(&mut bridge);
    }
    if BRIDGE.own(&bridge) & 4096 != 0 {
        bridge.call("_flush_board", &[tick.to_variant()]);
    } else {
        board(&mut bridge, tick);
    }
}

pub(crate) fn ensure(bridge: &mut Obj, tick: i64) {
    if whole(bridge, "_world_ticked_for") == tick {
        return;
    }
    let Some(mut world) = obj(bridge, "world") else {
        return;
    };
    bridge.set("_world_ticked_for", &tick.to_variant());
    if WORLD.own(&world) & 1 != 0 {
        world.call("tick", &[bridge.get("_commands")]);
    } else {
        world::tick(&mut world, bridge.get("_commands").to::<AnyDictionary>());
    }
}

fn place(world: &Obj, delta: f64) -> Option<(Obj, Gd<GSSimHunger>)> {
    let (wrapper, mut native) = body(world)?;
    let by = obj(world, "tunables")?;
    let rules = obj(&by, "mass_rules")?;
    let arena = obj(world, "arena")?.get("bounds").to::<Rect2>();
    let motor = obj(world, "motor")?;
    let body = obj(&motor, "body").filter(|body| {
        body.get_script()
            .is_some_and(|s| s.get_path().to_string().ends_with("gs_2d_body_flat.gd"))
    });
    let bounds = body
        .as_ref()
        .map_or_else(Rect2::default, |b| b.get("bounds").to::<Rect2>());
    let rocks = obj(world, "layout").map_or_else(PackedVector3Array::new, |l| {
        l.get("blocks").to::<PackedVector3Array>()
    });
    let row = PackedFloat64Array::from([
        num(&rules, "base_radius"),
        num(&rules, "radius_exponent"),
        num(&rules, "base_speed_scale"),
        num(&rules, "speed_exponent"),
        num(&rules, "min_speed_scale"),
        num(&rules, "decay_per_second"),
        num(&rules, "decay_floor"),
        num(&by, "friction"),
        num(&by, "boost_multiplier"),
        num(&by, "boost_mass_cost"),
        num(&by, "dead_reach"),
        num(&by, "full_speed_reach"),
        if flag(&by, "face_velocity") { 1. } else { 0. },
        num(&by, "face_min_speed"),
        1200.,
    ]);
    let ready = native
        .bind_mut()
        .set_place(row, arena, bounds, body.is_some(), rocks, delta);
    ready.then_some((wrapper, native))
}

pub(crate) fn predict_piece(bridge: &Obj, piece: Obj, tick: i64, delta: f64) {
    let Some(mut world) = obj(bridge, "world") else {
        return;
    };
    let monster = monster(&world, whole(&piece, "owner_id"));
    let command = monster.as_ref().and_then(|m| obj(m, "last_command"));
    if WORLD.own(&world) & 8 != 0 {
        world.call(
            "simulate_piece",
            &[
                piece.to_variant(),
                monster.to_variant(),
                command.to_variant(),
                delta.to_variant(),
                tick.to_variant(),
            ],
        );
    } else {
        world::simulate_piece(&world, piece, monster, command, delta, tick);
    }
}

fn client_world(world: &mut Obj, tick: i64) {
    if WORLD.own(world) & 2 != 0 {
        world.call("client_tick", &[tick.to_variant()]);
        return;
    }
    world.set("_tick", &tick.to_variant());
    if let Some((_, mut native)) = body(world) {
        native.bind_mut().expire(monsters(world), tick);
    }
    world::sync_grid(world);
    let rate = whole(world, "tick_rate");
    if let Some(mut spectate) = obj(world, "spectate") {
        spectate.call("tick", &[(1. / rate as f64).to_variant()]);
    }
    if let Ok(feast) = world
        .get("_feast")
        .try_to::<Gd<crate::hunger::feast::GSSimHungerFeast>>()
    {
        feast.bind().forget_throws(
            world.get("_shots").to::<AnyDictionary>(),
            tick,
            rate,
            900.,
            1150. * 1.3,
        );
    }
}

pub(crate) fn client_tick(mut bridge: Obj, tick: i64, movement: Option<Obj>) {
    let (Some(mut net), Some(mut world)) = (
        obj(&bridge, "net").filter(|net| !flag(net, "is_server")),
        obj(&bridge, "world"),
    ) else {
        return;
    };
    bridge.set("_tick", &tick.to_variant());
    if whole(&bridge, "_client_ticked_for") != tick {
        bridge.set("_client_ticked_for", &tick.to_variant());
        client_world(&mut world, tick);
    }
    let mut monster = local(&bridge);
    if let (Some(monster), Some(movement)) = (monster.as_mut(), movement.as_ref())
        && let Some(copy) = crate::gs_2d::command::duplicate(movement)
    {
        monster.set("last_command", &copy.to_variant());
    }
    let (Some(mut packet), Some(clock)) = (command(&bridge), obj(&net, "clock")) else {
        return;
    };
    let delta = crate::net_clock_frame::tick_duration(&clock);
    packet.set("tick", &tick.to_variant());
    packet.set("delta", &delta.to_variant());
    if let Some(movement) = movement {
        packet.set("command", &movement.to_variant());
    }
    if let Some(mut history) = obj(&net, "_local_inputs") {
        input_path::keep(&mut history, &packet);
    }
    if let Some(mut link) = obj(&bridge, "link") {
        let payload = input_path::kept_on(&mut bridge)
            .bind()
            .packet(&net, &packet, 5);
        send(&mut link, Route::Input, 1, payload);
    }
    crate::net_frame::predict_tick(&mut net, tick, &packet.to_variant());
    if WORLD.own(&world) & 4 != 0 {
        world.call(
            "separate_local",
            &[monster.to_variant(), delta.to_variant()],
        );
    } else {
        world::separate_local(&world, monster, delta);
    }
}

#[godot_api]
impl GSSimHungryNet {
    #[func(gd_self)]
    fn _send(this: Gd<Self>, peer: i64, payload: PackedByteArray, delivery: i64) {
        game_io::outgoing(&this.upcast(), peer, payload, delivery);
    }
    #[func(gd_self)]
    fn receive_event(this: Gd<Self>, payload: PackedByteArray) -> Variant {
        game_io::message(&this.upcast(), 1, payload)
    }
    #[func(gd_self)]
    fn receive_request(this: Gd<Self>, peer: i64, payload: PackedByteArray) -> Variant {
        game_io::message(&this.upcast(), peer, payload)
    }
    #[func(gd_self)]
    fn receive_snapshot(this: Gd<Self>, payload: PackedByteArray) -> Variant {
        game_io::snapshot(&this.upcast(), payload)
    }
    #[func(gd_self)]
    fn receive_input(this: Gd<Self>, peer: i64, payload: PackedByteArray) -> Variant {
        game_io::input(this.upcast(), peer, payload)
    }
    #[func(gd_self)]
    fn receive_voice(this: Gd<Self>, peer: i64, payload: PackedByteArray) -> Variant {
        voice(&this.upcast(), peer, payload)
    }
    #[func(gd_self)]
    fn _new_command(this: Gd<Self>) -> Option<Obj> {
        command(&this.upcast())
    }
    #[func(gd_self)]
    fn _live_world(this: Gd<Self>) -> Option<Obj> {
        obj(&this.upcast(), "world")
    }
    #[func(gd_self)]
    fn player_for_peer(this: Gd<Self>, peer: i64) -> i64 {
        lookup(&this.upcast(), "_player_of_peer", peer)
    }
    #[func(gd_self)]
    fn peer_for_player(this: Gd<Self>, player: i64) -> i64 {
        lookup(&this.upcast(), "_peer_of_player", player)
    }
    #[func(gd_self)]
    fn local_monster(this: Gd<Self>) -> Option<Obj> {
        local(&this.upcast())
    }
    #[func(gd_self)]
    fn _broadcast(this: Gd<Self>, kind: i64, body: PackedByteArray) {
        let _entered = crate::stock::entered(&this, "_broadcast");
        broadcast(&this.upcast(), kind, &body);
    }
    #[func(gd_self)]
    fn _tell(this: Gd<Self>, peer: i64, kind: i64, body: PackedByteArray) {
        let _entered = crate::stock::entered(&this, "_tell");
        tell(&this.upcast(), peer, kind, &body);
    }
    #[func(gd_self)]
    fn _flush_field(this: Gd<Self>) {
        field(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _flush_board(this: Gd<Self>, tick: i64) {
        board(&mut this.upcast(), tick);
    }
    #[func(gd_self)]
    fn server_tick(this: Gd<Self>, tick: i64) {
        run(this.upcast(), tick);
    }
    #[func(gd_self)]
    fn ensure_world_ticked(this: Gd<Self>, tick: i64) {
        ensure(&mut this.upcast(), tick);
    }
    #[func(gd_self)]
    fn client_tick(this: Gd<Self>, tick: i64, command: Option<Obj>) {
        client_tick(this.upcast(), tick, command);
    }
    #[func(gd_self)]
    fn predict_piece(this: Gd<Self>, piece: Option<Obj>, tick: i64, delta: f64) {
        if let Some(piece) = piece {
            predict_piece(&this.upcast(), piece, tick, delta);
        }
    }
    #[func(gd_self)]
    fn note_command(this: Gd<Self>, player_id: i64, command: Option<Obj>) {
        if let Some(command) = command {
            this.upcast::<Object>()
                .get("_commands")
                .call("set", &[player_id.to_variant(), command.to_variant()]);
        }
    }
}
