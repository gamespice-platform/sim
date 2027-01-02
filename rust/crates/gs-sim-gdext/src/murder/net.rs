//! The match's round clock and reliable channels, one turn per authority tick.
//! Attack lag and hull lag use distinct timelines and distinct widths.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
pub(crate) mod events;
pub(crate) mod roster;
use crate::gs_net::{
    game_io,
    game_link::{Route, send},
    input_path, match_link as m,
};
use crate::net_bits::stream::GSSimNetReader;
use crate::stock::Stock;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};
type Obj = Gd<Object>;
pub(crate) static BRIDGE: Stock = Stock::new(
    "mm_net_bridge_state.gd",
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
        "view_lag_q",
    ],
);
pub(crate) fn ask_view(bridge: &Gd<Object>, kind: i64, body: &PackedByteArray) {
    CHANNEL.ask(bridge, kind, body);
}
pub(crate) static CHANNEL: m::Channel = m::Channel {
    event: "MmEvent",
    request: "MmRequest",
    event_name: "mm.event",
    request_name: "mm.request",
    request_bits: 4,
};
static GAME: Stock = Stock::new(
    "mm_game.gd",
    &["tick_once", "alive_on", "alive_total", "sides_are_playable"],
);
static HULL: Stock = Stock::new("mm_hull_view.gd", &["fill", "record"]);
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimMmBridge {
    base: Base<Node>,
}
fn flag(o: &Obj, name: &str) -> bool {
    o.get(name).booleanize()
}
fn command(bridge: &Obj) -> Option<Obj> {
    m::held(bridge, "MmNetCommand")?
        .call("new", &[])
        .try_to()
        .ok()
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
pub(crate) fn counts(game: &mut Obj) -> (i64, i64) {
    let own = GAME.own(game);
    let mut n = [0, 0];
    for side in [1i64, 2] {
        n[side as usize - 1] = if own & 2 != 0 {
            game.call("alive_on", &[side.to_variant()]).to::<i64>()
        } else if !flag(game, "authoritative") && side == 2 && m::int(game, "remote_murderers") >= 0
        {
            m::int(game, "remote_murderers")
        } else if !flag(game, "authoritative") && side == 1 && m::int(game, "remote_alive") >= 0 {
            (m::int(game, "remote_alive") - m::int(game, "remote_murderers").max(0)).max(0)
        } else if let Ok(who) = game.get("_who").try_to::<Gd<crate::sides::GSSimSides>>() {
            who.bind().up_on(
                game.get("players").to::<AnyDictionary>(),
                game.get("sides").to::<AnyDictionary>(),
                side,
            )
        } else {
            0
        };
    }
    let total = if own & 4 != 0 {
        game.call("alive_total", &[]).to::<i64>()
    } else {
        n[0] + n[1]
    };
    (total, n[1])
}
fn clock(bridge: &Obj) -> PackedByteArray {
    let Some(mut game) = m::held(bridge, "game") else {
        return PackedByteArray::new();
    };
    let mut w = Writer::new();
    w.write_varint(m::int(&game, "round_number"));
    for field in ["phase_elapsed", "play_elapsed"] {
        w.write_float_range(m::float(&game, field).clamp(0., 1800.), 0., 1800., 15);
    }
    w.write_bits(m::int(&game, "phase").clamp(0, 7), 3);
    let (alive, killers) = counts(&mut game);
    w.write_bits(alive.clamp(0, 4095), 12);
    w.write_bits(killers.clamp(0, 4095), 12);
    let playable = if GAME.own(&game) & 8 != 0 {
        game.call("sides_are_playable", &[]).booleanize()
    } else if flag(&game, "authoritative") {
        game.get("players").to::<AnyDictionary>().len() >= 2
    } else {
        flag(&game, "remote_playable")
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
    let play = r.read_float_range(0., 1800., 15);
    let phase = r.read_bits(3);
    let alive = r.read_bits(12);
    let killers = r.read_bits(12);
    let playable = r.read_bits(1) != 0;
    if r.exhausted {
        return;
    }
    for (field, value) in [
        ("round_number", round),
        ("phase", phase),
        ("remote_alive", alive),
        ("remote_murderers", killers),
    ] {
        game.set(field, &value.to_variant());
    }
    game.set("phase_elapsed", &elapsed.to_variant());
    game.set("play_elapsed", &play.to_variant());
    game.set("remote_playable", &playable.to_variant());
}
fn lag(bridge: &Obj, tick: i64) -> i64 {
    let Some(net) = m::held(bridge, "net") else {
        return -1;
    };
    let (Some(clock), Some(mut interp)) = (m::held(&net, "clock"), m::held(&net, "interpolator"))
    else {
        return -1;
    };
    if !crate::net_clock_frame::synced(&clock) {
        return -1;
    }
    #[cfg(feature = "interp")]
    let delay = crate::gs_net::buffer_calls::stock_interpolator(&interp, 1)
        .map(|native| native.bind().delay_ticks());
    #[cfg(not(feature = "interp"))]
    let delay: Option<f64> = None;
    let delay = delay.unwrap_or_else(|| interp.call("delay_ticks", &[]).to::<f64>());
    let drawn = crate::net_clock_frame::received(&clock) as f64 - delay;
    (((tick as f64 - drawn) * 4.).round() as i64).clamp(0, 1023)
}
fn record(bridge: &Obj, game: &Obj, tick: i64) {
    let Some(mut hulls) = m::held(game, "hull_view") else {
        return;
    };
    if HULL.own(&hulls) & 2 != 0 {
        hulls.call("record", &[tick.to_variant()]);
        return;
    }
    if !m::held(game, "body_rules").is_some_and(|rules| flag(&rules, "solid")) {
        return;
    }
    let Some(mut view) = m::held(&hulls, "view") else {
        return;
    };
    let rewind = m::held(game, "combat")
        .and_then(|combat| m::held(&combat, "config"))
        .map_or(1., |cfg| m::float(&cfg, "max_rewind_ms") / 1000.);
    let capacity = (rewind * m::int(game, "tick_rate") as f64).ceil() as i64 + 4;
    view.set("capacity", &capacity.to_variant());
    let Some(native) = m::held(bridge, "RoundFrame").and_then(|script| {
        script
            .get("native")
            .try_to::<Gd<crate::rounds::GSSimRoundFrame>>()
            .ok()
    }) else {
        return;
    };
    let feet = native
        .bind()
        .feet_of(game.get("players").to::<VarDictionary>());
    #[cfg(feature = "hull_view")]
    if let Ok(history) = view
        .get("_native")
        .try_to::<Gd<crate::hull_view::GSSimHullView>>()
    {
        crate::hull_view::check_grid(&mut view);
        crate::hull_view::GSSimHullView::record(
            history,
            tick,
            feet.upcast_any_dictionary(),
            capacity,
            view.get("snap_fn").to::<Callable>(),
        );
        return;
    }
    view.call("record", &[tick.to_variant(), feet.to_variant()]);
}
#[cfg(all(feature = "motor", feature = "net_pack", feature = "weapon_net"))]
fn seat(bridge: &Obj) -> Option<Gd<crate::seat::GSSimSeatWire>> {
    m::held(bridge, "MmSeatWire")?.get("seat").try_to().ok()
}
pub(crate) fn ensure(bridge: &Obj, tick: i64) -> bool {
    if !BRIDGE.extends(bridge) || BRIDGE.own(bridge) & 128 != 0 {
        return false;
    }
    turn(bridge.clone(), tick);
    true
}
fn turn(mut bridge: Obj, tick: i64) {
    if m::int(&bridge, "_game_ticked_for") == tick {
        return;
    }
    let Some(mut game) = m::held(&bridge, "game") else {
        return;
    };
    bridge.set("_game_ticked_for", &tick.to_variant());
    #[cfg(all(feature = "motor", feature = "net_pack", feature = "weapon_net"))]
    let wire = seat(&bridge);
    #[cfg(all(feature = "motor", feature = "net_pack", feature = "weapon_net"))]
    if let Some(wire) = wire.as_ref() {
        wire.bind()
            .commands(bridge.get("_behaviours").to::<AnyDictionary>());
    }
    if GAME.own(&game) & 1 != 0 {
        game.call("tick_once", &[tick.to_variant()]);
    } else {
        super::world::tick_once(&mut game, tick);
    }
    record(&bridge, &game, tick);
    #[cfg(all(feature = "motor", feature = "net_pack", feature = "weapon_net"))]
    if let Some(wire) = wire {
        let scale = m::held(&bridge, "Movement").map_or(1., |sync| m::float(&sync, "timer_scale"));
        let wire = wire.bind();
        wire.pull_bodies(
            crate::any_dict::no_dict(),
            bridge.get("_toy_nets").to::<AnyArray>(),
        );
        wire.pull_all(bridge.get("_behaviours").to::<AnyDictionary>(), scale);
    }
}
pub(crate) fn server_tick(bridge: &Obj, tick: i64) -> bool {
    if !BRIDGE.extends(bridge) || BRIDGE.own(bridge) & 64 != 0 {
        return false;
    }
    server(bridge.clone(), tick);
    true
}
fn server(mut bridge: Obj, tick: i64) {
    bridge.set("_tick", &tick.to_variant());
    bridge.set("_game_ticked_for", &(-1i64).to_variant());
    if let Some(net) = m::held(&bridge, "net") {
        bridge.set("_in_server_tick", &true.to_variant());
        crate::net_frame::server_tick(net.clone(), tick);
        bridge.set("_in_server_tick", &false.to_variant());
        m::forget_unregistered(&bridge, &net);
    }
    if !ensure(&bridge, tick) {
        bridge.call("ensure_game_ticked", &[tick.to_variant()]);
    }
    if tick % 32 == 0 {
        let body = if BRIDGE.own(&bridge) & 4096 != 0 {
            bridge.call("_clock_body", &[]).to::<PackedByteArray>()
        } else {
            clock(&bridge)
        };
        if BRIDGE.own(&bridge) & 512 != 0 {
            bridge.call("_broadcast", &[5i64.to_variant(), body.to_variant()]);
        } else {
            CHANNEL.broadcast(&bridge, 5, &body);
        }
    }
}
pub(crate) fn client(mut bridge: Obj, tick: i64, movement: Option<Obj>) {
    let (Some(mut net), Some(mut game)) = (
        m::held(&bridge, "net").filter(|n| !flag(n, "is_server")),
        m::held(&bridge, "game"),
    ) else {
        return;
    };
    let Some(mut packet) = command(&bridge) else {
        return;
    };
    bridge.set("_tick", &tick.to_variant());
    let delta = m::tick_duration(&net);
    packet.set("tick", &tick.to_variant());
    packet.set("delta", &delta.to_variant());
    if let Some(movement) = movement {
        packet.set("move", &movement.to_variant());
    }
    let lag = if BRIDGE.own(&bridge) & 16384 != 0 {
        bridge.call("view_lag_q", &[tick.to_variant()]).to::<i64>()
    } else {
        lag(&bridge, tick)
    };
    packet.set("view_lag_q", &lag.to_variant());
    let mut mine = m::mine(&bridge, "local_player_id");
    if let Some(mut hulls) = m::held(&game, "hull_view") {
        if HULL.own(&hulls) & 1 != 0 {
            hulls.call(
                "fill",
                &[packet.to_variant(), tick.to_variant(), mine.to_variant()],
            );
        } else if m::held(&game, "body_rules")
            .is_some_and(|rules| flag(&rules, "solid") && flag(&rules, "unlag"))
        {
            game_io::fill_view(
                &mut packet,
                &net,
                tick,
                ["hull_lag_q", "hull_back", "hull_span"],
            );
        }
    }
    if let Some(mut history) = m::local_inputs(&net) {
        input_path::keep(&mut history, &packet);
    }
    if let Some(mine) = mine.as_mut() {
        for (from, to) in [
            ("move", "last_move"),
            ("hull_lag_q", "last_hull_q"),
            ("hull_back", "last_hull_back"),
            ("hull_span", "last_hull_span"),
            ("tick", "last_hull_tick"),
        ] {
            mine.set(to, &packet.get(from));
        }
    }
    if let Some(mut link) = m::held(&bridge, "link") {
        let payload = input_path::kept_on(&mut bridge)
            .bind()
            .packet(&net, &packet, 5);
        send(&mut link, Route::Input, 1, payload);
    }
    if m::int(&bridge, "_client_ticked_for") == tick {
        return;
    }
    bridge.set("_client_ticked_for", &tick.to_variant());
    if let Some(mut doors) = m::held(&game, "map").and_then(|map| m::held(&map, "doors")) {
        doors.call("pose_at", &[tick.to_variant()]);
    }
    crate::net_frame::predict_tick(&mut net, tick, &packet.to_variant());
    m::add(&mut game, "phase_elapsed", delta);
    if m::int(&game, "phase") == 2 {
        m::add(&mut game, "play_elapsed", delta);
    }
}
#[godot_api]
impl GSSimMmBridge {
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
        command(&this.upcast())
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
        server(this.upcast(), tick);
    }
    #[func(gd_self)]
    fn ensure_game_ticked(this: Gd<Self>, tick: i64) {
        turn(this.upcast(), tick);
    }
    #[func(gd_self)]
    fn view_lag_q(this: Gd<Self>, tick: i64) -> i64 {
        lag(&this.upcast(), tick)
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
