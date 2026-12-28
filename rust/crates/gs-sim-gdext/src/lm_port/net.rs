//! `GSSimLookAtMeNet`: Look At Me's bridge tick on both ends and one predicted player's step (`LmNetBridge`,
//! `LmPlayerNet`).

use godot::prelude::*;

use crate::gs_net::match_link::{self as m, MatchLink};

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimLookAtMeNet {
    /// The one seat wire every behaviour shares.
    wire: Option<Gd<Object>>,
    link: Option<MatchLink>,
    base: Base<RefCounted>,
}

#[godot_api]
impl GSSimLookAtMeNet {
    /// Once: the seat wire, [`MatchLink`]'s `kit`.
    #[func]
    fn setup(&mut self, wire: Option<Gd<Object>>, kit: VarArray) {
        self.wire = wire;
        self.link = MatchLink::new(&kit);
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
        crate::calls::hit("GSSimLookAtMeNet.receive_input");
        match self.link.as_ref() {
            Some(link) => link.receive(net, &peers, peer_id, &payload, ack_bytes),
            None => Variant::nil(),
        }
    }

    #[func]
    fn server_tick(&self, mut bridge: Gd<Object>, tick: i64) {
        crate::calls::hit("GSSimLookAtMeNet.server_tick");
        bridge.set("_game_ticked_for", &(-1).to_variant());
        if let Some(mut net) = m::held(&bridge, "net") {
            net.call("server_tick", &[tick.to_variant()]);
        }
        // A server with nobody on it has no behaviours to do it; the witches keep walking.
        bridge.call("ensure_game_ticked", &[tick.to_variant()]);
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
        crate::calls::hit("GSSimLookAtMeNet.ensure_ticked");
        bridge.set("_game_ticked_for", &tick.to_variant());
        if let Some(mut wire) = self.wire.clone() {
            wire.call("commands", &[bridge.get("_behaviours")]);
        }
        // The house's tick is the server's: step() counts one, so it starts one short. The witches are posed from it
        // on both ends.
        game.set("tick", &(tick - 1).to_variant());
        if let Some(net) = m::held(&bridge, "net") {
            game.call("step", &[m::tick_duration(&net).to_variant()]);
        }
    }

    /// One tick on a connected client: the command into the history, predicted, and sent.
    #[func]
    fn client_tick(&self, mut bridge: Gd<Object>, tick: i64, command: Gd<Object>, copies: i64) {
        crate::calls::hit("GSSimLookAtMeNet.client_tick");
        let Some(mut net) = m::held(&bridge, "net") else {
            return;
        };
        let Some(mut game) = m::held(&bridge, "game") else {
            return;
        };
        if net.get("is_server").booleanize() {
            return;
        }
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
        if let Some(mut inputs) = m::local_inputs(&mut net) {
            inputs.call("push", &[packet.to_variant()]);
        }
        if let Some(mut mine) = m::mine(&bridge, "local_key") {
            mine.set("last_move", &command.to_variant());
        }
        if let Some(mut out) = m::held(&bridge, "link") {
            link.send(&mut net, &mut out, &packet, copies);
        }
        if m::int(&bridge, "_client_ticked_for") != tick {
            bridge.set("_client_ticked_for", &tick.to_variant());
            game.set("tick", &tick.to_variant());
            net.call("predict_tick", &[tick.to_variant(), packet.to_variant()]);
        }
    }

    /// A replayed or fresh command onto the behaviour. An input that is not the game's command changes nothing.
    #[func]
    fn apply_input(&self, mut behaviour: Gd<Object>, input: Gd<Object>) {
        crate::calls::hit("GSSimLookAtMeNet.apply_input");
        if m::held(&input, "move").is_none() {
            return;
        }
        behaviour.set("last_move", &input.get("move"));
    }

    /// One player's tick. On the authority the whole game ticks as one; a predicting client simulates its one player:
    /// the same controller, the same command, the same doors excluded.
    #[func]
    fn simulate(
        &self,
        behaviour: Gd<Object>,
        tick: i64,
        delta: f64,
        timer_scale: f64,
    ) {
        crate::calls::hit("GSSimLookAtMeNet.simulate");
        let Some(mut player) = m::held(&behaviour, "player") else {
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
            player.call("carry_lift", &[tick.to_variant()]);
            controller.call("simulate_tick", &[tick.to_variant(), delta.to_variant()]);
        }
        if let Some(mut wire) = self.wire.clone() {
            wire.call("pull", &[behaviour.to_variant(), timer_scale.to_variant()]);
        }
    }
}
