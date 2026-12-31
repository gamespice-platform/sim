//! The bridge ticks a world once per server pass, including passes without a player.
//! A fresh prediction enters the same history as a replay before it reaches the controller.
use super::map::{child, flag, num, real};
use super::watch::GSSimWipeoutWatch;
use crate::seat::GSSimSeatWire;
use crate::stock::Stock;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;
use gs_sim_snapshot::Writer;

type Obj = Gd<Object>;
static BRIDGE: Stock = Stock::new(
    "wo_net_bridge.gd",
    &[
        "ensure_game_ticked",
        "client_tick",
        "_clock_body",
        "server_tick",
        "_broadcast",
        "_tell",
        "peer_for_player",
    ],
);
static PLAYER: Stock = Stock::new(
    "wo_player_net.gd",
    &["pull", "_net_state_applied", "_net_interpolated"],
);
static GAME: Stock = Stock::new(
    "wo_game.gd",
    &[
        "tick_once",
        "_step",
        "delta_for_tick",
        "finished_count",
        "alive_count",
        "sides_are_playable",
    ],
);

fn wire(owner: &Obj) -> Option<Gd<GSSimSeatWire>> {
    owner.get("_seat_wire").try_to().ok()
}
fn scale(owner: &Obj) -> f64 {
    child(owner, "_scale").map_or(0.0, |script| real(&script, "timer_scale"))
}

pub(crate) fn player_update(player: &Obj, tick: i64, operation: u8) -> bool {
    if !PLAYER.extends(player) || PLAYER.own(player) & (1 << operation) != 0 {
        return false;
    }
    if let Some(wire) = wire(player) {
        let scale = scale(player);
        match operation {
            0 => wire.bind().pull(player.clone(), scale),
            1 => wire.bind().applied(player.clone(), tick, scale, false),
            _ => wire.bind().interpolated(player.clone(), scale),
        }
    }
    true
}

pub(crate) fn ensure(bridge: &mut Obj, tick: i64) -> bool {
    if !BRIDGE.extends(bridge) || BRIDGE.own(bridge) & 1 != 0 {
        return false;
    }
    let Some(mut game) = child(bridge, "game") else {
        return true;
    };
    if num(bridge, "_game_ticked_for") == tick {
        return true;
    }
    bridge.set("_game_ticked_for", &tick.to_variant());
    let wire = wire(bridge);
    if let Some(wire) = &wire {
        wire.bind()
            .commands(bridge.get("_behaviours").to::<AnyDictionary>());
    }
    if GAME.extends(&game) && GAME.own(&game) & 7 == 0 {
        if child(&game, "match_node").is_some() {
            game.set("_tick", &tick.to_variant());
            let delta = 1.0 / num(&game, "tick_rate").max(1) as f64;
            super::game::step(&mut game, delta);
        }
    } else {
        game.call("tick_once", vslice![tick]);
    }
    if let Some(wire) = wire {
        let wire = wire.bind();
        wire.pull_bodies(
            bridge.get("_bodies").to::<AnyDictionary>(),
            bridge.get("_toy_nets").to::<AnyArray>(),
        );
        wire.pull_all(
            bridge.get("_behaviours").to::<AnyDictionary>(),
            scale(bridge),
        );
    }
    true
}

fn clock(game: &mut Obj) -> PackedByteArray {
    let players = game.get("players").to::<AnyDictionary>();
    let stock = GAME.extends(game);
    let own = GAME.own(game);
    let authority = flag(game, "authoritative");
    let finished = if !stock || own & 8 != 0 {
        game.call("finished_count", &[]).to::<i64>()
    } else if !authority && num(game, "remote_finished") >= 0 {
        num(game, "remote_finished")
    } else {
        num(game, "_finish_count")
    };
    let alive = if !stock || own & 16 != 0 {
        game.call("alive_count", &[]).to::<i64>()
    } else if !authority && num(game, "remote_alive") >= 0 {
        num(game, "remote_alive")
    } else {
        game.get("_watch")
            .try_to::<Gd<GSSimWipeoutWatch>>()
            .ok()
            .map_or(0, |watch| {
                watch.bind().up(players.values_array().upcast_any_array())
            })
    };
    let playable = if !stock || own & 32 != 0 {
        game.call("sides_are_playable", &[]).booleanize()
    } else if authority {
        players.len() >= 2
    } else {
        flag(game, "remote_playable")
    };
    let mut writer = Writer::default();
    writer.write_varint(num(game, "round_number"));
    for key in ["phase_elapsed", "course_elapsed"] {
        writer.write_float_range(real(game, key).clamp(0., 1800.), 0., 1800., 15);
    }
    writer.write_bits(num(game, "phase").clamp(0, 7), 3);
    writer.write_bits(finished.clamp(0, 255), 8);
    writer.write_bits(alive.clamp(0, 255), 8);
    writer.write_bits(i64::from(playable), 1);
    PackedByteArray::from(writer.bytes.as_slice())
}

