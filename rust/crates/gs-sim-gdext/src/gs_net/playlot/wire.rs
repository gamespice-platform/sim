//! Playlot's event and request bodies: one plain function a format for the bridge, and the same
//! formats as static functions for the suites, so both ends of a check read the shipped bytes.
use super::Obj;
use super::events::{clock, launch, pos, put, text};
use crate::gs_net::chat_runtime::KIND;
use crate::gs_net::death::{read_death_with, write_death};
use crate::net_bits::stream::{GSSimNetReader, write_text};
use crate::net_glue::int;
use godot::builtin::AnyArray;
use godot::classes::{Json, ResourceLoader};
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};

/// `GSEntity.STRIDE`: an entity id is its kind times this, plus a serial.
pub(super) const STRIDE: i64 = 1_000_000_000_000;
const DEATH: &str = "res://addons/gs_player_char/core/gs_player_death.gd";
const SPAWN: &str = "res://addons/gs_weapon/core/gs_weapon_spawn.gd";

fn script(path: &str) -> Option<Obj> {
    ResourceLoader::singleton()
        .load(path)
        .map(|script| script.upcast())
}

fn packed(w: Writer) -> PackedByteArray {
    PackedByteArray::from(w.bytes)
}

fn string(row: &VarDictionary, key: &str) -> String {
    row.get(key)
        .map_or_else(String::new, |value| value.stringify().to_string())
}

fn number(row: &VarDictionary, key: &str) -> i64 {
    row.get(key).map_or(0, |value| int(&value))
}

fn yes(r: &mut Reader) -> bool {
    r.read_bits(1) != 0
}

fn left(r: &Reader) -> i64 {
    r.end - r.bit_pos
}

fn refused() -> VarDictionary {
    vdict! { "ok" => false }
}

pub(super) fn notice(player: i64, text: &str) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_varint(player);
    write_text(&mut w, text, 256);
    packed(w)
}

pub(super) fn detonate(
    serial: i64,
    at: Vector3,
    radius: f64,
    fx: i64,
    seconds: f64,
) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_bits(1, 2);
    w.write_varint(serial);
    put(&mut w, at);
    w.write_float32(radius);
    w.write_bits(fx, 2);
    if fx > 0 {
        w.write_float32(seconds);
    }
    packed(w)
}

pub(super) fn blind(seconds: f64, strength: f64) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_bits(2, 2);
    w.write_float32(seconds);
    w.write_float_range(strength, 0., 1., 5);
    packed(w)
}

pub(super) fn hit(
    victim: i64,
    amount: f64,
    point: Vector3,
    killed: bool,
    headshot: bool,
) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_bits((victim / STRIDE).clamp(0, 15), 4);
    w.write_bits(victim.rem_euclid(STRIDE) & 0xffff_ffff, 32);
    w.write_float_range(amount.clamp(0., 1000.), 0., 1000., 14);
    put(&mut w, point);
    w.write_bits(i64::from(killed) | i64::from(headshot) << 1, 2);
    packed(w)
}

pub(super) fn shatter(at: Vector3, material: i64) -> PackedByteArray {
    let mut w = Writer::new();
    put(&mut w, at);
    w.write_bits(material.clamp(0, 7), 3);
    packed(w)
}

pub(super) fn combat(
    player: i64,
    health: i64,
    armour: i64,
    attacker: i64,
    died: bool,
    death: Option<Obj>,
) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_varint(player);
    w.write_bits(health.clamp(0, 255), 8);
    w.write_bits(armour.clamp(0, 255), 8);
    w.write_varint(attacker.max(0));
    w.write_bits(i64::from(died), 1);
    if died && let Some(death) = death {
        write_death(&mut w, &death);
    }
    packed(w)
}

pub(super) fn round(state: i64, seconds_left: f64, number: i64, label: &str) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_bits(state.clamp(0, 15), 4);
    w.write_bits((seconds_left as i64).clamp(0, 65535), 16);
    w.write_bits(number.clamp(0, 255), 8);
    write_text(&mut w, label, 48);
    packed(w)
}

