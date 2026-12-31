//! Zombie Zone's network bridge. The packet framing, send queue, command batch and
//! snapshot decoder use gs-net's native entry points. The game keeps its own state.
use super::{GSSimZzTicks, Obj, at, flag, int, num, obj, real, text};
use crate::gs_net::game_link::{Route, send};
use crate::gs_net::input_path;
use crate::net_glue::{fail, success};
use crate::stock::Stock;
use godot::builtin::AnyDictionary;
use godot::prelude::*;
use gs_sim_snapshot::Writer;

static BRIDGE: Stock = Stock::new(
    "zz_net_bridge.gd",
    &[
        "client_tick",
        "server_tick",
        "ensure_game_ticked",
        "_clock_body",
        "_broadcast_nav",
        "_tell",
        "_broadcast",
        "_ask",
    ],
);
static MANAGER: Stock = Stock::new("gs_net_manager.gd", &["send"]);
static PROPS: Stock = Stock::new("zz_phys_props.gd", &["hear"]);

pub(super) fn send_message(
    net: &mut Obj,
    factory: &mut Obj,
    peer: i64,
    kind: i64,
    body: &PackedByteArray,
    request: bool,
) {
    let Some(mut registry) = obj(net, "messages") else {
        return;
    };
    let name = if request { "zz.request" } else { "zz.event" };
    let key = StringName::from(name).to_variant();
    let entry = registry
        .get("_by_name")
        .call("get", std::slice::from_ref(&key));
    let custom = MANAGER.own(net) != 0
        || !MANAGER.extends(net)
        || !entry.is_nil() && crate::net_glue::prop(&entry, "script") != factory.to_variant();
    if custom {
        let message = factory.call("new", &[kind.to_variant(), body.to_variant()]);
        net.call("send", &[message, peer.to_variant()]);
        return;
    }
    let Some(mut stats) = obj(net, "stats") else {
        return;
    };
    let Some(mut probe) = obj(net, "_packet_probe") else {
        return;
    };
    let Ok(deliver) = net.get("send_fn").try_to::<Callable>() else {
        return;
    };
    if !deliver.is_valid() {
        return;
    }
    let id = crate::net_glue::id_in(&mut registry, &key);
    if id < 0 {
        return;
    }
    let mut inner = Writer::new();
    inner.write_bits(kind, if request { 4 } else { 7 });
    inner.write_bytes(body.as_slice());
    if inner.overflowed {
        return;
    }
    let mut packet = Writer::new();
    packet.write_bits(id, crate::net_packets::ID_BITS);
    packet.write_varint(inner.bit_pos as i64);
    packet.align();
    packet.append_aligned(&inner.bytes);
    let payload = PackedByteArray::from(packet.bytes);
    let length = payload.len() as i64;
    let delivery = crate::net_glue::prop(&entry, "delivery");
    deliver.call(&[peer.to_variant(), payload.to_variant(), delivery]);
    crate::net_packets::sent(&mut stats, length, 1, 1);
    crate::net_packets::note_probe(&mut probe, &key, true, length);
}

fn ctx(bridge: &Obj, name: &str) -> Option<AnyDictionary> {
    bridge.get(name).try_to().ok()
}

pub(crate) fn client_tick(
    bridge: &mut Obj,
    tick: i64,
    command: Variant,
    slot: Variant,
    actions: Variant,
) {
    if !BRIDGE.extends(bridge) || BRIDGE.own(bridge) & 1 != 0 {
        bridge.call("client_tick", &[tick.to_variant(), command, slot, actions]);
    } else if let Some(ctx) = ctx(bridge, "_client_ctx") {
        GSSimZzTicks::client_tick(
            bridge.clone(),
            tick,
            command,
            real(&slot) as i64,
            real(&actions) as i64,
            ctx,
        );
    }
}

