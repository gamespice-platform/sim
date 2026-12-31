//! Prop Hunt public events and private feedback. The bridge's ready set and
//! session mapping decide who receives a hit, a refusal or a decoy cost.
use super::{GSSimPhNet, Obj, adopt_clock, broadcast, flag, obj, tell, whole};
use crate::gs_net::death::{read_death, write_death};
use crate::gs_net::spectate as views;
use crate::net_bits::stream::write_text;
use crate::stock::Stock;
use godot::builtin::AnyDictionary;
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};

static PLAYER: Stock = Stock::new("ph_player_net.gd", &[]);
static TOY: Stock = Stock::new(
    "ph_toy_net.gd",
    &["_net_state_applied", "_net_interpolated", "_draw"],
);
pub(crate) fn listens(behaviour: &Obj) -> bool {
    PLAYER.extends(behaviour) || TOY.extends(behaviour)
}
pub(crate) fn update(behaviour: &mut Obj, tick: i64, hook: u32) -> bool {
    #[cfg(all(feature = "motor", feature = "net_pack", feature = "weapon_net"))]
    if super::player_update(behaviour, tick, hook) {
        return true;
    }
    if !TOY.extends(behaviour) || TOY.own(behaviour) & (hook | 4) != 0 {
        return false;
    }
    if hook == 1 {
        behaviour.set("_seen", &true.to_variant());
    }
    if !flag(behaviour, "_seen")
        || obj(behaviour, "identity").is_some_and(|id| flag(&id, "is_authoritative"))
    {
        return true;
    }
    if let Some(mut toy) = obj(behaviour, "toy") {
        toy.call(
            "show_state",
            &[
                behaviour.get("net_position"),
                behaviour.get("net_rotation"),
                behaviour.get("net_on"),
                behaviour.get("net_count"),
            ],
        );
    }
    true
}
pub(super) fn session(id: &StringName) -> i64 {
    let text = id.to_string();
    text.strip_prefix('u')
        .unwrap_or(&text)
        .parse()
        .unwrap_or_default()
}
fn key(id: i64) -> StringName {
    StringName::from(format!("u{id}").as_str())
}
fn peer(bridge: &Obj, id: &StringName) -> i64 {
    bridge
        .get("_peer_of_player")
        .to::<AnyDictionary>()
        .get(session(id))
        .map_or(0, |v| v.to::<i64>())
}
fn player(game: &Obj, id: i64) -> Option<Obj> {
    game.get("players")
        .to::<AnyDictionary>()
        .get(key(id))?
        .try_to()
        .ok()
}
fn text(r: &mut Reader, size: i64) -> GString {
    PackedByteArray::from(r.read_bytes(size)).get_string_from_utf8()
}
fn point(r: &mut Reader) -> Vector3 {
    Vector3::new(
        r.read_float32() as f32,
        r.read_float32() as f32,
        r.read_float32() as f32,
    )
}
fn put(w: &mut Writer, point: Vector3) {
    for axis in [point.x, point.y, point.z] {
        w.write_float32(f64::from(axis));
    }
}
pub(crate) fn dispatch(handler: &Callable, message: &Variant) -> bool {
    static BRIDGE: Stock = Stock::new("ph_net_bridge.gd", &["_on_event"]);
    let Some(mut bridge) = handler.object() else {
        return false;
    };
    if BRIDGE.extends(&bridge)
        && handler
            .method_name()
            .is_some_and(|name| name == "_on_request")
    {
        static REQUEST: Stock = Stock::new("ph_net_bridge.gd", &["_on_request", "_spectate_step"]);
        let Ok(packet) = message.try_to::<Obj>() else {
            return false;
        };
        if REQUEST.own(&bridge) != 0
            || whole(&packet, "kind") != 2
            || crate::net_packets::stock_name(&packet)
                .is_none_or(|name| name.stringify() != "ph.request")
        {
            return false;
        }
        if obj(&bridge, "net").is_none_or(|net| !flag(&net, "is_server")) {
            return true;
        }
        let peer = whole(&packet, "sender_peer_id");
        let bytes = packet.get("body").to::<PackedByteArray>();
        let mut r = Reader::new(bytes.as_slice());
        let raw = r.read_bits(2);
        if !r.exhausted
            && let Some(body) = views::step(&mut bridge, peer, raw.min(2) - 1, raw == 3)
        {
            tell(&bridge, peer, 10, &body);
        }
        return true;
    }
    if !BRIDGE.extends(&bridge)
        || BRIDGE.own(&bridge) != 0
        || handler.method_name().is_none_or(|name| name != "_on_event")
    {
        return false;
    }
    let Ok(message) = message.try_to::<Obj>() else {
        return false;
    };
    if crate::net_packets::stock_name(&message).is_none_or(|name| name.stringify() != "ph.event") {
        return false;
    }
    let (Some(mut game), Some(net)) = (obj(&bridge, "game"), obj(&bridge, "net")) else {
        return true;
    };
    if flag(&net, "is_server") {
        return true;
    }
    let kind = whole(&message, "kind");
    let bytes = message.get("body").to::<PackedByteArray>();
    let mut r = Reader::new(bytes.as_slice());
    match kind {
        12 => views::receive(&mut bridge, &mut r),
        4 => {
            let id = r.read_varint();
            let side = r.read_bits(3);
            if !r.exhausted {
                game.get("sides")
                    .call("set", &[key(id).to_variant(), side.to_variant()]);
                if let Some(mut player) = player(&game, id) {
                    player.set("team", &side.to_variant());
                }
                bridge.emit_signal("roster_changed", &[id.to_variant()]);
            }
        }
        5 => adopt_clock(&bridge, &mut r),
        7 => {
            let phase = r.read_bits(3);
            if !r.exhausted {
                game.set("phase", &phase.to_variant());
                game.set("phase_elapsed", &0.0f64.to_variant());
                bridge.emit_signal("phase_received", &[phase.to_variant()]);
            }
        }
        8 => {
            let id = r.read_varint();
            let by = r.read_varint();
            let why = StringName::from(&text(&mut r, 64));
            let weapon = StringName::from(&text(&mut r, 64));
            if r.bit_pos + 8 <= r.bytes.len() as i64 * 8 {
                let death = read_death(&bridge, &mut r);
                if !r.exhausted
                    && let Some(mut player) = player(&game, id)
                {
                    player.set("death", &death);
                }
            }
            if !r.exhausted {
                bridge.emit_signal(
                    "death_received",
                    &[
                        id.to_variant(),
                        by.to_variant(),
                        why.to_variant(),
                        weapon.to_variant(),
                    ],
                );
            }
        }
        9 => {
            let id = r.read_varint();
            let weapon = StringName::from(&text(&mut r, 64));
            if !r.exhausted {
                if let Some(mut player) = player(&game, id) {
                    player.call(
                        "note_dealt",
                        &[weapon.to_variant(), game.get("round_number")],
                    );
                }
                bridge.emit_signal("armed_received", &[id.to_variant(), weapon.to_variant()]);
            }
        }
        10 => {
            let notice = text(&mut r, 256);
            if !r.exhausted {
                bridge.emit_signal("notice_received", &[notice.to_variant()]);
            }
        }
        11 => {
            let chat = crate::gs_net::chat::read(&bridge, &mut r);
            if !r.exhausted {
                bridge.emit_signal("chat_received", &[chat.to_variant()]);
            }
        }
        14 => {
            let id = r.read_varint();
            let taunt = StringName::from(&text(&mut r, 64));
            let forced = r.read_bits(1) != 0;
            if !r.exhausted {
                bridge.emit_signal(
                    "taunt_received",
                    &[id.to_variant(), taunt.to_variant(), forced.to_variant()],
                );
            }
        }
        15 => {
            let amount = r.read_float_range(0., 1000., 14);
            if !r.exhausted {
                bridge.emit_signal("decoy_received", &[amount.to_variant()]);
            }
        }
        16 => {
            let index = r.read_bits(16);
            let direction = Vector3::new(
                r.read_float_range(-1., 1., 8) as f32,
                r.read_float_range(-1., 1., 8) as f32,
                r.read_float_range(-1., 1., 8) as f32,
            );
            let quiet = r.read_bits(1) != 0;
            if !r.exhausted {
                game.call(
                    "apply_broken",
                    &[
                        index.to_variant(),
                        direction.to_variant(),
                        quiet.to_variant(),
                    ],
                );
            }
        }
        17 => {
            let position = point(&mut r);
            let killed = r.read_bits(1) != 0;
            let head = r.read_bits(1) != 0;
            let position = if position.is_finite() {
                position
            } else {
                Vector3::ZERO
            };
            if !r.exhausted {
                bridge.emit_signal(
                    "hit_received",
                    &[
                        position.to_variant(),
                        killed.to_variant(),
                        head.to_variant(),
                    ],
                );
            }
        }
        19 => launch(&bridge, &game, &mut r),
        20..=23 => {
            if let Some(mut wire) = obj(&bridge, "weapon_net") {
                super::weapons::receive(&mut wire, kind, &mut r, obj(&game, "weapon_layer"));
            }
        }
        _ => return false,
    }
    true
}
fn launch(bridge: &Obj, game: &Obj, r: &mut Reader) {
    let (Some(mut shots), Some(mut factory)) = (obj(game, "projectiles"), obj(bridge, "Spawn"))
    else {
        return;
    };
    let id = r.read_varint();
    let weapon = StringName::from(&text(r, 32));
    let thrower = r.read_varint();
    let origin = point(r);
    let velocity = point(r);
    let gravity = r.read_float32();
    let radius = r.read_float32();
    let fuse = r.read_varint();
    let life = r.read_varint();
    let tick = r.read_varint();
    if r.exhausted
        || weapon.is_empty()
        || !origin.is_finite()
        || !velocity.is_finite()
        || !gravity.is_finite()
        || !radius.is_finite()
    {
        return;
    }
    let owner = player(game, thrower).map_or(0, |player| whole(&player, "entity_id"));
    let Ok(mut spawn) = factory
        .call(
            "make",
            &[
                weapon.to_variant(),
                origin.to_variant(),
                velocity.to_variant(),
                owner.to_variant(),
            ],
        )
        .try_to::<Obj>()
    else {
        return;
    };
    spawn.set("gravity_scale", &gravity.to_variant());
    spawn.set("radius", &radius.to_variant());
    for (field, n) in [("fuse_ticks", fuse), ("life_ticks", life), ("tick", tick)] {
        spawn.set(field, &n.to_variant());
    }
    shots.call("launch", &[spawn.to_variant(), id.to_variant()]);
}

