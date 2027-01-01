//! `GSSimBusesNet`: Buses from Hell's bridge tick on both ends and one predicted player's step (`BfhNetBridge`,
//! `BfhPlayerNet`).

use godot::builtin::AnyDictionary;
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

    /// One voice frame, either way: relayed on the server, played on a client. A `GSResult`.
    #[func]
    fn receive_voice(&self, bridge: Gd<Object>, peer: i64, payload: PackedByteArray) -> Variant {
        m::voice(&bridge, peer, payload)
    }

    #[func]
    pub(crate) fn server_tick(
        &self,
        mut bridge: Gd<Object>,
        tick: i64,
        clock_every: i64,
        clock_kind: i64,
    ) {
        crate::calls::hit("GSSimBusesNet.server_tick");
        bridge.set("_tick", &tick.to_variant());
        bridge.set("_game_ticked_for", &(-1).to_variant());
        if let Some(net) = m::held(&bridge, "net") {
            crate::net_frame::server_tick(net, tick);
        }
        // Belt and braces: the first player behaviour through has ticked the world already.
        if BRIDGE.own(&bridge) & 2 != 0 {
            bridge.call("ensure_game_ticked", &[tick.to_variant()]);
        } else {
            self.ensure_ticked(bridge.clone(), tick)
        }
        if clock_every > 0 && tick % clock_every == 0 {
            #[cfg(all(
                feature = "buses",
                feature = "vehicle",
                feature = "playlot",
                feature = "motor",
                feature = "volumes",
                feature = "events",
                feature = "players",
                feature = "weapon",
                feature = "present",
                feature = "killview",
                feature = "hull_view",
                feature = "rank",
                feature = "net_bits",
                feature = "net_core",
                feature = "snapshot",
                feature = "net_pack",
                feature = "weapon_net"
            ))]
            {
                let own = BRIDGE.own(&bridge);
                let body: PackedByteArray = if own & 4 != 0 {
                    bridge.call("_clock_bytes", &[]).to()
                } else if let Some(mut game) = m::held(&bridge, "game") {
                    clock(&mut game)
                } else {
                    return;
                };
                if own & 24 != 0 {
                    bridge.call("_broadcast", &[clock_kind.to_variant(), body.to_variant()]);
                } else {
                    CHANNEL.broadcast(&bridge, clock_kind, &body);
                }
            }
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
        crate::calls::hit("GSSimBusesNet.ensure_ticked");
        bridge.set("_game_ticked_for", &tick.to_variant());
        if let Some(mut wire) = self.wire.clone() {
            #[cfg(all(feature = "motor", feature = "net_pack", feature = "weapon_net"))]
            if let Ok(native) = wire.clone().try_cast::<crate::seat::GSSimSeatWire>() {
                native.bind().commands(bridge.get("_behaviours").to());
            } else {
                wire.call("commands", &[bridge.get("_behaviours")]);
            }
            #[cfg(not(all(feature = "motor", feature = "net_pack", feature = "weapon_net")))]
            wire.call("commands", &[bridge.get("_behaviours")]);
        }
        #[cfg(all(
            feature = "buses",
            feature = "vehicle",
            feature = "playlot",
            feature = "motor",
            feature = "volumes",
            feature = "events",
            feature = "players",
            feature = "weapon",
            feature = "present",
            feature = "killview",
            feature = "hull_view",
            feature = "rank",
            feature = "net_bits",
            feature = "net_core",
            feature = "snapshot",
            feature = "net_pack",
            feature = "weapon_net"
        ))]
        if super::world::GAME.extends(&game) && super::world::GAME.own(&game) & 2048 == 0 {
            super::world::tick_once(&mut game, tick)
        } else {
            game.call("tick_once", &[tick.to_variant()]);
        }
        #[cfg(not(all(
            feature = "buses",
            feature = "vehicle",
            feature = "playlot",
            feature = "motor",
            feature = "volumes",
            feature = "events",
            feature = "players",
            feature = "weapon",
            feature = "present",
            feature = "killview",
            feature = "hull_view",
            feature = "rank",
            feature = "net_bits",
            feature = "net_core",
            feature = "snapshot",
            feature = "net_pack",
            feature = "weapon_net"
        )))]
        game.call("tick_once", &[tick.to_variant()]);
        // The toys where the physics left them, before the snapshot.
        if self.toy_net.is_some() {
            crate::body_mirror::GSSimBodyMirror::new_gd()
                .bind()
                .pull_list(bridge.get("_toy_nets").to());
        }
        // The hammer is swung from where the player ended the tick.
        if let Some(seats) = self
            .seats
            .as_ref()
            .and_then(|s| s.clone().try_cast::<super::seats::GSSimBusesSeats>().ok())
        {
            seats.bind().swings(
                bridge.get("_behaviours").to(),
                game.clone(),
                self.swing_button,
            );
        }
        // After the world moved them, before the snapshot is built.
        if self.prop_net.is_some() {
            crate::body_mirror::GSSimBodyMirror::new_gd()
                .bind()
                .pull_all(bridge.get("_bodies").to());
        }
        if let Some(seats) = self
            .seats
            .as_ref()
            .and_then(|s| s.clone().try_cast::<super::seats::GSSimBusesSeats>().ok())
        {
            seats.bind().pull(
                bridge.get("_behaviours").to(),
                bridge.get("_bodies").to(),
                m::held(&game, "spectate"),
            );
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
    ) {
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
                super::tick::cool_hammer(&mut hammer, dt);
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
    pub(crate) fn apply_input(&self, mut behaviour: Gd<Object>, input: Gd<Object>) {
        crate::calls::hit("GSSimBusesNet.apply_input");
        if m::held(&input, "move").is_none() {
            return;
        }
        behaviour.set("last_move", &input.get("move"));
    }

    /// One player's tick. On the authority the whole game ticks as one; a predicting client simulates its one player.
    /// A rider takes the command but is not walked: the bus's position comes from the server.
    #[func]
    pub(crate) fn simulate(&self, behaviour: Gd<Object>, tick: i64, delta: f64, timer_scale: f64) {
        crate::calls::hit("GSSimBusesNet.simulate");
        let Some(player) = m::held(&behaviour, "player") else {
            return;
        };
        if m::held(&behaviour, "identity").is_some_and(|i| i.get("is_authoritative").booleanize()) {
            if let Some(mut bridge) = m::held(&behaviour, "bridge") {
                if BRIDGE.own(&bridge) & 2 != 0 {
                    bridge.call("ensure_game_ticked", &[tick.to_variant()]);
                } else {
                    self.ensure_ticked(bridge, tick)
                }
            }
        } else {
            let Some(controller) = m::held(&player, "controller") else {
                return;
            };
            if let Some(last) = m::held(&behaviour, "last_move") {
                crate::controller_turn::give(&controller, &crate::command_copy::of(&last));
            }
            if !player.get("riding").booleanize() {
                crate::controller_turn::tick(&controller, tick, delta);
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

static BRIDGE: crate::stock::Stock = crate::stock::Stock::new(
    "bfh_net_bridge.gd",
    &[
        "server_tick",
        "ensure_game_ticked",
        "_clock_bytes",
        "_broadcast",
        "_tell",
        "client_tick",
        "receive_input",
    ],
);

#[cfg(all(
    feature = "buses",
    feature = "vehicle",
    feature = "playlot",
    feature = "motor",
    feature = "volumes",
    feature = "events",
    feature = "players",
    feature = "weapon",
    feature = "present",
    feature = "killview",
    feature = "hull_view",
    feature = "rank",
    feature = "net_bits",
    feature = "net_core",
    feature = "snapshot",
    feature = "net_pack",
    feature = "weapon_net"
))]
static CHANNEL: m::Channel = m::Channel {
    event: "_event_type",
    request: "_request_type",
    event_name: "bfh.event",
    request_name: "bfh.request",
    request_bits: 4,
};

#[cfg(all(
    feature = "buses",
    feature = "vehicle",
    feature = "playlot",
    feature = "motor",
    feature = "volumes",
    feature = "events",
    feature = "players",
    feature = "weapon",
    feature = "present",
    feature = "killview",
    feature = "hull_view",
    feature = "rank",
    feature = "net_bits",
    feature = "net_core",
    feature = "snapshot",
    feature = "net_pack",
    feature = "weapon_net"
))]
pub(crate) fn server_tick(bridge: &Gd<Object>, tick: i64) -> bool {
    if !BRIDGE.extends(bridge) || BRIDGE.own(bridge) & 1 != 0 {
        return false;
    }
    if let Ok(native) = bridge.get("_wire").try_to::<Gd<GSSimBusesNet>>() {
        native.bind().server_tick(bridge.clone(), tick, 30, 7);
    }
    true
}

