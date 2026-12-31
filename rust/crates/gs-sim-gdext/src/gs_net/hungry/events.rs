//! Reliable field, projectile, combat, board and world cues. A malformed
//! packet cannot apply a partial field or trigger a combat effect.
use super::{GSSimHungryNet, Obj, broadcast, local, lookup, monster, obj, tell, whole};
use crate::gs_net::death::{read_death, write_death};
use crate::net_bits::stream::{GSSimNetReader, write_text};
use crate::stock::Stock;
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};
const ITEMS: [&str; 3] = ["pepper", "frost", "lure"];

fn text(r: &mut Reader, max: i64) -> GString {
    PackedByteArray::from(r.read_bytes(max)).get_string_from_utf8()
}
fn point(r: &mut Reader) -> Vector2 {
    Vector2::new(
        r.read_float_range(-8192., 8192., 20) as f32,
        r.read_float_range(-8192., 8192., 20) as f32,
    )
}
fn put(w: &mut Writer, point: Vector2) {
    for axis in [point.x, point.y] {
        w.write_float_range(f64::from(axis), -8192., 8192., 20);
    }
}
fn item(value: &Variant) -> i64 {
    let name = value.stringify();
    ITEMS.iter().position(|id| name == *id).unwrap_or(0) as i64
}
fn cue(bridge: &mut Obj, kind: i64, data: VarDictionary) {
    bridge.emit_signal("cue", &[kind.to_variant(), data.to_variant()]);
}

pub(crate) fn dispatch(handler: &Callable, message: &Variant) -> bool {
    static BRIDGE: Stock = Stock::new("hungry_net_bridge_client.gd", &["_on_event"]);
    let Some(bridge) = handler.object() else {
        return false;
    };
    if !BRIDGE.extends(&bridge)
        || BRIDGE.own(&bridge) != 0
        || handler.method_name().is_none_or(|name| name != "_on_event")
    {
        return false;
    }
    let Ok(message) = message.try_to::<Obj>() else {
        return false;
    };
    if crate::net_packets::stock_name(&message)
        .is_none_or(|name| name.stringify() != "hungry.event")
    {
        return false;
    }
    event(bridge, &message);
    true
}
fn event(mut bridge: Obj, message: &Obj) {
    let Some(world) = obj(&bridge, "world") else {
        return;
    };
    let kind = whole(message, "kind");
    let bytes = message.get("body").to::<PackedByteArray>();
    let mut r = Reader::new(bytes.as_slice());
    match kind {
        0 | 1 | 3 | 4 => {
            let Some(mut reader) = obj(&bridge, "Reader") else {
                return;
            };
            let reader = reader.call("new", &[bytes.to_variant()]);
            let method = match kind {
                0 => "_apply_hello",
                1 => "_apply_join",
                3 => "_apply_spawn",
                _ => "_apply_despawn",
            };
            bridge.call(method, &[reader]);
        }
        2 => {
            let id = r.read_varint();
            world.clone().call("remove_player", &[id.to_variant()]);
            bridge.emit_signal("roster_changed", &[id.to_variant()]);
        }
        13 => {
            let mut wire = VarDictionary::new();
            wire.set("n", r.read_varint());
            wire.set("t", r.read_bits(32));
            wire.set("c", text(&mut r, 24));
            let code = r.read_bits(4);
            let names = bridge.get("CHAT_KINDS");
            let name = if code < crate::net_glue::len(&names) {
                names.call("get", &[code.to_variant()])
            } else {
                "say".to_variant()
            };
            wire.set("k", name);
            for (field, limit) in [("s", 48), ("d", 32), ("w", 48), ("m", 160)] {
                wire.set(field, text(&mut r, limit));
            }
            let player = r.read_varint();
            if player > 0 {
                let mut meta = VarDictionary::new();
                meta.set("p", player);
                wire.set("x", meta);
            }
            if !r.exhausted {
                wire.set("ok", true);
                bridge.emit_signal("chat_received", &[wire.to_variant()]);
            }
        }
        14..=17 => {
            let mut data = VarDictionary::new();
            let signal = match kind {
                14 | 15 => {
                    data.set(
                        if kind == 14 { "hunter_id" } else { "place_id" },
                        r.read_bits(16),
                    );
                    data.set("kind_index", r.read_bits(6));
                    data.set(
                        if kind == 14 { "alive" } else { "present" },
                        r.read_bits(1) != 0,
                    );
                    data.set("position", point(&mut r));
                    if kind == 14 {
                        data.set("radius", r.read_float_range(0., 400., 10));
                        "hunter_received"
                    } else {
                        "hazard_received"
                    }
                }
                16 => {
                    data.set("player_id", r.read_varint());
                    data.set("id", text(&mut r, 40));
                    data.set("title", text(&mut r, 96));
                    data.set("value", r.read_varint());
                    "progress_received"
                }
                _ => {
                    data.set("cue", text(&mut r, 32));
                    data.set("seconds_left", r.read_bits(8));
                    data.set("runoff", r.read_bits(1) != 0);
                    "vote_cue_received"
                }
            };
            if !r.exhausted {
                data.set("ok", true);
                bridge.emit_signal(signal, &[data.to_variant()]);
            }
        }
        _ => world_event(&mut bridge, world, kind, &mut r),
    }
}

