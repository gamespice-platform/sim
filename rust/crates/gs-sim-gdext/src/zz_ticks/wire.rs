//! Zombie Zone's remaining event formats: one plain function a format for the join and
//! receive paths, and the same formats as static functions for the suites.
use super::items::{drop_body, name, place, point, round_body, text, write_place, write_point};
use super::{Obj, at, real};
use crate::gs_net::death::{read_death_with, write_death};
use crate::net_bits::stream::{GSSimNetReader, write_text};
use godot::builtin::AnyArray;
use godot::classes::Json;
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};
use std::cell::RefCell;
use std::f64::consts::PI;

const ID_BYTES: i64 = 64;
const MAP_BYTES: i64 = 65536 + 16;
pub(super) const MAP_PART_BYTES: usize = 32768;
const MAP_PARTS_MAX: i64 = 2048;
const AVATAR_BYTES: i64 = 1024;
const HELLO_RATE_MAX: i64 = 511;
const MAX_TOYS: i64 = 256;
const WORLD_EXTENT: f64 = 1024.0;

thread_local! {
    static DEATH: RefCell<Option<Obj>> = const { RefCell::new(None) };
    static AVATAR: RefCell<Option<Obj>> = const { RefCell::new(None) };
}

type Kept = std::thread::LocalKey<RefCell<Option<Obj>>>;
fn script(kept: &'static Kept, class: &str) -> Option<Obj> {
    kept.with(|kept| {
        let mut kept = kept.borrow_mut();
        if kept.is_none() {
            *kept = crate::zz_tick::global(class);
        }
        kept.clone()
    })
}

pub(super) fn bytes(w: Writer) -> PackedByteArray {
    PackedByteArray::from(w.bytes)
}

fn id_text(w: &mut Writer, value: &str) {
    write_text(w, value, ID_BYTES);
}

fn said(value: &Variant) -> String {
    if value.is_nil() {
        String::new()
    } else {
        value.stringify().to_string()
    }
}

fn left(r: &Reader) -> i64 {
    r.end - r.bit_pos
}

pub(super) struct Hello {
    pub id: i64,
    pub rate: i64,
    pub tick: i64,
    pub difficulty: i64,
    pub incaps: i64,
    pub caps: String,
    pub ok: bool,
}

pub(super) fn hello_body(
    id: i64,
    rate: i64,
    tick: i64,
    difficulty: i64,
    incaps: i64,
    caps: &str,
) -> PackedByteArray {
    if rate < 1 {
        godot_error!("HELLO tick rate {rate} is not a rate");
        return PackedByteArray::new();
    }
    let wide = rate > HELLO_RATE_MAX;
    let mut w = Writer::new();
    w.write_varint(id);
    w.write_bits(if wide { 0 } else { rate }, 9);
    w.write_varint(tick);
    w.write_bits(difficulty.clamp(0, 3), 2);
    w.write_varint(incaps.max(0));
    // Appended after the first release: the server's map limits and tick rate top.
    write_text(&mut w, caps, caps.len() as i64);
    if wide {
        w.write_varint(rate);
    }
    bytes(w)
}

pub(super) fn hello(r: &mut Reader) -> Hello {
    let id = r.read_varint();
    let mut rate = r.read_bits(9);
    let tick = r.read_varint();
    let difficulty = r.read_bits(2);
    let incaps = r.read_varint();
    let mut caps = String::new();
    let mut wide_ok = true;
    if !r.exhausted && left(r) > 0 {
        caps = text(r, 65536).to_string();
    }
    if !r.exhausted && left(r) > 0 {
        let wide = r.read_varint();
        wide_ok = wide > HELLO_RATE_MAX;
        rate = wide;
    }
    Hello {
        id,
        rate,
        tick,
        difficulty,
        incaps,
        caps,
        ok: !r.exhausted && wide_ok && rate >= 1,
    }
}