pub(crate) fn server_tick(bridge: &mut Obj, tick: i64) -> bool {
    if !BRIDGE.extends(bridge) || BRIDGE.own(bridge) & 8 != 0 {
        return false;
    }
    server(bridge, tick);
    true
}

static MANAGER: Stock = Stock::new("gs_net_manager.gd", &["send"]);

fn tell(bridge: &mut Obj, peer: i64, kind: i64, body: &PackedByteArray) {
    if peer <= 0 || body.is_empty() {
        return;
    }
    if BRIDGE.own(bridge) & 32 != 0 {
        bridge.call("_tell", vslice![peer, kind, body]);
        return;
    }
    let Some(mut net) = child(bridge, "net") else {
        return;
    };
    let Some(mut class) = child(bridge, "_event_type") else {
        return;
    };
    let message = class.call("new", vslice![kind, body]);
    if !MANAGER.extends(&net) || MANAGER.own(&net) != 0 {
        net.call("send", vslice![message, peer]);
        return;
    }
    let (Some(result), Some(probe)) = (child(&net, "_packet_result"), child(&net, "_packet_probe"))
    else {
        return;
    };
    crate::net_packets::GSSimNetPackets {}.send(
        net,
        message,
        peer,
        crate::net_bits::stream::GSSimNetWriter::new_gd().upcast(),
        result,
        probe,
    );
}

fn broadcast(bridge: &mut Obj, kind: i64, body: PackedByteArray) {
    if BRIDGE.own(bridge) & 16 != 0 {
        bridge.call("_broadcast", vslice![kind, body]);
        return;
    }
    if !child(bridge, "net").is_some_and(|net| flag(&net, "is_server")) {
        return;
    }
    let peers = bridge.get("_ready_peers").to::<VarDictionary>();
    for peer in peers.keys_array().iter_shared() {
        tell(bridge, peer.try_to().unwrap_or_default(), kind, &body);
    }
}

fn server(bridge: &mut Obj, tick: i64) {
    bridge.set("_tick", &tick.to_variant());
    bridge.set("_game_ticked_for", &(-1i64).to_variant());
    if let Some(net) = child(bridge, "net") {
        bridge.set("_in_server_tick", &true.to_variant());
        crate::net_frame::server_tick(net.clone(), tick);
        bridge.set("_in_server_tick", &false.to_variant());
        let mut gone = bridge.get("_unregistered_in_tick").to::<Array<i64>>();
        if !gone.is_empty() {
            if let Some(mut registry) = child(&net, "registry") {
                for id in gone.iter_shared() {
                    if crate::net_tables::identity(&mut registry, &id.to_variant()).is_nil() {
                        crate::net_frame::forget_history(&net, id);
                    }
                }
            }
            gone.clear();
        }
    }
    if !ensure(bridge, tick) {
        bridge.call("ensure_game_ticked", vslice![tick]);
    }
    if tick % 32 == 0 {
        let Some(mut game) = child(bridge, "game") else {
            return;
        };
        let body = if BRIDGE.own(bridge) & 4 == 0 {
            clock(&mut game)
        } else {
            bridge.call("_clock_body", &[]).to::<PackedByteArray>()
        };
        broadcast(bridge, 7, body);
    }
}

