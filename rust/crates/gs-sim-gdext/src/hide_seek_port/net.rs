//! `GSSimHideSeekNet`: Hide n Seek's bridge tick on both ends and one predicted player's step (`HsNetBridge`,
//! `HsPlayerNet`).

use godot::prelude::*;

use crate::gs_net::match_link::{self as m, MatchLink};

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimHideSeekNet {
    /// The one seat wire every behaviour shares.
    wire: Option<Gd<Object>>,
    link: Option<MatchLink>,
    toy_net: Option<Gd<Object>>,
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimHideSeekNet {
    /// Once: the seat wire, [`MatchLink`]'s `kit` and the toy mirrors.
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
        crate::calls::hit("GSSimHideSeekNet.receive_input");
        match self.link.as_ref() {
            Some(link) => link.receive(net, &peers, peer_id, &payload, ack_bytes),
            None => Variant::nil(),
        }
    }

    #[func]
    fn server_tick(&self, mut bridge: Gd<Object>, tick: i64, clock_every: i64, clock_kind: i64) {
        crate::calls::hit("GSSimHideSeekNet.server_tick");
        bridge.set("_tick", &tick.to_variant());
        bridge.set("_game_ticked_for", &(-1).to_variant());
        if let Some(mut net) = m::held(&bridge, "net") {
            // The toys where the physics left them, before the snapshot goes.
            if let Some(mut toys) = self.toy_net.clone() {
                toys.call("pull_list", &[bridge.get("_toy_nets")]);
            }
            bridge.set("_in_server_tick", &true.to_variant());
            net.call("server_tick", &[tick.to_variant()]);
            bridge.set("_in_server_tick", &false.to_variant());
            m::forget_unregistered(&bridge, &net);
        }
        // Belt and braces: a server with nobody on it has no behaviours, and its round clock must still run.
        bridge.call("ensure_game_ticked", &[tick.to_variant()]);
        if clock_every > 0 && tick % clock_every == 0 {
            let body = bridge.call("_clock_body", &[]);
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
        crate::calls::hit("GSSimHideSeekNet.ensure_ticked");
        bridge.set("_game_ticked_for", &tick.to_variant());
        if let Some(mut wire) = self.wire.clone() {
            wire.call("commands", &[bridge.get("_behaviours")]);
        }
        game.call("tick_once", &[tick.to_variant()]);
        // Every player's feet after this tick, for the next ticks' rewinds.
        if let Some(mut hulls) = m::held(&game, "hull_view") {
            hulls.call("record", &[tick.to_variant()]);
        }
    }

    /// One tick on a connected client: the command into the history, predicted, and sent.
    #[func]
    fn client_tick(
        &self,
        mut bridge: Gd<Object>,
        tick: i64,
        command: Gd<Object>,
        copies: i64,
        seek_phase: i64,
    ) {
        crate::calls::hit("GSSimHideSeekNet.client_tick");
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
        let Some(mut inputs) = m::local_inputs(&mut net) else {
            return;
        };
        // A tick already sent (the clock stepped back) keeps its first command, the one the server took.
        let packet = match m::object(&inputs.call("peek", &[tick.to_variant()])) {
            Some(kept) => kept,
            None => {
                let Some(mut packet) = link.command() else {
                    return;
                };
                packet.set("tick", &tick.to_variant());
                packet.set("delta", &dt.to_variant());
                packet.set("move", &command.to_variant());
                if let Some(mut hulls) = m::held(&game, "hull_view") {
                    hulls.call(
                        "fill",
                        &[packet.to_variant(), tick.to_variant(), Variant::nil()],
                    );
                }
                crate::gs_net::input_path::keep(&mut inputs, &packet);
                packet
            }
        };
        if let Some(mut mine) = m::mine(&bridge, "local_player_id") {
            mine.set("last_move", &packet.get("move"));
            mine.set("last_view_q", &packet.get("view_lag_q"));
            mine.set("last_view_back", &packet.get("view_back"));
            mine.set("last_view_span", &packet.get("view_span"));
            mine.set("last_view_tick", &tick.to_variant());
        }
        // One predicted player, and nothing else; the doors first, posed for this tick.
        if m::int(&bridge, "_client_ticked_for") != tick {
            bridge.set("_client_ticked_for", &tick.to_variant());
            if let Some(mut doors) = m::held(&game, "map").and_then(|map| m::held(&map, "doors")) {
                doors.call("pose_at", &[tick.to_variant()]);
            }
            crate::net_frame::predict_tick(&mut net, tick, &packet.to_variant());
            m::add(&mut game, "phase_elapsed", dt);
            if m::int(&game, "phase") == seek_phase {
                m::add(&mut game, "seek_elapsed", dt);
            }
        }
        // Sent after predict_tick, which neutralises the command in place under the prediction hold.
        if let Some(mut out) = m::held(&bridge, "link") {
            link.send(&mut net, &mut out, &packet, copies);
        }
    }

    /// A replayed or fresh command onto the behaviour. An input that is not the game's command changes nothing.
    #[func]
    fn apply_input(&self, mut behaviour: Gd<Object>, input: Gd<Object>) {
        crate::calls::hit("GSSimHideSeekNet.apply_input");
        if m::held(&input, "move").is_none() {
            return;
        }
        behaviour.set("last_move", &input.get("move"));
        behaviour.set("last_view_q", &input.get("view_lag_q"));
        behaviour.set("last_view_back", &input.get("view_back"));
        behaviour.set("last_view_span", &input.get("view_span"));
        behaviour.set("last_view_tick", &input.get("tick"));
    }

    /// One player's tick. On the authority the whole game ticks as one; a predicting client simulates its one player
    /// with the hold modifier the server applies, which travels in the movement state.
    #[func]
    fn simulate(&self, behaviour: Gd<Object>, tick: i64, delta: f64, timer_scale: f64) {
        crate::calls::hit("GSSimHideSeekNet.simulate");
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
            if let Some(mut game) = m::held(&behaviour, "bridge").and_then(|b| m::held(&b, "game"))
            {
                let step = Callable::from_object_method(&controller, "simulate_tick")
                    .bind(&[tick.to_variant(), delta.to_variant()]);
                game.call(
                    "step_against_view",
                    &[
                        player.get("player_id"),
                        tick.to_variant(),
                        step.to_variant(),
                    ],
                );
            }
        }
        if let Some(mut wire) = self.wire.clone() {
            wire.call("pull", &[behaviour.to_variant(), timer_scale.to_variant()]);
        }
    }
}
