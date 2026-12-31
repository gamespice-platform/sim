//! Deathrun's reliable gameplay channel. Only admission and course construction
//! need the setup readers. Gameplay packets are decoded before mutating the mirror.
use super::{BRIDGE, CHANNEL, GSSimDeathrunNet, adopt, m};
use crate::gs_net::death::{read_death, write_death};
use crate::gs_net::spectate as views;
use crate::net_bits::stream::write_text;
use crate::stock::Stock;
use godot::builtin::AnyDictionary;
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};
type Obj = Gd<Object>;

static EVENT: Stock = Stock::new("dr_event.gd", &["reader"]);
static REQUEST: Stock = Stock::new("dr_request.gd", &["reader"]);
static PLAYER: Stock = Stock::new("dr_player.gd", &["note_dealt"]);
static COURSE: Stock = Stock::new("dr_course.gd", &["trap_count", "set_fired", "reset_traps"]);
static GAME: Stock = Stock::new("dr_game.gd", &["apply_trap_fired"]);

fn key(id: i64) -> StringName {
    StringName::from(format!("u{id}").as_str())
}
fn optional(id: i64) -> StringName {
    if id == 0 {
        StringName::default()
    } else {
        key(id)
    }
}
fn session(id: &StringName) -> i64 {
    let text = id.to_string();
    text.strip_prefix('u')
        .unwrap_or(&text)
        .parse()
        .unwrap_or_default()
}
fn lookup(obj: &Obj, field: &str, id: i64) -> i64 {
    obj.get(field)
        .to::<AnyDictionary>()
        .get(id)
        .map_or(0, |v| v.to())
}
fn player(game: &Obj, id: i64) -> Option<Obj> {
    m::object(&game.get("players").to::<AnyDictionary>().get(key(id))?)
}
fn text(r: &mut Reader, size: i64) -> GString {
    PackedByteArray::from(r.read_bytes(size)).get_string_from_utf8()
}
fn point(r: &mut Reader, extent: f64, bits: i64) -> Vector3 {
    let [x, y, z] = r.read_vec3_range(-extent, extent, bits);
    Vector3::new(x, y, z)
}
fn pose(r: &mut Reader) -> Transform3D {
    let origin = point(r, 512., 20);
    let [x, y, z, w] = r.read_quaternion(9);
    Transform3D::new(Basis::from_quaternion(Quaternion::new(x, y, z, w)), origin)
}

pub(super) fn dispatch(handler: &Callable, message: &Variant) -> bool {
    let Some(bridge) = handler.object().filter(|o| BRIDGE.extends(o)) else {
        return false;
    };
    let Some(mut packet) = m::object(message) else {
        return false;
    };
    let Some(method) = handler.method_name() else {
        return false;
    };
    let own = BRIDGE.own(&bridge);
    if method == "_on_event"
        && own & 16384 == 0
        && EVENT.extends(&packet)
        && EVENT.own(&packet) == 0
    {
        receive(bridge, &mut packet);
    } else if method == "_on_request"
        && own & 32768 == 0
        && REQUEST.extends(&packet)
        && REQUEST.own(&packet) == 0
    {
        request(bridge, &packet);
    } else {
        return false;
    }
    true
}
pub(super) fn request(mut bridge: Obj, packet: &Obj) {
    if !m::held(&bridge, "net").is_some_and(|net| net.get("is_server").booleanize()) {
        return;
    }
    let peer = m::int(packet, "sender_peer_id");
    let body: PackedByteArray = packet.get("body").to();
    let mut r = Reader::new(body.as_slice());
    match m::int(packet, "kind") {
        0 => {
            super::roster::admit(&mut bridge, peer);
        }
        1 => {
            let channel = StringName::from(&text(&mut r, 24));
            let message = text(&mut r, 200);
            if !r.exhausted {
                bridge.emit_signal("say_requested", vslice![peer, channel, message]);
            }
        }
        2 => {
            let step = r.read_bits(2).min(2) - 1;
            if !r.exhausted {
                if let Some(body) = views::step(&mut bridge, peer, step, false) {
                    CHANNEL.tell(&bridge, peer, 10, &body);
                }
            }
        }
        3 => {
            if let Some(body) = views::step(&mut bridge, peer, 0, true) {
                CHANNEL.tell(&bridge, peer, 10, &body);
            }
        }
        kind @ (4 | 5) => {
            let Some(mut game) = m::held(&bridge, "game") else {
                return;
            };
            let id = key(lookup(&bridge, "_player_of_peer", peer));
            if kind == 4 {
                crate::round_use::controls::light(&mut game, &id);
            } else if let Some(mut layer) = m::held(&game, "weapon_layer") {
                layer.call("throw_for", vslice![id]);
            }
        }
        _ => {}
    }
}

