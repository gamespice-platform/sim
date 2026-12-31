//! Stock game chat callbacks use the same session and readiness tables as voice.
use super::{GSSimGameServices, Obj, Stock, field, game};
use godot::classes::Node;
use godot::prelude::*;
static SERVICES: [Stock; 5] = [
    Stock::new(
        "fc_services.gd",
        &[
            "_send_chat",
            "_playing_peers",
            "_name_of",
            "_key_of",
            "_is_admin",
            "_position_of",
            "_chat_team",
            "_chat_member",
            "_chat_gagged",
            "_send_wire",
        ],
    ),
    Stock::new(
        "airdrift_services.gd",
        &[
            "_send",
            "_playing_peers",
            "_name_of",
            "_key_of",
            "_is_admin",
            "_position_of",
            "_chat_team",
            "_chat_member",
            "_chat_gagged",
            "_send_wire",
        ],
    ),
    Stock::new(
        "hungry_services.gd",
        &[
            "_send_chat",
            "_chat_peers",
            "_name_of",
            "_key_of",
            "_is_admin",
            "_position_of",
        ],
    ),
    Stock::new(
        "playlot_services.gd",
        &[
            "_send_chat",
            "_chat_peers",
            "_name_of",
            "_key_of",
            "_is_admin",
            "_position_of",
        ],
    ),
    Stock::new(
        "gs_game_services.gd",
        &[
            "_send_chat",
            "_chat_peers",
            "_name_of",
            "_key_of",
            "_is_admin",
            "_position_of",
        ],
    ),
];
fn kind(host: &Obj) -> Option<usize> {
    SERVICES.iter().position(|s| s.extends(host))
}
fn session(host: &Obj, peer: i64) -> Option<Obj> {
    field(host, "server")?
        .get("_sessions")
        .to::<VarDictionary>()
        .get(peer)?
        .try_to()
        .ok()
}
fn name(host: &Obj, peer: i64, which: usize) -> GString {
    if let Some(player) = session(host, peer) {
        return player.get("display_name").stringify();
    }
    if which == 2
        && let Some(world) = field(host, "world")
        && let Some(monster) = world
            .get("_monsters")
            .to::<VarDictionary>()
            .get(game::peer_id(host, peer))
            .and_then(|v| v.try_to::<Obj>().ok())
    {
        return monster.get("display_name").stringify();
    }
    if which < 2 {
        GString::from("unnamed")
    } else {
        GString::from(&format!("player {peer}"))
    }
}
fn key(host: &Obj, peer: i64, which: usize) -> GString {
    if matches!(which, 2 | 3) {
        let id = game::peer_id(host, peer);
        return if id == 0 {
            GString::new()
        } else {
            GString::from(&id.to_string())
        };
    }
    session(host, peer).map_or_else(GString::new, |s| s.get("userid").stringify())
}
fn admin(host: &Obj, peer: i64, which: usize) -> bool {
    let Some(row) = session(host, peer) else {
        return false;
    };
    let flags = row.get("permissions").to::<PackedStringArray>();
    if which < 2 {
        flags.as_slice().iter().any(|f| *f == "chat")
    } else {
        !flags.is_empty()
    }
}
fn peers(host: &Obj, which: usize) -> PackedInt32Array {
    let mut out = PackedInt32Array::new();
    if matches!(which, 2 | 3) {
        if let Some(bridge) = field(host, "bridge") {
            for key in bridge
                .get("_ready_peers")
                .to::<VarDictionary>()
                .keys_array()
                .iter_shared()
            {
                out.push(key.to::<i64>() as i32)
            }
        }
    } else if let Some(mut server) = field(host, "server") {
        for session in crate::server_frame::sessions::sessions(&mut server, true) {
            out.push(session.get("peer_id").to::<i64>() as i32)
        }
    }
    out
}
fn system(host: &Obj, peer: i64, wire: &VarDictionary) {
    let Some(mut server) = field(host, "server") else {
        return;
    };
    let Some(session) = session(host, peer) else {
        return;
    };
    if matches!(session.get("state").to::<i64>(), 5 | 6) {
        return;
    }
    let live = server
        .clone()
        .try_cast::<Node>()
        .ok()
        .and_then(|node| node.get_multiplayer())
        .is_some_and(|mp| {
            mp.has_multiplayer_peer() && mp.get_peers().as_slice().contains(&(peer as i32))
        });
    if live {
        crate::server_frame::packets::send(
            &mut server,
            peer,
            &StringName::from("chat.line"),
            wire.clone(),
            2,
        );
    }
}
fn publish(host: &Obj, mut wire: VarDictionary, recipients: PackedInt32Array, which: usize) {
    if which < 2 {
        for peer in recipients.as_slice() {
            system(host, i64::from(*peer), &wire)
        }
        return;
    }
    if matches!(which, 2 | 3) {
        wire = wire.duplicate_shallow();
        if let Some(id) = wire
            .get("s")
            .and_then(|value| value.stringify().to_string().parse::<i64>().ok())
            .filter(|id| *id > 0)
        {
            wire.set("x", &vdict! {"p"=>id})
        }
    }
    let Some(mut link) = field(host, if which == 2 { "bridge" } else { "link" }) else {
        return;
    };
    let mut bridge = if which == 2 {
        Some(link.clone())
    } else {
        field(&link, "bridge")
    };
    for peer in recipients.as_slice() {
        let id = i64::from(*peer);
        if let Some(bridge) = bridge.as_mut()
            && crate::gs_net::game_io::send_chat(bridge, id, &wire)
        {
            continue;
        }
        if link.has_method("send_chat") {
            link.call("send_chat", vslice![id, wire]);
        }
    }
}
fn member(host: &Obj, peer: i64, channel: &StringName) -> bool {
    if host.get("CH_RUNNING").stringify() != GString::from(channel) {
        return true;
    }
    let Some(mut run) = game::player(host, peer)
        .and_then(|player| field(&player, "timer"))
        .and_then(|timer| field(&timer, "run"))
    else {
        return false;
    };
    run.call("is_running", &[]).booleanize()
}
pub(crate) fn chat_callback(cb: &Callable, args: &[Variant]) -> Option<Variant> {
    let host = cb.object()?;
    let method = cb.method_name()?.to_string();
    // Zombie Zone, Buses From Hell and Dangerous Delivery answer this one of the base's callbacks themselves.
    if method == "_position_of"
        && let Some(host) = game::service(cb, "_position_of")
    {
        return Some(game::position(&host, args.first()?.to()).to_variant());
    }
    let which = kind(&host)?;
    let at = match method.as_str() {
        "_send_chat" | "_send" => 0,
        "_playing_peers" | "_chat_peers" => 1,
        "_name_of" => 2,
        "_key_of" => 3,
        "_is_admin" => 4,
        "_position_of" => 5,
        "_chat_team" => 6,
        "_chat_member" => 7,
        "_chat_gagged" => 8,
        _ => return None,
    };
    if SERVICES[which].own(&host) & (1 << at) != 0 {
        return None;
    }
    if at == 0 {
        publish(&host, args.first()?.to(), args.get(1)?.to(), which);
        return Some(Variant::nil());
    }
    if at == 1 {
        return Some(peers(&host, which).to_variant());
    }
    let peer = args.first()?.to::<i64>();
    Some(match at {
        2 => name(&host, peer, which).to_variant(),
        3 => key(&host, peer, which).to_variant(),
        4 => admin(&host, peer, which).to_variant(),
        5 => game::position(&host, peer).to_variant(),
        6 => StringName::from(
            game::player(&host, peer)
                .map_or(0, |p| p.get("team").to::<i64>())
                .to_string()
                .as_str(),
        )
        .to_variant(),
        7 => member(&host, peer, &args.get(1)?.to()).to_variant(),
        _ => session(&host, peer)
            .is_some_and(|s| s.get("gagged").booleanize())
            .to_variant(),
    })
}
#[godot_api(secondary)]
impl GSSimGameServices {
    #[func(gd_self)]
    fn _name_of(this: Gd<Self>, peer_id: i64) -> GString {
        let host = this.upcast::<Object>();
        name(&host, peer_id, kind(&host).unwrap_or(4))
    }
    #[func(gd_self)]
    fn _key_of(this: Gd<Self>, peer_id: i64) -> GString {
        let host = this.upcast::<Object>();
        key(&host, peer_id, kind(&host).unwrap_or(4))
    }
    #[func(gd_self)]
    fn _is_admin(this: Gd<Self>, peer_id: i64) -> bool {
        let host = this.upcast::<Object>();
        admin(&host, peer_id, kind(&host).unwrap_or(4))
    }
    #[func(gd_self)]
    fn _session_for(this: Gd<Self>, peer_id: i64) -> Option<Obj> {
        session(&this.upcast(), peer_id)
    }
    #[func(gd_self)]
    fn _chat_peers(this: Gd<Self>) -> PackedInt32Array {
        let host = this.upcast::<Object>();
        peers(&host, kind(&host).unwrap_or(4))
    }
    #[func(gd_self)]
    fn _playing_peers(this: Gd<Self>) -> PackedInt32Array {
        peers(&this.upcast(), 0)
    }
    #[func(gd_self)]
    fn _chat_gagged(this: Gd<Self>, peer: i64) -> bool {
        session(&this.upcast(), peer).is_some_and(|s| s.get("gagged").booleanize())
    }
    #[func(gd_self)]
    fn _chat_member(this: Gd<Self>, peer: i64, channel_id: StringName) -> bool {
        member(&this.upcast(), peer, &channel_id)
    }
    #[func(gd_self)]
    fn _chat_team(this: Gd<Self>, peer: i64) -> StringName {
        StringName::from(
            game::player(&this.upcast(), peer)
                .map_or(0, |p| p.get("team").to::<i64>())
                .to_string()
                .as_str(),
        )
    }
    #[func(gd_self)]
    fn _position_of(this: Gd<Self>, peer_id: i64) -> Vector3 {
        game::position(&this.upcast(), peer_id)
    }
    #[func(gd_self)]
    fn _send_chat(this: Gd<Self>, wire: VarDictionary, recipients: PackedInt32Array) {
        let host = this.upcast::<Object>();
        publish(&host, wire, recipients, kind(&host).unwrap_or(4))
    }
    #[func(gd_self)]
    fn _send(this: Gd<Self>, wire: VarDictionary, recipients: PackedInt32Array) {
        publish(&this.upcast(), wire, recipients, 1)
    }
    #[func(gd_self)]
    fn _send_wire(this: Gd<Self>, session: Option<Obj>, wire: VarDictionary) {
        if let Some(session) = session {
            system(&this.upcast(), session.get("peer_id").to(), &wire)
        }
    }
    #[func(gd_self)]
    fn _on_command_entered(
        this: Gd<Self>,
        peer_id: i64,
        command: GString,
        args: PackedStringArray,
        _raw: GString,
    ) {
        this.upcast::<Object>()
            .emit_signal("command_entered", vslice![peer_id, command, args]);
    }
    #[func(gd_self)]
    fn _on_message_accepted(this: Gd<Self>, message: Option<Obj>, _recipients: PackedInt32Array) {
        let Some(message) = message else { return };
        let mut host = this.upcast::<Object>();
        let payload = if kind(&host).is_some_and(|which| which < 2) {
            message.to_variant()
        } else {
            crate::gs_net::chat_runtime::wire(&message).to_variant()
        };
        host.emit_signal("said", vslice![message.get("sender_peer"), payload]);
    }
    #[func(gd_self)]
    fn say(this: Gd<Self>, peer_id: i64, channel_id: StringName, text: GString) -> Option<Obj> {
        let Some(mut router) = field(&this.upcast(), "chat") else {
            return crate::gs_net::moderation::fail("unsupported", "This server has no chat.", "");
        };
        crate::gs_net::chat_router::submit(&mut router, peer_id, channel_id, text, 0)
    }
}