pub(crate) fn server_tick(bridge: &mut Obj, tick: i64) -> bool {
    if !BRIDGE.extends(bridge) || BRIDGE.own(bridge) & 2 != 0 {
        return false;
    }
    let Some(ctx) = ctx(bridge, "_tick_ctx") else {
        return false;
    };
    GSSimZzTicks::server_tick(bridge.clone(), tick, ctx);
    true
}

pub(crate) fn ensure_game_ticked(bridge: &mut Obj, tick: i64) -> bool {
    if !BRIDGE.extends(bridge) || BRIDGE.own(bridge) & 4 != 0 {
        return false;
    }
    let Some(ctx) = ctx(bridge, "_tick_ctx") else {
        return false;
    };
    GSSimZzTicks::ensure_game_ticked(bridge.clone(), tick, ctx);
    true
}

#[cfg(all(feature = "motor", feature = "net_pack", feature = "weapon_net"))]
pub(crate) fn player_listens(behaviour: &Obj) -> bool {
    static PLAYER: Stock = Stock::new("zz_player_net.gd", &[]);
    PLAYER.extends(behaviour)
}

#[cfg(all(feature = "motor", feature = "net_pack", feature = "weapon_net"))]
pub(crate) fn player_update(behaviour: &Obj, tick: i64, hook: u32) -> bool {
    static PLAYER: Stock = Stock::new(
        "zz_player_net.gd",
        &["pull", "_net_state_applied", "_net_interpolated"],
    );
    if !PLAYER.extends(behaviour) || PLAYER.own(behaviour) & (1 << hook) != 0 {
        return false;
    }
    let Ok(wire) = behaviour
        .get("_seat_native")
        .try_to::<Gd<crate::seat::GSSimSeatWire>>()
    else {
        return false;
    };
    let scale = obj(behaviour, "_seat_scale").map_or(1.0, |sync| num(&sync, "timer_scale"));
    let wire = wire.bind();
    match hook {
        0 => wire.pull(behaviour.clone(), scale),
        1 => wire.applied(behaviour.clone(), tick, scale, false),
        _ => wire.interpolated(behaviour.clone(), scale),
    }
    true
}

pub(super) fn interest(bridge: &mut Obj, mut interest: Obj, config: Obj) {
    let key = varray![
        config.get("net_common_radius"),
        config.get("net_special_radius"),
        config.get("net_far_every"),
        config.get("net_far_distance"),
        config.get("net_far_coherent"),
        config.get("net_far_tiers")
    ];
    if key.to_variant() == bridge.get("_interest_applied") {
        return;
    }
    bridge.set("_interest_applied", &key.to_variant());
    if interest.get("radius_by_tag").get_type() == VariantType::DICTIONARY {
        let mut tags = VarDictionary::new();
        tags.set("common", &config.get("net_common_radius"));
        tags.set("special", &config.get("net_special_radius"));
        interest.set("radius_by_tag", &tags.to_variant());
    }
    for (field, setting) in [
        ("far_every", "net_far_every"),
        ("far_distance", "net_far_distance"),
        ("far_coherent", "net_far_coherent"),
        ("far_tiers", "net_far_tiers"),
    ] {
        interest.set(field, &config.get(setting));
    }
}

pub(crate) fn nav_percent(game: &Obj) -> i64 {
    static GAME: Stock = Stock::new("zz_game.gd", &["nav_percent", "survival_state"]);
    if !GAME.extends(game) || GAME.own(game) & 1 != 0 {
        return real(&game.clone().call("nav_percent", &[])) as i64;
    }
    if !flag(game, "authoritative") {
        return int(game, "remote_nav");
    }
    let Some(mut job) = obj(game, "horde").and_then(|horde| obj(&horde, "_nav_job")) else {
        return -1;
    };
    if int(&job, "_step") == 6 {
        return 99;
    }
    let Some(mut lock) = obj(&job, "_lock") else {
        return -1;
    };
    lock.call("lock", &[]);
    let builder = obj(&job, "_builder");
    let expected = int(&job, "_builds_expected").max(1);
    let done = int(&job, "_builds_done");
    lock.call("unlock", &[]);
    let mut inner = 0.0;
    if let Some(builder) = builder
        && let Some(mut lock) = obj(&builder, "_lock")
    {
        lock.call("lock", &[]);
        inner = num(&builder, "_progress");
        lock.call("unlock", &[]);
    }
    let progress = ((done as f64 + inner) / expected as f64)
        .min(0.999)
        .max(num(&job, "_shown"));
    job.set("_shown", &progress.to_variant());
    ((progress * 100.0) as i64).clamp(0, 99)
}