pub(super) fn receive(mut bridge: Obj, packet: &mut Obj) {
    if !m::held(&bridge, "net").is_some_and(|net| !net.get("is_server").booleanize()) {
        return;
    }
    let Some(mut game) = m::held(&bridge, "game") else {
        return;
    };
    let body: PackedByteArray = packet.get("body").to();
    let mut r = Reader::new(body.as_slice());
    let kind = m::int(packet, "kind");
    match kind {
        0..=2 | 16 => super::roster::receive(&mut bridge, &mut game, kind, &mut r),
        3 => {
            if let Some(body) = views::step(&mut bridge, peer, 0, true) {
                CHANNEL.tell(&bridge, peer, 10, &body);
            }
        }
        kind @ (4 | 5) => {
            let Some(mut game) = m::held(&bridge, "game") else {
                return;
            };
            let id = key(lookup(&bridge, "_player_of_peer", peer));
            if kind == 4 {
                crate::round_use::controls::light(&mut game, &id);
            } else if let Some(mut layer) = m::held(&game, "weapon_layer") {
                layer.call("throw_for", vslice![id]);
            }
        }
        _ => {}
    }
}

pub(super) fn receive(mut bridge: Obj, packet: &mut Obj) {
    if !m::held(&bridge, "net").is_some_and(|net| !net.get("is_server").booleanize()) {
        return;
    }
    let Some(mut game) = m::held(&bridge, "game") else {
        return;
    };
    let body: PackedByteArray = packet.get("body").to();
    let mut r = Reader::new(body.as_slice());
    let kind = m::int(packet, "kind");
    match kind {
        0..=2 | 16 => {
            let reader = packet.call("reader", &[]);
            let method = match kind {
                0 => "_apply_hello",
                1 => "_apply_stage",
                2 => "_apply_join",
                _ => "_read_toys",
            };
            bridge.call(method, &[reader]);
        }
        3 => {
            let id = r.read_varint();
            if !r.exhausted {
                crate::gs_net::arena_roster::release(&mut bridge, id);
                game.call("remove_player", vslice![key(id)]);
                bridge.emit_signal("roster_changed", vslice![id]);
            }
        }
        4 => {
            let id = r.read_varint();
            let team = r.read_varint();
            if !r.exhausted {
                crate::any_dict::edit(game.get("sides").to(), |sides| sides.set(key(id), team));
                if let Some(mut p) = player(&game, id) {
                    p.set("team", &team.to_variant());
                }
                bridge.emit_signal("roster_changed", vslice![id]);
            }
        }
        5 => adopt(&bridge, &body),
        6 => {
            let number = r.read_varint();
            let began = r.read_bits(1) != 0;
            let winner = r.read_varint();
            let why = text(&mut r, 256);
            if r.exhausted {
                return;
            }
            game.set("round_number", &number.to_variant());
            if began {
                for field in ["phase_elapsed", "run_elapsed"] {
                    game.set(field, &0.0f64.to_variant());
                }
                if let Some(mut stage) = m::held(&game, "stage") {
                    if COURSE.extends(&stage) && COURSE.own(&stage) & 4 == 0 {
                        let mut fired: PackedInt32Array = stage.get("fired").to();
                        fired.as_mut_slice().fill(-1);
                        stage.set("fired", &fired.to_variant());
                        stage.set("_posed_tick", &i64::from(i32::MIN).to_variant());
                    } else {
                        stage.call("reset_traps", &[]);
                    }
                }
            }
            bridge.emit_signal("round_changed", vslice![number, began, winner, why]);
        }
        7 => {
            let phase = r.read_bits(3);
            if r.exhausted {
                return;
            }
            game.set("phase", &phase.to_variant());
            game.set("phase_elapsed", &0.0f64.to_variant());
            if let Some(mut stage) = m::held(&game, "stage") {
                stage.set("gate_closed", &(phase <= 1).to_variant());
            }
            bridge.emit_signal("phase_received", vslice![phase]);
        }
        8 => {
            let id = r.read_varint();
            let by = r.read_varint();
            let why = StringName::from(&text(&mut r, 64));
            let weapon = StringName::from(&text(&mut r, 64));
            if r.bit_pos + 8 <= r.bytes.len() as i64 * 8 {
                let death = read_death(&bridge, &mut r);
                if !r.exhausted
                    && let Some(mut p) = player(&game, id)
                {
                    p.set("death", &death);
                }
            }
            if !r.exhausted {
                bridge.emit_signal("death_received", vslice![id, by, why, weapon]);
            }
        }
        9 | 20 => {
            let id = r.read_varint();
            let weapon = StringName::from(&text(&mut r, 64));
            if r.exhausted {
                return;
            }
            if kind == 20 {
                if let Some(mut net) = m::held(&bridge, "weapon_net") {
                    net.emit_signal("lost_received", vslice![id, weapon]);
                }
                return;
            }
            if let Some(mut p) = player(&game, id) {
                let round = m::int(&game, "round_number");
                if PLAYER.extends(&p) && PLAYER.own(&p) == 0 {
                    let dealt = p.get("dealt");
                    if m::int(&p, "dealt_round") != round {
                        dealt.call("clear", &[]);
                        p.set("dealt_round", &round.to_variant());
                    }
                    if !dealt.call("has", vslice![weapon]).booleanize() {
                        dealt.call("append", vslice![weapon]);
                    }
                } else {
                    p.call("note_dealt", vslice![weapon, round]);
                }
            }
            bridge.emit_signal("armed_received", vslice![id, weapon]);
        }
        10 => {
            let msg = text(&mut r, 256);
            if !r.exhausted {
                bridge.emit_signal("notice_received", vslice![msg]);
            }
        }
        11 => {
            let wire = crate::gs_net::chat::read(&bridge, &mut r);
            if !r.exhausted {
                bridge.emit_signal("chat_received", vslice![wire]);
            }
        }
        12 => views::receive(&mut bridge, &mut r),
        13 => {
            let id = r.read_varint();
            let place = r.read_varint();
            let seconds = r.read_varint() as f64 / 1000.;
            if !r.exhausted {
                bridge.emit_signal("finished_received", vslice![id, place, seconds]);
            }
        }
        14 => {
            let index = r.read_varint();
            let tick = r.read_varint();
            let by = r.read_varint();
            let Some(mut stage) = m::held(&game, "stage") else {
                return;
            };
            let stock = COURSE.extends(&stage) && COURSE.own(&stage) & 3 == 0;
            let count = if stock {
                crate::net_glue::len(&stage.get("traps"))
            } else {
                stage.call("trap_count", &[]).to()
            };
            if r.exhausted || index >= count {
                return;
            }
            if stock && GAME.extends(&game) && GAME.own(&game) == 0 {
                let mut fired: PackedInt32Array = stage.get("fired").to();
                if let Some(when) = fired.as_mut_slice().get_mut(index as usize) {
                    *when = tick as i32;
                    stage.set("fired", &fired.to_variant());
                    stage.set("_posed_tick", &i64::from(i32::MIN).to_variant());
                }
                crate::any_dict::edit(game.get("pressed_by").to(), |pressed| {
                    pressed.set(index, optional(by))
                });
            } else {
                game.call("apply_trap_fired", vslice![index, tick, optional(by)]);
            }
            bridge.emit_signal("trap_received", vslice![index, tick, by]);
        }
        15 => {
            let point = Vector3::new(
                r.read_float32() as f32,
                r.read_float32() as f32,
                r.read_float32() as f32,
            );
            let killed = r.read_bits(1) != 0;
            let headshot = r.read_bits(1) != 0;
            if !r.exhausted {
                let at = if point.is_finite() {
                    point
                } else {
                    Vector3::ZERO
                };
                bridge.emit_signal("hit_received", vslice![at, killed, headshot]);
            }
        }
        17..=19 => weapons(kind, &mut r, &game),
        _ => {}
    }
}

