//! Fatal Contact event bodies share gs-net's native bit cursor, including unaligned fields,
//! bounded strings and the optional fields appended to earlier versions of the wire.

use crate::game_frame::num;
use crate::net_bits::stream::{GSSimNetReader, write_text};
use crate::net_glue::int;
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};

const WORLD: f64 = 4096.0;

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimFcEventWire {}

fn text(reader: &mut Reader, limit: i64) -> GString {
    PackedByteArray::from(reader.read_bytes(limit)).get_string_from_utf8()
}

fn vec(reader: &mut Reader, extent: f64, bits: i64) -> Vector3 {
    let [x, y, z] = reader.read_vec3_range(-extent, extent, bits);
    Vector3::new(x, y, z)
}

fn write_vec(writer: &mut Writer, v: Vector3, extent: f64, bits: i64) {
    writer.write_vec3_range([v.x, v.y, v.z], -extent, extent, bits);
}

fn write_at(writer: &mut Writer, at: Transform3D) {
    write_vec(writer, at.origin, WORLD, 20);
    let q = at.basis.get_quaternion();
    writer.write_quaternion([q.x, q.y, q.z, q.w], 9);
}

fn read_at(reader: &mut Reader) -> Transform3D {
    let origin = vec(reader, WORLD, 20);
    let [x, y, z, w] = reader.read_quaternion(9);
    Transform3D::new(Basis::from_quaternion(Quaternion::new(x, y, z, w)), origin)
}

fn row(reader: &mut Reader, fields: impl FnOnce(&mut Reader, &mut VarDictionary)) -> VarDictionary {
    let mut out = VarDictionary::new();
    fields(reader, &mut out);
    out.set("ok", !reader.exhausted);
    out
}

