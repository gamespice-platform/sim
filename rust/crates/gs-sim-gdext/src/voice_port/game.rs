//! Game-specific voice link, speaker locations and talk controls.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{manager, object, route};
use crate::stock::Stock;
use godot::builtin::AnyDictionary;
use godot::classes::{InputEvent, Node, Node3D};
use godot::prelude::*;
type Obj = Gd<Object>;
static FC: Stock = Stock::new(
    "fc_services.gd",
    &[
        "relay_voice",
        "_send_voice",
        "_voice_position",
        "_voice_team",
        "_player_of",
    ],
);
static AIR: Stock = Stock::new(
    "airdrift_services.gd",
    &[
        "relay_voice",
        "_send_voice",
        "_voice_position",
        "_voice_team",
        "_player_of",
    ],
);
static SANDBOX: Stock = Stock::new(
    "playlot_services.gd",
    &["relay_voice", "_send_voice", "_position_of"],
);
static HUNGER: Stock = Stock::new(
    "hungry_services.gd",
    &["relay_voice", "_send_voice", "_position_of"],
);
static ZOMBIE: Stock = Stock::new(
    "zz_services.gd",
    &[
        "relay_voice",
        "_send_voice",
        "_position_of",
        "_voice_team",
        "_player_of",
    ],
);
static BUSES: Stock = Stock::new(
    "bfh_services.gd",
    &[
        "relay_voice",
        "_send_voice",
        "_position_of",
        "_voice_team",
        "_player_of",
    ],
);
/// The base of the round games whose `game.players` is keyed `u<session id>`.
static ROUNDS: Stock = Stock::new("gs_player_game_services.gd", &["_player_of", "_player_key"]);
/// The game scripts whose `team_of(player_id)` is `sides.get(player_id, 0)`.
static SIDED: [Stock; 8] = [
    Stock::new("dr_game.gd", &["team_of"]),
    Stock::new("hs_game_state.gd", &["team_of"]),
    Stock::new("ph_game.gd", &["team_of"]),
    Stock::new("mm_game_state.gd", &["team_of"]),
    Stock::new("sc_game_state.gd", &["team_of"]),
    Stock::new("wo_game.gd", &["team_of"]),
    Stock::new("zz_game.gd", &["team_of"]),
    Stock::new("bfh_game_roster.gd", &["team_of"]),
];
static DELIVERY: Stock = Stock::new(
    "dd_services.gd",
    &["relay_voice", "_send_voice", "_position_of"],
);
static FC_CLIENT: Stock = Stock::new(
    "fc_client_extras.gd",
    &["receive", "_send_frame", "_speaker_position", "set_talking"],
);
static AIR_CLIENT: Stock = Stock::new(
    "airdrift_client_extras.gd",
    &["receive", "_send_frame", "_speaker_position", "set_talking"],
);
static PLAYLOT: Stock = Stock::new(
    "playlot_voice.gd",
    &["receive", "_send_frame", "_send", "set_talking"],
);
static HUNGRY: Stock = Stock::new(
    "hungry_voice.gd",
    &["receive", "_send_frame", "_send", "set_talking"],
);
fn field(host: &Obj, key: &str) -> Option<Obj> {
    object(&host.get(key))
}
fn table(host: &Obj, key: &str) -> Option<AnyDictionary> {
    host.get(key).try_to().ok()
}
fn item(host: &Obj, key: &str, id: i64) -> Option<Obj> {
    object(&table(host, key)?.get(id)?)
}
fn label(host: &Obj, key: &str) -> i64 {
    host.get(key).try_to().unwrap_or_default()
}
fn matches(hook: &Stock, node: &Obj, mask: u32) -> bool {
    hook.extends(node) && hook.own(node) & mask == 0
}
pub(super) fn service(callback: &Callable, method: &str) -> Option<Obj> {
    if callback.method_name().is_none_or(|name| name != method) {
        return None;
    }
    let host = callback.object()?;
    let mask = match method {
        "_send_voice" => 2,
        "relay_voice" => 1,
        "_voice_position" | "_position_of" => 4,
        "_voice_team" => 8,
        _ => return None,
    };
    let hooks: &[&Stock] = if method == "_position_of" {
        &[&SANDBOX, &HUNGER, &ZOMBIE, &BUSES, &DELIVERY]
    } else {
        &[&FC, &AIR]
    };
    if hooks.iter().any(|hook| matches(hook, &host, mask))
        || method == "_send_voice" && (matches(&SANDBOX, &host, 2) || matches(&HUNGER, &host, 2))
    {
        Some(host)
    } else {
        None
    }
}
pub(super) fn client(callback: &Callable, method: &str) -> Option<Obj> {
    if callback.method_name().is_none_or(|name| name != method) {
        return None;
    }
    let host = callback.object()?;
    let mask = match method {
        "receive" => 1,
        "_send_frame" => 2,
        "_send" | "_speaker_position" => 4,
        _ => return None,
    };
    if [&FC_CLIENT, &AIR_CLIENT, &PLAYLOT, &HUNGRY]
        .iter()
        .any(|hook| matches(hook, &host, mask))
    {
        Some(host)
    } else {
        None
    }
}
pub(super) fn peer_id(host: &Obj, peer: i64) -> i64 {
    field(host, "bridge")
        .and_then(|bridge| table(&bridge, "_player_of_peer")?.get(peer))
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default()
}
pub(super) fn player(host: &Obj, peer: i64) -> Option<Obj> {
    if [&FC, &AIR, &ZOMBIE, &BUSES]
        .iter()
        .any(|hook| hook.own(host) & 16 != 0)
    {
        return object(&host.clone().call("_player_of", vslice![peer]));
    }
    let game = field(host, "game")?;
    if SANDBOX.extends(host) {
        let session = peer_id(host, peer);
        if session == 0 {
            return None;
        }
        return object(&table(&game, "players")?.get(&StringName::from(&session.to_string()))?);
    }
    if ZOMBIE.extends(host) || BUSES.extends(host) {
        let session = peer_id(host, peer);
        if session == 0 {
            return None;
        }
        return object(&table(&game, "players")?.get(&StringName::from(&format!("u{session}")))?);
    }
    if ROUNDS.extends(host) {
        let own = ROUNDS.own(host);
        if own & 1 != 0 {
            return object(&host.clone().call("_player_of", vslice![peer]));
        }
        let session = peer_id(host, peer);
        if session == 0 {
            return None;
        }
        let key = if own & 2 != 0 {
            host.clone().call("_player_key", vslice![session])
        } else {
            StringName::from(&format!("u{session}")).to_variant()
        };
        return object(&table(&game, "players")?.get(&key)?);
    }
    let session = item(&field(host, "server")?, "_sessions", peer)?;
    let id = label(&session, "userid");
    if AIR.extends(host) {
        object(&table(&game, "players")?.get(&StringName::from(&format!("u{id}")))?)
    } else {
        item(&game, "_players", id)
    }
}
/// Where a Dangerous Delivery peer's truck is; none for somebody in the lot.
fn truck_at(host: &Obj, peer: i64) -> Option<Vector3> {
    let bridge = field(&field(host, "link")?, "bridge")?;
    let key = table(&bridge, "_player_of_peer")?.get(peer)?;
    let driver = object(&table(&field(host, "game")?, "drivers")?.get(&key)?)?;
    let truck = field(&driver, "truck")?.try_cast::<Node3D>().ok()?;
    Some(truck.get_global_position())
}
/// The simulated position, not the node's: the node is wherever the last frame drew it.
fn at(player: &Obj) -> Option<Vector3> {
    let state = field(&field(player, "controller")?, "state")?;
    let f = state.get("_f").try_to::<PackedFloat64Array>().ok()?;
    let [x, y, z, ..] = f.as_slice() else {
        return None;
    };
    Some(Vector3::new(*x as f32, *y as f32, *z as f32))
}
pub(super) fn position(host: &Obj, peer: i64) -> Vector3 {
    if HUNGER.extends(host) {
        #[cfg(all(feature = "hunger", feature = "net_bits", feature = "motor2d"))]
        if let Some(world) = field(host, "world") {
            return crate::gs_net::hungry::voice_position(&world, peer_id(host, peer));
        }
        return Vector3::ZERO;
    }
    if DELIVERY.extends(host) {
        return truck_at(host, peer).unwrap_or_default();
    }
    player(host, peer).as_ref().and_then(at).unwrap_or_default()
}
/// The side `peer`'s player is on, read off the game each time: sides change between rounds.
fn side(host: &Obj, peer: i64) -> i64 {
    let (Some(player), Some(mut game)) = (player(host, peer), field(host, "game")) else {
        return 0;
    };
    let id = player.get("player_id");
    if SIDED.iter().any(|s| s.extends(&game) && s.own(&game) == 0) {
        return table(&game, "sides")
            .and_then(|sides| sides.get(&id))
            .and_then(|side| side.try_to_relaxed().ok())
            .unwrap_or_default();
    }
    game.call("team_of", &[id])
        .try_to_relaxed()
        .unwrap_or_default()
}
/// Murder Mystery's public side: the router only hears who is out of the round, never who the murderer is.
static MURDER: Stock = Stock::new("mm_services.gd", &["_team_of"]);
fn murder(callback: &Callable) -> Option<Obj> {
    if callback.is_custom() || callback.method_name().is_none_or(|name| name != "_team_of") {
        return None;
    }
    callback
        .object()
        .filter(|host| MURDER.extends(host) && MURDER.own(host) == 0)
}
/// The host behind a `_team_of` callback no script answers.
fn sided(callback: &Callable) -> Option<Obj> {
    if callback.method_name().is_none_or(|name| name != "_team_of") {
        return None;
    }
    callback.object().filter(|host| {
        host.is_class("GSSimGameServices") && super::route::SERVICES.own(host) & 16 == 0
    })
}
pub(super) fn team(callback: &Callable, peer: i64) -> Variant {
    if let Some(host) = murder(callback) {
        return i64::from(side(&host, peer) > 0).to_variant();
    }
    if let Some(host) = sided(callback) {
        return side(&host, peer).to_variant();
    }
    if let Some(host) = service(callback, "_voice_team") {
        return StringName::from(
            &player(&host, peer)
                .map_or(0, |p| label(&p, "team"))
                .to_string(),
        )
        .to_variant();
    }
    callback.call(vslice![peer])
}
fn speaker_position(host: &Obj, id: i64) -> Variant {
    field(host, "game")
        .and_then(|game| item(&game, "_players", id))
        .as_ref()
        .and_then(at)
        .map_or_else(Variant::nil, |v| v.to_variant())
}
pub(super) fn speaker(callback: &Callable, id: i64) -> Variant {
    if let Some(host) = client(callback, "_speaker_position") {
        return speaker_position(&host, id);
    }
    callback.call(vslice![id])
}
pub(super) fn deliver(host: &Obj, peer: i64, payload: PackedByteArray) {
    if !SANDBOX.extends(host) && !HUNGER.extends(host) {
        route::deliver(host, peer, payload);
        return;
    }
    let Some(bridge) = field(host, "bridge") else {
        return;
    };
    if SANDBOX.extends(host)
        && field(&bridge, "net").is_some_and(|net| net.get("is_server").booleanize())
        && !table(&bridge, "_ready_peers").is_some_and(|peers| peers.contains_key(peer))
    {
        super::bump(&mut host.clone(), "voice_held", 1);
        return;
    }
    route::deliver(&bridge, peer, payload);
}
pub(super) fn send(host: &Obj, bytes: PackedByteArray) {
    let Some(mut link) = field(host, "bridge").and_then(|bridge| field(&bridge, "link")) else {
        return;
    };
    let frame = FC_CLIENT.extends(host) || AIR_CLIENT.extends(host);
    #[cfg(feature = "net_core")]
    {
        use crate::gs_net::game_link::{Route, send};
        send(
            &mut link,
            if frame {
                Route::VoiceFrame
            } else {
                Route::Voice
            },
            1,
            bytes,
        );
    }
    #[cfg(not(feature = "net_core"))]
    if frame {
        link.call("send_voice_frame", vslice![bytes]);
    } else {
        link.call("send_voice", vslice![1, bytes]);
    }
}
pub(super) fn forward(host: &Obj, bytes: PackedByteArray) {
    if let Ok(callback) = host.get("send_fn").try_to::<Callable>()
        && callback.is_valid()
    {
        route::capture(&callback, bytes);
    }
}
fn voice(host: &Obj) -> Option<Obj> {
    field(
        host,
        if FC_CLIENT.extends(host) || AIR_CLIENT.extends(host) {
            "voice"
        } else {
            "manager"
        },
    )
}
pub(super) fn receive(host: &Obj, bytes: PackedByteArray) {
    if let Some(mut voice) = voice(host) {
        manager::receive(&mut voice, bytes);
    }
}