fn weapons(kind: i64, r: &mut Reader, game: &Obj) {
    let Some(mut drops) = m::held(game, "weapon_layer").and_then(|layer| m::held(&layer, "drops"))
    else {
        return;
    };
    let id = r.read_varint();
    match kind {
        17 => {
            let mut state = VarDictionary::new();
            state.set("id", StringName::from(&text(r, 64)));
            state.set("magazine", r.read_varint());
            state.set("reserve", r.read_varint());
            let at = pose(r);
            let velocity = point(r, 64., 12);
            let seconds = r.read_varint() as f64;
            let rest = r.read_bits(1) != 0;
            if !r.exhausted {
                crate::gs_net::drop_mirror::dropped(
                    &mut drops, id, state, at, velocity, seconds, rest,
                );
            }
        }
        18 => {
            let at = pose(r);
            if !r.exhausted {
                crate::gs_net::drop_mirror::settled(&mut drops, id, at);
            }
        }
        _ => {
            if !r.exhausted {
                crate::gs_net::drop_mirror::removed(&mut drops, id);
            }
        }
    }
}

fn round(bridge: &Obj, number: i64, began: bool, winner: i64, why: &str) {
    let mut w = Writer::new();
    w.write_varint(number);
    w.write_bits(i64::from(began), 1);
    w.write_varint(winner.max(0));
    write_text(&mut w, why, 256);
    CHANNEL.broadcast(bridge, 6, &PackedByteArray::from(w.bytes));
}
pub(super) fn armed(bridge: &Obj, kind: i64, id: StringName, weapon: StringName) {
    let mut w = Writer::new();
    w.write_varint(session(&id));
    write_text(&mut w, &weapon.to_string(), 64);
    CHANNEL.broadcast(bridge, kind, &PackedByteArray::from(w.bytes));
}
fn peer(bridge: &Obj, id: &StringName) -> i64 {
    lookup(bridge, "_peer_of_player", session(id))
}
#[godot_api]
impl GSSimDeathrunNet {
    #[func]
    fn event(&self, bridge: Obj, mut packet: Obj) {
        receive(bridge, &mut packet)
    }
    #[func]
    fn request(&self, bridge: Obj, packet: Obj) {
        request(bridge, &packet)
    }
    #[func]
    fn began(&self, number: i64, _course: StringName, bridge: Obj) {
        round(&bridge, number, true, 0, "")
    }
    #[func]
    fn over(&self, number: i64, winner: i64, why: GString, bridge: Obj) {
        round(&bridge, number, false, winner, &why.to_string())
    }
    #[func]
    fn phase(&self, phase: i64, bridge: Obj) {
        let mut w = Writer::new();
        w.write_bits(phase.clamp(0, 7), 3);
        CHANNEL.broadcast(&bridge, 7, &PackedByteArray::from(w.bytes));
    }
    #[func]
    fn died(
        &self,
        id: StringName,
        by: StringName,
        why: StringName,
        weapon: StringName,
        bridge: Obj,
    ) {
        let mut w = Writer::new();
        w.write_varint(session(&id));
        w.write_varint(session(&by));
        write_text(&mut w, &why.to_string(), 64);
        write_text(&mut w, &weapon.to_string(), 64);
        if let Some(death) = m::held(&bridge, "game")
            .and_then(|game| player(&game, session(&id)))
            .and_then(|p| m::held(&p, "death"))
        {
            write_death(&mut w, &death);
        }
        CHANNEL.broadcast(&bridge, 8, &PackedByteArray::from(w.bytes));
    }
    #[func]
    fn armed(&self, id: StringName, weapon: StringName, bridge: Obj) {
        armed(&bridge, 9, id, weapon)
    }
    #[func]
    fn side(&self, id: StringName, side: i64, bridge: Obj) {
        let mut w = Writer::new();
        w.write_varint(session(&id));
        w.write_varint(side.max(0));
        CHANNEL.broadcast(&bridge, 4, &PackedByteArray::from(w.bytes));
    }
    #[func]
    fn finished(&self, id: StringName, place: i64, seconds: f64, bridge: Obj) {
        let mut w = Writer::new();
        w.write_varint(session(&id));
        w.write_varint(place);
        w.write_varint((seconds * 1000.).round().max(0.) as i64);
        CHANNEL.broadcast(&bridge, 13, &PackedByteArray::from(w.bytes));
    }
    #[func]
    fn trap(&self, index: i64, tick: i64, by: StringName, bridge: Obj) {
        let mut w = Writer::new();
        w.write_varint(index);
        w.write_varint(tick);
        w.write_varint(session(&by));
        CHANNEL.broadcast(&bridge, 14, &PackedByteArray::from(w.bytes));
    }
    #[func]
    fn hit(&self, id: StringName, point: Vector3, killed: bool, headshot: bool, bridge: Obj) {
        let peer = peer(&bridge, &id);
        if peer <= 0 {
            return;
        }
        let mut w = Writer::new();
        for axis in [point.x, point.y, point.z] {
            w.write_float32(f64::from(axis));
        }
        w.write_bits(i64::from(killed), 1);
        w.write_bits(i64::from(headshot), 1);
        CHANNEL.tell(&bridge, peer, 15, &PackedByteArray::from(w.bytes));
    }
    #[func]
    fn refused(&self, id: StringName, why: GString, bridge: Obj) {
        self.notice(peer(&bridge, &id), why, bridge)
    }
    #[func]
    fn notice(&self, peer: i64, msg: GString, bridge: Obj) {
        let mut w = Writer::new();
        write_text(&mut w, &msg.to_string(), 256);
        CHANNEL.tell(&bridge, peer, 10, &PackedByteArray::from(w.bytes));
    }
    #[func]
    fn chat(&self, peer: i64, wire: VarDictionary, bridge: Obj) {
        CHANNEL.tell(
            &bridge,
            peer,
            11,
            &crate::gs_net::chat::write(&bridge, &wire),
        );
    }
    #[func]
    fn ask_spectate(&self, bridge: Obj, direction: i64) {
        CHANNEL.ask(&bridge, 2, &views::ask(direction, false));
    }
    #[func]
    fn ask_roam(&self, bridge: Obj) {
        CHANNEL.ask(&bridge, 3, &PackedByteArray::from(&[0u8][..]));
    }
    #[func]
    fn spectate(&self, id: GString, bridge: Obj) {
        if let Some((peer, body)) = views::changed(&bridge, &id) {
            CHANNEL.tell(&bridge, peer, 12, &body);
        }
    }
}