#[godot_api]
impl GSSimFcEventWire {
    #[func]
    pub(crate) fn write_hello(
        tick_rate: i64,
        session_id: i64,
        peer_id: i64,
        server_tick: i64,
        map_name: GString,
        score_limit: i64,
        time_limit_sec: f64,
        snapshot_rate: i64,
    ) -> PackedByteArray {
        let mut w = Writer::new();
        w.write_bits(tick_rate, 8);
        w.write_varint(session_id);
        w.write_varint(peer_id);
        w.write_bits(server_tick, 32);
        write_text(&mut w, &map_name.to_string(), 64);
        w.write_bits(score_limit, 16);
        w.write_float32(time_limit_sec);
        w.write_bits(snapshot_rate.clamp(0, 255), 8);
        PackedByteArray::from(w.bytes)
    }
    #[func]
    fn read_hello(mut reader: Gd<GSSimNetReader>) -> VarDictionary {
        reader.bind_mut().cursor(|r| {
            row(r, |r, out| {
                out.set("tick_rate", r.read_bits(8));
                out.set("session_id", r.read_varint());
                out.set("peer_id", r.read_varint());
                out.set("server_tick", r.read_bits(32));
                out.set("map_name", &text(r, 64));
                out.set("score_limit", r.read_bits(16));
                out.set("time_limit_sec", r.read_float32());
                out.set("snapshot_rate", r.read_bits(8));
            })
        })
    }
    #[func]
    pub(crate) fn write_leave(session_id: i64) -> PackedByteArray {
        let mut w = Writer::new();
        w.write_varint(session_id);
        PackedByteArray::from(w.bytes)
    }
    #[func]
    pub(crate) fn read_leave(mut reader: Gd<GSSimNetReader>) -> VarDictionary {
        reader.bind_mut().cursor(|r| {
            row(r, |r, out| {
                out.set("session_id", r.read_varint());
            })
        })
    }
    #[func]
    pub(crate) fn write_npc_gone(net_id: i64) -> PackedByteArray {
        let mut w = Writer::new();
        w.write_varint(net_id);
        PackedByteArray::from(w.bytes)
    }
    #[func]
    pub(crate) fn read_npc_gone(mut reader: Gd<GSSimNetReader>) -> VarDictionary {
        reader.bind_mut().cursor(|r| {
            row(r, |r, out| {
                out.set("net_id", r.read_varint());
            })
        })
    }
    #[func]
    pub(crate) fn write_bullet_end(id: i64) -> PackedByteArray {
        let mut w = Writer::new();
        w.write_varint(id);
        PackedByteArray::from(w.bytes)
    }
    #[func]
    pub(crate) fn read_bullet_end(mut reader: Gd<GSSimNetReader>) -> VarDictionary {
        reader.bind_mut().cursor(|r| {
            row(r, |r, out| {
                out.set("id", r.read_varint());
            })
        })
    }
    #[func]
    pub(crate) fn write_prop_act(act: i64, yaw: f64, pitch: f64) -> PackedByteArray {
        let mut w = Writer::new();
        w.write_bits(act, 3);
        w.write_angle(yaw, 12);
        w.write_angle(pitch, 12);
        PackedByteArray::from(w.bytes)
    }
    #[func]
    pub(crate) fn read_prop_act(mut reader: Gd<GSSimNetReader>) -> VarDictionary {
        reader.bind_mut().cursor(|r| {
            row(r, |r, out| {
                out.set("act", r.read_bits(3));
                out.set("yaw", r.read_angle(12));
                out.set("pitch", r.read_angle(12));
            })
        })
    }
    #[func]
    pub(crate) fn write_fov(degrees: f64) -> PackedByteArray {
        let mut w = Writer::new();
        w.write_bits(degrees.round().clamp(0.0, 255.0) as i64, 8);
        PackedByteArray::from(w.bytes)
    }
    #[func]
    pub(crate) fn read_fov(mut reader: Gd<GSSimNetReader>) -> f64 {
        reader.bind_mut().cursor(|r| {
            let degrees = r.read_bits(8);
            if r.exhausted { 0.0 } else { degrees as f64 }
        })
    }
    #[func]
    fn write_weapon_drop(
        id: i64,
        weapon_index: i64,
        magazine: i64,
        reserve: i64,
        at: Transform3D,
        velocity: Vector3,
        seconds: f64,
        rest: bool,
        team: i64,
    ) -> PackedByteArray {
        let mut w = Writer::new();
        w.write_varint(id);
        w.write_varint(weapon_index);
        w.write_varint(magazine);
        w.write_varint(reserve);
        write_at(&mut w, at);
        write_vec(&mut w, velocity, 64.0, 12);
        w.write_varint(seconds.max(0.0).ceil() as i64);
        w.write_bits(i64::from(rest), 1);
        w.write_varint(team);
        PackedByteArray::from(w.bytes)
    }

    #[func]
    fn read_weapon_drop(mut reader: Gd<GSSimNetReader>) -> VarDictionary {
        reader.bind_mut().cursor(|r| {
            row(r, |r, out| {
                out.set("id", r.read_varint());
                out.set("weapon", r.read_varint());
                out.set("magazine", r.read_varint());
                out.set("reserve", r.read_varint());
                out.set("at", read_at(r));
                out.set("velocity", vec(r, 64.0, 12));
                out.set("seconds", r.read_varint());
                out.set("rest", r.read_bits(1) != 0);
                out.set("team", r.read_varint());
            })
        })
    }

    #[func]
    fn write_weapon_settled(id: i64, at: Transform3D) -> PackedByteArray {
        let mut w = Writer::new();
        w.write_varint(id);
        write_at(&mut w, at);
        PackedByteArray::from(w.bytes)
    }

    #[func]
    fn read_weapon_settled(mut reader: Gd<GSSimNetReader>) -> VarDictionary {
        reader.bind_mut().cursor(|r| {
            row(r, |r, out| {
                out.set("id", r.read_varint());
                out.set("at", read_at(r));
            })
        })
    }

