//! Reliable GameSpice Game messages. The registry and a direct write/read
//! use the same codecs. Subclasses can still override the public wire hooks.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use crate::net_bits::stream::{GSSimNetReader, GSSimNetWriter, write_text};
use crate::{
    net_glue::{fail, fail_with, flag, success, whole},
    stock::Stock,
};
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};
type Obj = Gd<Object>;
const HOOKS: &[&str] = &[
    "_type_name",
    "type_name",
    "_write",
    "write",
    "_read",
    "read",
    "_validate",
    "validate",
];
static ACTION: Stock = Stock::new("gs_game_avatar_action_message.gd", HOOKS);
static ASK: Stock = Stock::new("gs_game_avatar_loadout_ask.gd", HOOKS);
static PEER: Stock = Stock::new("gs_game_avatar_peer_message.gd", HOOKS);
static MODEL: Stock = Stock::new("gs_game_avatar_model_message.gd", HOOKS);
static LOADOUT: Stock = Stock::new("gs_game_avatar_loadout_message.gd", HOOKS);
static LAYER: Stock = Stock::new("gs_game_map_layer_message.gd", HOOKS);
static BENCH: Stock = Stock::new("gs_game_workbench_message.gd", HOOKS);
static TRAIL: Stock = Stock::new("gs_trail_message.gd", HOOKS);
#[derive(Clone, Copy)]
enum Kind {
    Action,
    Ask,
    Peer,
    Model,
    Loadout,
    Layer,
    Bench,
    Trail,
}
fn kind(message: &Obj, mask: u32) -> Option<(Kind, &'static str)> {
    for (script, kind, name) in [
        (&ACTION, Kind::Action, "game.avatar_action"),
        (&ASK, Kind::Ask, "game.avatar_loadout_ask"),
        (&PEER, Kind::Peer, "game.avatar_peer"),
        (&MODEL, Kind::Model, "game.avatar_model"),
        (&LOADOUT, Kind::Loadout, "game.avatar_loadout"),
        (&LAYER, Kind::Layer, "game.map_layer"),
        (&BENCH, Kind::Bench, "game.workbench"),
        (&TRAIL, Kind::Trail, "trail.equip"),
    ] {
        if script.extends(message) && script.own(message) & mask == 0 {
            return Some((kind, name));
        }
    }
    None
}
pub(crate) fn stock_name(message: &Obj) -> Option<&'static str> {
    kind(message, 3)
        .map(|(_, name)| name)
        .or_else(|| super::profile::name(message))
}
fn string(reader: &mut Reader, limit: i64) -> GString {
    PackedByteArray::from(reader.read_bytes(limit)).get_string_from_utf8()
}
fn text(message: &Obj, field: &str, w: &mut Writer, limit: i64) {
    write_text(w, &message.get(field).to::<GString>().to_string(), limit);
}
fn read_text(message: &mut Obj, field: &str, r: &mut Reader, limit: i64) {
    message.set(field, &string(r, limit).to_variant());
}
fn integer(message: &mut Obj, field: &str, value: i64) {
    message.set(field, &value.to_variant());
}
fn encode_loadout(message: &Obj, w: &mut Writer) {
    let entries = message.get("entries").to::<AnyArray>();
    w.write_varint(entries.len() as i64);
    for item in entries.iter_shared() {
        let Ok(row) = item.try_to::<AnyDictionary>() else {
            continue;
        };
        write_text(
            w,
            &row.get("id")
                .unwrap_or_else(|| GString::new().to_variant())
                .stringify()
                .to_string(),
            32,
        );
        let kind = row
            .get("kind")
            .and_then(|v| v.try_to_relaxed::<i64>().ok())
            .unwrap_or_default();
        w.write_bits(kind.clamp(0, 2), 2);
        w.write_bits(
            i64::from(row.get("loop").is_some_and(|v| v.booleanize())),
            1,
        );
        write_text(
            w,
            &row.get("clip")
                .unwrap_or_else(|| GString::new().to_variant())
                .stringify()
                .to_string(),
            64,
        );
    }
    let worn = message.get("wearables").to::<PackedStringArray>();
    w.write_bits(worn.len() as i64, 3);
    for id in worn.as_slice() {
        write_text(w, &id.to_string(), 32);
    }
}
fn decode_loadout(message: &mut Obj, r: &mut Reader) {
    let count = r.read_varint().min((r.end - r.bit_pos).max(0) / 19 + 1);
    let mut entries = VarArray::new();
    for _ in 0..count {
        if r.exhausted {
            break;
        }
        let id = string(r, 32);
        let kind = r.read_bits(2);
        let looping = r.read_bits(1) != 0;
        let clip = string(r, 64);
        entries.push(&vdict! {"id"=>&id,"kind"=>kind,"loop"=>looping,"clip"=>&clip}.to_variant());
    }
    message.set("entries", &entries.to_variant());
    let mut worn = PackedStringArray::new();
    for _ in 0..r.read_bits(3) {
        worn.push(&string(r, 32));
    }
    message.set("wearables", &worn.to_variant());
}
pub(crate) fn write(message: &Obj, w: &mut Writer, public: bool) -> bool {
    let Some((kind, _)) = kind(message, if public { 12 } else { 4 }) else {
        return super::profile::write(message, w, if public { 12 } else { 4 });
    };
    match kind {
        Kind::Ask => {}
        Kind::Trail => {
            w.write_varint(whole(message, "actor"));
            text(message, "id", w, 32);
        }
        Kind::Action | Kind::Peer | Kind::Model | Kind::Loadout => {
            w.write_varint(whole(message, "actor"));
            match kind {
                Kind::Action => {
                    text(message, "id", w, 32);
                    w.write_bits(i64::from(flag(message, "loop")), 1);
                    w.write_bits(whole(message, "start_tick"), 32);
                }
                Kind::Peer => w.write_varint(whole(message, "userid")),
                Kind::Model => text(message, "id", w, 32),
                Kind::Loadout => encode_loadout(message, w),
                _ => {}
            }
        }
        Kind::Layer | Kind::Bench => {
            let code = whole(message, "kind");
            w.write_bits(code, 8);
            w.write_varint(whole(message, "seq"));
            if matches!(kind, Kind::Bench) {
                w.write_bits(i64::from(flag(message, "allowed")), 1);
                text(message, "flags", w, 64);
                text(message, "text", w, 8192);
            } else {
                match code {
                    1 => {
                        text(message, "map", w, 512);
                        text(message, "hash", w, 64);
                        w.write_varint(whole(message, "size"));
                    }
                    3..=6 => {
                        text(message, "map", w, 512);
                        w.write_varint(whole(message, "offset"));
                        w.write_varint(whole(message, "total"));
                        w.write_bytes(message.get("data").to::<PackedByteArray>().as_slice());
                    }
                    8 => {
                        w.write_bits(i64::from(flag(message, "ok")), 1);
                        text(message, "text", w, 512);
                    }
                    _ => {}
                }
            }
        }
    }
    true
}
pub(crate) fn read(message: &mut Obj, r: &mut Reader, public: bool) -> bool {
    let Some((kind, _)) = kind(message, if public { 48 } else { 16 }) else {
        return super::profile::read(message, r, if public { 48 } else { 16 });
    };
    match kind {
        Kind::Ask => {}
        Kind::Trail => {
            integer(message, "actor", r.read_varint());
            read_text(message, "id", r, 32);
        }
        Kind::Action | Kind::Peer | Kind::Model | Kind::Loadout => {
            integer(message, "actor", r.read_varint());
            match kind {
                Kind::Action => {
                    read_text(message, "id", r, 32);
                    message.set("loop", &(r.read_bits(1) != 0).to_variant());
                    integer(message, "start_tick", r.read_bits(32));
                }
                Kind::Peer => integer(message, "userid", r.read_varint()),
                Kind::Model => read_text(message, "id", r, 32),
                Kind::Loadout => decode_loadout(message, r),
                _ => {}
            }
        }
        Kind::Layer | Kind::Bench => {
            let code = r.read_bits(8);
            integer(message, "kind", code);
            integer(message, "seq", r.read_varint());
            if matches!(kind, Kind::Bench) {
                message.set("allowed", &(r.read_bits(1) != 0).to_variant());
                read_text(message, "flags", r, 64);
                read_text(message, "text", r, 8192);
            } else {
                match code {
                    1 => {
                        read_text(message, "map", r, 512);
                        read_text(message, "hash", r, 64);
                        integer(message, "size", r.read_varint());
                    }
                    3..=6 => {
                        read_text(message, "map", r, 512);
                        integer(message, "offset", r.read_varint());
                        integer(message, "total", r.read_varint());
                        message.set(
                            "data",
                            &PackedByteArray::from(r.read_bytes(65536)).to_variant(),
                        );
                    }
                    8 => {
                        message.set("ok", &(r.read_bits(1) != 0).to_variant());
                        read_text(message, "text", r, 512);
                    }
                    _ => {}
                }
            }
        }
    }
    true
}
pub(crate) fn validate(message: &Obj, result: &mut Obj) -> Option<Variant> {
    let (kind, _) = kind(message, 192)?;
    let actor = if matches!(
        kind,
        Kind::Action | Kind::Peer | Kind::Model | Kind::Loadout
    ) {
        whole(message, "actor")
    } else {
        0
    };
    let invalid = match kind {
        Kind::Ask => None,
        Kind::Trail => (!crate::worn_trail::wire_id(&message.get("id").to::<GString>()))
            .then_some("trail id out of range or has a character outside a-z, 0-9, _"),
        Kind::Action => {
            let id = message.get("id").to::<GString>();
            (id.is_empty() || id.len() > 32).then_some("avatar action id out of range")
        }
        Kind::Peer => {
            (actor <= 0 || whole(message, "userid") < 0).then_some("avatar peer out of range")
        }
        Kind::Model => {
            let id = message.get("id").to::<GString>();
            (actor <= 0
                || id.len() > 32
                || (!id.is_empty() && !id.to_string().starts_with("avatar/")))
            .then_some("avatar model out of range")
        }
        Kind::Loadout => {
            let rows = message.get("entries").to::<AnyArray>();
            let max = message.get_script().map_or(0, |script| {
                script
                    .get("max_entries")
                    .try_to_relaxed::<i64>()
                    .unwrap_or_default()
            });
            if actor <= 0 || message.get("wearables").to::<PackedStringArray>().len() > 7 {
                Some("avatar loadout out of range")
            } else if max > 0 && rows.len() as i64 > max {
                return Some(fail_with(
                    result,
                    &"quota".to_variant(),
                    "avatar loadout has more entries than max_entries",
                    &format!("{} > {max}", rows.len()),
                ));
            } else if rows.iter_shared().any(|item| {
                let Ok(row) = item.try_to::<AnyDictionary>() else {
                    return true;
                };
                let id = row
                    .get("id")
                    .unwrap_or_else(|| GString::new().to_variant())
                    .stringify();
                id.is_empty()
                    || id.len() > 32
                    || row.get("kind").is_some_and(|v| v.to::<i64>() > 2)
                    || row.get("clip").is_some_and(|v| v.stringify().len() > 64)
            }) {
                Some("avatar loadout entry out of range")
            } else {
                None
            }
        }
        Kind::Layer => {
            let code = whole(message, "kind");
            if code > 8 {
                Some("map layer frame kind out of range")
            } else if (3..=6).contains(&code) {
                let bytes = message.get("data").to::<PackedByteArray>();
                let offset = whole(message, "offset");
                (bytes.is_empty()
                    || offset < 0
                    || offset.saturating_add(bytes.len() as i64) > whole(message, "total"))
                .then_some("map layer piece outside its body")
            } else {
                None
            }
        }
        Kind::Bench => (whole(message, "kind") > 3).then_some("workbench frame kind out of range"),
    };
    Some(if let Some(reason) = invalid {
        fail(result, &"invalid".to_variant(), reason)
    } else {
        success(result, &true.to_variant())
    })
}

