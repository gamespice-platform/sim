//! Map changes, checkpoint requests and private spectator state.
use super::{GSSimAirdriftNet, Obj, flag, obj, tell, whole};
use crate::{net_bits::stream::write_text, stock::Stock};
use godot::{classes::Json, prelude::*};
use gs_sim_snapshot::Writer;

static WORLD: Stock = Stock::new(
    "airdrift_net_bridge_world.gd",
    &[
        "_on_map_message",
        "_on_map_reply",
        "_map_admit",
        "_map_forget",
        "_apply_spectate",
        "_on_spectate_asked",
        "_checkpoint",
    ],
);
static WIRE: Stock = Stock::new("airdrift_net_bridge_wire.gd", &["transit_text"]);
fn protocol(payload: &VarDictionary) -> Option<String> {
    let kind = payload.get("kind")?.stringify().to_string();
    matches!(
        kind.as_str(),
        "map.announce" | "map.load" | "map.progress" | "map.ready" | "map.abort"
    )
    .then_some(kind)
}
fn send(bridge: &Obj, peer: Option<i64>, payload: VarDictionary) {
    let cap = if peer.is_some() { 4096 } else { 256 };
    let text = Json::stringify(&payload.to_variant()).to_string();
    if text.len() > cap {
        if let Some(mut log) = obj(bridge, "_log_type") {
            let mut info = vdict! {"kind"=>&payload.get("kind").unwrap_or_default().stringify(),"cap"=>cap as i64};
            let error = if let Some(id) = peer {
                info.set("peer", id);
                "a map-change message is too large to send"
            } else {
                "a map-change reply is too large to send"
            };
            log.call("error", vslice!["g2g.net", error, info]);
        }
        return;
    }
    let mut writer = Writer::new();
    write_text(&mut writer, &text, cap as i64);
    let body = PackedByteArray::from(writer.bytes);
    if let Some(id) = peer {
        tell(bridge, id, 4, &body)
    } else {
        super::requests::ask(bridge, 7, &body)
    }
}
pub(super) fn peer(bridge: &mut Obj, id: i64, admit: bool) {
    let (bit, hook, method) = if admit {
        (4, "_map_admit", "admit_peer")
    } else {
        (8, "_map_forget", "remove_peer")
    };
    if WORLD.own(bridge) & bit != 0 {
        bridge.call(hook, vslice![id]);
    } else if id > 0
        && let Some(mut host) = obj(bridge, "map_host")
    {
        host.call(method, vslice![id]);
    }
}
pub(super) fn reply(bridge: &mut Obj, id: i64, payload: VarDictionary) {
    if WORLD.own(bridge) & 2 != 0 {
        bridge.call("_on_map_reply", vslice![id, payload]);
    } else if protocol(&payload).is_some()
        && let Some(mut host) = obj(bridge, "map_host")
    {
        host.call("handle", vslice![id, payload]);
    }
}
pub(super) fn receive(bridge: &mut Obj, payload: VarDictionary) {
    if WORLD.own(bridge) & 1 != 0 {
        bridge.call("_on_map_message", vslice![payload]);
        return;
    }
    let Some(kind) = protocol(&payload) else {
        if let Some(mut log) = obj(bridge, "_log_type") {
            log.call(
                "warn",
                vslice![
                    "g2g.net",
                    "the server sent a map message this client cannot read"
                ],
            );
        }
        return;
    };
    let Some(mut client) = obj(bridge, "map_client") else {
        return;
    };
    if kind == "map.load" {
        let id = payload
            .get("map")
            .map(|v| StringName::from(&v.stringify()))
            .unwrap_or_default();
        bridge.set("_server_map", &id.to_variant());
    }
    let def = payload
        .get("map")
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .unwrap_or_default();
    let id = if kind == "map.announce" {
        def.get("id")
            .map(|v| StringName::from(&v.stringify()))
            .unwrap_or_default()
    } else {
        StringName::default()
    };
    let unpublished = def
        .get("content_version")
        .is_some_and(|v| v.to_string().starts_with("unpublished-"));
    bridge.set("_map_handling", &id.to_variant());
    bridge.set("_map_unpublished", &unpublished.to_variant());
    client.call("handle", vslice![payload]);
    bridge.set("_map_handling", &StringName::default().to_variant());
}
pub(crate) fn cover(bridge: &Obj) -> GString {
    if WIRE.own(bridge) != 0 {
        return bridge.clone().call("transit_text", &[]).stringify();
    }
    if !super::in_transit(bridge) {
        return GString::new();
    }
    let announced = obj(bridge, "map_client").and_then(|c| obj(&c, "announced"));
    let mut id = bridge.get("_server_map").to::<StringName>();
    if id.is_empty()
        && let Some(def) = announced.as_ref()
    {
        id = def.get("id").to()
    }
    if id.is_empty() {
        return GString::from("Joining…");
    }
    let def = obj(bridge, "game")
        .and_then(|game| obj(&game, "maps"))
        .and_then(|maps| obj(&maps, "catalogue"))
        .and_then(|mut catalogue| catalogue.call("get_map", vslice![id]).try_to::<Obj>().ok())
        .or_else(|| announced.filter(|def| def.get("id") == id.to_variant()));
    let name = def.map_or_else(
        || id.to_string(),
        |mut def| def.call("label", &[]).to_string(),
    );
    let fraction = crate::game_frame::num(bridge, "map_fetch_fraction");
    if fraction > 0. && fraction < 1. {
        GString::from(format!("Loading {name}… {}%", (fraction * 100.) as i64).as_str())
    } else {
        GString::from(format!("Loading {name}…").as_str())
    }
}
pub(super) fn mirror(bridge: &mut Obj, target: GString, mode: i64, name: GString) {
    if WORLD.own(bridge) & 16 != 0 {
        bridge.call("_apply_spectate", vslice![target, mode, name]);
        return;
    }
    let key = super::events::key(whole(bridge, "local_player_id")).stringify();
    let wanted = if target.is_empty() && mode != 6 {
        0
    } else {
        mode
    };
    if let Some(mut manager) = obj(bridge, "game")
        .and_then(|game| obj(&game, "spectate"))
        .and_then(|host| obj(&host, "manager"))
    {
        #[cfg(all(feature = "motor", feature = "players"))]
        if let Some(mut view) = crate::spectate::manager::view(&mut manager, &key, true) {
            view.set("mode", &wanted.to_variant());
            view.set("target", &target.to_variant());
            view.set("until_tick", &(-1i64).to_variant());
        }
        #[cfg(not(all(feature = "motor", feature = "players")))]
        manager.call(
            "apply_wire",
            vslice![vdict! {"k"=>key,"v"=>vdict!{"m"=>wanted,"t"=>target.clone(),"u"=>-1i64}}],
        );
    }
    bridge.emit_signal(
        "spectate_received",
        vslice![StringName::from(&target), name],
    );
}
fn notice(bridge: &Obj, peer: i64, id: i64, message: &str) {
    let mut writer = Writer::new();
    writer.write_varint(id);
    write_text(&mut writer, message, 256);
    tell(bridge, peer, 8, &PackedByteArray::from(writer.bytes));
}
pub(super) fn spectate(
    bridge: &mut Obj,
    game: &Obj,
    peer: i64,
    session: i64,
    id: StringName,
    step: i64,
) {
    if WORLD.own(bridge) & 32 != 0 {
        bridge.call("_on_spectate_asked", vslice![peer, session, id, step]);
        return;
    }
    let Some(mut host) = obj(game, "spectate") else {
        notice(bridge, peer, session, "Spectating is not available here.");
        return;
    };
    let key = GString::from(&id);
    let result = match step {
        0 => {
            host.call("stop", vslice![key]);
            return;
        }
        1 => crate::spectate_camera::host::controls::direction(&host, &key, 1),
        2 => host.call("previous_target", vslice![key]),
        4 => host.call("toggle_roam", vslice![key]),
        _ => host.call("watch_best", vslice![id]),
    };
    if let Ok(result) = result.try_to::<Obj>()
        && !flag(&result, "ok")
        && let Some(error) = obj(&result, "error")
    {
        notice(bridge, peer, session, &error.get("message").to_string());
    }
}
pub(super) fn checkpoint(bridge: &mut Obj, game: &Obj, id: &Variant, action: i64) {
    if WORLD.own(bridge) & 64 != 0 {
        bridge.call("_checkpoint", vslice![*id, action]);
        return;
    }
    let Some(mut player) = crate::gs_net::arena_join::player(game, id) else {
        return;
    };
    let Some(mut timers) = obj(game, "timers") else {
        return;
    };
    let key = game
        .get("_record_keys")
        .to::<VarDictionary>()
        .get(id)
        .unwrap_or_else(|| id.clone());
    let Ok(mut checkpoints) = timers.call("checkpoints_for", vslice![key]).try_to::<Obj>() else {
        return;
    };
    let Some(mut state) =
        obj(&player, "controller").and_then(|controller| obj(&controller, "state"))
    else {
        return;
    };
    match action {
        0 => {
            let grounded = state.call("is_grounded", &[]);
            let crouched = state.call("is_crouched", &[]);
            checkpoints.call(
                "save",
                vslice![
                    crate::fps_state::get(&state, "position"),
                    crate::fps_state::get(&state, "velocity"),
                    crate::fps_state::get(&state, "yaw"),
                    state.get("pitch"),
                    grounded,
                    crouched
                ],
            );
        }
        1 => {
            if let Ok(cp) = checkpoints.call("load_current", &[]).try_to::<Obj>() {
                player.call("teleport", vslice![cp.get("position"), cp.get("yaw")]);
                state.set("velocity", &cp.get("velocity"));
                state.set("pitch", &cp.get("pitch"));
            }
        }
        2 => {
            checkpoints.call("clear", &[]);
        }
        _ => {}
    }
}
#[godot_api(secondary)]
impl GSSimAirdriftNet {
    #[func(gd_self)]
    fn _send_map(this: Gd<Self>, peer_id: i64, payload: VarDictionary) {
        send(&this.upcast(), Some(peer_id), payload)
    }
    #[func(gd_self)]
    fn _send_map_reply(this: Gd<Self>, payload: VarDictionary) {
        send(&this.upcast(), None, payload)
    }
    #[func(gd_self)]
    fn _map_admit(this: Gd<Self>, peer_id: i64) {
        let _entered = crate::stock::entered(&this, "_map_admit");
        peer(&mut this.upcast(), peer_id, true)
    }
    #[func(gd_self)]
    fn _map_forget(this: Gd<Self>, peer_id: i64) {
        let _entered = crate::stock::entered(&this, "_map_forget");
        peer(&mut this.upcast(), peer_id, false)
    }
    #[func(gd_self)]
    fn _on_map_reply(this: Gd<Self>, peer_id: i64, payload: VarDictionary) {
        let _entered = crate::stock::entered(&this, "_on_map_reply");
        reply(&mut this.upcast(), peer_id, payload)
    }
    #[func(gd_self)]
    fn _on_map_message(this: Gd<Self>, payload: VarDictionary) {
        let _entered = crate::stock::entered(&this, "_on_map_message");
        receive(&mut this.upcast(), payload)
    }
    #[func(gd_self)]
    fn transit_text(this: Gd<Self>) -> GString {
        let _entered = crate::stock::entered(&this, "transit_text");
        cover(&this.upcast())
    }
    #[func(gd_self)]
    fn hunter_count(this: Gd<Self>) -> i64 {
        let bridge = this.upcast::<Object>();
        let server = obj(&bridge, "net").is_some_and(|net| flag(&net, "is_server"));
        crate::net_glue::len(&bridge.get(if server {
            "_hunter_nets"
        } else {
            "_hunter_mirrors"
        }))
    }
    #[func(gd_self)]
    fn _apply_spectate(this: Gd<Self>, target: GString, mode: i64, name: GString) {
        let _entered = crate::stock::entered(&this, "_apply_spectate");
        mirror(&mut this.upcast(), target, mode, name)
    }
    #[func(gd_self)]
    fn _on_spectate_asked(
        this: Gd<Self>,
        peer_id: i64,
        session_id: i64,
        id: StringName,
        step: i64,
    ) {
        let _entered = crate::stock::entered(&this, "_on_spectate_asked");
        let mut bridge = this.upcast();
        if let Some(game) = obj(&bridge, "game") {
            spectate(&mut bridge, &game, peer_id, session_id, id, step)
        }
    }
    #[func(gd_self)]
    fn _checkpoint(this: Gd<Self>, id: StringName, action: i64) {
        let _entered = crate::stock::entered(&this, "_checkpoint");
        let mut bridge = this.upcast();
        if let Some(game) = obj(&bridge, "game") {
            checkpoint(&mut bridge, &game, &id.to_variant(), action)
        }
    }
}