    #[func]
    fn write_kill(
        killer_id: i64,
        victim_id: i64,
        weapon: GString,
        headshot: bool,
        critical: bool,
        death: Option<Gd<Object>>,
    ) -> PackedByteArray {
        let mut w = Writer::new();
        w.write_varint(killer_id);
        w.write_varint(victim_id);
        write_text(&mut w, &weapon.to_string(), 32);
        w.write_bits(i64::from(headshot), 1);
        w.write_bits(i64::from(critical), 1);
        if let Some(death) = death {
            write_text(&mut w, &death.get("reaction").stringify().to_string(), 24);
            w.write_varint(int(&death.get("roll_seed")));
            w.write_varint((num(&death, "damage").round() as i64).clamp(0, 10000));
            let dir = death
                .get("direction")
                .try_to::<Vector3>()
                .unwrap_or(Vector3::ZERO);
            let has_dir = dir.length_squared() > 0.0001;
            w.write_bits(i64::from(has_dir), 1);
            if has_dir {
                w.write_direction([dir.x, dir.y, dir.z], 10);
            }
            w.write_bits(i64::from(death.get("headshot").booleanize()), 1);
            w.write_varint(int(&death.get("parts")).saturating_add(1));
        }
        PackedByteArray::from(w.bytes)
    }

    #[func]
    fn read_kill(mut reader: Gd<GSSimNetReader>) -> VarDictionary {
        reader.bind_mut().cursor(|r| {
            row(r, |r, out| {
                out.set("killer_id", r.read_varint());
                out.set("victim_id", r.read_varint());
                out.set("weapon", &text(r, 32));
                out.set("headshot", r.read_bits(1) != 0);
                out.set("critical", r.bit_pos < r.end && r.read_bits(1) != 0);
                if r.end - r.bit_pos >= 8 {
                    let mut reaction = text(r, 24);
                    if reaction.is_empty() {
                        reaction = GString::from("limp")
                    }
                    out.set("death_reaction", &reaction);
                    out.set("death_seed", r.read_varint());
                    out.set("death_damage", r.read_varint() as f64);
                    let direction = if r.read_bits(1) != 0 {
                        let [x, y, z] = r.read_direction(10);
                        Vector3::new(x, y, z)
                    } else {
                        Vector3::ZERO
                    };
                    out.set("death_dir", direction);
                    r.read_bits(1);
                    let parts = if r.end - r.bit_pos >= 8 {
                        r.read_varint().saturating_sub(1)
                    } else {
                        -1
                    };
                    out.set("death_parts", parts);
                }
            })
        })
    }