pub(super) fn progress(player: i64, id: &str, title: &str, value: i64) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_varint(player);
    write_text(&mut w, id, 40);
    write_text(&mut w, title, 96);
    w.write_varint(value.max(0));
    packed(w)
}

pub(super) fn vote_cue(cue: &str, seconds_left: i64, runoff: bool) -> PackedByteArray {
    let mut w = Writer::new();
    write_text(&mut w, cue, 32);
    w.write_bits(seconds_left.clamp(0, 255), 8);
    w.write_bits(i64::from(runoff), 1);
    packed(w)
}

pub(super) fn movement(w: &mut Writer, speed: Vector3) {
    for value in [speed.x, speed.y, speed.z] {
        w.write_float32(f64::from(value));
    }
}

/// Speed, jump height and gravity, or zero for numbers no server of ours would send.
fn read_movement(r: &mut Reader) -> Vector3 {
    if left(r) < 96 {
        return Vector3::ZERO;
    }
    let speed = r.read_float32();
    let jump = r.read_float32();
    let gravity = r.read_float32();
    if (1.0..=30.0).contains(&speed)
        && (0.2..=5.0).contains(&jump)
        && (2.0..=60.0).contains(&gravity)
    {
        Vector3::new(speed as f32, jump as f32, gravity as f32)
    } else {
        Vector3::ZERO
    }
}

pub(super) fn hello(
    player: i64,
    rate: i64,
    tick: i64,
    map: &str,
    speed: Vector3,
) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_varint(player);
    w.write_bits(rate, 9);
    w.write_varint(tick);
    write_text(&mut w, map, 64);
    movement(&mut w, speed);
    packed(w)
}

pub(super) fn weapon(player: i64, id: &str) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_varint(player);
    write_text(&mut w, id, 64);
    packed(w)
}

pub(super) fn prop(net: i64, kind: &str, owner: i64, entity: bool, at: Vector3) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_varint(net);
    write_text(&mut w, kind, 64);
    w.write_varint(owner);
    w.write_bits(i64::from(entity), 1);
    put(&mut w, at);
    packed(w)
}

pub(super) fn ack(seq: i64, accepted: bool, reason: &str) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_bits(0, 2);
    w.write_varint(seq.max(0));
    w.write_bits(i64::from(accepted), 1);
    write_text(&mut w, reason, 120);
    packed(w)
}

/// Empty past the cap: a truncated bag is JSON the client cannot parse.
pub(super) fn bag(through: i64, document: &Variant) -> PackedByteArray {
    let text = Json::stringify(document).to_string();
    if text.len() > 12000 {
        return PackedByteArray::new();
    }
    let mut w = Writer::new();
    w.write_bits(1, 2);
    w.write_varint(through.max(0));
    write_text(&mut w, &text, 12000);
    packed(w)
}

pub(super) fn resync(seq: i64) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_bits(1, 2);
    w.write_varint(seq.max(0));
    packed(w)
}

pub(super) fn buy(item: &str) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_bits(2, 2);
    write_text(&mut w, item, 64);
    packed(w)
}

pub(super) fn selection(
    net: i64,
    name: &str,
    settings: &Variant,
    refused: &str,
) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_varint(net.max(0));
    write_text(&mut w, name, 64);
    write_text(&mut w, &Json::stringify(settings).to_string(), 512);
    write_text(&mut w, refused, 256);
    packed(w)
}

pub(super) fn addon(name: &str, body: &VarDictionary) -> PackedByteArray {
    let mut w = Writer::new();
    write_text(&mut w, name, 48);
    write_text(
        &mut w,
        &Json::stringify(&body.to_variant()).to_string(),
        900,
    );
    packed(w)
}

/// The most builds one list carries; `pg_builds` in chat still lists all of them.
const BUILDS_MAX: usize = 64;

pub(super) fn builds(list: &AnyArray) -> PackedByteArray {
    let mut w = Writer::new();
    let count = list.len().min(BUILDS_MAX);
    w.write_bits(count as i64, 7);
    for i in 0..count {
        let row = list.at(i).try_to::<VarDictionary>().unwrap_or_default();
        write_text(&mut w, &string(&row, "name"), 32);
        w.write_bits(number(&row, "props").clamp(0, 255), 8);
        let custom = row.get("custom").is_some_and(|value| value.booleanize());
        w.write_bits(i64::from(custom), 1);
    }
    packed(w)
}