#[godot_api(secondary)]
impl GSSimPhNet {
    #[func(gd_self)]
    fn _spectate_step(
        this: Gd<Self>,
        peer: i64,
        direction: i64,
        #[opt(default = false)] roam: bool,
    ) {
        let mut bridge = this.upcast::<Object>();
        if let Some(body) = views::step(&mut bridge, peer, direction, roam) {
            tell(&bridge, peer, 10, &body);
        }
    }

    #[func(gd_self)]
    fn _apply_spectate(this: Gd<Self>, mut reader: Gd<crate::net_bits::stream::GSSimNetReader>) {
        reader
            .bind_mut()
            .cursor(|r| views::receive(&mut this.upcast(), r));
    }

    #[func(gd_self)]
    fn _on_spectate_changed(this: Gd<Self>, key: GString) {
        let bridge = this.upcast::<Object>();
        if let Some((peer, body)) = views::changed(&bridge, &key) {
            tell(&bridge, peer, 12, &body);
        }
    }
    #[func(gd_self)]
    fn ask_spectate(this: Gd<Self>, direction: i64) {
        super::ask(&this.upcast(), 2, &views::ask(direction, false));
    }
    #[func(gd_self)]
    fn ask_spectate_roam(this: Gd<Self>) {
        super::ask(&this.upcast(), 2, &views::ask(0, true));
    }

