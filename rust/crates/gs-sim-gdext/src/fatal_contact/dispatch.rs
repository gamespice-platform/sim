//! Fatal Contact's registered handlers take stock events straight from the packet's wire body.
//! A handler that a game's bridge overrides still receives its original message and reader.

use super::GSSimFcEventWire as Wire;
use crate::game_frame::obj;
use crate::net_bits::stream::GSSimNetReader;
use crate::net_glue::{flag, int, whole};
use crate::stock::Stock;
use godot::prelude::*;

type Obj = Gd<Object>;

static BRIDGE: Stock = Stock::new(
    "fc_net_bridge.gd",
    &[
        "_on_event",
        "_on_request",
        "_on_world_event",
        "_on_prop_act",
        "_on_vehicle_ask",
    ],
);
static GAME: Stock = Stock::new("fc_game.gd", &["player_for"]);
static PLAYER: Stock = Stock::new("fc_player.gd", &["is_alive"]);
static PROPS: Stock = Stock::new("fc_props.gd", &["queue_act"]);
static VEHICLES: Stock = Stock::new("fc_vehicles.gd", &["ask"]);

pub(crate) fn dispatch(handler: &Callable, message: &Variant) -> bool {
    let Some(bridge) = handler.object() else {
        return false;
    };
    if !BRIDGE.extends(&bridge) {
        return false;
    }
    let Some(method) = handler.method_name() else {
        return false;
    };
    let Ok(message) = message.try_to::<Obj>() else {
        return false;
    };
    let hooks = BRIDGE.own(&bridge);
    let name = crate::net_packets::stock_name(&message);
    if method == "_on_request"
        && hooks & 2 == 0
        && name.as_ref().is_some_and(|v| v.stringify() == "arena.request")
    {
        request(bridge, message);
        return true;
    }
    if method == "_on_event"
        && hooks & 1 == 0
        && name.as_ref().is_some_and(|v| v.stringify() == "arena.event")
    {
        event(bridge, message);
        return true;
    }
    false
}

fn body(message: &Obj) -> PackedByteArray {
    message.get("body").try_to().unwrap_or_default()
}

fn reader(message: &Obj) -> Gd<GSSimNetReader> {
    let mut reader = GSSimNetReader::new_gd();
    reader.bind_mut()._bytes = body(message);
    reader
}

fn script_reader(message: &Obj) -> Variant {
    message.clone().call("reader", &[])
}

fn ok(row: &VarDictionary) -> bool {
    row.get("ok").is_some_and(|v| v.booleanize())
}

fn field(row: &VarDictionary, name: &str) -> Variant {
    row.get(name).unwrap_or_default()
}

