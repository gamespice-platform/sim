//! `GSSimLookAtMeNet`: Look At Me's bridge tick on both ends and one predicted player's step (`LmNetBridge`,
//! `LmPlayerNet`).

use super::{look::GSSimLookAtMeLook, tick::GSSimLookAtMeTick};
use crate::gs_net::{
    game_io,
    game_link::{Route, send},
};
use crate::stock::Stock;
use godot::prelude::*;
type Obj = Gd<Object>;
pub(crate) static BRIDGE: Stock = Stock::new(
    "lm_net_bridge_client.gd",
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
    ],
);
static GAME: Stock = Stock::new("lm_game.gd", &["step"]);
static PERSON: Stock = Stock::new("lm_player.gd", &["carry_lift"]);
fn driver(bridge: &Obj) -> Option<Gd<GSSimLookAtMeNet>> {
    bridge.get("_lm_net").try_to().ok()
}
pub(crate) fn server(bridge: &Obj, tick: i64) -> bool {
    if !BRIDGE.extends(bridge) || BRIDGE.own(bridge) & 64 != 0 {
        return false;
    }
    if let Some(net) = driver(bridge) {
        net.bind().server_tick(bridge.clone(), tick);
    }
    true
}
pub(crate) fn client(bridge: &Obj, tick: i64, command: &Obj) -> bool {
    if !BRIDGE.extends(bridge) || BRIDGE.own(bridge) & 256 != 0 {
        return false;
    }
    if let Some(net) = driver(bridge) {
        net.bind()
            .client_tick(bridge.clone(), tick, command.clone(), 5);
    }
    true
}
fn input(bridge: &Obj, peer: i64, payload: PackedByteArray) -> Variant {
    let Some(driver) = driver(bridge) else {
        return Variant::nil();
    };
    driver.bind().receive_input(
        m::held(bridge, "net"),
        bridge.get("_key_of_peer").to(),
        peer,
        payload,
        4,
    )
}
fn voice(bridge: &Obj, peer: i64, payload: PackedByteArray) -> Variant {
    let mut bridge = bridge.clone();
    if m::held(&bridge, "net").is_some_and(|net| net.get("is_server").booleanize()) {
        if let Ok(relay) = bridge.get("voice_relay_fn").try_to::<Callable>()
            && relay.is_valid()
        {
            relay.call(&[peer.to_variant(), payload.to_variant()]);
        }
    } else {
        bridge.emit_signal("voice_arrived", &[payload.to_variant()]);
    }
    m::held(&bridge, "_io_result").map_or_else(Variant::nil, |mut result| {
        result.call("success", &[true.to_variant()])
    })
}
pub(crate) fn incoming(bridge: &Obj, route: Route, peer: i64, payload: PackedByteArray) -> bool {
    match route {
        Route::Input if BRIDGE.own(bridge) & 16 == 0 => {
            input(bridge, peer, payload);
        }
        Route::Voice if BRIDGE.own(bridge) & 32 == 0 => {
            voice(bridge, peer, payload);
        }
        _ => return false,
    }
    true
}
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimLmBridge {
    base: Base<Node>,
}
#[godot_api]
impl GSSimLmBridge {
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
        input(&this.upcast(), peer, payload)
    }
    #[func(gd_self)]
    fn receive_voice(this: Gd<Self>, peer: i64, payload: PackedByteArray) -> Variant {
        voice(&this.upcast(), peer, payload)
    }
    #[func(gd_self)]
    fn send_voice_up(this: Gd<Self>, payload: PackedByteArray) {
        if let Some(mut link) = m::held(&this.upcast(), "link") {
            send(&mut link, Route::Voice, 1, payload);
        }
    }
    #[func(gd_self)]
    fn server_tick(this: Gd<Self>, tick: i64) {
        let bridge = this.upcast::<Object>();
        if let Some(net) = driver(&bridge) {
            net.bind().server_tick(bridge, tick);
        }
    }
    #[func(gd_self)]
    fn ensure_game_ticked(this: Gd<Self>, tick: i64) {
        let bridge = this.upcast::<Object>();
        if let Some(net) = driver(&bridge) {
            net.bind().ensure_ticked(bridge, tick);
        }
    }
    #[func(gd_self)]
    fn client_tick(this: Gd<Self>, tick: i64, command: Option<Obj>) {
        let bridge = this.upcast::<Object>();
        let Some(net) = driver(&bridge) else {
            return;
        };
        let command = command.or_else(|| {
            m::held(&bridge, "FpsCommand")?
                .call("new", &[])
                .try_to()
                .ok()
        });
        if let Some(command) = command {
            net.bind().client_tick(bridge, tick, command, 5);
        }
    }
}

