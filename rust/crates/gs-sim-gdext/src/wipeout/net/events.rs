//! Reliable turns. The peer id always comes from the message's transport stamp.
use super::{BRIDGE, Obj, broadcast, child, flag, num, tell};
use crate::gs_net::{
    chat, death,
    game_io::{GSSimGameNetIo, WO_CHANNEL},
    spectate,
};
use crate::net_bits::stream::write_text;
use crate::stock::Stock;
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};
fn key(id: i64) -> StringName {
    StringName::from(format!("u{id}").as_str())
}
pub(super) fn id(key: &StringName) -> i64 {
    key.to_string()
        .trim_start_matches('u')
        .parse()
        .unwrap_or_default()
}
fn player(game: &Obj, session: i64) -> Option<Obj> {
    game.get("players")
        .to::<godot::builtin::AnyDictionary>()
        .get(&key(session))?
        .try_to()
        .ok()
}
fn text(r: &mut Reader, n: i64) -> GString {
    PackedByteArray::from(r.read_bytes(n)).get_string_from_utf8()
}
fn point(r: &mut Reader) -> Vector3 {
    let [x, y, z] = r.read_vec3_range(-512., 512., 24);
    Vector3::new(x, y, z)
}
fn say(bridge: &mut Obj, peer: i64, text: &GString) {
    if BRIDGE.own(bridge) & 1024 != 0 {
        bridge.call("notice", vslice![peer, *text]);
        return;
    }
    let mut w = Writer::new();
    write_text(&mut w, &text.to_string(), 256);
    tell(bridge, peer, 13, &PackedByteArray::from(w.bytes));
}
fn ask(bridge: &mut Obj, kind: i64, body: PackedByteArray) {
    if BRIDGE.own(bridge) & 128 != 0 {
        bridge.call("_ask", vslice![kind, body]);
    } else {
        WO_CHANNEL.ask(bridge, kind, &body)
    }
}
fn move_side(bridge: &mut Obj, game: &mut Obj, peer: i64, session: i64, team: i64) {
    let Some(cfg) = child(game, "config") else {
        return;
    };
    if session == 0 || team < 1 || team > num(&cfg, "team_count") {
        return;
    }
    if !flag(&cfg, "allow_team_choice") {
        say(bridge, peer, &GString::from("This server picks the sides."));
        return;
    }
    let Some(mut player) = player(game, session) else {
        return;
    };
    let key = key(session);
    game.get("sides").call("set", vslice![key, team]);
    player.set("team", &team.to_variant());
    if let Some(mut matched) = child(game, "match_node") {
        matched.call(
            "switch_team",
            vslice![GString::from(&key), team, num(bridge, "_tick")],
        );
    }
    let mut w = Writer::new();
    w.write_varint(session);
    w.write_varint(team);
    broadcast(bridge, 4, PackedByteArray::from(w.bytes));
    say(
        bridge,
        peer,
        &GString::from("You are on the other side from the next round."),
    );
}
fn request(bridge: &mut Obj, kind: i64, peer: i64, r: &mut Reader) {
    let session = bridge
        .get("_player_of_peer")
        .to::<VarDictionary>()
        .get(peer)
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default();
    match kind {
        0 => {
            bridge.call("_admit", vslice![peer]);
        }
        1 => {
            let channel = StringName::from(&text(r, 24));
            let msg = text(r, 200);
            if !r.exhausted {
                bridge.emit_signal("say_requested", vslice![peer, channel, msg]);
            }
        }
        2 => {
            let team = r.read_varint();
            if !r.exhausted
                && let Some(mut game) = child(bridge, "game")
            {
                move_side(bridge, &mut game, peer, session, team)
            }
        }
        3 | 4 => {
            let dir = if kind == 3 {
                r.read_bits(2).min(2) - 1
            } else {
                0
            };
            if !r.exhausted
                && let Some(bytes) = spectate::step(bridge, peer, dir, kind == 4)
            {
                tell(bridge, peer, 13, &bytes)
            }
        }
        5 | 6 if session != 0 => {
            if let Some(mut game) = child(bridge, "game") {
                if kind == 5 {
                    game.call("toggle_flashlight", vslice![key(session)]);
                } else if let Some(mut layer) = child(&game, "weapon_layer") {
                    layer.call("throw_for", vslice![key(session)]);
                }
            }
        }
        _ => {}
    }
}
fn apply(bridge: &mut Obj, game: &mut Obj, kind: i64, r: &mut Reader) {
    match kind {
        4 => {
            let id = r.read_varint();
            let team = r.read_varint();
            if !r.exhausted {
                game.get("sides").call("set", vslice![key(id), team]);
                if let Some(mut player) = player(game, id) {
                    player.set("team", &team.to_variant())
                }
                bridge.emit_signal("roster_changed", vslice![id]);
            }
        }
        7 => {
            let number = r.read_varint();
            let elapsed = r.read_float_range(0., 1800., 15);
            let course = r.read_float_range(0., 1800., 15);
            let phase = r.read_bits(3);
            let finished = r.read_bits(8);
            let alive = r.read_bits(8);
            let playable = r.read_bits(1) != 0;
            if !r.exhausted {
                game.set("round_number", &number.to_variant());
                game.set("phase_elapsed", &elapsed.to_variant());
                game.set("course_elapsed", &course.to_variant());
                game.set("phase", &phase.to_variant());
                game.set("remote_finished", &finished.to_variant());
                game.set("remote_alive", &alive.to_variant());
                game.set("remote_playable", &playable.to_variant());
            }
        }
        8 => {
            let number = r.read_varint();
            let began = r.read_bits(1) != 0;
            let winner = r.read_varint();
            let why = text(r, 256);
            if !r.exhausted {
                game.set("round_number", &number.to_variant());
                if began {
                    game.set("phase_elapsed", &0.0.to_variant());
                    game.set("course_elapsed", &0.0.to_variant())
                }
                bridge.emit_signal("round_changed", vslice![number, began, winner, why]);
            }
        }
        9 => {
            let phase = r.read_bits(3);
            if !r.exhausted {
                game.set("phase", &phase.to_variant());
                game.set("phase_elapsed", &0.0.to_variant());
                if let Some(mut stage) = child(game, "stage")
                    && stage.call("is_course", &[]).booleanize()
                {
                    stage.set("gate_closed", &(phase == 0 || phase == 1).to_variant())
                }
                bridge.emit_signal("phase_received", vslice![phase]);
            }
        }
        10 => {
            let id = r.read_varint();
            let by = r.read_varint();
            let why = StringName::from(&text(r, 64));
            let weapon = StringName::from(&text(r, 64));
            let death = (r.end - r.bit_pos >= 8).then(|| death::read_death(bridge, r));
            if !r.exhausted {
                if let Some(mut player) = player(game, id)
                    && let Some(death) = death
                {
                    player.set("death", &death)
                }
                bridge.emit_signal("death_received", vslice![id, by, why, weapon]);
            }
        }
        11 => {
            let p = point(r);
            let radius = r.read_float_range(0., 64., 12);
            if !r.exhausted {
                bridge.emit_signal("blast_received", vslice![p, radius]);
            }
        }
        12 => {
            let id = r.read_varint();
            let weapon = StringName::from(&text(r, 64));
            if !r.exhausted {
                if let Some(mut player) = player(game, id) {
                    static PLAYER: Stock = Stock::new("wo_player.gd", &["note_dealt"]);
                    let round = num(game, "round_number");
                    if PLAYER.own(&player) != 0 {
                        player.call("note_dealt", vslice![weapon, round]);
                    } else {
                        let mut dealt = player.get("dealt").to::<Array<StringName>>();
                        if num(&player, "dealt_round") != round {
                            dealt.clear();
                            player.set("dealt_round", &round.to_variant())
                        }
                        if !dealt.contains(&weapon) {
                            dealt.push(&weapon)
                        }
                    }
                }
                bridge.emit_signal("armed_received", vslice![id, weapon]);
            }
        }
        13 => {
            let msg = text(r, 256);
            if !r.exhausted {
                bridge.emit_signal("notice_received", vslice![msg]);
            }
        }
        14 => {
            let wire = chat::read(bridge, r);
            if !r.exhausted {
                bridge.emit_signal("chat_received", vslice![wire]);
            }
        }
        15 => spectate::receive(bridge, r),
        16 => {
            let id = r.read_varint();
            let event = r.read_bits(2);
            let value = r.read_varint();
            let seconds = r.read_float_range(0., 1800., 20);
            if !r.exhausted {
                bridge.emit_signal("progress_received", vslice![id, event, value, seconds]);
            }
        }
        17 => {
            let id = r.read_varint();
            let weapon = StringName::from(&text(r, 64));
            let at = point(r);
            if !r.exhausted {
                game.get("pickups")
                    .call("set", vslice![id, vdict! {"weapon"=>&weapon,"at"=>at}]);
                bridge.emit_signal("pickup_received", vslice![id, weapon, at]);
            }
        }
        18 => {
            let id = r.read_varint();
            let by = r.read_varint();
            if !r.exhausted {
                game.get("pickups").call("erase", vslice![id]);
                bridge.emit_signal("pickup_gone_received", vslice![id, by]);
            }
        }
        19 => {
            let p = Vector3::new(
                r.read_float32() as f32,
                r.read_float32() as f32,
                r.read_float32() as f32,
            );
            let killed = r.read_bits(1) != 0;
            let head = r.read_bits(1) != 0;
            if !r.exhausted {
                bridge.emit_signal(
                    "hit_received",
                    vslice![if p.is_finite() { p } else { Vector3::ZERO }, killed, head],
                );
            }
        }
        21 => {
            let size = r.read_varint();
            let bytes = PackedByteArray::from(r.read_bytes(1 << 20));
            if !r.exhausted
                && size > 0
                && size <= 8 << 20
                && let Some(mut stage) = child(game, "stage")
            {
                let raw = bytes
                    .to_variant()
                    .call("decompress", vslice![size, 1i64])
                    .to::<PackedByteArray>();
                let value = godot::classes::Json::parse_string(&raw.get_string_from_utf8());
                if value.get_type() == VariantType::DICTIONARY {
                    stage.call("io_receive", vslice![value]);
                }
            }
        }
        22 => {
            let p = point(r);
            let material = r.read_bits(3);
            if !r.exhausted {
                game.emit_signal("prop_shattered", vslice![p, material]);
            }
        }
        23..=26 => {
            if let Some(mut wire) = child(bridge, "weapon_net") {
                super::weapons::receive(&mut wire, kind, r, child(game, "weapon_layer"));
            }
        }
        _ => {}
    }
}
fn event(bridge: &mut Obj, kind: i64, body: PackedByteArray) {
    let Some(mut game) = child(bridge, "game") else {
        return;
    };
    if matches!(kind, 0..=3 | 5 | 6 | 20) {
        if let Some(mut factory) = child(bridge, "_wire_reader") {
            let reader = factory.call("new", vslice![body]);
            let method = match kind {
                0 => "_apply_hello",
                1 => "_apply_stage",
                2 => "_apply_join",
                3 => "_apply_leave",
                5 => "_apply_prop",
                6 => "_apply_prop_gone",
                20 => "_receive_toys",
                _ => "_receive_world_io",
            };
            bridge.call(method, &[reader]);
        }
        return;
    }
    apply(bridge, &mut game, kind, &mut Reader::new(body.as_slice()))
}
fn packet(bridge: &mut Obj, message: Obj, asking: bool) {
    let Some(net) = child(bridge, "net") else {
        return;
    };
    if flag(&net, "is_server") != asking {
        return;
    }
    let kind = num(&message, "kind");
    let bytes = message.get("body").to::<PackedByteArray>();
    if asking {
        request(
            bridge,
            kind,
            num(&message, "sender_peer_id"),
            &mut Reader::new(bytes.as_slice()),
        )
    } else {
        event(bridge, kind, bytes)
    }
}
pub(crate) fn dispatch(handler: &Callable, message: &Variant) -> bool {
    let (Some(mut bridge), Some(method), Ok(message)) = (
        handler.object(),
        handler.method_name(),
        message.try_to::<Obj>(),
    ) else {
        return false;
    };
    if !BRIDGE.extends(&bridge) {
        return false;
    }
    let (asking, hook, name) = match method.to_string().as_str() {
        "_on_request" => (true, 512, "wo.request"),
        "_on_event" => (false, 256, "wo.event"),
        _ => return false,
    };
    if BRIDGE.own(&bridge) & hook != 0
        || crate::net_packets::stock_name(&message).is_none_or(|n| n.stringify() != name)
    {
        return false;
    }
    packet(&mut bridge, message, asking);
    true
}
pub(super) fn armed(bridge: &mut Obj, player: StringName, weapon: StringName) {
    let mut w = Writer::new();
    w.write_varint(id(&player));
    write_text(&mut w, &weapon.to_string(), 64);
    broadcast(bridge, 12, PackedByteArray::from(w.bytes));
}
fn round(bridge: &mut Obj, number: i64, began: bool, winner: i64, why: GString) {
    let mut w = Writer::new();
    w.write_varint(number);
    w.write_bits(i64::from(began), 1);
    w.write_varint(winner.max(0));
    write_text(&mut w, &why.to_string(), 256);
    broadcast(bridge, 8, PackedByteArray::from(w.bytes));
}
fn progress(bridge: &mut Obj, id_: StringName, kind: i64, value: i64, seconds: f64) {
    let mut w = Writer::new();
    w.write_varint(id(&id_));
    w.write_bits(kind, 2);
    w.write_varint(value.max(0));
    w.write_float_range(seconds, 0., 1800., 20);
    broadcast(bridge, 16, PackedByteArray::from(w.bytes))
}
#[godot_api(secondary)]
impl GSSimGameNetIo {
    #[func(gd_self)]
    fn _send_world_io(this: Gd<Self>, peer: Variant, msg: VarDictionary) {
        let mut bridge = this.upcast::<Object>();
        let raw = godot::classes::Json::stringify(&msg.to_variant()).to_utf8_buffer();
        let packed = raw
            .to_variant()
            .call("compress", vslice![1i64])
            .to::<PackedByteArray>();
        let mut w = Writer::new();
        w.write_varint(raw.len() as i64);
        w.write_bytes(packed.as_slice());
        tell(
            &mut bridge,
            peer.try_to().unwrap_or_default(),
            21,
            &PackedByteArray::from(w.bytes),
        );
    }
    #[func(gd_self)]
    fn _on_prop_shattered(this: Gd<Self>, at: Vector3, material: i64) {
        let mut w = Writer::new();
        w.write_vec3_range([at.x, at.y, at.z], -512., 512., 24);
        w.write_bits(material.clamp(0, 7), 3);
        broadcast(&mut this.upcast(), 22, PackedByteArray::from(w.bytes));
    }
    #[func(gd_self)]
    fn _on_player_fell(this: Gd<Self>, player: StringName, checkpoint: i64) {
        progress(&mut this.upcast(), player, 0, checkpoint + 1, 0.)
    }
    #[func(gd_self)]
    fn _on_checkpoint(this: Gd<Self>, player: StringName, index: i64) {
        let mut bridge = this.upcast::<Object>();
        let elapsed = child(&bridge, "game")
            .map_or(0., |game| crate::game_frame::num(&game, "course_elapsed"));
        progress(&mut bridge, player, 1, index, elapsed)
    }
    #[func(gd_self)]
    fn _on_finished(this: Gd<Self>, player: StringName, place: i64, seconds: f64) {
        progress(&mut this.upcast(), player, 2, place, seconds)
    }
    #[func(gd_self)]
    fn _on_pickup(this: Gd<Self>, pickup_id: i64, weapon_id: StringName, at: Vector3) {
        let mut w = Writer::new();
        w.write_varint(pickup_id);
        write_text(&mut w, &weapon_id.to_string(), 64);
        w.write_vec3_range([at.x, at.y, at.z], -512., 512., 24);
        broadcast(&mut this.upcast(), 17, PackedByteArray::from(w.bytes));
    }
    #[func(gd_self)]
    fn _on_pickup_gone(this: Gd<Self>, pickup_id: i64, by: StringName) {
        let mut w = Writer::new();
        w.write_varint(pickup_id);
        w.write_varint(id(&by).max(0));
        broadcast(&mut this.upcast(), 18, PackedByteArray::from(w.bytes));
    }
    #[func(gd_self)]
    fn _on_request(this: Gd<Self>, message: Obj) {
        packet(&mut this.upcast(), message, true)
    }
    #[func(gd_self)]
    fn _on_event(this: Gd<Self>, message: Obj) {
        packet(&mut this.upcast(), message, false)
    }
    #[func(gd_self)]
    fn _on_round_began(this: Gd<Self>, number: i64, _layout_id: StringName) {
        round(&mut this.upcast(), number, true, 0, GString::new())
    }
    #[func(gd_self)]
    fn _on_round_over(this: Gd<Self>, number: i64, winner: i64, why: GString) {
        round(&mut this.upcast(), number, false, winner, why)
    }
    #[func(gd_self)]
    fn _on_phase_changed(this: Gd<Self>, phase: i64) {
        let mut w = Writer::new();
        w.write_bits(phase, 3);
        broadcast(&mut this.upcast(), 9, PackedByteArray::from(w.bytes));
    }
    #[func(gd_self)]
    fn _on_player_died(
        this: Gd<Self>,
        player_id: StringName,
        by: StringName,
        why: StringName,
        weapon_id: StringName,
    ) {
        let mut bridge = this.upcast::<Object>();
        let mut w = Writer::new();
        w.write_varint(id(&player_id));
        w.write_varint(id(&by));
        write_text(&mut w, &why.to_string(), 64);
        write_text(&mut w, &weapon_id.to_string(), 64);
        if let Some(death) = child(&bridge, "game")
            .and_then(|game| player(&game, id(&player_id)))
            .and_then(|player| child(&player, "death"))
        {
            death::write_death(&mut w, &death)
        }
        broadcast(&mut bridge, 10, PackedByteArray::from(w.bytes));
    }
    #[func(gd_self)]
    fn _on_blast(this: Gd<Self>, at: Vector3, radius: f64) {
        let mut w = Writer::new();
        w.write_vec3_range([at.x, at.y, at.z], -512., 512., 24);
        w.write_float_range(radius, 0., 64., 12);
        broadcast(&mut this.upcast(), 11, PackedByteArray::from(w.bytes));
    }
    #[func(gd_self)]
    fn _on_spectate_changed(this: Gd<Self>, player_id: StringName) {
        let mut bridge = this.upcast::<Object>();
        if let Some((peer, body)) = spectate::changed(&bridge, &GString::from(&player_id)) {
            tell(&mut bridge, peer, 15, &body)
        }
    }
    #[func(gd_self)]
    fn announce_armed(this: Gd<Self>, player_id: StringName, weapon_id: StringName) {
        armed(&mut this.upcast(), player_id, weapon_id)
    }
    #[func(gd_self)]
    fn notice(this: Gd<Self>, peer_id: i64, text: GString) {
        let mut w = Writer::new();
        write_text(&mut w, &text.to_string(), 256);
        tell(
            &mut this.upcast(),
            peer_id,
            13,
            &PackedByteArray::from(w.bytes),
        );
    }
    #[func(gd_self)]
    fn send_chat(this: Gd<Self>, peer_id: i64, wire: VarDictionary) {
        let mut bridge = this.upcast::<Object>();
        let bytes = chat::write(&bridge, &wire);
        tell(&mut bridge, peer_id, 14, &bytes);
    }
    #[func(gd_self)]
    fn ask_ready(this: Gd<Self>) {
        ask(&mut this.upcast(), 0, PackedByteArray::from([0u8]))
    }
    #[func(gd_self)]
    fn ask_say(this: Gd<Self>, channel_id: StringName, text: GString) {
        if text.to_string().trim().is_empty() {
            return;
        }
        let mut w = Writer::new();
        write_text(&mut w, &channel_id.to_string(), 24);
        write_text(&mut w, &text.to_string(), 200);
        ask(&mut this.upcast(), 1, PackedByteArray::from(w.bytes));
    }
    #[func(gd_self)]
    fn ask_team(this: Gd<Self>, team: i64) {
        let mut w = Writer::new();
        w.write_varint(team.max(0));
        ask(&mut this.upcast(), 2, PackedByteArray::from(w.bytes))
    }
    #[func(gd_self)]
    fn ask_spectate(this: Gd<Self>, direction: i64) {
        ask(&mut this.upcast(), 3, spectate::ask(direction, false))
    }
    #[func(gd_self)]
    fn ask_roam(this: Gd<Self>) {
        ask(&mut this.upcast(), 4, PackedByteArray::from([0u8]))
    }
    #[func(gd_self)]
    fn ask_flashlight(this: Gd<Self>) {
        ask(&mut this.upcast(), 5, PackedByteArray::from([0u8]))
    }
    #[func(gd_self)]
    fn ask_drop_weapon(this: Gd<Self>) {
        ask(&mut this.upcast(), 6, PackedByteArray::from([0u8]))
    }
}
