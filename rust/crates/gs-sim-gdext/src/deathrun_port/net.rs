//! `GSSimDeathrunNet`: Deathrun's bridge tick on both ends and one predicted player's step (`DrNetBridge`,
//! `DrPlayerNet`).

use godot::prelude::*;

use crate::gs_net::game_link::Route;
use crate::gs_net::match_link::{self as m, MatchLink};
use crate::stock::Stock;
use godot::builtin::AnyDictionary;
pub(crate) static BRIDGE: Stock = Stock::new(
    "dr_net_bridge.gd",
    &[
        "_send",
        "receive_event",
        "receive_request",
        "receive_snapshot",
        "receive_input",
        "receive_voice",
        "server_tick",
        "ensure_game_ticked",
        "client_tick",
        "_broadcast",
        "_tell",
        "_ask",
        "_clock_body",
        "_apply_clock",
        "_on_event",
        "_on_request",
    ],
);
pub(crate) fn ask_view(bridge: &Gd<Object>, kind: i64, body: &PackedByteArray) {
    CHANNEL.ask(bridge, kind, body);
}
pub(crate) static CHANNEL: m::Channel = m::Channel {
    event: "_event_type",
    request: "_request_type",
    event_name: "dr.event",
    request_name: "dr.request",
    request_bits: 4,
};

fn driver(bridge: &Gd<Object>) -> Option<Gd<GSSimDeathrunNet>> {
    bridge.get("_dr_net").try_to().ok()
}

pub(crate) fn server(bridge: &Gd<Object>, tick: i64) -> bool {
    if !BRIDGE.extends(bridge) || BRIDGE.own(bridge) & 64 != 0 {
        return false;
    }
    if let Some(net) = driver(bridge) {
        net.bind().server_tick(bridge.clone(), tick, 32, 5);
    }
    true
}

pub(crate) fn client(
    bridge: &Gd<Object>,
    tick: i64,
    command: &Gd<Object>,
    extra: &[Variant],
) -> bool {
    if !BRIDGE.extends(bridge) || BRIDGE.own(bridge) & 256 != 0 || extra.len() != 3 {
        return false;
    }
    if let Some(net) = driver(bridge) {
        let held = varray![&extra[0], &extra[1], &extra[2]];
        net.bind().client_tick(
            bridge.clone(),
            tick,
            command.clone(),
            5,
            held,
            PackedInt64Array::from(&[2, 3][..]),
        );
    }
    true
}

pub(crate) fn incoming(
    bridge: &Gd<Object>,
    route: Route,
    peer: i64,
    payload: PackedByteArray,
) -> bool {
    let own = BRIDGE.own(bridge);
    match route {
        Route::Input if own & 16 == 0 => {
            if let Some(net) = driver(bridge) {
                net.bind().receive_input(
                    m::held(bridge, "net"),
                    bridge.get("_player_of_peer").to(),
                    peer,
                    payload,
                    4,
                );
            }
        }
        Route::Voice if own & 32 == 0 => {
            m::voice(bridge, peer, payload);
        }
        _ => return false,
    }
    true
}

fn clock(bridge: &Gd<Object>) -> PackedByteArray {
    let Some(game) = m::held(bridge, "game") else {
        return PackedByteArray::new();
    };
    let mut writer = gs_sim_snapshot::Writer::new();
    writer.write_varint(m::int(&game, "round_number"));
    for key in ["phase_elapsed", "run_elapsed"] {
        writer.write_varint((m::float(&game, key) * 1000.0).round().max(0.0) as i64);
    }
    writer.write_bits(m::int(&game, "phase").clamp(0, 7), 3);
    let players: AnyDictionary = game.get("players").to();
    let sides: AnyDictionary = game.get("sides").to();
    let who = crate::sides::GSSimSides::new_gd();
    for side in [1, 2] {
        writer.write_bits(
            who.bind()
                .up_on(players.clone(), sides.clone(), side)
                .clamp(0, 255),
            8,
        );
    }
    writer.write_bits(i64::from(players.len() >= 2), 1);
    PackedByteArray::from(writer.bytes)
}