/// A launch after its sub-kind: the serial, a `GSWeaponSpawn` made with `factory`, the owner.
/// Damage is not sent: a client's copy hurts nobody.
pub(super) fn read_launch(factory: Option<Obj>, r: &mut Reader) -> (i64, Option<Obj>, StringName) {
    let serial = r.read_varint();
    let id = StringName::from(&text(r, 64));
    let owner = StringName::from(&text(r, 64));
    let origin = pos(r);
    let velocity = Vector3::new(
        r.read_float32() as f32,
        r.read_float32() as f32,
        r.read_float32() as f32,
    );
    let gravity = r.read_float32();
    let radius = r.read_float32();
    let splash = r.read_float32();
    let fuse = r.read_varint();
    let life = r.read_varint();
    let sticks = yes(r);
    if r.exhausted {
        return (serial, None, owner);
    }
    let spawn = factory.and_then(|mut factory| factory.call("new", &[]).try_to::<Obj>().ok());
    if let Some(mut spawn) = spawn.clone() {
        for (field, value) in [
            ("id", id.to_variant()),
            ("origin", origin.to_variant()),
            ("velocity", velocity.to_variant()),
            ("gravity_scale", gravity.to_variant()),
            ("radius", radius.to_variant()),
            ("splash_radius", splash.to_variant()),
            ("fuse_ticks", fuse.to_variant()),
            ("life_ticks", life.to_variant()),
        ] {
            spawn.set(field, &value);
        }
        spawn.get("meta").call(
            "set",
            &[StringName::from("sticks").to_variant(), sticks.to_variant()],
        );
    }
    (serial, spawn, owner)
}

fn read_chat(r: &mut Reader) -> VarDictionary {
    let mut wire = vdict! { "n" => r.read_varint(), "t" => r.read_bits(32), "c" => &text(r, 24) };
    let kind = r.read_bits(4) as usize;
    wire.set("k", KIND.get(kind).copied().unwrap_or("say"));
    for (field, limit) in [("s", 48), ("d", 64), ("w", 48), ("m", 200)] {
        wire.set(field, &text(r, limit));
    }
    let player = r.read_varint();
    if player > 0 {
        wire.set("x", &vdict! { "p" => player });
    }
    wire.set("ok", !r.exhausted);
    wire
}

fn write_chat(wire: &VarDictionary) -> PackedByteArray {
    let mut w = Writer::new();
    w.write_varint(number(wire, "n"));
    w.write_bits(number(wire, "t"), 32);
    write_text(&mut w, &string(wire, "c"), 24);
    let name = string(wire, "k");
    let kind = KIND.iter().position(|kind| *kind == name).unwrap_or(0);
    w.write_bits(kind as i64, 4);
    for (field, limit) in [("s", 48), ("d", 64), ("w", 48), ("m", 200)] {
        write_text(&mut w, &string(wire, field), limit);
    }
    let player = wire
        .get("x")
        .and_then(|meta| meta.try_to::<VarDictionary>().ok())
        .map_or(0, |meta| number(&meta, "p"));
    w.write_varint(player.max(0));
    packed(w)
}

type Bits = Gd<GSSimNetReader>;

/// Reads one body with the reader's own cursor, then says whether it was all there.
fn read(mut bits: Bits, body: impl FnOnce(&mut Reader) -> VarDictionary) -> VarDictionary {
    bits.bind_mut().cursor(|r| {
        let mut out = body(r);
        if !out.contains_key("ok") {
            out.set("ok", !r.exhausted);
        }
        out
    })
}

/// The formats as statics, for a suite that writes or reads one body by hand.
#[derive(GodotClass)]
#[class(no_init, base = RefCounted)]
pub struct GSSimPlaylotEvents {}