fn field(world: &mut Obj, r: &mut Reader) {
    let count = r.read_varint();
    if !(0..=2400).contains(&count) {
        return;
    }
    let mut added = VarArray::new();
    let mut planted = VarDictionary::new();
    for _ in 0..count {
        let id = r.read_varint();
        added.push(&id.to_variant());
        if id >= 4_000_000 {
            let mut row = VarDictionary::new();
            row.set("position", point(r));
            row.set("tier", r.read_bits(3));
            planted.set(id, row);
        }
        if r.exhausted {
            return;
        }
    }
    let count = r.read_varint();
    if !(0..=2400).contains(&count) {
        return;
    }
    let mut removed = VarArray::new();
    for _ in 0..count {
        removed.push(&r.read_varint().to_variant());
        if r.exhausted {
            return;
        }
    }
    super::field::apply(
        world,
        added.upcast_any_array(),
        removed.upcast_any_array(),
        planted.upcast_any_dictionary(),
    );
}

fn world_event(bridge: &mut Obj, mut world: Obj, kind: i64, r: &mut Reader) {
    let mut data = VarDictionary::new();
    match kind {
        5 => {
            field(&mut world, r);
            return;
        }
        6 => {
            world.call("adopt_field_seed", &[r.read_varint().to_variant()]);
            return;
        }
        7 => {
            let id = r.read_varint();
            let thrower = r.read_varint();
            let item = r.read_bits(4) as usize;
            let origin = point(r);
            let direction = Vector2::new(
                r.read_float_range(-1., 1., 10) as f32,
                r.read_float_range(-1., 1., 10) as f32,
            );
            let tick = r.read_bits(32);
            if r.exhausted || item >= ITEMS.len() {
                return;
            }
            let Some(mut factory) = obj(bridge, "HungryProjectile") else {
                return;
            };
            let shot = factory.call(
                "make",
                &[
                    id.to_variant(),
                    thrower.to_variant(),
                    StringName::from(ITEMS[item]).to_variant(),
                    origin.to_variant(),
                    direction.to_variant(),
                    tick.to_variant(),
                ],
            );
            world.call("adopt_projectile", std::slice::from_ref(&shot));
            data.set("shot", shot);
        }
        8 => {
            let id = r.read_varint();
            data.set("id", id);
            data.set("position", point(r));
            data.set("hit", r.read_varint());
            if r.exhausted {
                return;
            }
            world.call("drop_projectile", &[id.to_variant()]);
            data.set("ok", true);
        }
        9 | 10 => {
            data.set("first", r.read_varint());
            data.set("second", r.read_varint());
            data.set("extra", r.read_varint());
            if kind == 10 && r.bit_pos + 8 <= r.bytes.len() as i64 * 8 {
                data.set("death", read_death(bridge, r));
            }
            if r.exhausted {
                return;
            }
            data.set("ok", true);
        }
        11 => {
            let mut rows = VarArray::new();
            for _ in 0..r.read_bits(5) {
                let mut row = VarDictionary::new();
                row.set("id", r.read_varint());
                row.set("mass", r.read_bits(20));
                if r.exhausted {
                    break;
                }
                rows.push(&row.to_variant());
            }
            bridge.set("board", &rows.to_variant());
            data.set("rows", rows);
        }
        12 => {
            let mut carried = VarArray::new();
            for _ in 0..r.read_bits(3).min(3) {
                let index = r.read_bits(4) as usize;
                if r.exhausted || index >= ITEMS.len() {
                    break;
                }
                carried.push(&StringName::from(ITEMS[index]).to_variant());
            }
            if let Some(monster) = local(bridge) {
                let items = monster.get("carried");
                items.call("clear", &[]);
                for item in carried.iter_shared() {
                    items.call("append", &[item]);
                }
            }
            data.set("carried", carried);
        }
        _ => return,
    }
    cue(bridge, kind, data);
}