fn event(mut bridge: Obj, message: Obj) {
    let Some(net) = obj(&bridge, "net") else {
        return;
    };
    let Some(game) = obj(&bridge, "game") else {
        return;
    };
    if flag(&net, "is_server") {
        return;
    }
    let kind = whole(&message, "kind");
    if Wire::emit_event(bridge.clone(), kind, body(&message)) {
        return;
    }
    match kind {
        0 => {
            let info = Wire::read_hello(reader(&message));
            if ok(&info) {
                bridge.set("_hello", &info.to_variant());
                bridge.call(
                    "_adopt_tick_rate",
                    &[field(&info, "tick_rate"), field(&info, "snapshot_rate")],
                );
                bridge.emit_signal("hello_received", &[info.to_variant()]);
            }
        }
        1 => {
            #[cfg(feature = "motor")]
            super::seats::receive(&mut bridge, body(&message));
            #[cfg(not(feature = "motor"))]
            bridge.call("apply_join", &[message.get("body")]);
        }
        2 => {
            let left = Wire::read_leave(reader(&message));
            if ok(&left) {
                #[cfg(feature = "motor")]
                super::seats::leave(&mut bridge, int(&field(&left, "session_id")));
                #[cfg(not(feature = "motor"))]
                bridge.call("_drop_session", &[field(&left, "session_id")]);
            }
        }
        3 => {
            let kill = Wire::read_kill(reader(&message));
            if ok(&kill) {
                if let Some(mut spectate) = obj(&game, "spectate") {
                    crate::spectate_camera::host::events::kill(&mut spectate, &kill.to_variant());
                }
                bridge.emit_signal("kill_received", &[kill.to_variant()]);
            }
        }
        8 => {
            let monster = Wire::read_npc(reader(&message));
            if ok(&monster) {
                #[cfg(feature = "motor")]
                super::seats::monster(&mut bridge, monster);
                #[cfg(not(feature = "motor"))]
                bridge.call("_mirror_monster", &[monster.to_variant()]);
            }
        }
        9 => {
            let gone = Wire::read_npc_gone(reader(&message));
            if ok(&gone) {
                #[cfg(feature = "motor")]
                super::seats::gone(&mut bridge, int(&field(&gone, "net_id")));
                #[cfg(not(feature = "motor"))]
                bridge.call("_drop_monster_mirror", &[field(&gone, "net_id")]);
            }
        }
        10 => {
            let launch = Wire::read_launch(reader(&message));
            if ok(&launch) {
                #[cfg(feature = "motor")]
                super::received::launch(&mut bridge, launch);
                #[cfg(not(feature = "motor"))]
                bridge.call("_mirror_launch", &[launch.to_variant()]);
            }
        }
        20 => {
            if let Some(mut clip) = obj(&bridge, "_wire_clip")
                && let Ok(view) = clip
                    .call("unpack", &[message.get("body")])
                    .try_to::<VarDictionary>()
                && ok(&view)
            {
                bridge.emit_signal(
                    "killview_received",
                    &[field(&view, "clip"), field(&view, "info")],
                );
            }
        }
        _ if BRIDGE.own(&bridge) & 4 != 0 => {
            bridge.call(
                "_on_world_event",
                &[message.to_variant(), script_reader(&message)],
            );
        }
        _ => world(bridge, game, message, kind),
    }
}