pub(super) fn toys_body(map: &str, ids: &[i64]) -> PackedByteArray {
    let mut w = Writer::new();
    id_text(&mut w, map);
    w.write_varint(ids.len() as i64);
    for id in ids {
        w.write_varint((*id).max(0));
    }
    bytes(w)
}

/// The map's id and its toys' net ids; `None` for a body that cannot be one.
pub(super) fn toys(r: &mut Reader) -> (StringName, Option<Vec<i64>>) {
    let map = name(r);
    let count = r.read_varint();
    if !(0..=MAX_TOYS).contains(&count) {
        return (map, None);
    }
    let ids: Vec<i64> = (0..count).map(|_| r.read_varint()).collect();
    (map, (!r.exhausted).then_some(ids))
}

pub(super) fn map_body(encoded: &[u8]) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_bytes(encoded);
    bytes(w)
}

pub(super) fn map(r: &mut Reader) -> Option<PackedByteArray> {
    let encoded = r.read_bytes(MAP_BYTES);
    (!r.exhausted && !encoded.is_empty()).then(|| PackedByteArray::from(encoded))
}

pub(super) struct MapPart {
    pub seq: i64,
    pub index: i64,
    pub count: i64,
    pub piece: Vec<u8>,
    pub ok: bool,
}

pub(super) fn map_part(r: &mut Reader) -> MapPart {
    let seq = r.read_varint();
    let index = r.read_varint();
    let count = r.read_varint();
    let piece = r.read_bytes(MAP_PART_BYTES as i64);
    let ok = !r.exhausted
        && (1..=MAP_PARTS_MAX).contains(&count)
        && (0..count).contains(&index)
        && !piece.is_empty();
    MapPart {
        seq,
        index,
        count,
        piece,
        ok,
    }
}

pub(super) struct Join {
    pub id: i64,
    pub net_id: i64,
    pub name: GString,
    pub team: i64,
    pub avatar: Variant,
    pub ok: bool,
}

pub(super) fn join_body(
    id: i64,
    net_id: i64,
    shown: &str,
    team: i64,
    avatar: &Variant,
) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_varint(id);
    w.write_varint(net_id);
    write_text(&mut w, shown, 64);
    w.write_varint(team.max(0));
    let look = avatar.try_to::<Obj>().map_or(String::new(), |mut avatar| {
        Json::stringify(&avatar.call("to_dict", &[])).to_string()
    });
    write_text(&mut w, &look, AVATAR_BYTES);
    bytes(w)
}

fn avatar(json: &GString) -> Variant {
    if json.is_empty() {
        return Variant::nil();
    }
    let parsed = Json::parse_string(json);
    if parsed.get_type() != VariantType::DICTIONARY {
        return Variant::nil();
    }
    let Some(mut class) = script(&AVATAR, "GSAvatar") else {
        return Variant::nil();
    };
    let read = class.call("from_dict", &[parsed]);
    if crate::net_glue::prop(&read, "ok").booleanize() {
        crate::net_glue::prop(&read, "value")
    } else {
        Variant::nil()
    }
}

pub(super) fn join(r: &mut Reader) -> Join {
    let id = r.read_varint();
    let net_id = r.read_varint();
    let shown = text(r, 64);
    let team = r.read_varint();
    let look = text(r, AVATAR_BYTES);
    Join {
        id,
        net_id,
        name: shown,
        team,
        avatar: avatar(&look),
        ok: !r.exhausted,
    }
}

pub(super) fn id_body(id: i64) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_varint(id);
    bytes(w)
}

pub(super) fn armed_body(id: i64, weapon: &str) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_varint(id);
    id_text(&mut w, weapon);
    bytes(w)
}

pub(super) fn classed_body(id: i64, class: &str, skin: &str) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_varint(id);
    id_text(&mut w, class);
    id_text(&mut w, skin);
    bytes(w)
}