pub(super) fn client_tick(
    bridge: &mut Obj,
    tick: i64,
    command: Option<Obj>,
    slot: i64,
    grab: bool,
) {
    let Some(mut net) = child(bridge, "net").filter(|net| !flag(net, "is_server")) else {
        return;
    };
    let Some(mut game) = child(bridge, "game") else {
        return;
    };
    let Some(clock) = child(&net, "clock") else {
        return;
    };
    let Some(mut packet) = child(bridge, "_packet_type")
        .and_then(|mut script| script.call("new", &[]).try_to::<Obj>().ok())
    else {
        return;
    };
    let Some(command) = command.or_else(crate::player_controller::drive::new_command) else {
        return;
    };
    let delta = crate::net_clock_frame::tick_duration(&clock);
    bridge.set("_tick", &tick.to_variant());
    packet.set("tick", &tick.to_variant());
    packet.set("delta", &delta.to_variant());
    packet.set("move", &command.to_variant());
    packet.set("slot", &slot.to_variant());
    packet.set("grab", &grab.to_variant());
    if let Some(mut history) = child(&net, "_local_inputs") {
        crate::gs_net::server_roster::offer_to(&mut history, &packet, true);
    }
    let behaviours = bridge.get("_behaviours").to::<VarDictionary>();
    if let Some(mut mine) = behaviours
        .get(bridge.get("local_player_id"))
        .and_then(|value| value.try_to::<Obj>().ok())
    {
        mine.set("last_move", &command.to_variant());
        mine.set("last_slot", &slot.to_variant());
        mine.set("last_grab", &grab.to_variant());
        if let Some(mut player) = child(&mine, "player") {
            player.set("wanted_slot", &slot.to_variant());
        }
    }
    if let Some(mut link) = child(bridge, "link") {
        let inputs = crate::gs_net::input_path::kept_on(bridge);
        let payload = inputs.bind().packet(&net, &packet, 5);
        crate::gs_net::game_link::send(
            &mut link,
            crate::gs_net::game_link::Route::Input,
            1,
            payload,
        );
    }
    if num(bridge, "_client_ticked_for") != tick {
        bridge.set("_client_ticked_for", &tick.to_variant());
        crate::net_frame::predict_tick(&mut net, tick, &packet.to_variant());
        for key in ["phase_elapsed", "course_elapsed"] {
            if key == "course_elapsed" && num(&game, "phase") != 2 {
                continue;
            }
            let elapsed = real(&game, key) + crate::net_clock_frame::tick_duration(&clock);
            game.set(key, &elapsed.to_variant());
        }
    }
}

#[godot_api(secondary)]
impl GSSimWipeoutWatch {
    #[func]
    fn hit_landed(
        &self,
        id: StringName,
        point: Vector3,
        killed: bool,
        headshot: bool,
        mut bridge: Obj,
    ) {
        let id = id.to_string();
        let session = id
            .strip_prefix('u')
            .unwrap_or(&id)
            .parse::<i64>()
            .unwrap_or_default();
        let peer = if BRIDGE.own(&bridge) & 64 != 0 {
            bridge
                .call("peer_for_player", vslice![session])
                .try_to()
                .unwrap_or_default()
        } else {
            bridge
                .get("_peer_of_player")
                .to::<VarDictionary>()
                .get(session)
                .and_then(|peer| peer.try_to().ok())
                .unwrap_or_default()
        };
        if peer <= 0 {
            return;
        }
        let mut writer = Writer::default();
        for value in [point.x, point.y, point.z] {
            writer.write_float32(f64::from(value))
        }
        writer.write_bits(i64::from(killed), 1);
        writer.write_bits(i64::from(headshot), 1);
        tell(
            &mut bridge,
            peer,
            19,
            &PackedByteArray::from(writer.bytes.as_slice()),
        );
    }
    #[func]
    fn tick_server(mut bridge: Obj, tick: i64) {
        server(&mut bridge, tick);
    }
    #[func]
    fn tick_world(mut bridge: Obj, tick: i64) {
        ensure(&mut bridge, tick);
    }
    #[func]
    fn tick_client(mut bridge: Obj, tick: i64, command: Option<Obj>, slot: i64, grab: bool) {
        client_tick(&mut bridge, tick, command, slot, grab);
    }
}