#[cfg(all(
    feature = "buses",
    feature = "vehicle",
    feature = "playlot",
    feature = "motor",
    feature = "volumes",
    feature = "events",
    feature = "players",
    feature = "weapon",
    feature = "present",
    feature = "killview",
    feature = "hull_view",
    feature = "rank",
    feature = "net_bits",
    feature = "net_core",
    feature = "snapshot",
    feature = "net_pack",
    feature = "weapon_net"
))]
pub(crate) fn client_tick(bridge: &Gd<Object>, tick: i64, command: &Gd<Object>) -> bool {
    if !BRIDGE.extends(bridge) || BRIDGE.own(bridge) & 32 != 0 {
        return false;
    }
    if let Ok(native) = bridge.get("_wire").try_to::<Gd<GSSimBusesNet>>() {
        native
            .bind()
            .client_tick(bridge.clone(), tick, command.clone(), 5);
    }
    true
}

#[cfg(all(
    feature = "buses",
    feature = "vehicle",
    feature = "playlot",
    feature = "motor",
    feature = "volumes",
    feature = "events",
    feature = "players",
    feature = "weapon",
    feature = "present",
    feature = "killview",
    feature = "hull_view",
    feature = "rank",
    feature = "net_bits",
    feature = "net_core",
    feature = "snapshot",
    feature = "net_pack",
    feature = "weapon_net"
))]
pub(crate) fn player_update(behaviour: &Gd<Object>, tick: i64, operation: u8) -> bool {
    static PLAYER: crate::stock::Stock = crate::stock::Stock::new(
        "bfh_player_net.gd",
        &["pull", "_net_state_applied", "_net_interpolated"],
    );
    if !PLAYER.extends(behaviour) || PLAYER.own(behaviour) & (1 << operation) != 0 {
        return false;
    }
    let Some(player) = m::held(behaviour, "player") else {
        return true;
    };
    let scale = m::held(behaviour, "_scale").map_or(0., |sync| m::float(&sync, "timer_scale"));
    if let Ok(wire) = behaviour
        .get("_seat_wire")
        .try_to::<Gd<crate::seat::GSSimSeatWire>>()
    {
        match operation {
            0 => wire.bind().pull(behaviour.clone(), scale),
            1 => wire.bind().applied(
                behaviour.clone(),
                tick,
                scale,
                behaviour.get("net_riding").booleanize(),
            ),
            _ => wire.bind().interpolated(behaviour.clone(), scale),
        }
    }
    if operation == 1
        && player.is_instance_valid()
        && let Ok(watched) = behaviour
            .get("_watched")
            .try_to::<Gd<super::seats::GSSimBusesSeats>>()
    {
        watched
            .bind()
            .adopt(behaviour.clone(), m::held(behaviour, "bridge"));
    }
    true
}