#[godot_api]
impl GSSimPlaylotEvents {
    #[func]
    fn write_hello(
        player_id: i64,
        tick_rate: i64,
        server_tick: i64,
        map_id: StringName,
        #[opt(default = Vector3::new(7.0, 1.15, 20.0))] movement: Vector3,
    ) -> PackedByteArray {
        hello(
            player_id,
            tick_rate,
            server_tick,
            &map_id.to_string(),
            movement,
        )
    }

    #[func]
    fn read_hello(r: Bits) -> VarDictionary {
        read(r, |r| {
            let mut out = vdict! {
                "player_id" => r.read_varint(),
                "tick_rate" => r.read_bits(9),
                "server_tick" => r.read_varint(),
                "map_id" => &StringName::from(&text(r, 64)),
            };
            out.set("ok", !r.exhausted);
            out.set("movement", read_movement(r));
            out
        })
    }

    #[func]
    fn write_movement(movement: Vector3) -> PackedByteArray {
        let mut w = Writer::new();
        self::movement(&mut w, movement);
        packed(w)
    }

    #[func]
    fn read_movement(mut r: Bits) -> Vector3 {
        r.bind_mut().cursor(read_movement)
    }

    #[func]
    fn write_join(
        player_id: i64,
        net_id: i64,
        display_name: GString,
        style_index: i64,
        #[opt(default = &PackedInt32Array::new())] skins: PackedInt32Array,
    ) -> PackedByteArray {
        let mut w = Writer::new();
        w.write_varint(player_id);
        w.write_varint(net_id);
        write_text(&mut w, &display_name.to_string(), 64);
        w.write_bits(style_index.max(0), 8);
        for i in 0..3 {
            let skin = skins.get(i).map_or(0, |skin| i64::from(skin) + 1);
            w.write_bits(skin.clamp(0, 255), 8);
        }
        packed(w)
    }

    #[func]
    fn read_join(r: Bits) -> VarDictionary {
        read(r, |r| {
            let mut out = vdict! {
                "player_id" => r.read_varint(),
                "net_id" => r.read_varint(),
                "name" => &text(r, 64),
                "style_index" => r.read_bits(8),
            };
            let mut skins = [-1i32; 3];
            if left(r) >= 8 {
                for skin in &mut skins {
                    *skin = r.read_bits(8) as i32 - 1;
                }
            }
            let worn = skins.iter().any(|skin| *skin >= 0);
            out.set(
                "skins",
                &if worn {
                    PackedInt32Array::from(skins.as_slice())
                } else {
                    PackedInt32Array::new()
                },
            );
            out
        })
    }

    #[func]
    fn write_player(player_id: i64) -> PackedByteArray {
        let mut w = Writer::new();
        w.write_varint(player_id);
        packed(w)
    }

    #[func]
    fn write_prop(
        net_id: i64,
        kind_id: StringName,
        owner_id: i64,
        is_entity: bool,
        at: Vector3,
    ) -> PackedByteArray {
        prop(net_id, &kind_id.to_string(), owner_id, is_entity, at)
    }

    #[func]
    fn read_prop(r: Bits) -> VarDictionary {
        read(r, |r| {
            vdict! {
                "net_id" => r.read_varint(),
                "kind_id" => &StringName::from(&text(r, 64)),
                "owner_id" => r.read_varint(),
                "is_entity" => yes(r),
                "position" => pos(r),
            }
        })
    }

    #[func]
    fn write_prop_gone(
        net_id: i64,
        reason: StringName,
        #[opt(default=crate::any_dict::Opt(None::<Obj>))] death: crate::any_dict::Opt<Option<Obj>>,
    ) -> PackedByteArray {
        let mut w = Writer::new();
        w.write_varint(net_id);
        write_text(&mut w, &reason.to_string(), 64);
        if let Some(death) = death.0 {
            write_death(&mut w, &death);
        }
        packed(w)
    }

    #[func]
    fn read_prop_gone(r: Bits) -> VarDictionary {
        read(r, |r| {
            let mut out = vdict! {
                "net_id" => r.read_varint(),
                "reason" => &StringName::from(&text(r, 64)),
            };
            // A byte or more left is the fall; less is the padding to the last byte.
            if left(r) >= 8 {
                out.set("death", &read_death_with(script(DEATH), r));
            }
            out
        })
    }