#[derive(GodotClass)]
#[class(base=RefCounted,init,tool)]
pub struct GSSimNetMessage {
    base: Base<RefCounted>,
}
#[godot_api]
impl GSSimNetMessage {
    #[func(gd_self)]
    fn type_name(this: Gd<Self>) -> StringName {
        let mut message = this.upcast::<Object>();
        if let Some(name) = crate::net_packets::stock_name(&message) {
            return name.to();
        }
        message.call("_type_name", &[]).try_to().unwrap_or_default()
    }
    #[func(gd_self)]
    fn _type_name(this: Gd<Self>) -> StringName {
        crate::net_packets::stock_name(&this.upcast())
            .and_then(|v| v.try_to_relaxed().ok())
            .unwrap_or_default()
    }
    #[func(gd_self)]
    fn _validate(this: Gd<Self>) -> Variant {
        let message = this.upcast::<Object>();
        let Some(mut result) = crate::game_frame::obj(&message, "_message_result") else {
            return Variant::nil();
        };
        if let Some(valid) = crate::net_packets::validation(&message, &mut result, false)
            .or_else(|| validate(&message, &mut result))
        {
            return valid;
        }
        success(&mut result, &true.to_variant())
    }
    #[func(gd_self)]
    fn validate(this: Gd<Self>) -> Variant {
        let mut message = this.upcast::<Object>();
        if let Some(mut result) = crate::game_frame::obj(&message, "_message_result")
            && let Some(valid) = crate::net_packets::validation(&message, &mut result, true)
                .or_else(|| validate(&message, &mut result))
        {
            return valid;
        }
        message.call("_validate", &[])
    }
    #[func(gd_self)]
    fn write(this: Gd<Self>, mut writer: Gd<GSSimNetWriter>) {
        let mut message = this.upcast::<Object>();
        if let Some((_, _, width)) = crate::net_packets::arena(&message, 4) {
            crate::net_packets::write_arena(&message, &mut writer.bind_mut(), width);
        } else if !write(&message, &mut writer.bind_mut().bits, false) {
            message.call("_write", vslice![writer]);
        }
    }
    #[func(gd_self)]
    fn read(this: Gd<Self>, mut reader: Gd<GSSimNetReader>) {
        let mut message = this.upcast::<Object>();
        let done = reader.bind_mut().cursor(|r| {
            if let Some((_, limit, width)) = crate::net_packets::arena(&message, 16) {
                crate::net_packets::read_arena(&mut message, r, limit, width);
                true
            } else {
                read(&mut message, r, false)
            }
        });
        if !done {
            message.call("_read", vslice![reader]);
        }
    }
    #[func(gd_self)]
    fn reader(this: Gd<Self>) -> Option<Obj> {
        let message = this.upcast::<Object>();
        let mut factory = crate::game_frame::obj(&message, "_message_reader")?;
        factory
            .call("new", vslice![message.get("body")])
            .try_to()
            .ok()
    }
    #[func(gd_self)]
    fn to_bytes(this: Gd<Self>) -> PackedByteArray {
        let mut message = this.upcast::<Object>();
        let mut writer = GSSimNetWriter::new_gd();
        if let Some((_, _, width)) = crate::net_packets::arena(&message, 4) {
            crate::net_packets::write_arena(&message, &mut writer.bind_mut(), width);
        } else if !write(&message, &mut writer.bind_mut().bits, false) {
            let Some(mut factory) = crate::game_frame::obj(&message, "_message_writer") else {
                return PackedByteArray::new();
            };
            let Ok(mut body) = factory.call("new", &[]).try_to::<Obj>() else {
                return PackedByteArray::new();
            };
            message.call("_write", vslice![body]);
            return crate::net_say::to_bytes(&mut body);
        }
        PackedByteArray::from(writer.bind().bits.bytes.as_slice())
    }
    #[func(gd_self)]
    fn _write(this: Gd<Self>, mut writer: Gd<GSSimNetWriter>) {
        let message = this.upcast::<Object>();
        if let Some((_, _, width)) = crate::net_packets::arena(&message, 4) {
            crate::net_packets::write_arena(&message, &mut writer.bind_mut(), width);
        } else if !write(&message, &mut writer.bind_mut().bits, false) {
            godot_error!("{} does not implement _write().", message.get_class());
        }
    }
    #[func(gd_self)]
    fn _read(this: Gd<Self>, mut reader: Gd<GSSimNetReader>) {
        let mut message = this.upcast::<Object>();
        reader.bind_mut().cursor(|r| {
            if let Some((_, limit, width)) = crate::net_packets::arena(&message, 16) {
                crate::net_packets::read_arena(&mut message, r, limit, width);
            } else if !read(&mut message, r, false) {
                godot_error!("{} does not implement _read().", message.get_class());
            }
        });
    }
}