#[cfg(all(
    feature = "buses",
    feature = "vehicle",
    feature = "playlot",
    feature = "motor",
    feature = "volumes",
    feature = "events",
    feature = "players",
    feature = "weapon",
    feature = "present",
    feature = "killview",
    feature = "hull_view",
    feature = "rank",
    feature = "net_bits",
    feature = "net_core",
    feature = "snapshot",
    feature = "net_pack",
    feature = "weapon_net"
))]
pub(crate) fn covered(host: &mut Gd<Object>) -> bool {
    static CLIENT: crate::stock::Stock = crate::stock::Stock::new("bfh_client.gd", &["_covered"]);
    if CLIENT.own(host) != 0 {
        return host.call("_covered", &[]).booleanize();
    }
    m::held(host, "gate").is_some_and(|gate| m::int(&gate, "_state") != 2)
}

#[cfg(all(
    feature = "buses",
    feature = "vehicle",
    feature = "playlot",
    feature = "motor",
    feature = "volumes",
    feature = "events",
    feature = "players",
    feature = "weapon",
    feature = "present",
    feature = "killview",
    feature = "hull_view",
    feature = "rank",
    feature = "net_bits",
    feature = "net_core",
    feature = "snapshot",
    feature = "net_pack",
    feature = "weapon_net"
))]
pub(crate) fn roaming(host: &mut Gd<Object>) -> bool {
    static CLIENT: crate::stock::Stock = crate::stock::Stock::new("bfh_client.gd", &["is_roaming"]);
    if !CLIENT.extends(host) || CLIENT.own(host) != 0 {
        return host.call("is_roaming", &[]).booleanize();
    }
    mode(host) == 6
}