    #[func]
    fn write_weapon(player_id: i64, weapon_id: StringName) -> PackedByteArray {
        weapon(player_id, &weapon_id.to_string())
    }

    #[func]
    fn write_notice(player_id: i64, text: GString) -> PackedByteArray {
        notice(player_id, &text.to_string())
    }

    #[func]
    fn read_notice(r: Bits) -> VarDictionary {
        read(r, |r| {
            vdict! { "player_id" => r.read_varint(), "text" => &text(r, 256) }
        })
    }

    #[func]
    fn write_chat(wire: VarDictionary) -> PackedByteArray {
        write_chat(&wire)
    }

    #[func]
    fn read_chat(r: Bits) -> VarDictionary {
        read(r, read_chat)
    }

    #[func]
    fn write_say(channel_id: StringName, text: GString) -> PackedByteArray {
        let mut w = Writer::new();
        write_text(&mut w, &channel_id.to_string(), 24);
        write_text(&mut w, &text.to_string(), 200);
        packed(w)
    }

    #[func]
    fn read_say(r: Bits) -> VarDictionary {
        read(r, |r| {
            vdict! { "channel" => &text(r, 24), "text" => &text(r, 200) }
        })
    }

    #[func]
    fn write_combat(
        player_id: i64,
        health: i64,
        armour: i64,
        attacker_id: i64,
        died: bool,
        #[opt(default=crate::any_dict::Opt(None::<Obj>))] death: crate::any_dict::Opt<Option<Obj>>,
    ) -> PackedByteArray {
        combat(player_id, health, armour, attacker_id, died, death.0)
    }

    #[func]
    fn read_combat(r: Bits) -> VarDictionary {
        read(r, |r| {
            let mut out = vdict! {
                "player_id" => r.read_varint(),
                "health" => r.read_bits(8),
                "armour" => r.read_bits(8),
                "attacker_id" => r.read_varint(),
            };
            let died = yes(r);
            out.set("died", died);
            if died && left(r) >= 8 {
                out.set("death", &read_death_with(script(DEATH), r));
            }
            out
        })
    }

    #[func]
    fn write_match(
        state: i64,
        seconds_left: f64,
        round_number: i64,
        label: GString,
    ) -> PackedByteArray {
        round(state, seconds_left, round_number, &label.to_string())
    }

    #[func]
    fn read_match(r: Bits) -> VarDictionary {
        read(r, |r| {
            vdict! {
                "state" => r.read_bits(4),
                "seconds_left" => r.read_bits(16) as f64,
                "round" => r.read_bits(8),
                "label" => &text(r, 48),
            }
        })
    }

    #[func]
    fn write_progress(
        player_id: i64,
        id: StringName,
        title: GString,
        value: i64,
    ) -> PackedByteArray {
        progress(player_id, &id.to_string(), &title.to_string(), value)
    }

    #[func]
    fn read_progress(r: Bits) -> VarDictionary {
        read(r, |r| {
            vdict! {
                "player_id" => r.read_varint(),
                "id" => &text(r, 40),
                "title" => &text(r, 96),
                "value" => r.read_varint(),
            }
        })
    }

    #[func]
    fn write_vote(token: GString) -> PackedByteArray {
        let mut w = Writer::new();
        write_text(&mut w, &token.to_string(), 48);
        packed(w)
    }

    #[func]
    fn read_vote(mut r: Bits) -> GString {
        r.bind_mut().cursor(|r| text(r, 48))
    }

    #[func]
    fn write_vote_cue(cue: GString, seconds_left: i64, runoff: bool) -> PackedByteArray {
        vote_cue(&cue.to_string(), seconds_left, runoff)
    }

    #[func]
    fn read_vote_cue(r: Bits) -> VarDictionary {
        read(r, |r| {
            vdict! {
                "cue" => &text(r, 32),
                "seconds_left" => r.read_bits(8),
                "runoff" => yes(r),
            }
        })
    }

    #[func]
    fn write_clock(state: VarDictionary) -> PackedByteArray {
        clock(&state)
    }

