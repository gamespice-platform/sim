//! One authoritative simulation before a snapshot, even with no peers.
//! The local player's packet names the same pair of snapshots used for prediction.
use super::game::{GAME, Obj, flag, int, players};
use super::{game, walk, world};
use crate::copter::GSSimCopter;
use crate::game_frame::{num, obj};
use crate::gs_net::input_path;
use crate::hull_view::GSSimHullView;
use crate::seat::GSSimSeatWire;
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::prelude::*;
use gs_sim_snapshot::Writer;

pub(super) static BRIDGE: Stock = Stock::new(
    "sc_net_bridge.gd",
    &[
        "ensure_game_ticked",
        "server_tick",
        "client_tick",
        "_clock_body",
        "_broadcast",
        "_tell",
    ],
);
static PLAYER: Stock = Stock::new(
    "sc_player_net.gd",
    &["pull", "_net_state_applied", "_net_interpolated"],
);
static VIEW: Stock = Stock::new("sc_hull_view.gd", &["record", "fill"]);
static MANAGER: Stock = Stock::new("gs_net_manager.gd", &["send"]);

fn wire(owner: &Obj) -> Option<Gd<GSSimSeatWire>> {
    owner.get("_seat_wire").try_to().ok()
}
fn scale(owner: &Obj) -> f64 {
    obj(owner, "_scale").map_or(0.0, |sync| num(&sync, "timer_scale"))
}

pub(crate) fn predict(player: &mut Obj, tick: i64, delta: f64) -> bool {
    static BODY: Stock = Stock::new("sc_player.gd", &["step_controller"]);
    if !BODY.extends(player) || BODY.own(player) != 0 {
        return false;
    }
    walk::controller(player, tick, delta, false);
    true
}

pub(crate) fn player_update(behaviour: &Obj, tick: i64, operation: u8) -> bool {
    if !PLAYER.extends(behaviour) || PLAYER.own(behaviour) & (1 << operation) != 0 {
        return false;
    }
    let Some(wire) = wire(behaviour) else {
        return true;
    };
    let scale = scale(behaviour);
    match operation {
        0 => wire.bind().pull(behaviour.clone(), scale),
        1 => {
            let Some(mut player) = obj(behaviour, "player") else {
                return true;
            };
            let riding = flag(behaviour, "net_riding");
            if riding != flag(&player, "riding")
                && obj(behaviour, "identity").is_some_and(|i| !flag(&i, "is_authoritative"))
            {
                player.call("set_riding", vslice![riding]);
            }
            wire.bind()
                .applied(behaviour.clone(), tick, scale, flag(&player, "riding"));
        }
        _ => wire.bind().interpolated(behaviour.clone(), scale),
    }
    true
}

fn record(hulls: &Obj, tick: i64) {
    let Some(game) = obj(hulls, "_game") else {
        return;
    };
    if !obj(&game, "body_rules").is_some_and(|r| flag(&r, "solid")) {
        return;
    }
    let Some(mut view) = obj(hulls, "view") else {
        return;
    };
    let seconds = obj(&game, "combat")
        .and_then(|c| obj(&c, "config"))
        .map_or(1.0, |c| num(&c, "max_rewind_ms") / 1000.0);
    let cap = (seconds * num(&game, "tick_rate")).ceil() as i64 + 4;
    view.set("capacity", &cap.to_variant());
    if cap <= 0 {
        return;
    }
    let native = if let Ok(native) = view.get("_native").try_to::<Gd<GSSimHullView>>() {
        native
    } else {
        let made = GSSimHullView::new_gd();
        view.set("_native", &made.to_variant());
        view.set("_native_asked", &true.to_variant());
        made
    };
    let mut feet = VarDictionary::new();
    for (key, value) in players(&game).iter_shared() {
        if let Ok(player) = value.try_to::<Obj>()
            && let Some(state) = obj(&player, "controller").and_then(|c| obj(&c, "state"))
        {
            feet.set(&key, state.get("position"));
        }
    }
    GSSimHullView::record(
        native,
        tick,
        feet.upcast_any_dictionary(),
        cap,
        view.get("snap_fn").to(),
    );
}