#[cfg(all(
    feature = "buses",
    feature = "vehicle",
    feature = "playlot",
    feature = "motor",
    feature = "volumes",
    feature = "events",
    feature = "players",
    feature = "weapon",
    feature = "present",
    feature = "killview",
    feature = "hull_view",
    feature = "rank",
    feature = "net_bits",
    feature = "net_core",
    feature = "snapshot",
    feature = "net_pack",
    feature = "weapon_net"
))]
pub(super) fn mode(host: &Gd<Object>) -> i64 {
    let Some(spectate) = m::held(host, "game").and_then(|game| m::held(&game, "spectate")) else {
        return 0;
    };
    let Some(player) = m::held(host, "player") else {
        return 0;
    };
    crate::spectate_camera::host::watching(&spectate, &player.get("player_id").stringify()).0
}

#[cfg(all(
    feature = "buses",
    feature = "vehicle",
    feature = "playlot",
    feature = "motor",
    feature = "volumes",
    feature = "events",
    feature = "players",
    feature = "weapon",
    feature = "present",
    feature = "killview",
    feature = "hull_view",
    feature = "rank",
    feature = "net_bits",
    feature = "net_core",
    feature = "snapshot",
    feature = "net_pack",
    feature = "weapon_net"
))]
pub(super) fn counts(game: &mut Gd<Object>) -> (i64, i64) {
    use super::world::flag;
    static GAME: crate::stock::Stock = crate::stock::Stock::new(
        "bfh_game.gd",
        &["crates_left", "alive_runners", "runners", "_players_on"],
    );
    let own = GAME.own(game);
    let cover = if own & 1 != 0 {
        game.call("crates_left", &[]).to()
    } else if !flag(game, "authoritative") && m::int(game, "remote_cover") >= 0 {
        m::int(game, "remote_cover")
    } else if let Some(props) = m::held(game, "props") {
        props
            .get("_props")
            .to::<AnyDictionary>()
            .values_shared()
            .filter_map(|v| v.try_to::<Gd<Object>>().ok())
            .filter(|p| {
                flag(p, "alive")
                    && m::held(p, "node").is_some()
                    && m::held(p, "def").is_some_and(|d| d.get("id").to_string() == "crate")
            })
            .count() as i64
    } else {
        0
    };
    let alive = if own & 14 != 0 {
        game.call("alive_runners", &[]).to()
    } else {
        let sides = game.get("sides").to::<AnyDictionary>();
        game.get("players")
            .to::<AnyDictionary>()
            .iter_shared()
            .filter(|(id, v)| {
                sides.get(id).is_some_and(|n| n.to::<i64>() == 2)
                    && v.try_to::<Gd<Object>>()
                        .ok()
                        .and_then(|p| m::held(&p, "health"))
                        .is_some_and(|h| flag(&h, "alive"))
            })
            .count() as i64
    };
    (cover, alive)
}

#[cfg(all(
    feature = "buses",
    feature = "vehicle",
    feature = "playlot",
    feature = "motor",
    feature = "volumes",
    feature = "events",
    feature = "players",
    feature = "weapon",
    feature = "present",
    feature = "killview",
    feature = "hull_view",
    feature = "rank",
    feature = "net_bits",
    feature = "net_core",
    feature = "snapshot",
    feature = "net_pack",
    feature = "weapon_net"
))]
fn clock(game: &mut Gd<Object>) -> PackedByteArray {
    let (cover, alive) = counts(game);
    let mut writer = gs_sim_snapshot::Writer::new();
    writer.write_varint(m::int(game, "round_number"));
    writer.write_float_range(
        m::float(game, "round_elapsed").clamp(0., 900.),
        0.,
        900.,
        14,
    );
    writer.write_bits(cover.clamp(0, 1023), 10);
    writer.write_bits(alive.clamp(0, 255), 8);
    writer.write_bits(i64::from(super::world::playable(game)), 1);
    let won = m::held(game, "match_node")
        .map(|m| m.get("rounds_won").to::<VarDictionary>())
        .unwrap_or_default();
    for team in [1i64, 2] {
        writer.write_varint(
            won.get(team)
                .and_then(|v| v.try_to_relaxed::<i64>().ok())
                .unwrap_or_default()
                .max(0),
        );
    }
    PackedByteArray::from(writer.bytes.as_slice())
}