pub(super) fn phase_body(phase: i64) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_bits(phase.clamp(0, 7), 3);
    bytes(w)
}

pub(super) fn npc_body(net_id: i64, kind: &str, variant: i64, at: Vector3) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_varint(net_id);
    id_text(&mut w, kind);
    w.write_bits(variant, 16);
    write_point(&mut w, at);
    bytes(w)
}

pub(super) fn pin_body(player: i64, npc: i64, kind: &str) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_varint(player);
    w.write_varint(npc);
    id_text(&mut w, kind);
    bytes(w)
}

pub(super) fn loot_body(
    id: i64,
    kind: &str,
    item: &str,
    at: Vector3,
    price: i64,
) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_varint(id);
    id_text(&mut w, kind);
    id_text(&mut w, item);
    write_point(&mut w, at);
    w.write_varint(price.max(0));
    bytes(w)
}

pub(super) fn hazard_body(
    id: i64,
    kind: &str,
    at: Vector3,
    radius: f64,
    seconds: f64,
    height: f64,
) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_varint(id);
    id_text(&mut w, kind);
    write_point(&mut w, at);
    w.write_float_range(radius, 0.0, 64.0, 12);
    w.write_float_range(seconds, 0.0, 600.0, 14);
    w.write_float_range(height, 0.0, 16.0, 8);
    bytes(w)
}

pub(super) fn turret_body(id: i64, at: Vector3, yaw: f64, seconds: f64) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_varint(id);
    write_point(&mut w, at);
    w.write_float_range(godot::global::wrapf(yaw, -PI, PI), -PI, PI, 10);
    w.write_float_range(seconds, 0.0, 600.0, 14);
    bytes(w)
}

pub(super) fn objective_body(index: i64, state: i64) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_varint(index.max(0));
    w.write_bits(state.clamp(0, 3), 2);
    bytes(w)
}

pub(super) fn copy_body(
    id: i64,
    model: i64,
    offset: Vector3,
    alive: bool,
    mover: i64,
) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_varint(id);
    w.write_varint(model);
    write_point(&mut w, offset);
    w.write_bits(i64::from(alive), 1);
    w.write_varint((mover + 1).max(0));
    bytes(w)
}

pub(super) fn gate_body(gate: &str) -> PackedByteArray {
    let mut w = Writer::new();
    id_text(&mut w, gate);
    bytes(w)
}

pub(super) fn barricade_body(id: &str, fraction: f64, intact: bool) -> PackedByteArray {
    let mut w = Writer::new();
    id_text(&mut w, id);
    w.write_bits((fraction.clamp(0.0, 1.0) * 255.0).round() as i64, 8);
    w.write_bits(i64::from(intact), 1);
    bytes(w)
}

/// The rows of `ZzBoxes.summary` as the short JSON the HUD's list is read from.
pub(super) fn effects_body(summary: impl Iterator<Item = Variant>) -> PackedByteArray {
    let mut rows = VarArray::new();
    for effect in summary {
        let field = |name: &str| at(&effect, &name.to_variant()).unwrap_or_default();
        let mut row = VarArray::new();
        row.push(&said(&field("title")).to_variant());
        row.push(&(real(&field("stacks")) as i64).to_variant());
        row.push(&((real(&field("seconds")) * 10.0).round() / 10.0).to_variant());
        row.push(&said(&field("who")).to_variant());
        row.push(&((real(&field("scale")) * 100.0).round() / 100.0).to_variant());
        row.push(&said(&field("id")).to_variant());
        rows.push(&row.to_variant());
    }
    let mut w = Writer::new();
    write_text(
        &mut w,
        &Json::stringify(&rows.to_variant()).to_string(),
        2048,
    );
    bytes(w)
}