fn adopt(bridge: &Gd<Object>, body: &PackedByteArray) {
    let Some(mut game) = m::held(bridge, "game") else {
        return;
    };
    let mut reader = gs_sim_snapshot::Reader::new(body.as_slice());
    let values = [
        ("round_number", reader.read_varint().to_variant()),
        (
            "phase_elapsed",
            (reader.read_varint() as f64 / 1000.0).to_variant(),
        ),
        (
            "run_elapsed",
            (reader.read_varint() as f64 / 1000.0).to_variant(),
        ),
        ("phase", reader.read_bits(3).to_variant()),
        ("remote_runners", reader.read_bits(8).to_variant()),
        ("remote_activators", reader.read_bits(8).to_variant()),
        ("remote_playable", (reader.read_bits(1) != 0).to_variant()),
    ];
    if !reader.exhausted {
        for (key, value) in values {
            game.set(key, &value);
        }
    }
}

pub(crate) fn dispatch(handler: &Callable, message: &Variant) -> bool {
    events::dispatch(handler, message)
}
mod events;
pub(crate) mod roster;
#[cfg(all(feature = "course", feature = "hull_view"))]
mod hulls;
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimDeathrunNet {
    /// The one seat wire every behaviour shares.
    wire: Option<Gd<Object>>,
    link: Option<MatchLink>,
    toy_net: Option<Gd<Object>>,
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimDeathrunNet {
    #[func]
    fn receive_voice(&self, bridge: Gd<Object>, peer: i64, payload: PackedByteArray) -> Variant {
        m::voice(&bridge, peer, payload)
    }
    #[func]
    fn broadcast(&self, bridge: Gd<Object>, kind: i64, body: PackedByteArray) {
        CHANNEL.broadcast(&bridge, kind, &body)
    }
    #[func]
    fn tell(&self, bridge: Gd<Object>, peer: i64, kind: i64, body: PackedByteArray) {
        CHANNEL.tell(&bridge, peer, kind, &body)
    }
    #[func]
    fn ask(&self, bridge: Gd<Object>, kind: i64, body: PackedByteArray) {
        CHANNEL.ask(&bridge, kind, &body)
    }
    /// Once: the seat wire, [`MatchLink`]'s `kit` and the toy mirror's script.
    #[func]
    fn setup(&mut self, wire: Option<Gd<Object>>, kit: VarArray, toy_net: Option<Gd<Object>>) {
        self.wire = wire;
        self.link = MatchLink::new(&kit);
        self.toy_net = toy_net;
    }

    /// One input packet, into the peer's buffer: a `GSResult`.
    #[func]
    fn receive_input(
        &self,
        net: Option<Gd<Object>>,
        peers: VarDictionary,
        peer_id: i64,
        payload: PackedByteArray,
        ack_bytes: i64,
    ) -> Variant {
        crate::calls::hit("GSSimDeathrunNet.receive_input");
        match self.link.as_ref() {
            Some(link) => link.receive(net, &peers, peer_id, &payload, ack_bytes),
            None => Variant::nil(),
        }
    }

    #[func]
    fn server_tick(&self, mut bridge: Gd<Object>, tick: i64, clock_every: i64, clock_kind: i64) {
        crate::calls::hit("GSSimDeathrunNet.server_tick");
        bridge.set("_tick", &tick.to_variant());
        bridge.set("_game_ticked_for", &(-1).to_variant());
        if let Some(mut net) = m::held(&bridge, "net") {
            bridge.set("_in_server_tick", &true.to_variant());
            crate::net_frame::server_tick(net.clone(), tick);
            bridge.set("_in_server_tick", &false.to_variant());
            m::forget_unregistered(&bridge, &net);
        }
        // Belt and braces: a server with nobody on it has no behaviours, and its round clock must still run.
        if BRIDGE.own(&bridge) & 128 != 0 {
            bridge.call("ensure_game_ticked", &[tick.to_variant()]);
        } else {
            self.ensure_ticked(bridge.clone(), tick);
        }
        if clock_every > 0 && tick % clock_every == 0 {
            let body = if BRIDGE.own(&bridge) & 4096 != 0 {
                bridge.call("_clock_body", &[]).to()
            } else {
                clock(&bridge)
            };
            if BRIDGE.own(&bridge) & 512 != 0 {
                bridge.call("_broadcast", &vslice![clock_kind, body]);
            } else {
                CHANNEL.broadcast(&bridge, clock_kind, &body);
            }
        }
    }

    /// The whole world, once a tick.
    #[func]
    fn ensure_ticked(&self, mut bridge: Gd<Object>, tick: i64) {
        let Some(mut game) = m::held(&bridge, "game") else {
            return;
        };
        if m::int(&bridge, "_game_ticked_for") == tick {
            return;
        }
        crate::calls::hit("GSSimDeathrunNet.ensure_ticked");
        bridge.set("_game_ticked_for", &tick.to_variant());
        if let Some(mut wire) = self.wire.clone() {
            if let Ok(native) = wire.clone().try_cast::<crate::seat::GSSimSeatWire>() {
                native.bind().commands(bridge.get("_behaviours").to());
            } else {
                wire.call("commands", &[bridge.get("_behaviours")]);
            }
        }
        #[cfg(all(
            feature = "course",
            feature = "motor",
            feature = "rank",
            feature = "present",
            feature = "players",
            feature = "survivors"
        ))]
        super::world::tick_once(game.clone(), tick);
        #[cfg(not(all(
            feature = "course",
            feature = "motor",
            feature = "rank",
            feature = "present",
            feature = "players",
            feature = "survivors"
        )))]
        game.call("tick_once", &[tick.to_variant()]);
        // Every player's feet after this tick, for the next ticks' rewinds.
        if let Some(mut hulls) = m::held(&game, "hull_view") {
            #[cfg(all(feature = "course", feature = "hull_view"))]
            if !hulls::record(&hulls, tick) {
                hulls.call("record", &[tick.to_variant()]);
            }
            #[cfg(not(all(feature = "course", feature = "hull_view")))]
            hulls.call("record", &[tick.to_variant()]);
        }
        // The toys where the physics left them, before the snapshot.
        if let Some(mut script) = self.toy_net.clone() {
            if script
                .get("resource_path")
                .stringify()
                .to_string()
                .ends_with("/dr_toy_net.gd")
            {
                crate::body_mirror::GSSimBodyMirror::new_gd()
                    .bind()
                    .pull_list(bridge.get("_toy_pull").to());
            } else if let Some(mut mirror) = m::object(&script.call("mirror", &[])) {
                mirror.call("pull_list", &[bridge.get("_toy_pull")]);
            }
        }
    }

    /// One tick on a connected client. `held` is `[slot, use, aim]`, `running` the phases whose run clock moves.
    #[func]
    fn client_tick(
        &self,
        mut bridge: Gd<Object>,
        tick: i64,
        command: Gd<Object>,
        copies: i64,
        held: VarArray,
        running: PackedInt64Array,
    ) {
        crate::calls::hit("GSSimDeathrunNet.client_tick");
        let Some(mut net) = m::held(&bridge, "net") else {
            return;
        };
        let Some(mut game) = m::held(&bridge, "game") else {
            return;
        };
        if net.get("is_server").booleanize() {
            return;
        }
        bridge.set("_tick", &tick.to_variant());
        let dt = m::tick_duration(&net);
        let Some(link) = self.link.as_ref() else {
            return;
        };
        let Some(mut packet) = link.command() else {
            return;
        };
        let (slot, using, aim) = (held.at(0), held.at(1), held.at(2));
        packet.set("tick", &tick.to_variant());
        packet.set("delta", &dt.to_variant());
        packet.set("move", &command.to_variant());
        packet.set("slot", &slot);
        packet.set("use", &using);
        packet.set("aim", &aim);
        let mine = m::mine(&bridge, "local_player_id");
        if let Some(mut hulls) = m::held(&game, "hull_view") {
            let who = mine
                .as_ref()
                .map_or_else(Variant::nil, |mine| mine.to_variant());
            #[cfg(all(feature = "course", feature = "hull_view"))]
            let native = hulls::fill(&hulls, &mut packet, tick, mine.as_ref());
            #[cfg(not(all(feature = "course", feature = "hull_view")))]
            let native = false;
            if !native {
                hulls.call("fill", &[packet.to_variant(), tick.to_variant(), who]);
            }
        }
        // Into the local history before predicting: reconciliation replays it.
        if let Some(mut inputs) = m::local_inputs(&mut net) {
            crate::gs_net::input_path::keep(&mut inputs, &packet);
        }
        if let Some(mut mine) = mine {
            mine.set("last_move", &command.to_variant());
            mine.set("last_slot", &slot);
            mine.set("last_use", &using);
            mine.set("last_aim", &aim);
            if let Some(mut player) = m::held(&mine, "player") {
                player.set("wanted_slot", &slot);
                player.set("aiming", &aim);
            }
        }
        if let Some(mut out) = m::held(&bridge, "link") {
            link.send(&mut net, &mut out, &packet, copies);
        }
        // One predicted player; the course is posed by its own controller at each tick it simulates.
        if m::int(&bridge, "_client_ticked_for") != tick {
            bridge.set("_client_ticked_for", &tick.to_variant());
            crate::net_frame::predict_tick(&mut net, tick, &packet.to_variant());
            m::add(&mut game, "phase_elapsed", dt);
            if running.as_slice().contains(&m::int(&game, "phase")) {
                m::add(&mut game, "run_elapsed", dt);
            }
        }
    }

    /// A replayed or fresh command onto the behaviour. An input that is not the game's command changes nothing.
    #[func]
    pub(crate) fn apply_input(&self, mut behaviour: Gd<Object>, input: Gd<Object>) {
        crate::calls::hit("GSSimDeathrunNet.apply_input");
        if m::held(&input, "move").is_none() {
            return;
        }
        behaviour.set("last_move", &input.get("move"));
        behaviour.set("last_slot", &input.get("slot"));
        behaviour.set("last_use", &input.get("use"));
        behaviour.set("last_aim", &input.get("aim"));
        behaviour.set("last_view_q", &input.get("view_lag_q"));
        behaviour.set("last_view_back", &input.get("view_back"));
        behaviour.set("last_view_span", &input.get("view_span"));
        behaviour.set("last_view_tick", &input.get("tick"));
        if let Some(mut player) = m::held(&behaviour, "player") {
            player.set("wanted_slot", &input.get("slot"));
            player.set("wants_use", &input.get("use"));
            player.set("aiming", &input.get("aim"));
        }
    }

    /// One player's tick. On the authority the whole game ticks as one; a predicting client simulates its one player,
    /// and only while it is in the round: nobody out is simulated on the server.
    #[func]
    pub(crate) fn simulate(&self, behaviour: Gd<Object>, tick: i64, delta: f64, timer_scale: f64) {
        crate::calls::hit("GSSimDeathrunNet.simulate");
        let Some(mut player) = m::held(&behaviour, "player") else {
            return;
        };
        if m::held(&behaviour, "identity").is_some_and(|i| i.get("is_authoritative").booleanize()) {
            if let Some(mut bridge) = m::held(&behaviour, "bridge") {
                if BRIDGE.own(&bridge) & 128 != 0 {
                    bridge.call("ensure_game_ticked", &[tick.to_variant()]);
                } else {
                    self.ensure_ticked(bridge, tick);
                }
            }
        } else if super::Names::new().plays(&player) {
            let Some(controller) = m::held(&player, "controller") else {
                return;
            };
            if let Some(last) = m::held(&behaviour, "last_move") {
                crate::controller_turn::give(&controller, &crate::command_copy::of(&last));
            }
            if let Some(game) = m::held(&behaviour, "bridge").and_then(|b| m::held(&b, "game")) {
                crate::hull_step::against(&game, &player.get("player_id"), tick, || {
                    #[cfg(all(
                        feature = "course",
                        feature = "killview",
                        feature = "events",
                        feature = "weapon",
                        feature = "net_bits",
                        feature = "motor",
                        feature = "rank",
                        feature = "present",
                        feature = "players",
                        feature = "survivors"
                    ))]
                    super::player::step(&player, tick, delta, false);
                    #[cfg(not(all(
                        feature = "course",
                        feature = "killview",
                        feature = "events",
                        feature = "weapon",
                        feature = "net_bits",
                        feature = "motor",
                        feature = "rank",
                        feature = "present",
                        feature = "players",
                        feature = "survivors"
                    )))]
                    player
                        .clone()
                        .call("step_controller", &vslice![tick, delta]);
                });
            }
        }
        if let Some(mut wire) = self.wire.clone() {
            if let Ok(native) = wire.clone().try_cast::<crate::seat::GSSimSeatWire>() {
                native.bind().pull(behaviour, timer_scale);
            } else {
                wire.call("pull", &vslice![behaviour, timer_scale]);
            }
        }
    }
}