fn world(mut bridge: Obj, mut game: Obj, message: Obj, kind: i64) {
    match kind {
        5 => {
            let scores = Wire::read_scores(reader(&message));
            if ok(&scores) {
                if SCORE_HOOK.own(&bridge) != 0 {
                    bridge.call("_apply_scores", &[scores.to_variant()]);
                } else {
                    scores_of(&game, scores);
                }
            }
        }
        11 => {
            let rules = Wire::read_rules(reader(&message));
            if ok(&rules) {
                let rules = field(&rules, "rules");
                bridge.call("_follow_weapon_set", std::slice::from_ref(&rules));
                #[cfg(feature = "motor")]
                super::received::rules(&mut game, rules.to());
                #[cfg(not(feature = "motor"))]
                game.call("set_movement_rules", &[rules]);
            }
        }
        12 => {
            let drop = Wire::read_drop(reader(&message));
            if ok(&drop)
                && let Some(mut drops) = obj(&game, "drops")
            {
                #[cfg(feature = "motor")]
                crate::fc_tick::drops::received(
                    &mut drops,
                    int(&field(&drop, "id")),
                    int(&field(&drop, "kind")),
                    field(&drop, "at").to(),
                    field(&drop, "from").to(),
                    int(&field(&drop, "value")),
                );
                #[cfg(not(feature = "motor"))]
                drops.call(
                    "mirror_drop",
                    &[
                        field(&drop, "id"),
                        field(&drop, "kind"),
                        field(&drop, "at"),
                        field(&drop, "from"),
                        field(&drop, "value"),
                    ],
                );
            }
        }
        13 => {
            let taken = Wire::read_taken(reader(&message));
            if ok(&taken)
                && let Some(mut drops) = obj(&game, "drops")
            {
                #[cfg(feature = "motor")]
                crate::fc_tick::drops::taken(
                    &mut drops,
                    int(&field(&taken, "id")),
                    int(&field(&taken, "taker")),
                );
                #[cfg(not(feature = "motor"))]
                drops.call(
                    "mirror_taken",
                    &[field(&taken, "id"), field(&taken, "taker")],
                );
            }
        }
        16 => {
            let toys = Wire::read_toys(reader(&message));
            if ok(&toys) {
                #[cfg(feature = "motor")]
                super::world_wire::toys(&mut bridge, toys);
                #[cfg(not(feature = "motor"))]
                bridge.call("_apply_toys", &[toys.to_variant()]);
            }
        }
        17 => {
            let jail = Wire::read_jail(reader(&message));
            if ok(&jail) {
                #[cfg(feature = "motor")]
                super::received::jail(&mut game, jail);
                #[cfg(not(feature = "motor"))]
                game.call("apply_jail_state", &[jail.to_variant()]);
            }
        }
        18 => {
            let bullet = Wire::read_bullet(reader(&message));
            if ok(&bullet)
                && let Some(mut flights) = obj(&game, "bullet_flights")
                && let Some(mut _content) = obj(&bridge, "_wire_content")
            {
                let index = int(&field(&bullet, "weapon"));
                #[cfg(feature = "motor")]
                let weapon = weapon_at(&bridge, index).to_variant();
                #[cfg(not(feature = "motor"))]
                let weapon = _content.call("weapon_at", &[field(&bullet, "weapon")]);
                #[cfg(feature = "motor")]
                if let Ok(native) = flights
                    .clone()
                    .try_cast::<crate::fc_tick::bullets::GSSimFcBullets>()
                {
                    native.bind().fly(
                        game,
                        int(&field(&bullet, "id")),
                        weapon.to(),
                        field(&bullet, "origin").to(),
                        field(&bullet, "velocity").to(),
                        int(&field(&bullet, "owner")),
                    );
                    return;
                }
                flights.call(
                    "fly",
                    &[
                        game.to_variant(),
                        field(&bullet, "id"),
                        weapon,
                        field(&bullet, "origin"),
                        field(&bullet, "velocity"),
                        field(&bullet, "owner"),
                    ],
                );
            }
        }
        19 => {
            let ended = Wire::read_bullet_end(reader(&message));
            if ok(&ended)
                && let Some(mut flights) = obj(&game, "bullet_flights")
            {
                #[cfg(feature = "motor")]
                if let Ok(native) = flights
                    .clone()
                    .try_cast::<crate::fc_tick::bullets::GSSimFcBullets>()
                {
                    native.bind().end(game, int(&field(&ended, "id")));
                    return;
                }
                flights.call("end", &[game.to_variant(), field(&ended, "id")]);
            }
        }
        #[cfg(feature = "motor")]
        23..=25 if weapons::stock(&bridge) => weapons::receive(&bridge, kind, reader(&message)),
        23..=25 => {
            bridge.call(
                "_apply_weapon_drop_event",
                &[kind.to_variant(), script_reader(&message)],
            );
        }
        26 => {
            let bytes = body(&message);
            if !bytes.is_empty()
                && let Some(mut map) = obj(&game, "map_held")
            {
                let told = godot::classes::Json::parse_string(&bytes.get_string_from_utf8());
                if told.get_type() == VariantType::DICTIONARY {
                    #[cfg(feature = "motor")]
                    super::received::map(&mut map, &game, told.to());
                    #[cfg(not(feature = "motor"))]
                    map.call("take", &[game.to_variant(), told]);
                }
            }
        }
        27 => {
            #[cfg(feature = "motor")]
            super::world_wire::broken(&mut bridge, reader(&message), true);
            #[cfg(not(feature = "motor"))]
            bridge.call("_apply_pane_broken", &[script_reader(&message)]);
        }
        28 => {
            #[cfg(feature = "motor")]
            super::world_wire::broken(&mut bridge, reader(&message), false);
            #[cfg(not(feature = "motor"))]
            bridge.call("_apply_prop_broken", &[script_reader(&message)]);
        }
        29 => {
            if let Some(mut objectives) = obj(&game, "objectives") {
                #[cfg(feature = "motor")]
                super::received::objective(&mut objectives, body(&message).get_string_from_utf8());
                #[cfg(not(feature = "motor"))]
                objectives.call(
                    "apply_ctf_text",
                    &[body(&message).get_string_from_utf8().to_variant()],
                );
            }
        }
        30 => {
            #[cfg(feature = "motor")]
            super::received::teams(&mut game, body(&message).get_string_from_utf8());
            #[cfg(not(feature = "motor"))]
            game.call(
                "apply_teams_text",
                &[body(&message).get_string_from_utf8().to_variant()],
            );
        }
        31 => {
            if !more(&mut bridge, &message) {
                bridge.call("_apply_more_event", &[script_reader(&message)]);
            }
        }
        _ => {}
    }
}