/// A map sound the server remembers: `from` and `to` already in the wire's own steps, below 0 for none.
pub(super) fn map_fx_body(
    fx: i64,
    entity: i64,
    on: bool,
    seconds: f64,
    from: f64,
    to: f64,
) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_bits(fx, 2);
    w.write_varint(entity.max(0));
    w.write_bits(i64::from(on), 1);
    let tenths = if seconds.is_finite() && seconds > 0.0 {
        (seconds * 10.0).round() as i64
    } else {
        0
    };
    w.write_varint(tenths);
    for end in [from, to] {
        let step = if end < 0.0 {
            0
        } else {
            (end.round() as i64 + 1).clamp(1, 256)
        };
        w.write_bits(step, 9);
    }
    bytes(w)
}

/// The one clamp both ends of a map's ending use: scale 0.05-1 (NaN is 1), seconds 0-15 (NaN is 0),
/// the camera point only when it is finite and inside the world.
fn sane_ending(scale: f64, seconds: f64, camera: &Variant) -> (f64, f64, Option<Vector3>) {
    let camera = camera.try_to::<Vector3>().ok().filter(|p| {
        p.is_finite()
            && [p.x, p.y, p.z]
                .iter()
                .all(|axis| f64::from(axis.abs()) <= WORLD_EXTENT)
    });
    (
        if scale.is_nan() {
            1.0
        } else {
            scale.clamp(0.05, 1.0)
        },
        if seconds.is_nan() {
            0.0
        } else {
            seconds.clamp(0.0, 15.0)
        },
        camera,
    )
}

const FX_FADE: i64 = 0;
const FX_BEAT: i64 = 2;
const FX_END: i64 = 3;

fn read_with(
    mut reader: Gd<GSSimNetReader>,
    read: impl FnOnce(&mut Reader) -> VarDictionary,
) -> VarDictionary {
    reader.bind_mut().cursor(|r| {
        let mut out = read(r);
        if !out.contains_key("ok") {
            out.set("ok", !r.exhausted);
        }
        out
    })
}

#[derive(GodotClass)]
#[class(base=RefCounted, init)]
pub struct GSSimZzWire {}

#[godot_api]
impl GSSimZzWire {
    #[func]
    fn write_hello(
        player_id: i64,
        tick_rate: i64,
        server_tick: i64,
        difficulty: i64,
        max_incaps: i64,
        caps: Variant,
    ) -> PackedByteArray {
        hello_body(
            player_id,
            tick_rate,
            server_tick,
            difficulty,
            max_incaps,
            &said(&caps),
        )
    }

    #[func]
    fn read_hello(reader: Gd<GSSimNetReader>) -> VarDictionary {
        read_with(reader, |r| {
            let h = hello(r);
            vdict! {"player_id"=>h.id,"tick_rate"=>h.rate,"server_tick"=>h.tick,"difficulty"=>h.difficulty,
            "max_incaps"=>h.incaps,"caps"=>&GString::from(h.caps.as_str()),"ok"=>h.ok}
        })
    }

    #[func]
    fn write_map(encoded: PackedByteArray) -> PackedByteArray {
        map_body(encoded.as_slice())
    }

    #[func]
    fn read_map(reader: Gd<GSSimNetReader>) -> VarDictionary {
        read_with(reader, |r| {
            let encoded = map(r);
            let ok = encoded.is_some();
            vdict! {"encoded"=>&encoded.unwrap_or_default(),"ok"=>ok}
        })
    }

    /// The MAP_PART bodies of a map too big for one message; empty when one message holds it.
    #[func]
    fn write_map_parts(encoded: PackedByteArray, seq: i64) -> Array<PackedByteArray> {
        let all = encoded.as_slice();
        if all.len() <= MAP_PART_BYTES {
            return Array::new();
        }
        let count = all.len().div_ceil(MAP_PART_BYTES) as i64;
        all.chunks(MAP_PART_BYTES)
            .enumerate()
            .map(|(index, piece)| {
                let mut w = Writer::new();
                w.write_varint(seq);
                w.write_varint(index as i64);
                w.write_varint(count);
                w.write_bytes(piece);
                bytes(w)
            })
            .collect()
    }