    #[func]
    pub(crate) fn write_match(
        state: i64,
        remaining_ticks: i64,
        round_number: i64,
        score_limit: i64,
    ) -> PackedByteArray {
        let mut w = Writer::new();
        w.write_bits(state, 4);
        w.write_svarint(remaining_ticks);
        w.write_bits(round_number, 16);
        if score_limit >= 0 {
            w.write_bits(score_limit, 16)
        }
        PackedByteArray::from(w.bytes)
    }
    #[func]
    pub(crate) fn read_match(mut reader: Gd<GSSimNetReader>) -> VarDictionary {
        reader.bind_mut().cursor(|r| {
            row(r, |r, out| {
                out.set("state", r.read_bits(4));
                out.set("remaining_ticks", r.read_svarint());
                out.set("round", r.read_bits(16));
                if !r.exhausted && r.end - r.bit_pos >= 8 {
                    out.set("score_limit", r.read_bits(16));
                }
            })
        })
    }
    #[func]
    pub(crate) fn write_scores(rows: AnyArray, team_scores: AnyDictionary) -> PackedByteArray {
        let mut w = Writer::new();
        w.write_varint(rows.len() as i64);
        for row in rows.iter_shared() {
            let Some(row) = row.try_to::<AnyDictionary>().ok() else {
                continue;
            };
            let field = |name: &str| row.get(name).map_or(0, |v| int(&v));
            for name in ["session_id", "kills", "deaths", "assists"] {
                w.write_varint(field(name))
            }
            w.write_svarint(field("score"));
            w.write_varint(field("objectives"));
        }
        w.write_varint(team_scores.len() as i64);
        for (team, score) in team_scores.iter_shared() {
            w.write_varint(int(&team));
            w.write_svarint(int(&score));
        }
        PackedByteArray::from(w.bytes)
    }
    #[func]
    pub(crate) fn read_scores(mut reader: Gd<GSSimNetReader>) -> VarDictionary {
        reader.bind_mut().cursor(|r| {
            row(r, |r, out| {
                let mut rows = Array::<VarDictionary>::new();
                let mut teams = VarDictionary::new();
                let count = r.read_varint();
                if !(0..=512).contains(&count) {
                    r.exhausted = true;
                }
                if !r.exhausted {
                    for _ in 0..count {
                        let mut one = VarDictionary::new();
                        for name in ["session_id", "kills", "deaths", "assists"] {
                            one.set(name, r.read_varint());
                        }
                        one.set("score", r.read_svarint());
                        one.set("objectives", r.read_varint());
                        rows.push(&one);
                    }
                    let count = r.read_varint();
                    if !(0..=512).contains(&count) {
                        r.exhausted = true;
                    }
                    if !r.exhausted {
                        for _ in 0..count {
                            teams.set(r.read_varint(), r.read_svarint());
                        }
                    }
                }
                out.set("rows", &rows);
                out.set("teams", &teams);
            })
        })
    }
    #[func]
    pub(crate) fn write_notice(text: GString) -> PackedByteArray {
        let mut w = Writer::new();
        write_text(&mut w, &text.to_string(), 256);
        PackedByteArray::from(w.bytes)
    }
    #[func]
    pub(crate) fn read_notice(mut reader: Gd<GSSimNetReader>) -> VarDictionary {
        reader.bind_mut().cursor(|r| {
            row(r, |r, out| {
                out.set("text", &text(r, 256));
            })
        })
    }
    #[func]
    pub(crate) fn write_name(display_name: GString) -> PackedByteArray {
        let mut w = Writer::new();
        write_text(&mut w, &display_name.to_string(), 64);
        PackedByteArray::from(w.bytes)
    }
    #[func]
    fn read_name(mut reader: Gd<GSSimNetReader>) -> VarDictionary {
        reader.bind_mut().cursor(|r| {
            row(r, |r, out| {
                out.set("display_name", &text(r, 64));
            })
        })
    }
    #[func]
    pub(crate) fn write_vote(cue: GString, seconds_left: i64, runoff: bool) -> PackedByteArray {
        let mut w = Writer::new();
        write_text(&mut w, &cue.to_string(), 32);
        w.write_bits(seconds_left.clamp(0, 255), 8);
        w.write_bits(i64::from(runoff), 1);
        PackedByteArray::from(w.bytes)
    }
    #[func]
    pub(crate) fn read_vote(mut reader: Gd<GSSimNetReader>) -> VarDictionary {
        reader.bind_mut().cursor(|r| {
            row(r, |r, out| {
                out.set("cue", &text(r, 32));
                out.set("seconds_left", r.read_bits(8));
                out.set("runoff", r.read_bits(1) != 0);
            })
        })
    }
    #[func]
    pub(crate) fn write_npc(net_id: i64, kind_id: StringName, at: Vector3) -> PackedByteArray {
        let mut w = Writer::new();
        w.write_varint(net_id);
        write_text(&mut w, &kind_id.to_string(), 64);
        write_vec(&mut w, at, WORLD, 24);
        PackedByteArray::from(w.bytes)
    }
    #[func]
    pub(crate) fn read_npc(mut reader: Gd<GSSimNetReader>) -> VarDictionary {
        reader.bind_mut().cursor(|r| {
            row(r, |r, out| {
                out.set("net_id", r.read_varint());
                out.set("kind_id", &StringName::from(&text(r, 64)));
                out.set("position", vec(r, WORLD, 24));
            })
        })
    }
    #[func]
    pub(crate) fn write_rules(rules: AnyDictionary) -> PackedByteArray {
        let mut w = Writer::new();
        w.write_varint(rules.len() as i64);
        for (key, value) in rules.iter_shared() {
            write_text(&mut w, &key.stringify().to_string(), 32);
            w.write_float32(crate::game_frame::float(&value));
        }
        PackedByteArray::from(w.bytes)
    }
    #[func]
    pub(crate) fn read_rules(mut reader: Gd<GSSimNetReader>) -> VarDictionary {
        reader.bind_mut().cursor(|r| {
            row(r, |r, out| {
                let mut rules = VarDictionary::new();
                let count = r.read_varint();
                if count < 0 {
                    r.exhausted = true;
                }
                for _ in 0..count {
                    let key = text(r, 32);
                    let value = r.read_float32();
                    if r.exhausted {
                        break;
                    }
                    rules.set(&key, value);
                }
                out.set("rules", &rules);
            })
        })
    }
    #[func]
    pub(crate) fn write_jail(
        enabled: bool,
        open_ticks: i64,
        cooldown_ticks: i64,
        opened_at: i64,
    ) -> PackedByteArray {
        let mut w = Writer::new();
        w.write_bits(i64::from(enabled), 1);
        w.write_varint(open_ticks);
        w.write_varint(cooldown_ticks);
        w.write_varint(opened_at.saturating_add(1));
        PackedByteArray::from(w.bytes)
    }
    #[func]
    pub(crate) fn read_jail(mut reader: Gd<GSSimNetReader>) -> VarDictionary {
        reader.bind_mut().cursor(|r| {
            row(r, |r, out| {
                out.set("enabled", r.read_bits(1) == 1);
                out.set("open_ticks", r.read_varint());
                out.set("cooldown_ticks", r.read_varint());
                out.set("opened_at", r.read_varint().saturating_sub(1));
            })
        })
    }
    #[func]
    pub(crate) fn write_drop(
        id: i64,
        kind: i64,
        value: i64,
        from: Vector3,
        at: Vector3,
    ) -> PackedByteArray {
        let mut w = Writer::new();
        w.write_varint(id);
        w.write_bits(kind, 4);
        w.write_bits(value.clamp(0, 65535), 16);
        for v in [from, at] {
            for n in [v.x, v.y, v.z] {
                w.write_float32(f64::from(n));
            }
        }
        PackedByteArray::from(w.bytes)
    }
    #[func]
    pub(crate) fn read_drop(mut reader: Gd<GSSimNetReader>) -> VarDictionary {
        reader.bind_mut().cursor(|r| {
            row(r, |r, out| {
                out.set("id", r.read_varint());
                out.set("kind", r.read_bits(4));
                out.set("value", r.read_bits(16));
                for name in ["from", "at"] {
                    out.set(
                        name,
                        Vector3::new(
                            r.read_float32() as f32,
                            r.read_float32() as f32,
                            r.read_float32() as f32,
                        ),
                    );
                }
            })
        })
    }
    #[func]
    pub(crate) fn write_taken(id: i64, taker: i64) -> PackedByteArray {
        let mut w = Writer::new();
        w.write_varint(id);
        w.write_varint(taker);
        PackedByteArray::from(w.bytes)
    }
    #[func]
    pub(crate) fn read_taken(mut reader: Gd<GSSimNetReader>) -> VarDictionary {
        reader.bind_mut().cursor(|r| {
            row(r, |r, out| {
                out.set("id", r.read_varint());
                out.set("taker", r.read_varint());
            })
        })
    }
    #[func]
    pub(crate) fn write_launch(spawn: Gd<Object>, weapon_index: i64) -> PackedByteArray {
        let mut w = Writer::new();
        w.write_varint(int(&spawn.get("owner_entity")));
        w.write_varint(weapon_index);
        write_vec(&mut w, spawn.get("origin").to(), WORLD, 24);
        write_vec(&mut w, spawn.get("velocity").to(), 64.0, 16);
        w.write_float_range(num(&spawn, "gravity_scale"), 0.0, 4.0, 8);
        w.write_varint(int(&spawn.get("fuse_ticks")));
        w.write_varint(int(&spawn.get("life_ticks")).max(1));
        w.write_varint(int(&spawn.get("tick")));
        PackedByteArray::from(w.bytes)
    }
    #[func]
    pub(crate) fn read_launch(mut reader: Gd<GSSimNetReader>) -> VarDictionary {
        reader.bind_mut().cursor(|r| {
            row(r, |r, out| {
                out.set("owner", r.read_varint());
                out.set("weapon", r.read_varint());
                out.set("origin", vec(r, WORLD, 24));
                out.set("velocity", vec(r, 64.0, 16));
                out.set("gravity", r.read_float_range(0.0, 4.0, 8));
                out.set("fuse", r.read_varint());
                out.set("life", r.read_varint());
                out.set("tick", r.read_varint());
            })
        })
    }
    #[func]
    pub(crate) fn write_bullet(
        id: i64,
        owner: i64,
        weapon_index: i64,
        origin: Vector3,
        velocity: Vector3,
    ) -> PackedByteArray {
        let mut w = Writer::new();
        w.write_varint(id);
        w.write_varint(owner);
        w.write_varint(weapon_index);
        write_vec(&mut w, origin, WORLD, 24);
        write_vec(&mut w, velocity, 1500.0, 16);
        PackedByteArray::from(w.bytes)
    }
    #[func]
    pub(crate) fn read_bullet(mut reader: Gd<GSSimNetReader>) -> VarDictionary {
        reader.bind_mut().cursor(|r| {
            row(r, |r, out| {
                out.set("id", r.read_varint());
                out.set("owner", r.read_varint());
                out.set("weapon", r.read_varint());
                out.set("origin", vec(r, WORLD, 24));
                out.set("velocity", vec(r, 1500.0, 16));
            })
        })
    }
    #[func]
    pub(crate) fn write_hit(
        victim_id: i64,
        amount: f64,
        point: Vector3,
        headshot: bool,
        lethal: bool,
        shot_tick: i64,
    ) -> PackedByteArray {
        let mut w = Writer::new();
        w.write_varint(victim_id);
        w.write_bits((amount.round() as i64).clamp(0, 4095), 12);
        write_vec(&mut w, point, WORLD, 20);
        w.write_bits(i64::from(headshot), 1);
        w.write_bits(i64::from(lethal), 1);
        w.write_varint(shot_tick.saturating_add(1));
        PackedByteArray::from(w.bytes)
    }
    #[func]
    pub(crate) fn read_hit(mut reader: Gd<GSSimNetReader>) -> VarDictionary {
        reader.bind_mut().cursor(|r| {
            row(r, |r, out| {
                out.set("victim_id", r.read_varint());
                out.set("amount", r.read_bits(12));
                out.set("point", vec(r, WORLD, 20));
                out.set("headshot", r.read_bits(1) != 0);
                out.set("lethal", r.read_bits(1) != 0);
                out.set(
                    "shot_tick",
                    if !r.exhausted && r.end - r.bit_pos >= 8 {
                        r.read_varint().saturating_sub(1)
                    } else {
                        -1
                    },
                );
            })
        })
    }
    #[func]
    pub(crate) fn write_stomp(
        attacker: i64,
        victim: i64,
        fall_speed: f64,
        point: Vector3,
        sound: GString,
        effect: GString,
    ) -> PackedByteArray {
        let mut w = Writer::new();
        w.write_varint(attacker);
        w.write_varint(victim);
        w.write_bits((fall_speed.round() as i64).clamp(0, 255), 8);
        write_vec(&mut w, point, WORLD, 20);
        write_text(&mut w, &sound.to_string(), 64);
        write_text(&mut w, &effect.to_string(), 64);
        PackedByteArray::from(w.bytes)
    }
    #[func]
    pub(crate) fn read_stomp(mut reader: Gd<GSSimNetReader>) -> VarDictionary {
        reader.bind_mut().cursor(|r| {
            row(r, |r, out| {
                out.set("attacker_id", r.read_varint());
                out.set("victim_id", r.read_varint());
                out.set("fall_speed", r.read_bits(8) as f64);
                out.set("point", vec(r, WORLD, 20));
                out.set("sound", &text(r, 64));
                out.set("effect", &text(r, 64));
            })
        })
    }
    #[func]
    pub(crate) fn write_grenade_fx(
        fx: i64,
        point: Vector3,
        radius: f64,
        seconds: f64,
        victim: i64,
        strength: f64,
    ) -> PackedByteArray {
        let mut w = Writer::new();
        w.write_bits(fx.clamp(0, 3), 2);
        write_vec(&mut w, point, WORLD, 20);
        w.write_float_range(radius, 0.0, 63.75, 8);
        w.write_float_range(seconds, 0.0, 127.5, 8);
        w.write_varint(victim);
        w.write_float_range(strength, 0.0, 1.0, 5);
        PackedByteArray::from(w.bytes)
    }
    #[func]
    pub(crate) fn read_grenade_fx(mut reader: Gd<GSSimNetReader>) -> VarDictionary {
        reader.bind_mut().cursor(|r| {
            row(r, |r, out| {
                out.set("fx", r.read_bits(2));
                out.set("position", vec(r, WORLD, 20));
                out.set("radius", r.read_float_range(0.0, 63.75, 8));
                out.set("seconds", r.read_float_range(0.0, 127.5, 8));
                out.set("victim", r.read_varint());
                out.set("strength", r.read_float_range(0.0, 1.0, 5));
            })
        })
    }
    #[func]
    pub(crate) fn write_toys(map_id: StringName, net_ids: PackedInt64Array) -> PackedByteArray {
        let mut w = Writer::new();
        write_text(&mut w, &map_id.to_string(), 64);
        w.write_varint(net_ids.len() as i64);
        for &id in net_ids.as_slice() {
            w.write_varint(id)
        }
        PackedByteArray::from(w.bytes)
    }
    #[func]
    pub(crate) fn read_toys(mut reader: Gd<GSSimNetReader>) -> VarDictionary {
        reader.bind_mut().cursor(|r| {
            row(r, |r, out| {
                out.set("map_id", &StringName::from(&text(r, 64)));
                let count = r.read_varint();
                let mut ids = PackedInt64Array::new();
                if !(0..=256).contains(&count) {
                    r.exhausted = true;
                } else {
                    for _ in 0..count {
                        ids.push(r.read_varint());
                    }
                }
                out.set("ids", &ids);
            })
        })
    }
    #[func]
    pub(crate) fn write_award(
        killer_id: i64,
        victim_id: i64,
        points: i64,
        streak: i64,
        medals: AnyArray,
    ) -> PackedByteArray {
        let mut w = Writer::new();
        w.write_varint(killer_id);
        w.write_varint(victim_id);
        w.write_bits(points.clamp(0, 65535), 16);
        w.write_bits(streak.clamp(0, 255), 8);
        let count = medals.len().min(12);
        w.write_bits(count as i64, 4);
        for medal in medals.iter_shared().take(count) {
            w.write_bits(int(&medal).clamp(0, 31), 5)
        }
        PackedByteArray::from(w.bytes)
    }
    #[func]
    pub(crate) fn read_award(mut reader: Gd<GSSimNetReader>) -> VarDictionary {
        reader.bind_mut().cursor(|r| {
            row(r, |r, out| {
                out.set("killer_id", r.read_varint());
                out.set("victim_id", r.read_varint());
                out.set("points", r.read_bits(16));
                out.set("streak", r.read_bits(8));
                let mut medals = Array::<i64>::new();
                for _ in 0..r.read_bits(4).min(12) {
                    medals.push(r.read_bits(5));
                }
                out.set("medals", &medals);
            })
        })
    }
}