    #[func]
    fn read_clock(r: Bits) -> VarDictionary {
        read(r, |r| {
            vdict! {
                "has_clock" => yes(r),
                "seconds_left" => r.read_varint(),
                "running" => yes(r),
            }
        })
    }

    #[func]
    fn write_loadout(pairs: AnyArray) -> PackedByteArray {
        let mut w = Writer::new();
        let count = pairs.len().min(8);
        w.write_bits(count as i64, 4);
        for i in 0..count {
            let pair = pairs.at(i);
            for field in 0..2i64 {
                let value = pair.call("get", &[field.to_variant()]);
                write_text(&mut w, &value.stringify().to_string(), 32);
            }
        }
        packed(w)
    }

    #[func]
    fn read_loadout(r: Bits) -> VarDictionary {
        read(r, |r| {
            let mut pairs = VarArray::new();
            for _ in 0..r.read_bits(4).min(8) {
                let slot = text(r, 32);
                let item = text(r, 32);
                if r.exhausted {
                    break;
                }
                pairs.push(&varray![&slot, &item].to_variant());
            }
            vdict! { "pairs" => &pairs }
        })
    }

    #[func]
    fn write_inv_op(seq: i64, op: VarDictionary) -> PackedByteArray {
        super::inventory::operation(seq, &op)
    }

    /// The sub-kind every inventory request starts with.
    #[func]
    fn read_inv_ask(mut r: Bits) -> i64 {
        r.bind_mut().cursor(|r| r.read_bits(2))
    }

    #[func]
    fn read_inv_op(r: Bits) -> VarDictionary {
        read(r, |r| {
            vdict! { "seq" => r.read_varint(), "op" => &super::inventory::read_op(r) }
        })
    }

    #[func]
    fn write_inv_resync(seq: i64) -> PackedByteArray {
        resync(seq)
    }

    #[func]
    fn read_inv_resync(r: Bits) -> VarDictionary {
        read(r, |r| vdict! { "seq" => r.read_varint() })
    }

    #[func]
    fn write_inv_buy(item_id: StringName) -> PackedByteArray {
        buy(&item_id.to_string())
    }

    #[func]
    fn read_inv_buy(r: Bits) -> VarDictionary {
        read(r, |r| vdict! { "item" => &StringName::from(&text(r, 64)) })
    }

    #[func]
    fn write_inv_ack(seq: i64, ok: bool, reason: GString) -> PackedByteArray {
        ack(seq, ok, &reason.to_string())
    }

    /// The sub-kind every inventory event starts with.
    #[func]
    fn read_inv_tell(mut r: Bits) -> i64 {
        r.bind_mut().cursor(|r| r.read_bits(2))
    }

    #[func]
    fn read_inv_ack(r: Bits) -> VarDictionary {
        read(r, |r| {
            vdict! {
                "seq" => r.read_varint(),
                "accepted" => yes(r),
                "reason" => &text(r, 120),
            }
        })
    }

    #[func]
    fn write_inv_doc(through_seq: i64, doc: VarDictionary) -> PackedByteArray {
        bag(through_seq, &doc.to_variant())
    }

    #[func]
    fn read_inv_doc(r: Bits) -> VarDictionary {
        read(r, |r| {
            let through = r.read_varint();
            let text = text(r, 12000);
            match super::joins::json(&text).filter(|_| !r.exhausted) {
                Some(doc) => vdict! { "through" => through, "doc" => &doc },
                None => refused(),
            }
        })
    }

    #[func]
    fn write_launch(
        serial: i64,
        spawn: Obj,
        owner_id: StringName,
        sticks: bool,
    ) -> PackedByteArray {
        launch(serial, &spawn, &owner_id.to_variant(), sticks)
    }

    #[func]
    fn read_launch(r: Bits) -> VarDictionary {
        let factory = script(SPAWN);
        read(r, |r| {
            let (serial, spawn, owner) = read_launch(factory, r);
            vdict! { "serial" => serial, "spawn" => &spawn.to_variant(), "owner_id" => &owner }
        })
    }

    #[func]
    fn write_detonate(
        serial: i64,
        at: Vector3,
        radius: f64,
        #[opt(default = 0)] fx: i64,
        #[opt(default = 0.0)] seconds: f64,
    ) -> PackedByteArray {
        detonate(serial, at, radius, fx, seconds)
    }