    #[func]
    fn read_map_part(reader: Gd<GSSimNetReader>) -> VarDictionary {
        read_with(reader, |r| {
            let p = map_part(r);
            vdict! {"seq"=>p.seq,"index"=>p.index,"count"=>p.count,"piece"=>&PackedByteArray::from(p.piece),"ok"=>p.ok}
        })
    }

    #[func]
    fn write_join(
        player_id: i64,
        net_id: i64,
        display_name: Variant,
        team: i64,
        avatar: Variant,
    ) -> PackedByteArray {
        join_body(player_id, net_id, &said(&display_name), team, &avatar)
    }

    #[func]
    fn read_join(reader: Gd<GSSimNetReader>) -> VarDictionary {
        read_with(reader, |r| {
            let j = join(r);
            vdict! {"player_id"=>j.id,"net_id"=>j.net_id,"name"=>&j.name,"team"=>j.team,"avatar"=>&j.avatar,"ok"=>j.ok}
        })
    }

    #[func]
    fn write_player(player_id: i64) -> PackedByteArray {
        id_body(player_id)
    }

    #[func]
    fn write_death(
        player_id: i64,
        by: i64,
        why: Variant,
        by_kind: Variant,
        death: Variant,
        weapon_id: Variant,
    ) -> PackedByteArray {
        let mut w = Writer::new();
        w.write_varint(player_id);
        w.write_varint(by);
        id_text(&mut w, &said(&why));
        id_text(&mut w, &said(&by_kind));
        id_text(&mut w, &said(&weapon_id));
        if let Ok(death) = death.try_to::<Obj>() {
            write_death(&mut w, &death);
        }
        bytes(w)
    }

    #[func]
    fn read_death(reader: Gd<GSSimNetReader>) -> VarDictionary {
        read_with(reader, |r| {
            let mut out = vdict! {"player_id"=>r.read_varint(),"by"=>r.read_varint(),"why"=>&name(r),"by_kind"=>&name(r),"weapon_id"=>&name(r)};
            if left(r) >= 8 {
                out.set(
                    "death",
                    &read_death_with(script(&DEATH, "GSPlayerDeath"), r),
                );
            }
            out
        })
    }

    #[func]
    fn write_pair(player_id: i64, other: i64) -> PackedByteArray {
        let mut w = Writer::new();
        w.write_varint(player_id);
        w.write_varint(other.max(0));
        bytes(w)
    }

    #[func]
    fn read_pair(reader: Gd<GSSimNetReader>) -> VarDictionary {
        read_with(
            reader,
            |r| vdict! {"player_id"=>r.read_varint(),"other"=>r.read_varint()},
        )
    }

    #[func]
    fn write_round(
        number: i64,
        began: bool,
        won: bool,
        why: Variant,
        next_in: f64,
        next_map: Variant,
    ) -> PackedByteArray {
        round_body(
            number,
            began,
            won,
            why.stringify(),
            next_in,
            next_map.stringify(),
        )
    }

    #[func]
    fn read_round(reader: Gd<GSSimNetReader>) -> VarDictionary {
        read_with(reader, |r| {
            let number = r.read_varint();
            let began = r.read_bits(1) != 0;
            let won = r.read_bits(1) != 0;
            let why = text(r, 256);
            let next = ((r.read_varint() - 1) as f64 / 10.0).max(-1.0);
            vdict! {"round"=>number,"began"=>began,"won"=>won,"why"=>&why,"next_in"=>next,"next_map"=>&text(r, 256)}
        })
    }

    #[func]
    fn write_possess(net_id: i64) -> PackedByteArray {
        id_body(net_id.max(0))
    }

    #[func]
    fn read_possess(reader: Gd<GSSimNetReader>) -> VarDictionary {
        read_with(reader, |r| vdict! {"net_id"=>r.read_varint()})
    }