fn put_pose(w: &mut Writer, at: Transform3D) {
    let p = at.origin;
    w.write_vec3_range([p.x, p.y, p.z], -512., 512., 20);
    let q = at.basis.get_rotation_quaternion();
    w.write_quaternion([q.x, q.y, q.z, q.w], 9);
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimDeathrunWeapons {}
pub(super) fn watch(mut weapon: Obj, layer: Option<Obj>) {
    static WATCH: crate::stock::Stock = crate::stock::Stock::new("dr_weapon_net.gd", &["watch"]);
    if WATCH.own(&weapon) != 0 {
        weapon.call("watch", vslice![layer]);
        return;
    }
    let drops = layer.as_ref().and_then(|layer| m::held(layer, "drops"));
    if weapon.get("_watched") == drops.to_variant() {
        return;
    }
    weapon.set("_watched", &drops.to_variant());
    let (Some(mut layer), Some(mut drops)) = (layer, drops) else {
        return;
    };
    for (signal, method) in [
        ("dropped", "_on_dropped"),
        ("settled", "_on_settled"),
        ("removed", "_on_removed"),
    ] {
        drops.connect(signal, &Callable::from_object_method(&weapon, method));
    }
    for (signal, method) in [("lost", "_on_lost"), ("picked", "_on_picked")] {
        layer.connect(signal, &Callable::from_object_method(&weapon, method));
    }
}

pub(super) fn snapshot(host: &Obj, peer: i64, layer: Option<Obj>) {
    let Some(mut drops) = layer.and_then(|layer| m::held(&layer, "drops")) else {
        return;
    };
    let Some(bridge) = m::held(host, "_bridge") else {
        return;
    };
    static DROPS: Stock = Stock::new("gs_weapon_drops.gd", &["snapshot"]);
    let rows = if DROPS.extends(&drops) && DROPS.own(&drops) == 0 {
        crate::weapon_ticks::mirror::snapshot(&mut drops)
    } else {
        drops.call("snapshot", &[]).to::<Array<VarDictionary>>()
    };
    let Some(wire) = host.clone().try_cast::<GSSimDeathrunWeapons>().ok() else {
        return;
    };
    for row in rows.iter_shared() {
        let body = wire.bind()._drop_body(
            row.at("state").to(),
            row.at("id").to(),
            row.at("at").to(),
            Vector3::ZERO,
            row.at("life").to(),
            row.at("rest").booleanize(),
        );
        CHANNEL.tell(&bridge, peer, 17, &body);
    }
}
#[godot_api]
impl GSSimDeathrunWeapons {
    #[func(gd_self)]
    fn watch(this: Gd<Self>, layer: Option<Obj>) {
        watch(this.upcast(), layer)
    }
    #[func(gd_self)]
    fn send_snapshot(this: Gd<Self>, peer_id: i64, layer: Option<Obj>) {
        snapshot(&this.upcast(), peer_id, layer)
    }

    #[func]
    fn _drop_body(
        &self,
        state: VarDictionary,
        id: i64,
        at: Transform3D,
        velocity: Vector3,
        seconds: f64,
        rest: bool,
    ) -> PackedByteArray {
        let mut w = Writer::new();
        w.write_varint(id);
        write_text(
            &mut w,
            &state.get("id").unwrap_or_default().stringify().to_string(),
            64,
        );
        for field in ["magazine", "reserve"] {
            w.write_varint(crate::net_glue::int(&state.get(field).unwrap_or_default()).max(0));
        }
        put_pose(&mut w, at);
        w.write_vec3_range([velocity.x, velocity.y, velocity.z], -64., 64., 12);
        w.write_varint(seconds.max(0.).ceil() as i64);
        w.write_bits(i64::from(rest), 1);
        PackedByteArray::from(w.bytes)
    }
    #[func(gd_self)]
    fn _on_dropped(
        this: Gd<Self>,
        id: i64,
        state: VarDictionary,
        at: Transform3D,
        velocity: Vector3,
        _owner: i64,
    ) {
        let host = this.clone().upcast::<Object>();
        let Some(bridge) = m::held(&host, "_bridge") else {
            return;
        };
        let seconds = m::held(&host, "_watched")
            .and_then(|drops| m::held(&drops, "rules"))
            .map_or(0., |rules| m::float(&rules, "lifetime"));
        let body = this
            .bind()
            ._drop_body(state, id, at, velocity, seconds, false);
        CHANNEL.broadcast(&bridge, 17, &body);
    }
    #[func(gd_self)]
    fn _on_settled(this: Gd<Self>, id: i64, at: Transform3D) {
        if let Some(bridge) = m::held(&this.upcast(), "_bridge") {
            let mut w = Writer::new();
            w.write_varint(id);
            put_pose(&mut w, at);
            CHANNEL.broadcast(&bridge, 18, &PackedByteArray::from(w.bytes));
        }
    }
    #[func(gd_self)]
    fn _on_removed(this: Gd<Self>, id: i64, _taker: i64) {
        if let Some(bridge) = m::held(&this.upcast(), "_bridge") {
            let mut w = Writer::new();
            w.write_varint(id);
            CHANNEL.broadcast(&bridge, 19, &PackedByteArray::from(w.bytes));
        }
    }
    #[func(gd_self)]
    fn _on_lost(this: Gd<Self>, id: StringName, weapon: StringName) {
        if let Some(bridge) = m::held(&this.upcast(), "_bridge") {
            armed(&bridge, 20, id, weapon);
        }
    }
    #[func(gd_self)]
    fn _on_picked(this: Gd<Self>, id: StringName, weapon: StringName) {
        if let Some(bridge) = m::held(&this.upcast(), "_bridge") {
            armed(&bridge, 9, id, weapon);
        }
    }
}