pub(crate) fn survival_state(game: &Obj) -> Variant {
    use crate::director_waves::{GSSimDirectorWaves, HORDE};
    static GAME: Stock = Stock::new("zz_game.gd", &["survival_state"]);
    if !GAME.extends(game) || GAME.own(game) != 0 {
        return game.clone().call("survival_state", &[]);
    }
    if !flag(game, "authoritative") {
        return game.get("remote_survival");
    }
    let mut row = VarDictionary::new();
    let Some(survival) = obj(game, "survival") else {
        return row.to_variant();
    };
    let Some(waves) = obj(&survival, "waves") else {
        return row.to_variant();
    };
    for field in ["style", "stage", "index", "count"] {
        row.set(field, waves.get(field));
    }
    row.set("left", GSSimDirectorWaves::seconds_left(waves.clone()));
    row.set(
        "remaining",
        if int(&waves, "stage") == HORDE {
            GSSimDirectorWaves::remaining(waves.clone())
        } else {
            -1
        },
    );
    row.set("twist", survival.get("twist").stringify());
    row.set("daylight", GSSimDirectorWaves::daylight(waves));
    row.to_variant()
}

pub(super) fn broadcast_nav(bridge: &mut Obj, event: &mut Obj) {
    if BRIDGE.own(bridge) & 16 != 0 {
        bridge.call("_broadcast_nav", &[]);
        return;
    }
    let Some(game) = obj(bridge, "game") else {
        return;
    };
    let now = nav_percent(&game);
    if now == int(bridge, "_nav_sent") {
        return;
    }
    bridge.set("_nav_sent", &now.to_variant());
    let mut writer = Writer::new();
    writer.write_bits(if now < 0 { 127 } else { now.clamp(0, 100) }, 7);
    let kind = obj(bridge, "ZzEvents")
        .and_then(|events| at(&events.get("Kind"), &text("NAV")))
        .map_or(0, |v| real(&v) as i64);
    super::broadcast_body(bridge, event, kind, &PackedByteArray::from(writer.bytes));
}

fn objective_code(state: &str) -> i64 {
    match state {
        "holding" => 1,
        "done" => 2,
        _ => 0,
    }
}

pub(super) fn seconds(w: &mut Writer, seconds: f64) {
    w.write_varint((seconds * 100.0).round().max(0.0) as i64);
}

pub(super) fn clock_body(bridge: &mut Obj) -> PackedByteArray {
    if BRIDGE.own(bridge) & 8 != 0 {
        return bridge.call("_clock_body", &[]).try_to().unwrap_or_default();
    }
    let Some(mut game) = obj(bridge, "game") else {
        return PackedByteArray::new();
    };
    let index = crate::zz_asks::current_objective(&game);
    let state = if index < 0 {
        0
    } else {
        objective_code(
            &game
                .get("objective_states")
                .call("get", &[index.to_variant()])
                .stringify()
                .to_string(),
        )
    };
    let ends = if state == 1 {
        let until = game
            .get("objective_progress")
            .call("get", &[index.to_variant()]);
        (real(&until) - crate::zz_asks::now(&game)).max(0.0)
    } else {
        0.0
    };
    let grace = obj(&game, "grace")
        .filter(|grace| num(grace, "left") > 0.0)
        .filter(|_| obj(&game, "config").is_some_and(|config| int(&config, "grace_hud") == 1))
        .map_or(0.0, |grace| num(&grace, "left"));
    let alive = alive_on(&mut game);
    let mut w = Writer::new();
    w.write_varint(int(&game, "round_number"));
    w.write_bits(int(&game, "phase").clamp(0, 7), 3);
    for name in ["phase_elapsed", "survival_elapsed", "survival_goal"] {
        seconds(&mut w, num(&game, name));
    }
    w.write_varint(alive.max(0));
    w.write_bits(i64::from(crate::zz_asks::sides_are_playable(&game)), 1);
    w.write_varint((index + 1).max(0));
    w.write_bits(state, 2);
    seconds(&mut w, ends);
    seconds(&mut w, grace);
    PackedByteArray::from(w.bytes)
}