fn carry(bridge: &Obj, id: i64) {
    let Some(monster) = obj(bridge, "world").and_then(|world| monster(&world, id)) else {
        return;
    };
    let peer = lookup(bridge, "_peer_of_player", id);
    if peer <= 0 {
        return;
    }
    let items = monster.get("carried").to::<godot::builtin::AnyArray>();
    let mut w = Writer::new();
    w.write_bits(items.len().min(3) as i64, 3);
    for value in items.iter_shared().take(3) {
        w.write_bits(item(&value), 4);
    }
    tell(bridge, peer, 12, &PackedByteArray::from(w.bytes));
}
pub(super) fn hazard(
    bridge: &Obj,
    peer: Option<i64>,
    id: i64,
    index: i64,
    at: Vector2,
    present: bool,
    radius: Option<f64>,
) {
    let mut w = Writer::new();
    w.write_bits(id, 16);
    w.write_bits(index, 6);
    w.write_bits(i64::from(present), 1);
    put(&mut w, at);
    if let Some(radius) = radius {
        w.write_float_range(radius, 0., 400., 10);
    }
    let kind = if radius.is_some() { 14 } else { 15 };
    let body = PackedByteArray::from(w.bytes);
    if let Some(peer) = peer {
        tell(bridge, peer, kind, &body);
    } else {
        broadcast(bridge, kind, &body);
    }
}