fn session(bridge: &Obj, peer: i64) -> i64 {
    #[cfg(feature = "motor")]
    return super::signon::session(&mut bridge.clone(), peer);
    #[cfg(not(feature = "motor"))]
    int(&bridge
        .get("_players_by_peer")
        .call("get", &[peer.to_variant()]))
}

fn player(game: &Obj, id: i64) -> Option<Obj> {
    let value = if GAME.own(game) != 0 || !GAME.extends(game) {
        game.clone().call("player_for", &[id.to_variant()])
    } else {
        game.get("_players").call("get", &[id.to_variant()])
    };
    value.try_to().ok()
}

fn request(mut bridge: Obj, message: Obj) {
    let Some(net) = obj(&bridge, "net") else {
        return;
    };
    let peer = whole(&message, "sender_peer_id");
    if peer <= 0 || !flag(&net, "is_server") {
        return;
    }
    let kind = whole(&message, "kind");
    if kind == 0 || kind == 1 {
        bridge
            .get("_tick_asks")
            .call("append", &[varray![peer, kind].to_variant()]);
        return;
    }
    if kind == 5 {
        #[cfg(feature = "motor")]
        super::host_wire::asked(&mut bridge, peer, reader(&message));
        #[cfg(not(feature = "motor"))]
        bridge.call(
            "_on_host_ask",
            &[peer.to_variant(), script_reader(&message)],
        );
        return;
    }
    let game = obj(&bridge, "game");
    let id = session(&bridge, peer);
    let who = game.as_ref().and_then(|game| player(game, id));
    match kind {
        3 => {
            let body = Wire::read_prop_act(reader(&message));
            if BRIDGE.own(&bridge) & 8 != 0 {
                bridge.call("_on_prop_act", &[peer.to_variant(), body.to_variant()]);
            } else if let Some(game) = game {
                prop_act(&game, id, who, body);
            }
        }
        4 => {
            if let Some(who) = who
                && let Some(mut pov) = obj(&bridge, "KillPov")
            {
                let degrees = Wire::read_fov(reader(&message));
                #[cfg(feature = "motor")]
                super::received::lens(&bridge, who, degrees);
                #[cfg(not(feature = "motor"))]
                pov.call(
                    "note_field_of_view",
                    &[who.to_variant(), degrees.to_variant()],
                );
            }
        }
        6 | 8 => {
            #[cfg(feature = "motor")]
            super::received::attach(&bridge, who, reader(&message), kind == 8);
            #[cfg(not(feature = "motor"))]
            if let Some(mut attach) = obj(&bridge, "FcAttach") {
                attach.call(
                    "serve_wearer",
                    &[
                        who.to_variant(),
                        script_reader(&message),
                        (kind == 8).to_variant(),
                    ],
                );
            }
        }
        7 => {
            if BRIDGE.own(&bridge) & 16 != 0 {
                bridge.call(
                    "_on_vehicle_ask",
                    &[who.to_variant(), script_reader(&message)],
                );
            } else if let Some(game) = game {
                vehicle_ask(&game, who, reader(&message));
            }
        }
        9 => {
            if let Some(mut gadgets) = game
                .and_then(|game| obj(&game, "projectiles"))
                .and_then(|layer| obj(&layer, "gadgets"))
            {
                #[cfg(all(feature = "weapon", feature = "net_core", feature = "motor"))]
                if let Ok(native) = gadgets
                    .clone()
                    .try_cast::<crate::fc_tick::gadgets::GSSimFcGadgets>()
                {
                    crate::fc_tick::gadgets::GSSimFcGadgets::asked(native, id, reader(&message));
                    return;
                }
                gadgets.call("asked", &[id.to_variant(), script_reader(&message)]);
            }
        }
        _ => {}
    }
}