use crate::gs_net::match_link::{self as m, MatchLink};

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimLookAtMeNet {
    /// The one seat wire every behaviour shares.
    wire: Option<Gd<Object>>,
    link: Option<MatchLink>,
    _base: Base<RefCounted>,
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
        if let Some(net) = m::held(&bridge, "net") {
            crate::net_frame::server_tick(net, tick);
        }
        self.ensure(bridge, tick);
    }

    fn ensure(&self, mut bridge: Obj, tick: i64) {
        if BRIDGE.own(&bridge) & 128 != 0 {
            bridge.call("ensure_game_ticked", &[tick.to_variant()]);
        } else {
            self.ensure_ticked(bridge, tick);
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
        crate::calls::hit("GSSimLookAtMeNet.ensure_ticked");
        bridge.set("_game_ticked_for", &tick.to_variant());
        if let Some(mut wire) = self.wire.clone() {
            #[cfg(all(feature = "motor", feature = "net_pack", feature = "weapon_net"))]
            if let Ok(seat) = wire.clone().try_cast::<crate::seat::GSSimSeatWire>() {
                seat.bind().commands(bridge.get("_behaviours").to());
            } else {
                wire.call("commands", &[bridge.get("_behaviours")]);
            }
            #[cfg(not(all(feature = "motor", feature = "net_pack", feature = "weapon_net")))]
            wire.call("commands", &[bridge.get("_behaviours")]);
        }
        // The house's tick is the server's: step() counts one, so it starts one short. The witches are posed from it
        // on both ends.
        let Some(net) = m::held(&bridge, "net") else {
            return;
        };
        let delta = m::tick_duration(&net);
        if GAME.own(&game) != 0 {
            game.set("tick", &(tick - 1).to_variant());
            game.call("step", &[delta.to_variant()]);
        } else {
            game.set("tick", &tick.to_variant());
            if let Ok(ticker) = game.get("_ticker").try_to::<Gd<GSSimLookAtMeTick>>() {
                ticker.bind().step(game, delta);
            }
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
            crate::gs_net::input_path::keep(&mut inputs, &packet);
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
            crate::net_frame::predict_tick(&mut net, tick, &packet.to_variant());
        }
    }

    /// A replayed or fresh command onto the behaviour. An input that is not the game's command changes nothing.
    #[func]
    pub(crate) fn apply_input(&self, mut behaviour: Gd<Object>, input: Gd<Object>) {
        crate::calls::hit("GSSimLookAtMeNet.apply_input");
        if m::held(&input, "move").is_none() {
            return;
        }
        behaviour.set("last_move", &input.get("move"));
    }

    /// One player's tick. On the authority the whole game ticks as one; a predicting client simulates its one player:
    /// the same controller, the same command, the same doors excluded.
    #[func]
    pub(crate) fn simulate(&self, behaviour: Gd<Object>, tick: i64, delta: f64, timer_scale: f64) {
        crate::calls::hit("GSSimLookAtMeNet.simulate");
        let Some(mut player) = m::held(&behaviour, "player") else {
            return;
        };
        if m::held(&behaviour, "identity").is_some_and(|i| i.get("is_authoritative").booleanize()) {
            if let Some(bridge) = m::held(&behaviour, "bridge") {
                self.ensure(bridge, tick);
            }
        } else {
            let Some(controller) = m::held(&player, "controller") else {
                return;
            };
            if let Some(last) = m::held(&behaviour, "last_move") {
                crate::controller_turn::give(&controller, &crate::command_copy::of(&last));
            }
            if PERSON.own(&player) != 0 {
                player.call("carry_lift", &[tick.to_variant()]);
            } else if let (Some(level), Ok(lifter)) = (
                m::held(&player, "lift_level")
                    .and_then(|level| level.try_cast::<godot::classes::Node3D>().ok()),
                player.get("_lifter").try_to::<Gd<GSSimLookAtMeLook>>(),
            ) {
                let rate = m::int(&player, "tick_rate");
                GSSimLookAtMeLook::lift(lifter, player, level, tick, rate);
            }
            crate::controller_turn::tick(&controller, tick, delta);
        }
        if let Some(mut wire) = self.wire.clone() {
            #[cfg(all(feature = "motor", feature = "net_pack", feature = "weapon_net"))]
            if let Ok(seat) = wire.clone().try_cast::<crate::seat::GSSimSeatWire>() {
                seat.bind().pull(behaviour, timer_scale);
                return;
            }
            wire.call("pull", &[behaviour.to_variant(), timer_scale.to_variant()]);
        }
    }
}

#[cfg(all(feature = "motor", feature = "net_pack", feature = "weapon_net"))]
static PLAYER: Stock = Stock::new(
    "lm_player_net.gd",
    &["_net_state_applied", "_net_interpolated"],
);
#[cfg(all(feature = "motor", feature = "net_pack", feature = "weapon_net"))]
pub(crate) fn listens(behaviour: &Obj) -> bool {
    PLAYER.extends(behaviour)
}
#[cfg(all(feature = "motor", feature = "net_pack", feature = "weapon_net"))]
pub(crate) fn update(behaviour: &Obj, tick: i64, interpolated: bool) -> bool {
    if !PLAYER.extends(behaviour) || PLAYER.own(behaviour) & if interpolated { 2 } else { 1 } != 0 {
        return false;
    }
    if m::held(behaviour, "player").is_none() {
        return true;
    }
    let Some(bridge) = m::held(behaviour, "bridge") else {
        return false;
    };
    let Some(seat) = driver(&bridge)
        .and_then(|net| net.bind().wire.clone())
        .and_then(|wire| wire.try_cast::<crate::seat::GSSimSeatWire>().ok())
    else {
        return false;
    };
    let scale = m::held(&bridge, "Movement").map_or(1., |sync| m::float(&sync, "timer_scale"));
    if interpolated {
        seat.bind().interpolated(behaviour.clone(), scale);
    } else {
        seat.bind().applied(behaviour.clone(), tick, scale, false);
    }
    true
}