#[godot_api(secondary)]
impl GSSimHungryNet {
    #[func(gd_self)]
    fn _on_event(this: Gd<Self>, message: Obj) {
        event(this.upcast(), &message);
    }
    #[func(gd_self)]
    fn _on_event_world(this: Gd<Self>, kind: i64, mut reader: Gd<GSSimNetReader>) {
        let mut bridge = this.upcast::<Object>();
        let Some(world) = obj(&bridge, "world") else {
            return;
        };
        if kind == 3 || kind == 4 {
            bridge.call(
                if kind == 3 {
                    "_apply_spawn"
                } else {
                    "_apply_despawn"
                },
                &[reader.to_variant()],
            );
            return;
        }
        reader
            .bind_mut()
            .cursor(|r| world_event(&mut bridge, world, kind, r));
    }
    #[func(gd_self)]
    fn _on_projectile_thrown(this: Gd<Self>, shot: Obj) {
        let bridge = this.upcast::<Object>();
        let thrower = whole(&shot, "thrower_id");
        let mut w = Writer::new();
        w.write_varint(whole(&shot, "id"));
        w.write_varint(thrower);
        w.write_bits(item(&shot.get("item")), 4);
        put(&mut w, shot.get("origin").to::<Vector2>());
        let direction = shot.get("direction").to::<Vector2>();
        for axis in [direction.x, direction.y] {
            w.write_float_range(f64::from(axis), -1., 1., 10);
        }
        w.write_bits(whole(&shot, "spawn_tick"), 32);
        broadcast(&bridge, 7, &PackedByteArray::from(w.bytes));
        carry(&bridge, thrower);
    }
    #[func(gd_self)]
    fn _on_projectile_impact(this: Gd<Self>, shot: Obj, at: Vector2, hit_player: i64) {
        let mut w = Writer::new();
        w.write_varint(whole(&shot, "id"));
        put(&mut w, at);
        w.write_varint(hit_player);
        broadcast(&this.upcast(), 8, &PackedByteArray::from(w.bytes));
    }
    #[func(gd_self)]
    fn _on_monster_burst(this: Gd<Self>, player_id: i64, by_player: i64, count: i64) {
        let mut w = Writer::new();
        for v in [player_id, by_player, count] {
            w.write_varint(v);
        }
        broadcast(&this.upcast(), 9, &PackedByteArray::from(w.bytes));
    }
    #[func(gd_self)]
    fn _on_player_died(this: Gd<Self>, player_id: i64, killer_id: i64) {
        let bridge = this.upcast::<Object>();
        let mut w = Writer::new();
        for v in [player_id, killer_id, 0] {
            w.write_varint(v);
        }
        if let Some(death) = obj(&bridge, "world")
            .and_then(|world| monster(&world, player_id))
            .and_then(|m| obj(&m, "death"))
        {
            write_death(&mut w, &death);
        }
        broadcast(&bridge, 10, &PackedByteArray::from(w.bytes));
    }
    #[func(gd_self)]
    fn send_carry(this: Gd<Self>, player_id: i64) {
        carry(&this.upcast(), player_id);
    }
    #[func(gd_self)]
    fn _on_item_taken(this: Gd<Self>, player_id: i64, _grid_id: i64, _item: StringName) {
        carry(&this.upcast(), player_id);
    }
    #[func(gd_self)]
    fn broadcast_hunter(
        this: Gd<Self>,
        hunter_id: i64,
        kind_index: i64,
        at: Vector2,
        radius: f64,
        alive: bool,
    ) {
        hazard(
            &this.upcast(),
            None,
            hunter_id,
            kind_index,
            at,
            alive,
            Some(radius),
        );
    }
    #[func(gd_self)]
    fn send_hunter(
        this: Gd<Self>,
        peer_id: i64,
        hunter_id: i64,
        kind_index: i64,
        at: Vector2,
        radius: f64,
        alive: bool,
    ) {
        hazard(
            &this.upcast(),
            Some(peer_id),
            hunter_id,
            kind_index,
            at,
            alive,
            Some(radius),
        );
    }
    #[func(gd_self)]
    fn broadcast_hazard(
        this: Gd<Self>,
        place_id: i64,
        kind_index: i64,
        at: Vector2,
        present: bool,
    ) {
        hazard(
            &this.upcast(),
            None,
            place_id,
            kind_index,
            at,
            present,
            None,
        );
    }
    #[func(gd_self)]
    fn send_hazard(
        this: Gd<Self>,
        peer_id: i64,
        place_id: i64,
        kind_index: i64,
        at: Vector2,
        present: bool,
    ) {
        hazard(
            &this.upcast(),
            Some(peer_id),
            place_id,
            kind_index,
            at,
            present,
            None,
        );
    }
    #[func(gd_self)]
    fn broadcast_progress(
        this: Gd<Self>,
        player_id: i64,
        id: StringName,
        title: GString,
        value: i64,
    ) {
        let mut w = Writer::new();
        w.write_varint(player_id);
        write_text(&mut w, &id.to_string(), 40);
        write_text(&mut w, &title.to_string(), 96);
        w.write_varint(value.max(0));
        broadcast(&this.upcast(), 16, &PackedByteArray::from(w.bytes));
    }
    #[func(gd_self)]
    fn broadcast_vote_cue(this: Gd<Self>, cue: StringName, seconds_left: i64, runoff: bool) {
        let mut w = Writer::new();
        write_text(&mut w, &cue.to_string(), 32);
        w.write_bits(seconds_left.clamp(0, 255), 8);
        w.write_bits(i64::from(runoff), 1);
        broadcast(&this.upcast(), 17, &PackedByteArray::from(w.bytes));
    }
    #[func(gd_self)]
    fn send_chat(this: Gd<Self>, peer_id: i64, wire: VarDictionary) {
        let bridge = this.upcast::<Object>();
        send_chat(&bridge, peer_id, &wire);
    }
}

pub(crate) fn send_chat(bridge: &Obj, peer_id: i64, wire: &VarDictionary) {
    let mut w = Writer::new();
    let field = |key: &str| wire.get(key).unwrap_or_default();
    w.write_varint(crate::net_glue::int(&field("n")));
    w.write_bits(crate::net_glue::int(&field("t")), 32);
    let value = |key: &str| wire.get(key).map_or_else(String::new, |v| v.to_string());
    write_text(&mut w, &value("c"), 24);
    let names = bridge.get("CHAT_KINDS");
    let kind = names.call("find", &[field("k")]);
    w.write_bits(crate::net_glue::int(&kind).max(0), 4);
    for (key, limit) in [("s", 48), ("d", 32), ("w", 48), ("m", 160)] {
        write_text(&mut w, &value(key), limit);
    }
    let player = crate::any_dict::element(&field("x"))
        .get("p")
        .map_or(0, |v| crate::net_glue::int(&v));
    w.write_varint(player.max(0));
    tell(bridge, peer_id, 13, &PackedByteArray::from(w.bytes));
}