fn alive_on(game: &mut Obj) -> i64 {
    #[cfg(all(feature = "survivors", feature = "brain", feature = "interp"))]
    if let Ok(team) = game
        .get("roster")
        .try_to::<Gd<crate::zz_team::GSSimZzTeam>>()
    {
        let alive = team
            .bind()
            .standing(
                crate::zz_asks::dict(game, "players"),
                crate::zz_asks::dict(game, "sides"),
                1,
            )
            .x;
        return i64::from(alive);
    }
    real(&game.call("alive_on", &[1.to_variant()])) as i64
}

pub(super) fn survival_body(held: &Variant) -> PackedByteArray {
    let read = |field: &str, default: f64| at(held, &text(field)).map_or(default, |v| real(&v));
    let mut w = Writer::new();
    for field in ["style", "stage"] {
        w.write_bits((read(field, 0.0) as i64).clamp(0, 3), 2);
    }
    for field in ["index", "count"] {
        w.write_varint((read(field, 0.0) as i64).max(0));
    }
    seconds(&mut w, read("left", -1.0) + 1.0);
    w.write_varint((read("remaining", -1.0) as i64 + 1).max(0));
    let twist = at(held, &text("twist"))
        .map(|v| v.stringify().to_string())
        .unwrap_or_default();
    let index = match twist.as_str() {
        "sprinters" => 1,
        "swarm" => 2,
        "heavies" => 3,
        "hunters" => 4,
        _ => 0,
    };
    w.write_bits(index, 3);
    w.write_float_range((read("daylight", -1.0) + 1.0).clamp(0.0, 2.0), 0.0, 2.0, 8);
    PackedByteArray::from(w.bytes)
}

fn result(bridge: &Obj) -> Option<Obj> {
    obj(bridge, "_bridge_result")
}

static INCOMING: Stock = Stock::new(
    "zz_net_bridge.gd",
    &[
        "receive_snapshot",
        "receive_event",
        "receive_input",
        "receive_request",
        "receive_voice",
        "is_peer_ready",
    ],
);

pub(crate) fn ready(bridge: &Obj, peer: i64) -> Option<bool> {
    (INCOMING.extends(bridge) && INCOMING.own(bridge) & 32 == 0).then(|| {
        bridge
            .get("_ready_peers")
            .call("has", &[peer.to_variant()])
            .booleanize()
    })
}

pub(crate) fn incoming(bridge: &Obj, route: Route, peer: i64, payload: PackedByteArray) -> bool {
    let mask = match route {
        Route::Snapshot => 1,
        Route::Event => 2,
        Route::Input => 4,
        Route::Request => 8,
        Route::Voice => 16,
        _ => return false,
    };
    if !INCOMING.extends(bridge) || INCOMING.own(bridge) & mask != 0 {
        return false;
    }
    match route {
        Route::Snapshot => receive_snapshot(bridge, payload),
        Route::Event => receive_message(bridge, 1, payload),
        Route::Input => receive_input(bridge.clone(), peer, payload),
        Route::Request => receive_message(bridge, peer, payload),
        Route::Voice => voice(bridge.clone(), peer, payload),
        _ => return false,
    };
    true
}

