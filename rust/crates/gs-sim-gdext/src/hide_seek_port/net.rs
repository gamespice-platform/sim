//! `GSSimHideSeekNet`: Hide n Seek's bridge tick on both ends and one predicted player's step (`HsNetBridge`,
//! `HsPlayerNet`).
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use godot::prelude::*;

use crate::gs_net::match_link::{self as m, MatchLink};
use crate::gs_net::{game_io, game_link::Route};
use crate::net_bits::stream::GSSimNetReader;
use crate::stock::Stock;
use godot::builtin::AnyDictionary;
use gs_sim_snapshot::{Reader, Writer};
type Obj = Gd<Object>;
pub(crate) mod events;
#[cfg(feature = "net_bits")]
pub(crate) mod roster;
pub(crate) static BRIDGE: Stock = Stock::new(
    "hs_net_bridge_state.gd",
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
    ],
);
static DOORS: Stock = Stock::new("hs_doors.gd", &["pose_at"]);

/// `HsDoors.pose_at`: every door put where it is at a tick; doors that pose themselves are asked.
fn pose_doors(mut doors: Obj, tick: i64) {
    if DOORS.own(&doors) != 0 || doors.get("_own_posing").booleanize() {
        doors.call("pose_at", &[tick.to_variant()]);
    } else if let Ok(mut table) = doors
        .get("_state")
        .try_to::<Gd<crate::door_state::GSSimDoorState>>()
    {
        table.bind_mut().pose(
            tick,
            doors.get("_bodies").to(),
            doors.get("_reach").try_to().ok(),
        );
    }
}
pub(crate) fn ask_view(bridge: &Gd<Object>, kind: i64, body: &PackedByteArray) {
    CHANNEL.ask(bridge, kind, body);
}
pub(crate) static CHANNEL: m::Channel = m::Channel {
    event: "HsEvent",
    request: "HsRequest",
    event_name: "hs.event",
    request_name: "hs.request",
    request_bits: 4,
};
static GAME: Stock = Stock::new(
    "hs_game.gd",
    &["tick_once", "alive_on", "sides_are_playable"],
);
static HULL: Stock = Stock::new("hs_hull_view.gd", &["fill", "record"]);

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
    pub(crate) fn server_tick(
        &self,
        mut bridge: Gd<Object>,
        tick: i64,
        clock_every: i64,
        clock_kind: i64,
    ) {
        crate::calls::hit("GSSimHideSeekNet.server_tick");
        bridge.set("_tick", &tick.to_variant());
        bridge.set("_game_ticked_for", &(-1).to_variant());
        if let Some(net) = m::held(&bridge, "net") {
            // The toys where the physics left them, before the snapshot goes.
            if let Some(mut toys) = self.toy_net.clone() {
                if toys
                    .get("resource_path")
                    .stringify()
                    .to_string()
                    .ends_with("/gs_game_toy_net.gd")
                {
                    crate::body_mirror::GSSimBodyMirror::new_gd()
                        .bind()
                        .pull_list(bridge.get("_toy_nets").to());
                } else {
                    toys.call("pull_list", &[bridge.get("_toy_nets")]);
                }
            }
            bridge.set("_in_server_tick", &true.to_variant());
            crate::net_frame::server_tick(net.clone(), tick);
            bridge.set("_in_server_tick", &false.to_variant());
            m::forget_unregistered(&bridge, &net);
        }
        // Belt and braces: a server with nobody on it has no behaviours, and its round clock must still run.
        if BRIDGE.own(&bridge) & 128 == 0 {
            self.ensure_ticked(bridge.clone(), tick);
        } else {
            bridge.call("ensure_game_ticked", &[tick.to_variant()]);
        }
        if clock_every > 0 && tick % clock_every == 0 {
            let body = if BRIDGE.own(&bridge) & 4096 == 0 {
                clock(&bridge)
            } else {
                bridge.call("_clock_body", &[]).to::<PackedByteArray>()
            };
            broadcast(&bridge, clock_kind, &body);
        }
    }

    /// The whole world, once a tick.
    #[func]
    pub(crate) fn ensure_ticked(&self, mut bridge: Gd<Object>, tick: i64) {
        let Some(mut game) = m::held(&bridge, "game") else {
            return;
        };
        if m::int(&bridge, "_game_ticked_for") == tick {
            return;
        }
        crate::calls::hit("GSSimHideSeekNet.ensure_ticked");
        bridge.set("_game_ticked_for", &tick.to_variant());
        if let Some(mut wire) = self.wire.clone() {
            #[cfg(all(feature = "motor", feature = "net_pack", feature = "weapon_net"))]
            if let Ok(native) = wire.clone().try_cast::<crate::seat::GSSimSeatWire>() {
                native
                    .bind()
                    .commands(bridge.get("_behaviours").to::<AnyDictionary>());
            } else {
                wire.call("commands", &[bridge.get("_behaviours")]);
            }
            #[cfg(not(all(feature = "motor", feature = "net_pack", feature = "weapon_net")))]
            wire.call("commands", &[bridge.get("_behaviours")]);
        }
        if GAME.own(&game) & 1 != 0 {
            game.call("tick_once", &[tick.to_variant()]);
        } else {
            super::world::tick_once(&mut game, tick);
        }
        // Every player's feet after this tick, for the next ticks' rewinds.
        if let Some(mut hulls) = m::held(&game, "hull_view") {
            if HULL.own(&hulls) & 2 != 0 {
                hulls.call("record", &[tick.to_variant()]);
            } else {
                record(&game, &hulls, tick);
            }
        }
    }

    /// One tick on a connected client: the command into the history, predicted, and sent.
    #[func]
    pub(crate) fn client_tick(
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
        let Some(mut inputs) = m::local_inputs(&net) else {
            return;
        };
        // A tick already sent (the clock stepped back) keeps its first command, the one the server took.
        let packet = match m::peek(&inputs, tick) {
            Some(kept) => kept,
            None => {
                let Some(mut packet) = link.command() else {
                    return;
                };
                packet.set("tick", &tick.to_variant());
                packet.set("delta", &dt.to_variant());
                packet.set("move", &command.to_variant());
                if let Some(mut hulls) = m::held(&game, "hull_view") {
                    if HULL.own(&hulls) & 1 != 0 {
                        hulls.call(
                            "fill",
                            &[packet.to_variant(), tick.to_variant(), Variant::nil()],
                        );
                    } else if m::held(&game, "body_rules").is_some_and(|rules| {
                        rules.get("solid").booleanize() && rules.get("unlag").booleanize()
                    }) {
                        game_io::fill(&mut packet, &net, tick);
                    }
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
            if let Some(doors) = m::held(&game, "map").and_then(|map| m::held(&map, "doors")) {
                pose_doors(doors, tick);
            }
            crate::net_frame::predict_tick(&mut net, tick, &packet.to_variant());
            m::add(&mut game, "phase_elapsed", dt);
            if m::int(&game, "phase") == seek_phase {
                m::add(&mut game, "seek_elapsed", dt);
            }
        }
        // Sent after predict_tick, which neutralises the command in place under the prediction hold.
        if let Some(mut out) = m::held(&bridge, "link") {
            link.send(&net, &mut out, &packet, copies);
        }
    }

    /// A replayed or fresh command onto the behaviour. An input that is not the game's command changes nothing.
    #[func]
    pub(crate) fn apply_input(&self, mut behaviour: Gd<Object>, input: Gd<Object>) {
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
    pub(crate) fn simulate(&self, behaviour: Gd<Object>, tick: i64, delta: f64, timer_scale: f64) {
        crate::calls::hit("GSSimHideSeekNet.simulate");
        let Some(player) = m::held(&behaviour, "player") else {
            return;
        };
        if m::held(&behaviour, "identity").is_some_and(|i| i.get("is_authoritative").booleanize()) {
            if let Some(mut bridge) = m::held(&behaviour, "bridge") {
                if BRIDGE.own(&bridge) & 128 == 0 {
                    self.ensure_ticked(bridge, tick);
                } else {
                    bridge.call("ensure_game_ticked", &[tick.to_variant()]);
                }
            }
        } else {
            let Some(controller) = m::held(&player, "controller") else {
                return;
            };
            if let Some(last) = m::held(&behaviour, "last_move") {
                crate::controller_turn::give(&controller, &crate::command_copy::of(&last));
            }
            if let Some(game) = m::held(&behaviour, "bridge").and_then(|b| m::held(&b, "game")) {
                crate::hull_step::against(&game, &player.get("player_id"), tick, || {
                    crate::controller_turn::tick(&controller, tick, delta);
                });
            }
        }
        if let Some(mut wire) = self.wire.clone() {
            #[cfg(all(feature = "motor", feature = "net_pack", feature = "weapon_net"))]
            if let Ok(native) = wire.clone().try_cast::<crate::seat::GSSimSeatWire>() {
                native.bind().pull(behaviour, timer_scale);
                return;
            }
            wire.call("pull", &[behaviour.to_variant(), timer_scale.to_variant()]);
        }
    }
}

fn record(game: &Obj, hulls: &Obj, tick: i64) {
    if !m::held(game, "body_rules").is_some_and(|rules| rules.get("solid").booleanize()) {
        return;
    }
    let Some(mut view) = m::held(hulls, "view") else {
        return;
    };
    let rewind = m::held(game, "combat")
        .and_then(|combat| m::held(&combat, "config"))
        .map_or(1., |cfg| m::float(&cfg, "max_rewind_ms") / 1000.);
    let capacity = (rewind * m::int(game, "tick_rate") as f64).ceil() as i64 + 4;
    view.set("capacity", &capacity.to_variant());
    let Ok(round) = game
        .get("_round")
        .try_to::<Gd<super::rounds::GSSimHideRound>>()
    else {
        return;
    };
    let feet = round.bind().feet(game.get("players").to::<AnyDictionary>());
    #[cfg(feature = "hull_view")]
    crate::hull_view::check_grid(&mut view);
    #[cfg(feature = "hull_view")]
    if let Ok(native) = view
        .get("_native")
        .try_to::<Gd<crate::hull_view::GSSimHullView>>()
    {
        crate::hull_view::GSSimHullView::record(
            native,
            tick,
            feet.upcast_any_dictionary(),
            capacity,
            view.get("snap_fn").to::<Callable>(),
        );
        return;
    }
    view.call("record", &[tick.to_variant(), feet.to_variant()]);
}
fn native(bridge: &Obj) -> Option<Gd<GSSimHideSeekNet>> {
    m::held(bridge, "HsSeatWire")?.get("net").try_to().ok()
}
pub(crate) fn server_tick(bridge: &Obj, tick: i64) -> bool {
    if !BRIDGE.extends(bridge) || BRIDGE.own(bridge) & 64 != 0 {
        return false;
    }
    if let Some(native) = native(bridge) {
        native.bind().server_tick(bridge.clone(), tick, 32, 5);
    }
    true
}
pub(crate) fn incoming(bridge: &Obj, route: Route, peer: i64, payload: PackedByteArray) -> bool {
    match route {
        Route::Input if BRIDGE.own(bridge) & 16 == 0 => {
            game_io::input(bridge.clone(), peer, payload);
        }
        Route::Voice if BRIDGE.own(bridge) & 32 == 0 => {
            m::voice(bridge, peer, payload);
        }
        _ => return false,
    }
    true
}
fn broadcast(bridge: &Obj, kind: i64, body: &PackedByteArray) {
    if BRIDGE.own(bridge) & 512 != 0 {
        bridge
            .clone()
            .call("_broadcast", &[kind.to_variant(), body.to_variant()]);
    } else {
        CHANNEL.broadcast(bridge, kind, body);
    }
}
pub(crate) fn alive(game: &mut Obj, side: i64) -> i64 {
    if GAME.own(game) & 2 != 0 {
        return game.call("alive_on", &[side.to_variant()]).to::<i64>();
    }
    if !game.get("authoritative").booleanize() {
        let count = m::int(
            game,
            if side == 1 {
                "remote_hiders"
            } else {
                "remote_seekers"
            },
        );
        if count >= 0 {
            return count;
        }
    }
    let Ok(round) = game
        .get("_round")
        .try_to::<Gd<super::rounds::GSSimHideRound>>()
    else {
        return 0;
    };

    round.bind().left(
        game.get("players").to::<AnyDictionary>(),
        game.get("sides").to::<AnyDictionary>(),
        side,
    )
}
fn clock(bridge: &Obj) -> PackedByteArray {
    let Some(mut game) = m::held(bridge, "game") else {
        return PackedByteArray::new();
    };
    let mut w = Writer::new();
    w.write_varint(m::int(&game, "round_number"));
    for field in ["phase_elapsed", "seek_elapsed"] {
        w.write_float_range(m::float(&game, field).clamp(0., 1800.), 0., 1800., 15);
    }
    w.write_bits(m::int(&game, "phase").clamp(0, 7), 3);
    for side in [1, 2] {
        w.write_bits(alive(&mut game, side).clamp(0, 4095), 12);
    }
    let playable = if GAME.own(&game) & 4 != 0 {
        game.call("sides_are_playable", &[]).booleanize()
    } else if game.get("authoritative").booleanize() {
        game.get("players").to::<AnyDictionary>().len() >= 2
    } else {
        game.get("remote_playable").booleanize()
    };
    w.write_bits(i64::from(playable), 1);
    PackedByteArray::from(w.bytes)
}
fn adopt(bridge: &Obj, r: &mut Reader) {
    let Some(mut game) = m::held(bridge, "game") else {
        return;
    };
    let round = r.read_varint();
    let elapsed = r.read_float_range(0., 1800., 15);
    let seek = r.read_float_range(0., 1800., 15);
    let phase = r.read_bits(3);
    let hiders = r.read_bits(12);
    let seekers = r.read_bits(12);
    let playable = r.read_bits(1) != 0;
    if r.exhausted {
        return;
    }
    for (field, value) in [
        ("round_number", round),
        ("phase", phase),
        ("remote_hiders", hiders),
        ("remote_seekers", seekers),
    ] {
        game.set(field, &value.to_variant());
    }
    game.set("phase_elapsed", &elapsed.to_variant());
    game.set("seek_elapsed", &seek.to_variant());
    game.set("remote_playable", &playable.to_variant());
}
pub(crate) fn client(bridge: Obj, tick: i64, command: Option<Obj>) {
    let Some(native) = native(&bridge) else {
        return;
    };
    let command = command.or_else(|| {
        m::held(&bridge, "FpsCommand")?
            .call("new", &[])
            .try_to()
            .ok()
    });
    if let Some(command) = command {
        native.bind().client_tick(bridge, tick, command, 5, 2);
    }
}
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimHsBridge {
    base: Base<Node>,
}
#[godot_api]
impl GSSimHsBridge {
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
        m::voice(&this.upcast(), peer, payload)
    }
    #[func(gd_self)]
    fn _new_command(this: Gd<Self>) -> Option<Obj> {
        m::held(&this.upcast(), "HsNetCommand")?
            .call("new", &[])
            .try_to()
            .ok()
    }
    #[func(gd_self)]
    fn _broadcast(this: Gd<Self>, kind: i64, body: PackedByteArray) {
        CHANNEL.broadcast(&this.upcast(), kind, &body);
    }
    #[func(gd_self)]
    fn _tell(this: Gd<Self>, peer: i64, kind: i64, body: PackedByteArray) {
        CHANNEL.tell(&this.upcast(), peer, kind, &body);
    }
    #[func(gd_self)]
    fn _ask(this: Gd<Self>, kind: i64, body: PackedByteArray) {
        CHANNEL.ask(&this.upcast(), kind, &body);
    }
    #[func(gd_self)]
    fn server_tick(this: Gd<Self>, tick: i64) {
        let bridge = this.upcast::<Object>();
        if let Some(native) = native(&bridge) {
            native.bind().server_tick(bridge, tick, 32, 5);
        }
    }
    #[func(gd_self)]
    fn ensure_game_ticked(this: Gd<Self>, tick: i64) {
        let bridge = this.upcast::<Object>();
        if let Some(native) = native(&bridge) {
            native.bind().ensure_ticked(bridge, tick);
        }
    }
    #[func(gd_self)]
    fn client_tick(this: Gd<Self>, tick: i64, command: Option<Obj>) {
        client(this.upcast(), tick, command);
    }
    #[func(gd_self)]
    fn _clock_body(this: Gd<Self>) -> PackedByteArray {
        clock(&this.upcast())
    }
    #[func(gd_self)]
    fn _apply_clock(this: Gd<Self>, mut reader: Gd<GSSimNetReader>) {
        reader.bind_mut().cursor(|r| adopt(&this.upcast(), r));
    }
}
