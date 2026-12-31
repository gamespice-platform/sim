//! `GSSimDeathrunNet`: Deathrun's bridge tick on both ends and one predicted player's step (`DrNetBridge`,
//! `DrPlayerNet`).

use godot::prelude::*;

use crate::gs_net::match_link::{self as m, MatchLink};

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
        crate::calls::hit("GSSimDeathrunNet.ensure_ticked");
        bridge.set("_game_ticked_for", &tick.to_variant());
        if let Some(mut wire) = self.wire.clone() {
            wire.call("commands", &[bridge.get("_behaviours")]);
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
            hulls.call("record", &[tick.to_variant()]);
        }
        // The toys where the physics left them, before the snapshot.
        if let Some(mut mirror) = self
            .toy_net
            .clone()
            .and_then(|mut script| m::object(&script.call("mirror", &[])))
        {
            mirror.call("pull_list", &[bridge.get("_toy_pull")]);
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
            hulls.call("fill", &[packet.to_variant(), tick.to_variant(), who]);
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
    fn apply_input(&self, mut behaviour: Gd<Object>, input: Gd<Object>) {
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
    fn simulate(&self, behaviour: Gd<Object>, tick: i64, delta: f64, timer_scale: f64) {
        crate::calls::hit("GSSimDeathrunNet.simulate");
        let Some(mut player) = m::held(&behaviour, "player") else {
            return;
        };
        if m::held(&behaviour, "identity").is_some_and(|i| i.get("is_authoritative").booleanize()) {
            if let Some(mut bridge) = m::held(&behaviour, "bridge") {
                bridge.call("ensure_game_ticked", &[tick.to_variant()]);
            }
        } else if player.call("is_alive", &[]).booleanize() && !player.get("watching").booleanize()
        {
            let Some(controller) = m::held(&player, "controller") else {
                return;
            };
            if let Some(last) = m::held(&behaviour, "last_move") {
                crate::controller_turn::give(&controller, &crate::command_copy::of(&last));
            }
            if let Some(game) = m::held(&behaviour, "bridge").and_then(|b| m::held(&b, "game")) {
                crate::hull_step::against(&game, &player.get("player_id"), tick, || {
                    let args = [tick.to_variant(), delta.to_variant()];
                    player.clone().call("step_controller", &args);
                });
            }
        }
        if let Some(mut wire) = self.wire.clone() {
            wire.call("pull", &[behaviour.to_variant(), timer_scale.to_variant()]);
        }
    }
}