fn voice(mut bridge: Obj, peer_id: i64, payload: PackedByteArray) -> Variant {
    let Some(mut result) = result(&bridge) else {
        return Variant::nil();
    };
    if payload.is_empty() {
        return fail(
            &mut result,
            &"invalid".to_variant(),
            "An empty voice frame.",
        );
    }
    if obj(&bridge, "net").is_some_and(|net| flag(&net, "is_server")) {
        let id = at(&bridge.get("_player_of_peer"), &peer_id.to_variant())
            .map_or(0, |v| real(&v) as i64);
        if peer_id <= 0 || id == 0 {
            return fail(
                &mut result,
                &"forbidden".to_variant(),
                "That peer has nobody in the world.",
            );
        }
        let args = [peer_id.to_variant(), payload.to_variant()];
        if let Ok(voice) = bridge.get("voice_relay_fn").try_to::<Callable>()
            && voice.is_valid()
        {
            voice.call(&args);
        } else {
            bridge.emit_signal("voice_requested", &args);
        }
    } else {
        bridge.emit_signal("voice_arrived", &[payload.to_variant()]);
    }
    success(&mut result, &Variant::nil())
}

fn receive_message(bridge: &Obj, peer: i64, bytes: PackedByteArray) -> Variant {
    let Some(mut result) = result(bridge) else {
        return Variant::nil();
    };
    let Some(net) = obj(bridge, "net") else {
        return fail(&mut result, &"state".to_variant(), "No manager.");
    };
    crate::net_packets::packet(net, bytes, peer, result)
}

fn receive_snapshot(bridge: &Obj, payload: PackedByteArray) -> Variant {
    let Some(mut result) = result(bridge) else {
        return Variant::nil();
    };
    let Some(net) = obj(bridge, "net").filter(|net| !flag(net, "is_server")) else {
        return fail(
            &mut result,
            &"forbidden".to_variant(),
            "Only a client receives these.",
        );
    };
    if let Ok(rtt) = bridge.get("rtt_source").try_to::<Callable>()
        && rtt.is_valid()
        && let Some(stats) = obj(&net, "stats")
    {
        crate::net_say::note_rtt(&stats, real(&rtt.call(&[])));
    }
    if payload.len() > 4 && payload.as_slice()[..4] == [255; 4] {
        hear_props(bridge, payload.subarray(4..));
        return success(&mut result, &Variant::nil());
    }
    crate::net_packets::snapshot(net, payload, result)
}

pub(crate) fn hear_props(bridge: &Obj, bytes: PackedByteArray) {
    let Some(mut props) = obj(bridge, "game")
        .and_then(|game| obj(&game, "map"))
        .and_then(|map| obj(&map, "phys_props"))
    else {
        return;
    };
    if !PROPS.extends(&props) || PROPS.own(&props) != 0 {
        props.call("hear", &[bytes.to_variant()]);
        return;
    }
    if bytes.len() > 1 {
        if bytes[0] == 2 {
            props.set("_told", &bytes.to_variant());
        } else if let Ok(told) = props.get("_told").try_to::<PackedByteArray>()
            && told.len() > 1
            && bytes[1].wrapping_sub(told[1]).wrapping_sub(1) < 127
        {
            props.set("_told", &PackedByteArray::new().to_variant());
        }
    }
    if let Some(mut field) = obj(&props, "field") {
        #[cfg(feature = "prop_field")]
        crate::prop_field::transport::receive(&mut field, bytes);
        #[cfg(not(feature = "prop_field"))]
        field.call("receive", &[bytes.to_variant()]);
    }
}

