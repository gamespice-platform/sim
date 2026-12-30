//! `GSSimBusesNet`: Buses from Hell's bridge tick on both ends and one predicted player's step (`BfhNetBridge`,
//! `BfhPlayerNet`).

use godot::prelude::*;

use crate::gs_net::match_link::{self as m, MatchLink};

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimBusesNet {
    /// The one seat wire every behaviour shares.
    wire: Option<Gd<Object>>,
    link: Option<MatchLink>,
    seats: Option<Gd<Object>>,
    toy_net: Option<Gd<Object>>,
    prop_net: Option<Gd<Object>>,
    swing_button: i64,
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimBusesNet {
    /// Once: the seat wire, [`MatchLink`]'s `kit`, the seats, the toy and prop mirrors and the swing bit.
    #[func]
    fn setup(
        &mut self,
        wire: Option<Gd<Object>>,
        kit: VarArray,
        seats: Option<Gd<Object>>,
        toy_net: Option<Gd<Object>>,
        prop_net: Option<Gd<Object>>,
        swing_button: i64,
    ) {
        self.wire = wire;
        self.link = MatchLink::new(&kit);
        self.seats = seats;
        self.toy_net = toy_net;
        self.prop_net = prop_net;
        self.swing_button = swing_button;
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
        crate::calls::hit("GSSimBusesNet.receive_input");
        match self.link.as_ref() {
            Some(link) => link.receive(net, &peers, peer_id, &payload, ack_bytes),
            None => Variant::nil(),
        }
    }

    #[func]
    fn server_tick(&self, mut bridge: Gd<Object>, tick: i64, clock_every: i64, clock_kind: i64) {
        crate::calls::hit("GSSimBusesNet.server_tick");
        bridge.set("_tick", &tick.to_variant());
        bridge.set("_game_ticked_for", &(-1).to_variant());
        if let Some(mut net) = m::held(&bridge, "net") {
            net.call("server_tick", &[tick.to_variant()]);
        }
        // Belt and braces: the first player behaviour through has ticked the world already.
        bridge.call("ensure_game_ticked", &[tick.to_variant()]);
        if clock_every > 0 && tick % clock_every == 0 {
            let body = bridge.call("_clock_bytes", &[]);
            bridge.call("_broadcast", &[clock_kind.to_variant(), body]);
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
        crate::calls::hit("GSSimBusesNet.ensure_ticked");
        bridge.set("_game_ticked_for", &tick.to_variant());
        if let Some(mut wire) = self.wire.clone() {
            wire.call("commands", &[bridge.get("_behaviours")]);
        }
        game.call("tick_once", &[tick.to_variant()]);
        // The toys where the physics left them, before the snapshot.
        if let Some(mut toys) = self.toy_net.clone() {
            toys.call("pull_list", &[bridge.get("_toy_nets")]);
        }
        // The hammer is swung from where the player ended the tick.
        if let Some(mut seats) = self.seats.clone() {
            seats.call(
                "swings",
                &[
                    bridge.get("_behaviours"),
                    game.to_variant(),
                    self.swing_button.to_variant(),
                ],
            );
        }
        // After the world moved them, before the snapshot is built.
        if let Some(mut props) = self.prop_net.clone() {
            props.call("pull_all", &[bridge.get("_bodies")]);
        }
        if let Some(mut seats) = self.seats.clone() {
            seats.call(
                "pull",
                &[
                    bridge.get("_behaviours"),
                    bridge.get("_bodies"),
                    game.get("spectate"),
                ],
            );
        }
    }

    /// One tick on a connected client: the command into the history, predicted, and sent.
    #[func]
    fn client_tick(&self, mut bridge: Gd<Object>, tick: i64, command: Gd<Object>, copies: i64) {
        crate::calls::hit("GSSimBusesNet.client_tick");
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
        packet.set("tick", &tick.to_variant());
        packet.set("delta", &dt.to_variant());
        packet.set("move", &command.to_variant());
        // Into the local history before predicting: reconciliation replays it.
        if let Some(mut inputs) = m::local_inputs(&mut net) {
            crate::gs_net::input_path::keep(&mut inputs, &packet);
        }
        if let Some(mut mine) = m::mine(&bridge, "local_player_id") {
            mine.set("last_move", &command.to_variant());
            // The local hammer's cooldown, which is drawn and not decided.
            if let Some(mut hammer) = m::held(&mine, "player").and_then(|p| m::held(&p, "hammer")) {
                hammer.call("advance", &[dt.to_variant()]);
            }
        }
        if let Some(mut out) = m::held(&bridge, "link") {
            link.send(&mut net, &mut out, &packet, copies);
        }
        // One predicted player, and nothing else: crates and buses are drawn from snapshots.
        if m::int(&bridge, "_client_ticked_for") != tick {
            bridge.set("_client_ticked_for", &tick.to_variant());
            crate::net_frame::predict_tick(&mut net, tick, &packet.to_variant());
            m::add(&mut game, "round_elapsed", dt);
        }
    }

    /// A replayed or fresh command onto the behaviour. An input that is not the game's command changes nothing.
    #[func]
    fn apply_input(&self, mut behaviour: Gd<Object>, input: Gd<Object>) {
        crate::calls::hit("GSSimBusesNet.apply_input");
        if m::held(&input, "move").is_none() {
            return;
        }
        behaviour.set("last_move", &input.get("move"));
    }

    /// One player's tick. On the authority the whole game ticks as one; a predicting client simulates its one player.
    /// A rider takes the command but is not walked: the bus's position comes from the server.
    #[func]
    fn simulate(&self, behaviour: Gd<Object>, tick: i64, delta: f64, timer_scale: f64) {
        crate::calls::hit("GSSimBusesNet.simulate");
        let Some(player) = m::held(&behaviour, "player") else {
            return;
        };
        if m::held(&behaviour, "identity").is_some_and(|i| i.get("is_authoritative").booleanize()) {
            if let Some(mut bridge) = m::held(&behaviour, "bridge") {
                bridge.call("ensure_game_ticked", &[tick.to_variant()]);
            }
        } else {
            let Some(mut controller) = m::held(&player, "controller") else {
                return;
            };
            if let Some(mut last) = m::held(&behaviour, "last_move") {
                controller.call("apply_command", &[last.call("duplicate_command", &[])]);
            }
            if !player.get("riding").booleanize() {
                controller.call("simulate_tick", &[tick.to_variant(), delta.to_variant()]);
            }
        }
        if let Some(mut wire) = self.wire.clone() {
            wire.call("pull", &[behaviour.to_variant(), timer_scale.to_variant()]);
        }
    }
}