static BRIDGE: crate::stock::Stock = crate::stock::Stock::new(
    "fc_net_bridge.gd",
    &["_on_event", "_on_request", "_on_world_event"],
);

/// The common message handlers. A game that registered its own callable receives the original message.
pub(crate) fn dispatch(handler: &Callable, message: &Variant) -> bool {
    use crate::game_frame::obj;
    use crate::net_glue::{flag, whole};
    let Some(bridge) = handler.object() else {
        return false;
    };
    if !BRIDGE.extends(&bridge) {
        return false;
    }
    let Some(method) = handler.method_name() else {
        return false;
    };
    let hooks = BRIDGE.own(&bridge);
    let Ok(message) = message.try_to::<Gd<Object>>() else {
        return false;
    };
    let Some(net) = obj(&bridge, "net") else {
        return true;
    };
    if !matches!(method.to_string().as_str(), "_on_event" | "_on_request") {
        return false;
    }
    let kind = whole(&message, "kind");
    let name = crate::net_packets::stock_name(&message);
    if method == "_on_request"
        && hooks & 2 == 0
        && name
            .as_ref()
            .is_some_and(|v| v.stringify().to_string() == "arena.request")
    {
        let peer = whole(&message, "sender_peer_id");
        if peer <= 0 || !flag(&net, "is_server") {
            return true;
        }
        if kind == 0 || kind == 1 {
            bridge
                .get("_tick_asks")
                .call("append", &[varray![peer, kind].to_variant()]);
            return true;
        }
        return false;
    }
    if method != "_on_event"
        || hooks & 1 != 0
        || !name.is_some_and(|v| v.stringify().to_string() == "arena.event")
    {
        return false;
    }
    if flag(&net, "is_server") || obj(&bridge, "game").is_none() {
        return true;
    }
    GSSimFcEventWire::emit_event(
        bridge,
        kind,
        message.get("body").try_to().unwrap_or_default(),
    )
}