fn receive_input(mut bridge: Obj, peer: i64, bytes: PackedByteArray) -> Variant {
    let Some(mut result) = result(&bridge) else {
        return Variant::nil();
    };
    let Some(mut net) = obj(&bridge, "net").filter(|net| flag(net, "is_server")) else {
        return fail(
            &mut result,
            &"forbidden".to_variant(),
            "Only the server takes input.",
        );
    };
    if !bridge
        .get("_player_of_peer")
        .call("has", &[peer.to_variant()])
        .booleanize()
    {
        return fail(
            &mut result,
            &"forbidden".to_variant(),
            "That peer has no player.",
        );
    }
    if bytes.len() <= 4 {
        return fail(
            &mut result,
            &"parse".to_variant(),
            "Input packet is too short.",
        );
    }
    input_path::take_ack(&mut net, peer, &bytes, 4);
    let Ok(make) = bridge.get("_command_factory").try_to::<Callable>() else {
        return Variant::nil();
    };
    let commands = input_path::kept_on(&mut bridge)
        .bind()
        .read(&bytes.subarray(4..), &make);
    if commands.is_empty() {
        return fail(
            &mut result,
            &"parse".to_variant(),
            "Input packet carries no command.",
        );
    }
    let Some(buffer) = input_path::buffer_of(&mut net, &peer.to_variant()) else {
        return Variant::nil();
    };
    input_path::queue(&buffer, &commands, &result)
}