fn vehicle_ask(game: &Obj, who: Option<Obj>, mut reader: Gd<GSSimNetReader>) {
    let Some((who, mut vehicles)) = who.zip(obj(game, "vehicles")) else {
        return;
    };
    let id = who.get("player_id");
    let action = reader.bind_mut().cursor(|r| r.read_bits(8));
    if VEHICLES.own(&vehicles) != 0 || !VEHICLES.extends(&vehicles) {
        vehicles.call("ask", &[id, action.to_variant()]);
        return;
    }
    let asks = vehicles.get("asks");
    let Ok(rows) = asks.try_to::<AnyArray>() else {
        return;
    };
    if rows
        .iter_shared()
        .any(|row| crate::net_glue::at(&row, 0) == id)
    {
        return;
    }
    asks.call("append", &[varray![&id, action].to_variant()]);
}

fn prop_act(game: &Obj, id: i64, who: Option<Obj>, body: VarDictionary) {
    if id <= 0 || !ok(&body) {
        return;
    }
    let Some((mut who, mut props)) = who.zip(obj(game, "props")) else {
        return;
    };
    let living = if PLAYER.own(&who) != 0 || !PLAYER.extends(&who) {
        who.call("is_alive", &[]).booleanize()
    } else {
        obj(&who, "health").is_some_and(|health| flag(&health, "alive"))
    };
    if !living {
        return;
    }
    let yaw = field(&body, "yaw").to::<f64>().to_radians();
    let pitch = field(&body, "pitch").to::<f64>().to_radians();
    let direction = Vector3::new(
        (-yaw.sin() * pitch.cos()) as f32,
        pitch.sin() as f32,
        (-yaw.cos() * pitch.cos()) as f32,
    );
    let action = field(&body, "act");
    if PROPS.own(&props) != 0 || !PROPS.extends(&props) {
        props.call(
            "queue_act",
            &[id.to_variant(), action, direction.to_variant()],
        );
    } else {
        props
            .get("_queued_acts")
            .call("append", &[varray![id, &action, direction].to_variant()]);
    }
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimFcTransportNode {
    base: Base<Node>,
}

#[godot_api]
impl GSSimFcTransportNode {
    #[func(gd_self)]
    fn _on_event(this: Gd<Self>, message: Obj) {
        if crate::net_packets::stock_name(&message).is_some_and(|v| v.stringify() == "arena.event")
        {
            event(this.upcast(), message);
        }
    }

    #[func(gd_self)]
    fn _on_request(this: Gd<Self>, message: Obj) {
        if crate::net_packets::stock_name(&message)
            .is_some_and(|v| v.stringify() == "arena.request")
        {
            request(this.upcast(), message);
        }
    }

    #[func(gd_self)]
    fn _on_world_event(this: Gd<Self>, event: Obj, _reader: Obj) {
        let bridge = this.upcast::<Object>();
        let Some(game) = obj(&bridge, "game") else {
            return;
        };
        let kind = whole(&event, "kind");
        world(bridge, game, event, kind);
    }

    #[func(gd_self)]
    fn _on_prop_act(this: Gd<Self>, peer_id: i64, body: VarDictionary) {
        let bridge = this.upcast::<Object>();
        let Some(game) = obj(&bridge, "game") else {
            return;
        };
        let id = session(&bridge, peer_id);
        prop_act(&game, id, player(&game, id), body);
    }

    #[func(gd_self)]
    fn _on_vehicle_ask(this: Gd<Self>, player: Option<Obj>, reader: Gd<GSSimNetReader>) {
        if let Some(game) = obj(&this.upcast(), "game") {
            vehicle_ask(&game, player, reader);
        }
    }
}

fn more(bridge: &mut Obj, message: &Obj) -> bool {
    static BRIDGE_MORE: Stock = Stock::new("fc_net_bridge.gd", &["_apply_more_event"]);
    if BRIDGE_MORE.own(bridge) != 0 {
        return false;
    }
    let mut reader = reader(message);
    let code = reader.bind_mut().cursor(|r| r.read_varint());
    match code {
        #[cfg(feature = "motor")]
        1 => {
            super::host_wire::reply(bridge, reader);
            true
        }
        #[cfg(feature = "motor")]
        2 => {
            super::received::wait(bridge, reader);
            true
        }
        #[cfg(feature = "motor")]
        5 | 6 => {
            super::air_wire::receive(bridge, code, reader);
            true
        }
        #[cfg(all(feature = "motor", feature = "weapon"))]
        0 | 4 => {
            super::knife_wire::receive(bridge, code, reader);
            true
        }
        #[cfg(feature = "vehicle")]
        3 => {
            let side =
                obj(bridge, "_vehicle_net").or_else(|| bridge.call("_vehicles", &[]).try_to().ok());
            side.is_some_and(|side| crate::vehicle_game::wire::apply(side, reader))
        }
        10 => {
            let Some(side) = obj(bridge, "_props_net") else {
                return false;
            };
            if !PROP_SIDE.extends(&side) || PROP_SIDE.own(&side) & 1 != 0 {
                return false;
            }
            prop_message(side, reader);
            true
        }
        #[cfg(all(feature = "weapon", feature = "net_core", feature = "motor"))]
        7..=9 => {
            let Some(projectiles) = obj(bridge, "game").and_then(|game| obj(&game, "projectiles"))
            else {
                return true;
            };
            let Some(gadgets) = obj(&projectiles, "gadgets").and_then(|gadgets| {
                gadgets
                    .try_cast::<crate::fc_tick::gadgets::GSSimFcGadgets>()
                    .ok()
            }) else {
                return false;
            };
            crate::fc_tick::gadgets::GSSimFcGadgets::receive(gadgets, code, reader, projectiles);
            true
        }
        _ => false,
    }
}

static PROP_SIDE: Stock = Stock::new("fc_net_props.gd", &["apply", "moved"]);

fn prop_message(mut side: Obj, mut reader: Gd<GSSimNetReader>) {
    let (op, epoch, map, bytes) = reader.bind_mut().cursor(|r| {
        let op = r.read_varint();
        let epoch = r.read_varint();
        let map = PackedByteArray::from(r.read_bytes(1024)).get_string_from_utf8();
        let length = r.read_varint();
        let data = PackedByteArray::from(r.read_bytes(length));
        (op, epoch, map, data)
    });
    if reader.bind().exhausted {
        return;
    }
    let told = side.get("_told");
    if op == 1 {
        told.call("clear", &[]);
        side.set("_told_map", &map.to_variant());
        side.set("_told_epoch", &epoch.to_variant());
    } else if epoch != whole(&side, "_told_epoch") {
        return;
    }
    told.call("append", &[bytes.to_variant()]);
    let Some(game) = obj(&side, "bridge").and_then(|bridge| obj(&bridge, "game")) else {
        return;
    };
    let Some(props) = obj(&game, "map_props") else {
        return;
    };
    if !obj(&game, "map")
        .is_some_and(|map| map.get("id").stringify() == side.get("_told_map").stringify())
    {
        return;
    }
    if props.get("field") != side.get("_field") {
        #[cfg(feature = "motor")]
        super::world_wire::catch_up(&mut side);
        #[cfg(not(feature = "motor"))]
        side.call("_catch_up", &[]);
    } else if op == 1 {
        #[cfg(feature = "motor")]
        super::world_wire::give_state(&mut side, bytes);
        #[cfg(not(feature = "motor"))]
        side.call("_give_state", &[bytes.to_variant()]);
    } else if let Some(mut field) = obj(&side, "_field") {
        #[cfg(feature = "prop_field")]
        crate::prop_field::transport::receive(&mut field, bytes);
        #[cfg(not(feature = "prop_field"))]
        field.call("receive", &[bytes.to_variant()]);
    }
}

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimFcPropTransport {}

#[godot_api]
impl GSSimFcPropTransport {
    #[func(gd_self)]
    fn apply(this: Gd<Self>, reader: Gd<GSSimNetReader>) {
        prop_message(this.upcast(), reader);
    }

    #[func(gd_self)]
    fn moved(this: Gd<Self>, bytes: PackedByteArray) {
        crate::fatal_contact::receive::moved_stock(&this.upcast(), bytes);
    }

    #[cfg(feature = "motor")]
    #[func(gd_self)]
    fn _send(this: Gd<Self>, bytes: PackedByteArray, reliable: bool) {
        crate::fatal_contact::send::send_props(this.upcast(), &bytes, reliable);
    }

    #[cfg(feature = "motor")]
    #[func(gd_self)]
    fn _tell(this: Gd<Self>, peer: i64, op: i64, bytes: PackedByteArray) {
        crate::fatal_contact::send::tell_props(&this.upcast(), peer, op, &bytes);
    }
}

#[cfg(feature = "motor")]
#[path = "outgoing.rs"]
mod outgoing;
#[cfg(feature = "motor")]
#[path = "weapons.rs"]
pub(super) mod weapons;

#[cfg(feature = "motor")]
pub(super) fn weapon_at(bridge: &Obj, index: i64) -> StringName {
    let ids = crate::fc_tick::bridge::weapon_ids(bridge);
    if index < 1 {
        return StringName::default();
    }
    ids.get(index as usize - 1).unwrap_or_default()
}

static SCORE_HOOK: Stock = Stock::new("fc_net_bridge.gd", &["_apply_scores"]);
static BOARD: Stock = Stock::new(
    "gs_scoreboard.gd",
    &["find", "add_team_score", "team_score", "team_scores"],
);

fn scores_of(game: &Obj, scores: VarDictionary) {
    if flag(game, "is_authority") {
        return;
    }
    let Some(mut board) = obj(game, "match_node").and_then(|node| obj(&node, "scoreboard")) else {
        return;
    };
    let hooks = BOARD.own(&board);
    let records = board.get("_records");
    let mut last = None;
    let Ok(rows) = field(&scores, "rows").try_to::<Array<VarDictionary>>() else {
        return;
    };
    for row in rows.iter_shared() {
        let key = int(&field(&row, "session_id")).to_string().to_variant();
        let found = if hooks & 1 != 0 {
            board.call("find", &[key])
        } else {
            records.call("get", &[key])
        };
        let Ok(mut record) = found.try_to::<Obj>() else {
            continue;
        };
        last = Some(found);
        #[cfg(feature = "rank")]
        if let Ok(mut native) = record
            .clone()
            .try_cast::<crate::score_table::records::GSSimPlayerScore>()
        {
            native.bind_mut().mirror(&row);
            continue;
        }
        for name in ["kills", "deaths", "assists", "score"] {
            let value = field(&row, name);
            if record.get(name) != value {
                record.set(name, &value);
            }
        }
        let objectives = int(&field(&row, "objectives"));
        if int(&record.call("objectives", &[])) != objectives {
            let mut extra = VarDictionary::new();
            if objectives > 0 {
                extra.set(&StringName::from("objectives"), objectives);
            }
            record.set("extra", &extra.to_variant());
        }
    }
    if let Some(last) = last {
        board.emit_signal("score_changed", &[last]);
    }
    let Ok(teams) = field(&scores, "teams").try_to::<VarDictionary>() else {
        return;
    };
    for (team, value) in teams.iter_shared() {
        team_score(&mut board, hooks, int(&team), int(&value));
    }
    let held = if hooks & 8 != 0 {
        board.call("team_scores", &[])
    } else {
        board.get("_team_scores")
    };
    if let Ok(held) = held.try_to::<VarDictionary>() {
        for team in held.keys_array().iter_shared() {
            if !teams.contains_key(&team) {
                team_score(&mut board, hooks, int(&team), 0);
            }
        }
    }
}

fn team_score(board: &mut Obj, hooks: u32, team: i64, value: i64) {
    #[cfg(feature = "rank")]
    if hooks & 6 == 0 {
        use crate::score_table::records::{add_team_score, team_score};
        add_team_score(board, team, value - team_score(board, team));
        return;
    }
    let before = int(&board.call("team_score", &[team.to_variant()]));
    board.call(
        "add_team_score",
        &[team.to_variant(), (value - before).to_variant()],
    );
}

#[cfg(feature = "motor")]
#[path = "bridge_api.rs"]
mod bridge_api;