    #[func]
    fn write_npc(net_id: i64, kind: Variant, variant: i64, at: Vector3) -> PackedByteArray {
        npc_body(net_id, &said(&kind), variant, at)
    }

    #[func]
    fn read_npc(reader: Gd<GSSimNetReader>) -> VarDictionary {
        read_with(reader, |r| {
            vdict! {"net_id"=>r.read_varint(),"kind"=>&name(r),"variant"=>r.read_bits(16),"at"=>point(r)}
        })
    }

    #[func]
    fn write_npc_gone(net_id: i64, killed: bool, death: Variant) -> PackedByteArray {
        let mut w = Writer::new();
        w.write_varint(net_id);
        w.write_bits(i64::from(killed), 1);
        let death = death.try_to::<Obj>().ok();
        w.write_bits(i64::from(death.is_some()), 1);
        if let Some(death) = &death {
            write_death(&mut w, death);
        }
        bytes(w)
    }

    #[func]
    fn read_npc_gone(reader: Gd<GSSimNetReader>) -> VarDictionary {
        read_with(reader, |r| {
            let net_id = r.read_varint();
            let killed = r.read_bits(1) != 0;
            let death = if left(r) > 0 && r.read_bits(1) != 0 {
                read_death_with(script(&DEATH, "GSPlayerDeath"), r)
            } else {
                Variant::nil()
            };
            vdict! {"net_id"=>net_id,"killed"=>killed,"death"=>&death}
        })
    }

    #[func]
    fn write_pin(player_id: i64, npc_net_id: i64, kind: Variant) -> PackedByteArray {
        pin_body(player_id, npc_net_id, &said(&kind))
    }

    #[func]
    fn read_pin(reader: Gd<GSSimNetReader>) -> VarDictionary {
        read_with(
            reader,
            |r| vdict! {"player_id"=>r.read_varint(),"npc"=>r.read_varint(),"kind"=>&name(r)},
        )
    }

    #[func]
    fn write_loot(
        id: i64,
        kind: Variant,
        item: Variant,
        at: Vector3,
        price: i64,
    ) -> PackedByteArray {
        loot_body(id, &said(&kind), &said(&item), at, price)
    }

    #[func]
    fn read_loot(reader: Gd<GSSimNetReader>) -> VarDictionary {
        read_with(reader, |r| {
            vdict! {"id"=>r.read_varint(),"kind"=>&name(r),"item"=>&name(r),"at"=>point(r),"price"=>r.read_varint()}
        })
    }

    #[func]
    #[allow(clippy::too_many_arguments)]
    fn write_weapon_drop(
        id: i64,
        weapon: Variant,
        magazine: i64,
        reserve: i64,
        at: Transform3D,
        velocity: Vector3,
        seconds: f64,
        rest: bool,
    ) -> PackedByteArray {
        let state = vdict! {"id"=>&weapon,"magazine"=>magazine,"reserve"=>reserve};
        drop_body(id, &state, at, velocity, seconds, rest)
    }

    #[func]
    fn read_weapon_drop(reader: Gd<GSSimNetReader>) -> VarDictionary {
        read_with(reader, |r| {
            let id = r.read_varint();
            let weapon = name(r);
            let magazine = r.read_varint();
            let reserve = r.read_varint();
            let at = place(r);
            let [x, y, z] = r.read_vec3_range(-80.0, 80.0, 14);
            vdict! {"id"=>id,"weapon"=>&weapon,"magazine"=>magazine,"reserve"=>reserve,"at"=>at,
            "velocity"=>Vector3::new(x, y, z),"seconds"=>r.read_varint(),"rest"=>r.read_bits(1) != 0}
        })
    }

    #[func]
    fn write_weapon_settled(id: i64, at: Transform3D) -> PackedByteArray {
        let mut w = Writer::new();
        w.write_varint(id);
        write_place(&mut w, at);
        bytes(w)
    }