fn fill(view: &Obj, packet: &mut Obj, tick: i64, mine: Option<Obj>) {
    let (mut lag, mut back, mut span) = (-1i64, -1i64, 0i64);
    if let Some(rules) = obj(view, "_game").and_then(|g| obj(&g, "body_rules"))
        && flag(&rules, "solid")
        && flag(&rules, "unlag")
        && let Some(net) = obj(view, "_net")
        && let Some(clock) = obj(&net, "clock")
        && crate::net_clock_frame::synced(&clock)
        && let Some(interp) = obj(&net, "interpolator")
        && let Ok(native) = interp
            .get("_native")
            .try_to::<Gd<crate::interp::GSSimInterpolator>>()
    {
        let interp = native.bind();
        let drawn = crate::net_clock_frame::received(&clock) as f64
            + crate::net_clock_frame::render_alpha(&clock, -1.0, -1.0).clamp(-1.0, 2.0)
            + crate::net_clock_frame::receive_slip(&clock, -1.0, -1.0)
            - interp.delay_ticks();
        lag = ((tick as f64 - drawn) * 4.0).round().clamp(0.0, 4095.0) as i64;
        let pair = interp.bracket_at(tick as f64 - lag as f64 * 0.25);
        let older = tick - i64::from(pair.x);
        let width = i64::from(pair.y) - i64::from(pair.x);
        if pair.x >= 0 && older < 1024 && width < 64 {
            back = older;
            span = width;
        }
    }
    packet.set("view_lag_q", &lag.to_variant());
    packet.set("view_back", &back.to_variant());
    packet.set("view_span", &span.to_variant());
    if let Some(mut mine) = mine {
        mine.set("last_view_q", &lag.to_variant());
        mine.set("last_view_back", &back.to_variant());
        mine.set("last_view_span", &span.to_variant());
        mine.set("last_view_tick", &tick.to_variant());
    }
}

pub(crate) fn ensure(bridge: &mut Obj, tick: i64) -> bool {
    if !BRIDGE.extends(bridge) || BRIDGE.own(bridge) & 1 != 0 {
        return false;
    }
    if int(bridge, "_game_ticked_for") == tick {
        return true;
    }
    let Some(mut game) = obj(bridge, "game") else {
        return true;
    };
    bridge.set("_game_ticked_for", &tick.to_variant());
    let wire = wire(bridge);
    if let Some(wire) = &wire {
        wire.bind().commands(bridge.get("_behaviours").to());
    }
    if GAME.extends(&game) && GAME.own(&game) & (1 << 27) == 0 {
        game::tick_once(&mut game, tick)
    } else {
        game.call("tick_once", vslice![tick]);
    }
    if let Some(mut hulls) = obj(&game, "hull_view") {
        if VIEW.extends(&hulls) && VIEW.own(&hulls) & 1 == 0 {
            record(&hulls, tick)
        } else {
            hulls.call("record", vslice![tick]);
        }
    }
    if let Some(wire) = wire {
        let wire = wire.bind();
        wire.pull_bodies(bridge.get("_bodies").to(), bridge.get("_toy_nets").to());
        wire.pull_all(bridge.get("_behaviours").to(), scale(bridge));
    }
    true
}

fn clock(game: &mut Obj) -> PackedByteArray {
    let standing = obj(game, "platforms").map_or(0, |field| {
        field
            .get("decks")
            .to::<AnyArray>()
            .iter_shared()
            .filter(|v| v.try_to::<Obj>().is_ok_and(|d| int(&d, "state") == 0))
            .count() as i64
    });
    let (alive, teams) = world::side_rules(game).map_or((0, 0), |rules| {
        let rules = rules.bind();
        (
            rules.standing(players(game)),
            rules.teams_standing(players(game), game.get("sides").to()),
        )
    });
    let mut writer = Writer::default();
    writer.write_varint(int(game, "round_number"));
    writer.write_float_range(num(game, "round_elapsed").clamp(0., 1800.), 0., 1800., 15);
    writer.write_bits(int(game, "phase").clamp(0, 3), 2);
    writer.write_bits(standing.min(255), 8);
    writer.write_bits(alive.min(255), 8);
    writer.write_varint(teams.max(0));
    writer.write_bits(i64::from(game::playable(game)), 1);
    PackedByteArray::from(writer.bytes.as_slice())
}