    #[func]
    fn read_detonate(r: Bits) -> VarDictionary {
        read(r, |r| {
            let mut out = vdict! {
                "serial" => r.read_varint(),
                "position" => pos(r),
                "radius" => r.read_float32(),
            };
            let fx = r.read_bits(2);
            out.set("fx", fx);
            out.set("seconds", if fx > 0 { r.read_float32() } else { 0. });
            out
        })
    }

    #[func]
    fn write_blind(seconds: f64, #[opt(default = 1.0)] strength: f64) -> PackedByteArray {
        blind(seconds, strength)
    }

    #[func]
    fn read_blind(r: Bits) -> VarDictionary {
        read(r, |r| {
            vdict! {
                "seconds" => r.read_float32(),
                "strength" => r.read_float_range(0., 1., 5),
            }
        })
    }

    #[func]
    fn write_addon(addon: GString, body: VarDictionary) -> PackedByteArray {
        self::addon(&addon.to_string(), &body)
    }

    /// `ok` is false for a body that is not a JSON object.
    #[func]
    fn read_addon(r: Bits) -> VarDictionary {
        read(r, |r| {
            let addon = text(r, 48);
            let body = super::joins::json(&text(r, 900));
            let ok = body.is_some() && !r.exhausted;
            vdict! { "addon" => &addon, "body" => &body.unwrap_or_default(), "ok" => ok }
        })
    }

    #[func]
    fn write_builds(list: AnyArray) -> PackedByteArray {
        builds(&list)
    }

    #[func]
    fn read_builds(r: Bits) -> VarDictionary {
        read(r, |r| {
            let mut rows: Array<VarDictionary> = Array::new();
            for _ in 0..r.read_bits(7).min(BUILDS_MAX as i64) {
                rows.push(&vdict! {
                    "name" => &text(r, 32),
                    "props" => r.read_bits(8),
                    "custom" => yes(r),
                });
            }
            vdict! { "builds" => &rows }
        })
    }

    #[func]
    fn write_selection(
        net_id: i64,
        prop_name: GString,
        settings: VarDictionary,
        refused: GString,
    ) -> PackedByteArray {
        selection(
            net_id,
            &prop_name.to_string(),
            &settings.to_variant(),
            &refused.to_string(),
        )
    }

    #[func]
    fn read_selection(r: Bits) -> VarDictionary {
        read(r, |r| {
            let net_id = r.read_varint();
            let name = text(r, 64);
            let settings = text(r, 512);
            let why = text(r, 256);
            let settings = if settings.is_empty() {
                Some(VarDictionary::new())
            } else {
                super::joins::json(&settings)
            };
            match settings.filter(|_| !r.exhausted) {
                Some(settings) => vdict! {
                    "net_id" => net_id,
                    "name" => &name,
                    "settings" => &settings,
                    "refused" => &why,
                },
                None => refused(),
            }
        })
    }

    #[func]
    fn write_shatter(at: Vector3, material: i64) -> PackedByteArray {
        shatter(at, material)
    }

    #[func]
    fn read_shatter(r: Bits) -> VarDictionary {
        read(
            r,
            |r| vdict! { "at" => pos(r), "material" => r.read_bits(3) },
        )
    }

    #[func]
    fn write_hit(
        victim: i64,
        amount: f64,
        point: Vector3,
        killed: bool,
        headshot: bool,
    ) -> PackedByteArray {
        hit(victim, amount, point, killed, headshot)
    }

    #[func]
    fn read_hit(r: Bits) -> VarDictionary {
        read(r, |r| {
            let mut out = vdict! {
                "victim" => r.read_bits(4) * STRIDE + r.read_bits(32),
                "amount" => r.read_float_range(0., 1000., 14),
                "point" => pos(r),
            };
            let flags = r.read_bits(2);
            out.set("killed", flags & 1 != 0);
            out.set("headshot", flags & 2 != 0);
            out
        })
    }

    #[func]
    fn read_point(payload: GString) -> Vector3 {
        super::tools::point(&payload)
    }
}