    #[func]
    fn read_weapon_settled(reader: Gd<GSSimNetReader>) -> VarDictionary {
        read_with(reader, |r| vdict! {"id"=>r.read_varint(),"at"=>place(r)})
    }

    #[func]
    fn write_box(
        player_id: i64,
        type_id: Variant,
        title: Variant,
        message: Variant,
    ) -> PackedByteArray {
        let mut w = Writer::new();
        w.write_varint(player_id);
        id_text(&mut w, &said(&type_id));
        write_text(&mut w, &said(&title), 64);
        write_text(&mut w, &said(&message), 256);
        bytes(w)
    }

    #[func]
    fn read_box(reader: Gd<GSSimNetReader>) -> VarDictionary {
        read_with(reader, |r| {
            vdict! {"player_id"=>r.read_varint(),"type"=>&name(r),"title"=>&text(r, 64),"message"=>&text(r, 256)}
        })
    }

    #[func]
    fn write_effects(summary: AnyArray) -> PackedByteArray {
        effects_body(summary.iter_shared())
    }

    #[func]
    fn read_effects(reader: Gd<GSSimNetReader>) -> VarDictionary {
        read_with(reader, |r| vdict! {"effects"=>&super::people::effects(r)})
    }

    #[func]
    fn write_hazard(
        id: i64,
        kind: Variant,
        at: Vector3,
        radius: f64,
        seconds: f64,
        height: f64,
    ) -> PackedByteArray {
        hazard_body(id, &said(&kind), at, radius, seconds, height)
    }

    #[func]
    fn read_hazard(reader: Gd<GSSimNetReader>) -> VarDictionary {
        read_with(reader, |r| {
            vdict! {"id"=>r.read_varint(),"kind"=>&name(r),"at"=>point(r),"radius"=>r.read_float_range(0.0, 64.0, 12),
            "seconds"=>r.read_float_range(0.0, 600.0, 14),"height"=>r.read_float_range(0.0, 16.0, 8)}
        })
    }

    #[func]
    fn write_turret(id: i64, at: Vector3, yaw: f64, seconds: f64) -> PackedByteArray {
        turret_body(id, at, yaw, seconds)
    }

    #[func]
    fn read_turret(reader: Gd<GSSimNetReader>) -> VarDictionary {
        read_with(reader, |r| {
            vdict! {"id"=>r.read_varint(),"at"=>point(r),"yaw"=>r.read_float_range(-PI, PI, 10),"seconds"=>r.read_float_range(0.0, 600.0, 14)}
        })
    }

    #[func]
    fn write_objective(index: i64, state: i64) -> PackedByteArray {
        objective_body(index, state)
    }

    #[func]
    fn read_objective(reader: Gd<GSSimNetReader>) -> VarDictionary {
        read_with(
            reader,
            |r| vdict! {"index"=>r.read_varint(),"state"=>r.read_bits(2)},
        )
    }

    #[func]
    fn write_copy(
        id: i64,
        model: i64,
        offset: Vector3,
        alive: bool,
        mover: i64,
    ) -> PackedByteArray {
        copy_body(id, model, offset, alive, mover)
    }

    #[func]
    fn read_copy(reader: Gd<GSSimNetReader>) -> VarDictionary {
        read_with(reader, |r| {
            vdict! {"id"=>r.read_varint(),"model"=>r.read_varint(),"offset"=>point(r),"alive"=>r.read_bits(1) != 0,"mover"=>r.read_varint() - 1}
        })
    }

    #[func]
    fn write_barricade(id: Variant, fraction: f64, intact: bool) -> PackedByteArray {
        barricade_body(&said(&id), fraction, intact)
    }

    #[func]
    fn read_barricade(reader: Gd<GSSimNetReader>) -> VarDictionary {
        read_with(reader, |r| {
            vdict! {"id"=>&text(r, ID_BYTES),"fraction"=>r.read_bits(8) as f64 / 255.0,"intact"=>r.read_bits(1) != 0}
        })
    }