#[godot_api(secondary)]
impl GSSimFcEventWire {
    #[func]
    fn emit_event(mut bridge: Gd<Object>, kind: i64, body: PackedByteArray) -> bool {
        if !matches!(kind, 4 | 6 | 7 | 14 | 15 | 21 | 22) {
            return false;
        }
        let mut reader = GSSimNetReader::new_gd();
        reader.bind_mut()._bytes = body;
        let (signal, decoded) = match kind {
            4 => ("match_received", GSSimFcEventWire::read_match(reader)),
            6 => ("notice_received", GSSimFcEventWire::read_notice(reader)),
            7 => ("vote_received", GSSimFcEventWire::read_vote(reader)),
            14 => ("hit_received", GSSimFcEventWire::read_hit(reader)),
            15 => ("award_received", GSSimFcEventWire::read_award(reader)),
            21 => ("stomp_received", GSSimFcEventWire::read_stomp(reader)),
            22 => (
                "grenade_fx_received",
                GSSimFcEventWire::read_grenade_fx(reader),
            ),
            _ => return false,
        };
        if decoded.get("ok").is_some_and(|v| v.booleanize()) {
            let arg = if kind == 6 {
                decoded.get("text").unwrap_or_default()
            } else {
                decoded.to_variant()
            };
            bridge.emit_signal(signal, &[arg]);
        }
        true
    }
}