fn broadcast(bridge: &mut Obj, body: PackedByteArray) {
    if BRIDGE.own(bridge) & 16 != 0 {
        bridge.call("_broadcast", vslice![9i64, body]);
        return;
    }
    let Some(mut net) = obj(bridge, "net").filter(|n| flag(n, "is_server")) else {
        return;
    };
    let Some(mut events) = obj(bridge, "_event_type") else {
        return;
    };
    for key in bridge
        .get("_ready_peers")
        .to::<VarDictionary>()
        .keys_array()
        .iter_shared()
    {
        let peer = key.try_to::<i64>().unwrap_or_default();
        if peer <= 0 {
            continue;
        }
        if BRIDGE.own(bridge) & 32 != 0 {
            bridge.call("_tell", vslice![peer, 9i64, body]);
            continue;
        }
        let msg = events.call("new", vslice![9i64, body]);
        if MANAGER.own(&net) != 0 || !MANAGER.extends(&net) {
            net.call("send", vslice![msg, peer]);
            continue;
        }
        let (Some(result), Some(probe)) = (obj(&net, "_packet_result"), obj(&net, "_packet_probe"))
        else {
            continue;
        };
        crate::net_packets::GSSimNetPackets {}.send(
            net.clone(),
            msg,
            peer,
            crate::net_bits::stream::GSSimNetWriter::new_gd().upcast(),
            result,
            probe,
        );
    }
}

pub(crate) fn server_tick(bridge: &mut Obj, tick: i64) -> bool {
    if !BRIDGE.extends(bridge) || BRIDGE.own(bridge) & 2 != 0 {
        return false;
    }
    bridge.set("_tick", &tick.to_variant());
    bridge.set("_game_ticked_for", &(-1i64).to_variant());
    if let Some(net) = obj(bridge, "net") {
        bridge.set("_in_server_tick", &true.to_variant());
        crate::net_frame::server_tick(net.clone(), tick);
        bridge.set("_in_server_tick", &false.to_variant());
        let mut gone = bridge.get("_unregistered_in_tick").to::<Array<i64>>();
        if !gone.is_empty()
            && let Some(mut registry) = obj(&net, "registry")
        {
            for id in gone.iter_shared() {
                if crate::net_tables::identity(&mut registry, &id.to_variant()).is_nil() {
                    crate::net_frame::forget_history(&net, id);
                }
            }
            gone.clear();
        }
    }
    if !ensure(bridge, tick) {
        bridge.call("ensure_game_ticked", vslice![tick]);
    }
    if tick % 32 == 0
        && let Some(mut game) = obj(bridge, "game")
    {
        let body = if BRIDGE.own(bridge) & 8 != 0 {
            bridge.call("_clock_body", &[]).to()
        } else {
            clock(&mut game)
        };
        broadcast(bridge, body);
    }
    true
}