    /// A sound fade, a spin or a beat; an end below 0 is one the map gave none for.
    #[func]
    fn write_map_fx(
        fx: i64,
        entity: i64,
        flag: bool,
        seconds: f64,
        from: f64,
        to: f64,
    ) -> PackedByteArray {
        map_fx_body(fx, entity, flag, seconds, from, to)
    }

    #[func]
    fn write_map_end(won: bool, time_scale: f64, seconds: f64, camera: Variant) -> PackedByteArray {
        let (scale, seconds, camera) = sane_ending(time_scale, seconds, &camera);
        let mut w = Writer::new();
        w.write_bits(FX_END, 2);
        w.write_bits(i64::from(won), 1);
        w.write_bits(((seconds * 10.0).round() as i64).clamp(0, 150), 8);
        w.write_bits(((scale * 200.0).round() as i64).clamp(10, 200), 8);
        w.write_bits(i64::from(camera.is_some()), 1);
        if let Some(camera) = camera {
            write_point(&mut w, camera);
        }
        bytes(w)
    }

    #[func]
    fn sane_end(time_scale: f64, seconds: f64, camera: Variant) -> VarDictionary {
        let (scale, seconds, camera) = sane_ending(time_scale, seconds, &camera);
        vdict! {"time_scale"=>scale,"seconds"=>seconds,"camera"=>&camera.map_or(Variant::nil(), |at| at.to_variant())}
    }

    /// Decoded and clamped again: a fade's volumes are 0-1, a spin's pitches 1-255, a beat's number 0-255, -1 for none.
    #[func]
    fn read_map_fx(reader: Gd<GSSimNetReader>) -> VarDictionary {
        read_with(reader, |r| {
            let fx = r.read_bits(2);
            if fx == FX_END {
                let won = r.read_bits(1) != 0;
                let seconds = r.read_bits(8) as f64 / 10.0;
                let scale = r.read_bits(8) as f64 / 200.0;
                let camera = if r.read_bits(1) != 0 {
                    point(r).to_variant()
                } else {
                    Variant::nil()
                };
                let (scale, seconds, camera) = sane_ending(scale, seconds, &camera);
                return vdict! {"fx"=>fx,"won"=>won,"time_scale"=>scale,"seconds"=>seconds,
                "camera"=>&camera.map_or(Variant::nil(), |at| at.to_variant()),"ok"=>!r.exhausted};
            }
            let entity = r.read_varint();
            let flag = r.read_bits(1) != 0;
            let seconds = r.read_varint() as f64 / 10.0;
            let mut ends = [r.read_bits(9) as f64 - 1.0, r.read_bits(9) as f64 - 1.0];
            if fx == FX_FADE {
                ends = ends.map(|end| {
                    if end < 0.0 {
                        -1.0
                    } else {
                        (end / 200.0).clamp(0.0, 1.0)
                    }
                });
            }
            vdict! {"fx"=>fx,"entity"=>entity,"flag"=>flag,"seconds"=>seconds,"from"=>ends[0],"to"=>ends[1],
            "ok"=>!r.exhausted && fx <= FX_BEAT}
        })
    }

    #[cfg(feature = "weapon")]
    #[func]
    fn write_knife(
        id: i64,
        owner: i64,
        phase: i64,
        victim: i64,
        at: Vector3,
        motion: Vector3,
    ) -> PackedByteArray {
        let mut w = Writer::new();
        crate::knives::wire::write(
            &mut w,
            id,
            owner,
            phase,
            victim,
            at,
            motion,
            false,
            Vector3::ZERO,
        );
        bytes(w)
    }

    #[cfg(feature = "weapon")]
    #[func]
    fn read_knife(reader: Gd<GSSimNetReader>) -> VarDictionary {
        read_with(reader, crate::knives::wire::read)
    }
}
