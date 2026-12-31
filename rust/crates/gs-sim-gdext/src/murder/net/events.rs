//! Reliable round changes, catches, doors and player requests. A request's
//! peer comes from the transport, never from the payload.
use super::{CHANNEL, GSSimMmBridge, Obj, adopt, m};
use crate::gs_net::death::{read_death, write_death};
use crate::gs_net::spectate as views;
use crate::net_bits::stream::write_text;
use crate::stock::Stock;
use godot::builtin::AnyDictionary;
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};

#[cfg(all(feature = "motor", feature = "net_pack", feature = "weapon_net"))]
static PLAYER: Stock = Stock::new(
    "mm_player_net.gd",
    &["_net_state_applied", "_net_interpolated"],
);
#[cfg(all(feature = "motor", feature = "net_pack", feature = "weapon_net"))]
pub(crate) fn listens(behaviour: &Obj) -> bool {
    PLAYER.extends(behaviour)
}
#[cfg(all(feature = "motor", feature = "net_pack", feature = "weapon_net"))]
pub(crate) fn update(behaviour: &Obj, tick: i64, interpolated: bool) -> bool {
    if !PLAYER.extends(behaviour) || PLAYER.own(behaviour) & if interpolated { 2 } else { 1 } != 0 {
        return false;
    }
    if m::held(behaviour, "player").is_none() {
        return true;
    }
    let Some(bridge) = m::held(behaviour, "bridge") else {
        return false;
    };
    let Some(seat) = super::seat(&bridge) else {
        return false;
    };
    let scale = m::held(&bridge, "Movement").map_or(1., |sync| m::float(&sync, "timer_scale"));
    if interpolated {
        seat.bind().interpolated(behaviour.clone(), scale);
    } else {
        seat.bind().applied(behaviour.clone(), tick, scale, false);
    }
    true
}
fn key(id: i64) -> StringName {
    StringName::from(format!("u{id}").as_str())
}
fn session(id: &StringName) -> i64 {
    let text = id.to_string();
    text.strip_prefix('u')
        .unwrap_or(&text)
        .parse()
        .unwrap_or_default()
}
fn text(r: &mut Reader, size: i64) -> GString {
    PackedByteArray::from(r.read_bytes(size)).get_string_from_utf8()
}
fn player(game: &Obj, id: i64) -> Option<Obj> {
    game.get("players")
        .to::<AnyDictionary>()
        .get(key(id))?
        .try_to()
        .ok()
}
fn point(r: &mut Reader) -> Vector3 {
    Vector3::new(
        r.read_float32() as f32,
        r.read_float32() as f32,
        r.read_float32() as f32,
    )
}
fn write_point(w: &mut Writer, p: Vector3) {
    for axis in [p.x, p.y, p.z] {
        w.write_float32(f64::from(axis));
    }
}
fn peer_for(bridge: &Obj, id: i64) -> i64 {
    bridge
        .get("_peer_of_player")
        .to::<AnyDictionary>()
        .get(id)
        .map_or(0, |v| v.to::<i64>())
}
fn side(bridge: &Obj, game: &Obj, id: i64, mut team: i64) {
    if id == m::int(bridge, "local_player_id") && team > 0 && m::int(bridge, "local_role") > 0 {
        team = m::int(bridge, "local_role");
    }
    game.get("sides")
        .call("set", &[key(id).to_variant(), team.to_variant()]);
    if let Some(mut p) = player(game, id) {
        p.set("team", &team.to_variant());
    }
}
pub(crate) fn dispatch(handler: &Callable, message: &Variant) -> bool {
    static BRIDGE: Stock = Stock::new("mm_net_bridge.gd", &["_on_event", "_on_request"]);
    let Some(mut bridge) = handler.object() else {
        return false;
    };
    if !BRIDGE.extends(&bridge) {
        return false;
    }
    let Ok(message) = message.try_to::<Obj>() else {
        return false;
    };
    let Some(name) = crate::net_packets::stock_name(&message) else {
        return false;
    };
    let kind = m::int(&message, "kind");
    let body = message.get("body").to::<PackedByteArray>();
    let mut r = Reader::new(body.as_slice());
    if name.stringify() == "mm.request"
        && BRIDGE.own(&bridge) & 2 == 0
        && handler
            .method_name()
            .is_some_and(|name| name == "_on_request")
    {
        request(
            &mut bridge,
            m::int(&message, "sender_peer_id"),
            kind,
            &mut r,
        );
        return true;
    }
    if name.stringify() != "mm.event"
        || BRIDGE.own(&bridge) & 1 != 0
        || handler.method_name().is_none_or(|name| name != "_on_event")
    {
        return false;
    }
    let (Some(mut game), Some(net)) = (m::held(&bridge, "game"), m::held(&bridge, "net")) else {
        return true;
    };
    if net.get("is_server").booleanize() {
        return true;
    }
    match kind {
        11 => views::receive(&mut bridge, &mut r),
        4 => {
            let id = r.read_varint();
            let team = r.read_varint();
            if !r.exhausted {
                side(&bridge, &game, id, team);
                bridge.emit_signal("roster_changed", &[id.to_variant()]);
            }
        }
        5 => adopt(&bridge, &mut r),
        6 => {
            let number = r.read_varint();
            let began = r.read_bits(1) != 0;
            let winner = r.read_varint();
            let why = text(&mut r, 256);
            let killer = r.read_varint();
            if r.exhausted {
                return true;
            }
            game.set("round_number", &number.to_variant());
            if began {
                game.set("phase_elapsed", &0.0f64.to_variant());
                game.set("play_elapsed", &0.0f64.to_variant());
                if let Some(mut doors) =
                    m::held(&game, "map").and_then(|map| m::held(&map, "doors"))
                {
                    doors.call("reset", &[]);
                }
            } else {
                bridge.set("local_role", &0i64.to_variant());
            }
            bridge.emit_signal(
                "round_changed",
                &[
                    number.to_variant(),
                    began.to_variant(),
                    winner.to_variant(),
                    why.to_variant(),
                    killer.to_variant(),
                ],
            );
        }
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
                    &[id.to_variant(), by.to_variant(), why.to_variant()],
                );
            }
        }
        9 => {
            let notice = text(&mut r, 256);
            if !r.exhausted {
                bridge.emit_signal("notice_received", &[notice.to_variant()]);
            }
        }
        10 => {
            let chat = crate::gs_net::chat::read(&bridge, &mut r);
            if !r.exhausted {
                bridge.emit_signal("chat_received", &[chat.to_variant()]);
            }
        }
        12 => {
            let team = r.read_varint();
            let gun = r.read_bits(1) != 0;
            let weapon = StringName::from(&text(&mut r, 64));
            if r.exhausted {
                return true;
            }
            bridge.set("local_role", &team.to_variant());
            for (_, entry) in game.get("players").to::<AnyDictionary>().iter_shared() {
                if let Ok(mut p) = entry.try_to::<Obj>() {
                    p.set("weapon_id", &weapon.to_variant());
                }
            }
            let id = m::int(&bridge, "local_player_id");
            if let Some(mut p) = player(&game, id) {
                p.set("has_gun", &gun.to_variant());
            }
            side(&bridge, &game, id, team);
            bridge.emit_signal(
                "role_received",
                &[team.to_variant(), gun.to_variant(), weapon.to_variant()],
            );
        }
        13 => {
            let id = r.read_varint();
            let from = point(&mut r);
            let to = point(&mut r);
            let hit = r.read_bits(1) != 0;
            if !r.exhausted {
                bridge.emit_signal(
                    "shot_received",
                    &[
                        id.to_variant(),
                        from.to_variant(),
                        to.to_variant(),
                        hit.to_variant(),
                    ],
                );
            }
        }
        16 => {
            let id = r.read_varint();
            let down = r.read_bits(1) != 0;
            let at = point(&mut r);
            if r.exhausted {
                return true;
            }
            let mut drops = game.get("gun_drops");
            if down {
                let mut row = VarDictionary::new();
                row.set("at", at);
                row.set("dropped_by", StringName::new());
                row.set("since", 0.0f64);
                drops.call("set", &[id.to_variant(), row.to_variant()]);
            } else {
                drops.call("erase", &[id.to_variant()]);
            }
            bridge.emit_signal(
                "gun_received",
                &[id.to_variant(), down.to_variant(), at.to_variant()],
            );
        }
        14 => {
            let index = r.read_varint();
            let open = r.read_bits(1) != 0;
            let flip = r.read_bits(1) != 0;
            let tick = r.read_varint();
            if !r.exhausted
                && let Some(mut doors) =
                    m::held(&game, "map").and_then(|map| m::held(&map, "doors"))
                && index < doors.call("count", &[]).to::<i64>()
            {
                game.call(
                    "apply_door",
                    &[
                        index.to_variant(),
                        open.to_variant(),
                        flip.to_variant(),
                        tick.to_variant(),
                    ],
                );
                bridge.emit_signal(
                    "door_received",
                    &[index.to_variant(), open.to_variant(), tick.to_variant()],
                );
            }
        }
        _ => return false,
    }
    true
}
fn request(bridge: &mut Obj, peer: i64, kind: i64, r: &mut Reader) {
    if !m::held(bridge, "net").is_some_and(|net| net.get("is_server").booleanize()) {
        return;
    }
    let id = bridge
        .get("_player_of_peer")
        .to::<AnyDictionary>()
        .get(peer)
        .map_or(0, |v| v.to::<i64>());
    match kind {
        0 => {
            bridge.call("_admit", &[peer.to_variant()]);
        }
        1 => {
            let channel = StringName::from(&text(r, 24));
            let text = text(r, 200);
            if !r.exhausted {
                bridge.emit_signal(
                    "say_requested",
                    &[peer.to_variant(), channel.to_variant(), text.to_variant()],
                );
            }
        }
        2 => {
            let direction = r.read_bits(2).clamp(0, 2) - 1;
            if !r.exhausted {
                if let Some(body) = views::step(bridge, peer, direction, false) {
                    CHANNEL.tell(bridge, peer, 9, &body);
                }
            }
        }
        3 => {
            if let Some(body) = views::step(bridge, peer, 0, true) {
                CHANNEL.tell(bridge, peer, 9, &body);
            }
        }
        4 => {
            if let Some(mut game) = m::held(bridge, "game") {
                game.call("toggle_flashlight", &[key(id).to_variant()]);
            }
        }
        _ => {}
    }
}
fn round(bridge: &Obj, number: i64, began: bool, winner: i64, why: &str, killer: i64) {
    let mut w = Writer::new();
    w.write_varint(number);
    w.write_bits(i64::from(began), 1);
    w.write_varint(winner);
    write_text(&mut w, why, 256);
    w.write_varint(killer.max(0));
    CHANNEL.broadcast(bridge, 6, &PackedByteArray::from(w.bytes));
}
fn gun(bridge: &Obj, id: i64, down: bool, at: Vector3) {
    let mut w = Writer::new();
    w.write_varint(id.max(0));
    w.write_bits(i64::from(down), 1);
    write_point(&mut w, at);
    CHANNEL.broadcast(bridge, 16, &PackedByteArray::from(w.bytes));
}
fn tell_role(bridge: &Obj, id: i64) {
    let peer = peer_for(bridge, id);
    if peer <= 0
        || !bridge
            .get("_ready_peers")
            .to::<AnyDictionary>()
            .contains_key(peer)
    {
        return;
    }
    let Some(game) = m::held(bridge, "game") else {
        return;
    };
    if m::int(&game, "phase") == 0 {
        return;
    }
    let Some(p) = player(&game, id) else {
        return;
    };
    let team = game
        .get("sides")
        .to::<AnyDictionary>()
        .get(key(id))
        .map_or(0, |v| v.to::<i64>());
    if team <= 0 {
        return;
    }
    let mut w = Writer::new();
    w.write_varint(team);
    w.write_bits(i64::from(p.get("has_gun").booleanize()), 1);
    write_text(
        &mut w,
        &p.get("weapon_id").to::<StringName>().to_string(),
        64,
    );
    CHANNEL.tell(bridge, peer, 12, &PackedByteArray::from(w.bytes));
}
#[godot_api(secondary)]
impl GSSimMmBridge {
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
            CHANNEL.tell(&bridge, peer, 11, &body);
        }
    }
    #[func(gd_self)]
    fn ask_spectate(this: Gd<Self>, direction: i64) {
        CHANNEL.ask(&this.upcast(), 2, &views::ask(direction, false));
    }
    #[func(gd_self)]
    fn ask_roam(this: Gd<Self>) {
        CHANNEL.ask(&this.upcast(), 3, &PackedByteArray::from(&[0u8][..]));
    }

    #[func(gd_self)]
    fn _on_request(this: Gd<Self>, message: Obj) {
        let bytes = message.get("body").to::<PackedByteArray>();
        request(
            &mut this.upcast(),
            m::int(&message, "sender_peer_id"),
            m::int(&message, "kind"),
            &mut Reader::new(bytes.as_slice()),
        );
    }
    #[func(gd_self)]
    fn _on_round_began(this: Gd<Self>, number: i64, _layout_id: StringName) {
        round(&this.upcast(), number, true, 0, "", 0);
    }
    #[func(gd_self)]
    fn _on_round_over(this: Gd<Self>, number: i64, winner: i64, why: GString) {
        let bridge = this.upcast::<Object>();
        let killer = m::held(&bridge, "game")
            .filter(|game| {
                m::held(game, "config").is_some_and(|cfg| m::float(&cfg, "killcam_seconds") > 0.)
            })
            .map_or(0, |game| {
                session(&game.get("last_killer").to::<StringName>())
            });
        round(&bridge, number, false, winner, &why.to_string(), killer);
    }
    #[func(gd_self)]
    fn _on_phase_changed(this: Gd<Self>, phase: i64) {
        let mut w = Writer::new();
        w.write_bits(phase.clamp(0, 7), 3);
        CHANNEL.broadcast(&this.upcast(), 7, &PackedByteArray::from(w.bytes));
    }
    #[func(gd_self)]
    fn _on_side_changed(this: Gd<Self>, id: StringName, side: i64) {
        let mut w = Writer::new();
        w.write_varint(session(&id));
        w.write_varint(i64::from(side > 0));
        CHANNEL.broadcast(&this.upcast(), 4, &PackedByteArray::from(w.bytes));
    }
    #[func(gd_self)]
    fn _on_player_died(this: Gd<Self>, player_id: StringName, _by: StringName, why: StringName) {
        let bridge = this.upcast::<Object>();
        let mut w = Writer::new();
        w.write_varint(session(&player_id));
        // The killer is private to the victim's camera.
        w.write_varint(0);
        write_text(&mut w, &why.to_string(), 64);
        if let Some(death) = m::held(&bridge, "game")
            .and_then(|game| player(&game, session(&player_id)))
            .and_then(|p| m::held(&p, "death"))
        {
            write_death(&mut w, &death);
        }
        CHANNEL.broadcast(&bridge, 8, &PackedByteArray::from(w.bytes));
    }
    #[func(gd_self)]
    fn _tell_role(this: Gd<Self>, session_id: i64) {
        tell_role(&this.upcast(), session_id);
    }
    #[func(gd_self)]
    fn _on_role_drawn(this: Gd<Self>, id: StringName, _side: i64, _gun: bool) {
        tell_role(&this.upcast(), session(&id));
    }
    #[func(gd_self)]
    fn _on_refused(this: Gd<Self>, id: StringName, why: GString) {
        let bridge = this.upcast::<Object>();
        let mut w = Writer::new();
        write_text(&mut w, &why.to_string(), 256);
        CHANNEL.tell(
            &bridge,
            peer_for(&bridge, session(&id)),
            9,
            &PackedByteArray::from(w.bytes),
        );
    }
    #[func(gd_self)]
    fn _on_shot(this: Gd<Self>, by: StringName, from: Vector3, to: Vector3, hit: StringName) {
        let mut w = Writer::new();
        w.write_varint(session(&by).max(0));
        write_point(&mut w, from);
        write_point(&mut w, to);
        w.write_bits(i64::from(hit != StringName::new()), 1);
        CHANNEL.broadcast(&this.upcast(), 13, &PackedByteArray::from(w.bytes));
    }
    #[func(gd_self)]
    fn _on_gun_dropped(this: Gd<Self>, drop_id: i64, at: Vector3) {
        gun(&this.upcast(), drop_id, true, at);
    }
    #[func(gd_self)]
    fn _on_gun_taken(this: Gd<Self>, drop_id: i64, _by: StringName) {
        gun(&this.upcast(), drop_id, false, Vector3::ZERO);
    }
    #[func(gd_self)]
    fn _on_door_used(
        this: Gd<Self>,
        index: i64,
        open: bool,
        flip: bool,
        tick: i64,
        _by: StringName,
    ) {
        let mut w = Writer::new();
        w.write_varint(index.max(0));
        w.write_bits(i64::from(open), 1);
        w.write_bits(i64::from(flip), 1);
        w.write_varint(tick.max(0));
        CHANNEL.broadcast(&this.upcast(), 14, &PackedByteArray::from(w.bytes));
    }
    #[func(gd_self)]
    fn notice(this: Gd<Self>, peer_id: i64, text: GString) {
        let mut w = Writer::new();
        write_text(&mut w, &text.to_string(), 256);
        CHANNEL.tell(&this.upcast(), peer_id, 9, &PackedByteArray::from(w.bytes));
    }
    #[func(gd_self)]
    fn send_chat(this: Gd<Self>, peer_id: i64, wire: VarDictionary) {
        let bridge = this.upcast::<Object>();
        CHANNEL.tell(
            &bridge,
            peer_id,
            10,
            &crate::gs_net::chat::write(&bridge, &wire),
        );
    }
}