pub(super) fn client_tick(bridge: &mut Obj, tick: i64, command: Option<Obj>, slot: i64, aim: bool) {
    let Some(mut net) = obj(bridge, "net").filter(|n| !flag(n, "is_server")) else {
        return;
    };
    let (Some(mut game), Some(clock), Some(mut packet_type)) = (
        obj(bridge, "game"),
        obj(&net, "clock"),
        obj(bridge, "_packet_type"),
    ) else {
        return;
    };
    let Ok(mut packet) = packet_type.call("new", &[]).try_to::<Obj>() else {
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
    packet.set("aim", &aim.to_variant());
    let mine = bridge
        .get("_behaviours")
        .to::<VarDictionary>()
        .get(bridge.get("local_player_id"))
        .and_then(|v| v.try_to::<Obj>().ok());
    if let Some(mut view) = obj(&game, "hull_view") {
        if VIEW.own(&view) & 2 != 0 || !VIEW.extends(&view) {
            view.call("fill", vslice![packet, tick, mine]);
        } else {
            fill(&view, &mut packet, tick, mine.clone())
        }
    }
    if let Some(mut history) = obj(&net, "_local_inputs") {
        input_path::keep(&mut history, &packet);
    }
    if let Some(mut mine) = mine {
        mine.set("last_move", &command.to_variant());
        mine.set("last_slot", &slot.to_variant());
        mine.set("last_aim", &aim.to_variant());
        if let Some(mut player) = obj(&mine, "player") {
            player.set("wanted_slot", &slot.to_variant());
            player.set("aiming", &aim.to_variant());
        }
    }
    if let Some(mut link) = obj(bridge, "link") {
        let inputs = input_path::kept_on(bridge);
        let payload = inputs.bind().packet(&net, &packet, 5);
        crate::gs_net::game_link::send(
            &mut link,
            crate::gs_net::game_link::Route::Input,
            1,
            payload,
        );
    }
    if int(bridge, "_client_ticked_for") != tick {
        bridge.set("_client_ticked_for", &tick.to_variant());
        crate::net_frame::predict_tick(&mut net, tick, &packet.to_variant());
        let elapsed = num(&game, "round_elapsed") + delta;
        game.set("round_elapsed", &elapsed.to_variant());
    }
}

fn receive(bridge: &mut Obj, peer: i64, payload: PackedByteArray) -> Variant {
    let (Some(mut net), Some(mut result)) = (obj(bridge, "net"), obj(bridge, "_result_type"))
    else {
        return Variant::nil();
    };
    input_path::take_ack(&net, peer, &payload, 4);
    let make = bridge.get("_make_packet").to::<Callable>();
    let inputs = input_path::kept_on(bridge);
    let batch = inputs
        .bind()
        .read(&PackedByteArray::from(&payload.as_slice()[4..]), &make);
    if batch.is_empty() {
        return result.call("fail", vslice!["parse", "Input packet carries no command."]);
    }
    let Some(mut buffer) = input_path::buffer_of(&mut net, &peer.to_variant()) else {
        return Variant::nil();
    };
    let mut pushed = result.call("success", vslice![false]);
    for (at, input) in batch.iter().enumerate() {
        if at + 1 < batch.len() && int(input, "tick") <= int(&buffer, "_last_consumed_tick") {
            continue;
        }
        let code = crate::gs_net::server_roster::offer_to(&mut buffer, input, true);
        pushed = crate::gs_net::server_roster::said(
            &buffer,
            code,
            Some(input.clone()),
            &mut result,
            "state".to_variant(),
        );
    }
    pushed
}

#[godot_api(secondary)]
impl GSSimCopter {
    #[func]
    fn server_tick(mut bridge: Obj, tick: i64) {
        server_tick(&mut bridge, tick);
    }
    #[func]
    fn ensure_game_ticked(mut bridge: Obj, tick: i64) {
        ensure(&mut bridge, tick);
    }
    #[func]
    fn client_tick(mut bridge: Obj, tick: i64, command: Option<Obj>, slot: i64, aim: bool) {
        client_tick(&mut bridge, tick, command, slot, aim)
    }
    #[func]
    fn record_hulls(view: Obj, tick: i64) {
        record(&view, tick)
    }
    #[func]
    fn fill_view(view: Obj, mut packet: Obj, tick: i64, mine: Option<Obj>) {
        fill(&view, &mut packet, tick, mine)
    }
    #[func]
    fn receive_input(mut bridge: Obj, peer: i64, payload: PackedByteArray) -> Variant {
        receive(&mut bridge, peer, payload)
    }
}

#[cfg(all(
    feature = "brain",
    feature = "decks",
    feature = "motor",
    feature = "volumes",
    feature = "players",
    feature = "weapon",
    feature = "killview",
    feature = "events",
    feature = "present",
    feature = "hull_view",
    feature = "rank",
    feature = "doors",
    feature = "crowd",
    feature = "net_core",
    feature = "net_bits",
    feature = "snapshot",
    feature = "net_pack",
    feature = "weapon_net",
    feature = "interp"
))]
pub(crate) static IO: crate::stock::Stock = crate::stock::Stock::new(
    "sc_net_bridge.gd",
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
    feature = "brain",
    feature = "decks",
    feature = "motor",
    feature = "volumes",
    feature = "players",
    feature = "weapon",
    feature = "killview",
    feature = "events",
    feature = "present",
    feature = "hull_view",
    feature = "rank",
    feature = "doors",
    feature = "crowd",
    feature = "net_core",
    feature = "net_bits",
    feature = "snapshot",
    feature = "net_pack",
    feature = "weapon_net",
    feature = "interp"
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
            let peers = bridge
                .get("_player_of_peer")
                .to::<godot::builtin::AnyDictionary>();
            if payload.len() > 4
                && peers.contains_key(peer)
                && obj(bridge, "net").is_some_and(|net| flag(&net, "is_server"))
            {
                receive(&mut bridge.clone(), peer, payload);
            }
        }
        _ => return false,
    }
    true
}

pub(crate) mod events;