fn talk(host: &mut Obj, pressed: bool) {
    let Some(mut voice) = voice(host) else { return };
    let arena = FC_CLIENT.extends(host) || AIR_CLIENT.extends(host);
    if !arena
        && (!host.get("available").booleanize() || host.get("_talking").booleanize() == pressed)
    {
        return;
    }
    let started = manager::update(&mut voice, pressed);
    if pressed
        && let Some(status) = object(&started)
        && !status.get("ok").booleanize()
    {
        let why = field(&status, "error").map_or(Variant::nil(), |error| error.get("message"));
        if !arena {
            host.set("available", &false.to_variant());
            host.set("unavailable_reason", &why);
        }
        if let Some(mut log) = field(host, "_voice_log") {
            log.call(
                "info",
                vslice![
                    "voice",
                    "voice capture is not available",
                    vdict! {"why"=>&why}
                ],
            );
        }
        return;
    }
    let talking = pressed && voice.get("server_enabled").booleanize();
    host.set("_talking", &talking.to_variant());
    if !arena {
        host.emit_signal("talking_changed", vslice![talking]);
    }
}
pub(crate) fn talking(host: &mut Obj, pressed: bool) {
    if [&FC_CLIENT, &AIR_CLIENT, &PLAYLOT, &HUNGRY]
        .iter()
        .any(|hook| matches(hook, host, 8))
    {
        talk(host, pressed);
    } else {
        host.call("set_talking", vslice![pressed]);
    }
}
fn input(host: &mut Obj, event: Gd<InputEvent>) -> bool {
    if !event.is_class("InputEventKey") || event.is_echo() || !event.is_action("gs_voice_talk") {
        return false;
    }
    talking(host, event.is_pressed());
    true
}
use route::GSSimGameServices;
#[godot_api(secondary)]
impl GSSimGameServices {
    #[func(gd_self)]
    fn _voice_position(this: Gd<Self>, peer: i64) -> Vector3 {
        position(&this.upcast(), peer)
    }
    /// Which side `peer`'s player is on, for the team channel and team voice; 0 for none. A game may override it.
    #[func(gd_self)]
    fn _team_of(this: Gd<Self>, peer_id: i64) -> i64 {
        side(&this.upcast(), peer_id)
    }
    #[func(gd_self)]
    fn _voice_team(this: Gd<Self>, peer: i64) -> StringName {
        StringName::from(
            &player(&this.upcast(), peer)
                .map_or(0, |p| label(&p, "team"))
                .to_string(),
        )
    }
}
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimGameVoiceClient {
    base: Base<Node>,
}
#[godot_api]
impl GSSimGameVoiceClient {
    #[func(gd_self)]
    fn _send_frame(this: Gd<Self>, bytes: PackedByteArray) {
        send(&this.upcast(), bytes);
    }
    #[func(gd_self)]
    fn _send(this: Gd<Self>, bytes: PackedByteArray) {
        forward(&this.upcast(), bytes);
    }
    #[func(gd_self)]
    fn receive(this: Gd<Self>, payload: PackedByteArray) {
        receive(&this.upcast(), payload);
    }
    #[func(gd_self)]
    fn _speaker_position(this: Gd<Self>, speaker: i64) -> Variant {
        speaker_position(&this.upcast(), speaker)
    }
    #[func(gd_self)]
    fn _on_speaker_changed(this: Gd<Self>, speaker: i64, speaking: bool) {
        this.upcast::<Object>()
            .emit_signal("speaker_changed", vslice![speaker, speaking]);
    }
    #[func(gd_self)]
    fn handle_event(this: Gd<Self>, event: Gd<InputEvent>) -> bool {
        input(&mut this.upcast(), event)
    }
    #[func(gd_self)]
    fn set_talking(this: Gd<Self>, pressed: bool) {
        talk(&mut this.upcast(), pressed);
    }
    #[func(gd_self)]
    fn release(this: Gd<Self>) {
        talking(&mut this.upcast(), false);
    }
    #[func(gd_self)]
    fn is_talking(this: Gd<Self>) -> bool {
        this.upcast::<Object>().get("_talking").booleanize()
    }
    #[func(gd_self)]
    fn active_speakers(this: Gd<Self>) -> PackedInt64Array {
        let Some(voice) = voice(&this.upcast()) else {
            return PackedInt64Array::new();
        };
        manager::speakers(&voice)
            .iter_shared()
            .filter_map(|(id, row)| super::flag(&row.to(), "speaking").then(|| id.to::<i64>()))
            .collect()
    }
    #[func(gd_self)]
    fn set_local_mute(this: Gd<Self>, speaker: i64, muted: bool) {
        if let Some(voice) = voice(&this.upcast()) {
            manager::mute(&voice, speaker, muted);
        }
    }
    #[func(gd_self)]
    fn update_speakers(this: Gd<Self>) {
        let host = this.upcast::<Object>();
        if let (Some(voice), Some(game)) = (voice(&host), field(&host, "game"))
            && voice.get("positional_playback").booleanize()
            && let Some(players) = table(&game, "_players")
        {
            crate::fc_near::GSSimFcRows {}.place_speakers(voice, players);
        }
    }
}