    #[func(gd_self)]
    fn _on_side_changed(this: Gd<Self>, id: StringName, side: i64) {
        let mut w = Writer::new();
        w.write_varint(session(&id));
        w.write_bits(side.clamp(0, 7), 3);
        broadcast(&this.upcast(), 4, &PackedByteArray::from(w.bytes));
    }
    #[func(gd_self)]
    fn _on_player_died(
        this: Gd<Self>,
        player_id: StringName,
        by: StringName,
        why: StringName,
        weapon_id: StringName,
    ) {
        let bridge = this.upcast::<Object>();
        let mut w = Writer::new();
        w.write_varint(session(&player_id));
        w.write_varint(session(&by));
        for field in [why, weapon_id] {
            write_text(&mut w, &field.to_string(), 64);
        }
        if let Some(death) = obj(&bridge, "game")
            .and_then(|game| player(&game, session(&player_id)))
            .and_then(|player| obj(&player, "death"))
        {
            write_death(&mut w, &death);
        }
        broadcast(&bridge, 8, &PackedByteArray::from(w.bytes));
    }
    #[func(gd_self)]
    fn announce_armed(this: Gd<Self>, player_id: StringName, weapon_id: StringName) {
        let mut w = Writer::new();
        w.write_varint(session(&player_id));
        write_text(&mut w, &weapon_id.to_string(), 64);
        broadcast(&this.upcast(), 9, &PackedByteArray::from(w.bytes));
    }
    #[func(gd_self)]
    fn notice(this: Gd<Self>, peer_id: i64, text: GString) {
        let mut w = Writer::new();
        write_text(&mut w, &text.to_string(), 256);
        tell(&this.upcast(), peer_id, 10, &PackedByteArray::from(w.bytes));
    }
    #[func(gd_self)]
    fn send_chat(this: Gd<Self>, peer_id: i64, wire: VarDictionary) {
        let bridge = this.upcast::<Object>();
        tell(
            &bridge,
            peer_id,
            11,
            &crate::gs_net::chat::write(&bridge, &wire),
        );
    }
    #[func(gd_self)]
    fn _on_taunted(this: Gd<Self>, id: StringName, taunt_id: StringName, forced: bool) {
        let mut w = Writer::new();
        w.write_varint(session(&id));
        write_text(&mut w, &taunt_id.to_string(), 64);
        w.write_bits(i64::from(forced), 1);
        broadcast(&this.upcast(), 14, &PackedByteArray::from(w.bytes));
    }
    #[func(gd_self)]
    fn _on_decoy_hit(this: Gd<Self>, id: StringName, amount: f64) {
        let bridge = this.upcast::<Object>();
        let mut w = Writer::new();
        w.write_float_range(amount.clamp(0., 1000.), 0., 1000., 14);
        tell(
            &bridge,
            peer(&bridge, &id),
            15,
            &PackedByteArray::from(w.bytes),
        );
    }
    #[func(gd_self)]
    fn _on_prop_broken(this: Gd<Self>, index: i64, direction: Vector3) {
        let mut w = Writer::new();
        w.write_bits(index.clamp(0, 65535), 16);
        let d = if direction.length() > 0.001 {
            direction.normalized()
        } else {
            Vector3::ZERO
        };
        for axis in [d.x, d.y, d.z] {
            w.write_float_range(f64::from(axis), -1., 1., 8);
        }
        w.write_bits(0, 1);
        broadcast(&this.upcast(), 16, &PackedByteArray::from(w.bytes));
    }
    #[func(gd_self)]
    fn _on_hit_landed(
        this: Gd<Self>,
        id: StringName,
        point: Vector3,
        killed: bool,
        headshot: bool,
    ) {
        let bridge = this.upcast::<Object>();
        let mut w = Writer::new();
        put(&mut w, point);
        w.write_bits(i64::from(killed), 1);
        w.write_bits(i64::from(headshot), 1);
        tell(
            &bridge,
            peer(&bridge, &id),
            17,
            &PackedByteArray::from(w.bytes),
        );
    }
    #[func(gd_self)]
    fn _on_launched(this: Gd<Self>, flying: Obj) {
        let bridge = this.upcast::<Object>();
        let (Some(spawn), Some(mut entities)) = (
            obj(&flying, "spawn"),
            obj(&bridge, "game").and_then(|game| obj(&game, "entities")),
        ) else {
            return;
        };
        let player_id = entities
            .call("key_for_id", &[spawn.get("owner_entity")])
            .to::<StringName>();
        let mut w = Writer::new();
        w.write_varint(whole(&flying, "id").max(0));
        write_text(&mut w, &spawn.get("id").to_string(), 32);
        w.write_varint(session(&player_id).max(0));
        put(&mut w, spawn.get("origin").to::<Vector3>());
        put(&mut w, spawn.get("velocity").to::<Vector3>());
        w.write_float32(crate::game_frame::num(&spawn, "gravity_scale"));
        w.write_float32(crate::game_frame::num(&spawn, "radius"));
        w.write_varint(whole(&spawn, "fuse_ticks").max(0));
        w.write_varint(whole(&spawn, "life_ticks").max(1));
        w.write_varint(whole(&spawn, "tick").max(0));
        broadcast(&bridge, 19, &PackedByteArray::from(w.bytes));
    }
}