#[cfg(all(
    feature = "buses",
    feature = "vehicle",
    feature = "playlot",
    feature = "motor",
    feature = "volumes",
    feature = "events",
    feature = "players",
    feature = "weapon",
    feature = "present",
    feature = "killview",
    feature = "hull_view",
    feature = "rank",
    feature = "net_bits",
    feature = "net_core",
    feature = "snapshot",
    feature = "net_pack",
    feature = "weapon_net"
))]
pub(crate) static IO: crate::stock::Stock = crate::stock::Stock::new(
    "bfh_net_bridge.gd",
    &[
        "_send",
        "receive_event",
        "receive_request",
        "receive_snapshot",
        "receive_input",
        "receive_voice",
    ],
);

#[cfg(all(
    feature = "buses",
    feature = "vehicle",
    feature = "playlot",
    feature = "motor",
    feature = "volumes",
    feature = "events",
    feature = "players",
    feature = "weapon",
    feature = "present",
    feature = "killview",
    feature = "hull_view",
    feature = "rank",
    feature = "net_bits",
    feature = "net_core",
    feature = "snapshot",
    feature = "net_pack",
    feature = "weapon_net"
))]
pub(crate) fn incoming(
    bridge: &Gd<Object>,
    route: crate::gs_net::game_link::Route,
    peer: i64,
    payload: PackedByteArray,
) -> bool {
    use crate::gs_net::game_link::Route;
    let hooks = IO.own(bridge);
    match route {
        Route::Voice if hooks & 32 == 0 => {
            crate::gs_net::match_link::voice(bridge, peer, payload);
        }
        Route::Input if hooks & 16 == 0 => {
            if let Ok(wire) = bridge.get("_wire").try_to::<Gd<GSSimBusesNet>>() {
                wire.bind().receive_input(
                    m::held(bridge, "net"),
                    bridge.get("_player_of_peer").to(),
                    peer,
                    payload,
                    4,
                );
            }
        }
        _ => return false,
    }
    true
}

#[cfg(all(
    feature = "buses",
    feature = "vehicle",
    feature = "playlot",
    feature = "motor",
    feature = "volumes",
    feature = "events",
    feature = "players",
    feature = "weapon",
    feature = "present",
    feature = "killview",
    feature = "hull_view",
    feature = "rank",
    feature = "net_bits",
    feature = "net_core",
    feature = "snapshot",
    feature = "net_pack",
    feature = "weapon_net"
))]
pub(crate) mod events;

#[cfg(all(
    feature = "buses",
    feature = "vehicle",
    feature = "playlot",
    feature = "motor",
    feature = "volumes",
    feature = "events",
    feature = "players",
    feature = "weapon",
    feature = "present",
    feature = "killview",
    feature = "hull_view",
    feature = "rank",
    feature = "net_bits",
    feature = "net_core",
    feature = "snapshot",
    feature = "net_pack",
    feature = "weapon_net"
))]
mod outgoing;

#[cfg(all(
    feature = "buses",
    feature = "vehicle",
    feature = "playlot",
    feature = "motor",
    feature = "volumes",
    feature = "events",
    feature = "players",
    feature = "weapon",
    feature = "present",
    feature = "killview",
    feature = "hull_view",
    feature = "rank",
    feature = "net_bits",
    feature = "net_core",
    feature = "snapshot",
    feature = "net_pack",
    feature = "weapon_net"
))]
mod roster;

#[cfg(all(
    feature = "buses",
    feature = "vehicle",
    feature = "playlot",
    feature = "motor",
    feature = "volumes",
    feature = "events",
    feature = "players",
    feature = "weapon",
    feature = "present",
    feature = "killview",
    feature = "hull_view",
    feature = "rank",
    feature = "net_bits",
    feature = "net_core",
    feature = "snapshot",
    feature = "net_pack",
    feature = "weapon_net"
))]
mod wire;