fn ask(mut bridge: Obj, kind: i64, body: PackedByteArray) {
    let Some(mut net) = obj(&bridge, "net").filter(|net| !flag(net, "is_server")) else {
        return;
    };
    if BRIDGE.own(&bridge) & 128 != 0 {
        bridge.call("_ask", &[kind.to_variant(), body.to_variant()]);
    } else if let Some(mut request) = obj(&bridge, "ZzRequest") {
        send_message(&mut net, &mut request, 1, kind, &body, true);
    }
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimZzNetworkNode {
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimZzNetworkNode {
    fn process(&mut self, delta: f64) {
        let bridge = self.to_gd().upcast::<Object>();
        let Some(ctx) = ctx(&bridge, "_frame_ctx") else {
            return;
        };
        let _free = self.base_mut();
        GSSimZzTicks::bridge_frame(bridge, delta, ctx);
    }
}

#[godot_api(secondary)]
impl GSSimZzNetworkNode {
    #[func(gd_self)]
    fn server_tick(this: Gd<Self>, tick: i64) {
        let bridge = this.upcast::<Object>();
        if let Some(ctx) = ctx(&bridge, "_tick_ctx") {
            GSSimZzTicks::server_tick(bridge, tick, ctx);
        }
    }

    #[func(gd_self)]
    fn ensure_game_ticked(this: Gd<Self>, tick: i64) {
        let bridge = this.upcast::<Object>();
        if let Some(ctx) = ctx(&bridge, "_tick_ctx") {
            GSSimZzTicks::ensure_game_ticked(bridge, tick, ctx);
        }
    }

    #[func(gd_self)]
    fn client_tick(
        this: Gd<Self>,
        tick: i64,
        command: Variant,
        #[opt(default = 0)] slot: i64,
        #[opt(default = 0)] actions: i64,
    ) {
        let bridge = this.upcast::<Object>();
        if let Some(ctx) = ctx(&bridge, "_client_ctx") {
            GSSimZzTicks::client_tick(bridge, tick, command, slot, actions, ctx);
        }
    }

    #[func]
    fn objective_code(state: StringName) -> i64 {
        objective_code(&state.to_string())
    }

    #[func(gd_self)]
    fn _clock_body(this: Gd<Self>) -> PackedByteArray {
        clock_body(&mut this.upcast())
    }

    #[func(gd_self)]
    fn _send(this: Gd<Self>, peer_id: i64, payload: PackedByteArray, delivery: i64) {
        let bridge = this.upcast::<Object>();
        let Some(mut link) = obj(&bridge, "link") else {
            return;
        };
        let route = if delivery == 1 {
            Route::Snapshot
        } else if obj(&bridge, "net").is_some_and(|net| flag(&net, "is_server")) {
            Route::Event
        } else {
            Route::Request
        };
        send(&mut link, route, peer_id, payload);
    }

    #[func(gd_self)]
    fn _broadcast(this: Gd<Self>, kind: i64, body: PackedByteArray) {
        let mut bridge = this.upcast::<Object>();
        if let Some(mut event) = obj(&bridge, "ZzEvent") {
            super::broadcast_body(&mut bridge, &mut event, kind, &body);
        }
    }

    #[func(gd_self)]
    fn _tell(this: Gd<Self>, peer_id: i64, kind: i64, body: PackedByteArray) {
        let mut bridge = this.upcast::<Object>();
        if peer_id <= 0 || body.is_empty() {
            return;
        }
        if let (Some(mut net), Some(mut event)) = (obj(&bridge, "net"), obj(&bridge, "ZzEvent")) {
            super::tell_one(&mut bridge, &mut net, &mut event, peer_id, kind, &body);
        }
    }

    #[func(gd_self)]
    fn _ask(this: Gd<Self>, kind: i64, body: PackedByteArray) {
        let bridge = this.upcast::<Object>();
        if let (Some(mut net), Some(mut request)) = (
            obj(&bridge, "net").filter(|net| !flag(net, "is_server")),
            obj(&bridge, "ZzRequest"),
        ) {
            send_message(&mut net, &mut request, 1, kind, &body, true);
        }
    }

    #[func(gd_self)]
    fn ask_spectate(this: Gd<Self>, direction: i64) {
        let mut w = Writer::new();
        w.write_bits(direction.clamp(-1, 1) + 1, 2);
        ask(this.upcast(), 2, PackedByteArray::from(w.bytes));
    }

    #[func(gd_self)]
    fn is_peer_ready(this: Gd<Self>, peer_id: i64) -> bool {
        this.upcast::<Object>()
            .get("_ready_peers")
            .call("has", &[peer_id.to_variant()])
            .booleanize()
    }

    #[func(gd_self)]
    fn receive_snapshot(this: Gd<Self>, payload: PackedByteArray) -> Variant {
        receive_snapshot(&this.upcast(), payload)
    }

    #[func(gd_self)]
    fn receive_input(this: Gd<Self>, peer_id: i64, payload: PackedByteArray) -> Variant {
        receive_input(this.upcast(), peer_id, payload)
    }

    #[func(gd_self)]
    fn receive_event(this: Gd<Self>, payload: PackedByteArray) -> Variant {
        receive_message(&this.upcast(), 1, payload)
    }

    #[func(gd_self)]
    fn receive_request(this: Gd<Self>, peer_id: i64, payload: PackedByteArray) -> Variant {
        receive_message(&this.upcast(), peer_id, payload)
    }

    #[func(gd_self)]
    fn send_voice(this: Gd<Self>, payload: PackedByteArray) {
        let bridge = this.upcast::<Object>();
        if obj(&bridge, "net").is_some_and(|net| !flag(&net, "is_server"))
            && let Some(mut link) = obj(&bridge, "link")
        {
            send(&mut link, Route::Voice, 1, payload);
        }
    }

    #[func(gd_self)]
    fn receive_voice(this: Gd<Self>, peer_id: i64, payload: PackedByteArray) -> Variant {
        voice(this.upcast(), peer_id, payload)
    }
}

#[path = "events.rs"]
pub(crate) mod events;

#[cfg(all(feature = "zombie", feature = "figure", feature = "present"))]
#[path = "signals.rs"]
pub(crate) mod signals;

#[cfg(all(feature = "zombie", feature = "figure", feature = "present"))]
#[path = "items.rs"]
pub(crate) mod items;

#[path = "requests.rs"]
mod requests;

#[cfg(all(feature = "zombie", feature = "figure", feature = "present"))]
#[path = "people.rs"]
mod people;
