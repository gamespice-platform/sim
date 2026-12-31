//! The bowl's reliable messages as one table: every kind is a row of fields, read and written by the same walk. The hot
//! kinds are written and read in place by `outgoing` and `events`; the suites hold them to this table.
use super::GSSimBusesNet;
use crate::net_bits::stream::write_text;
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};
type Obj = Gd<Object>;

enum Field {
    /// A whole number, 0 and up.
    Num(&'static str),
    /// A whole number in this many bits.
    Bits(&'static str, i64),
    /// A number in 0..max, in this many bits.
    Range(&'static str, f64, i64),
    /// Text of at most this many bytes.
    Text(&'static str, i64),
    /// The same at a message's end: an older server may not send it, and then it is empty.
    Last(&'static str, i64),
    Flag(&'static str),
    At(&'static str),
    /// A list of net ids, 256 at most.
    Ids(&'static str),
    /// How a body falls, when there is one.
    Fall(&'static str),
}
use Field::*;

pub(super) const HELLO: i64 = 0;
pub(super) const JOIN: i64 = 1;
pub(super) const LEAVE: i64 = 2;
pub(super) const TEAM: i64 = 3;
pub(super) const PROP: i64 = 4;
pub(super) const PROP_GONE: i64 = 5;
pub(super) const CLOCK: i64 = 7;
pub(super) const NOTICE: i64 = 11;
pub(super) const CHAT: i64 = 12;
pub(super) const BOWL: i64 = 14;
pub(super) const TOYS: i64 = 15;
/// A request's kind is its number after these.
pub(super) const ASK: i64 = 100;

fn row(kind: i64) -> &'static [Field] {
    match kind {
        HELLO => &[
            Num("player_id"),
            Bits("tick_rate", 9),
            Num("server_tick"),
            Range("arena_radius", 512., 16),
            Range("round_seconds", 900., 14),
            Text("hook_layout", 32),
            Range("courtyard_west_lane", 64., 16),
            Text("district", 32),
            Flag("south_run"),
            Last("bowl_id", 32),
        ],
        JOIN => &[
            Num("player_id"),
            Num("net_id"),
            Text("name", 64),
            Bits("team", 2),
            Text("avatar", 1024),
        ],
        LEAVE => &[Num("player_id")],
        TEAM => &[Num("player_id"), Bits("team", 2)],
        PROP => &[
            Num("net_id"),
            Text("kind_id", 64),
            At("position"),
            Flag("vehicle"),
        ],
        PROP_GONE => &[Num("net_id"), Text("reason", 64)],
        6 => &[Num("player_id"), Num("net_id"), Flag("seated")],
        CLOCK => &[
            Num("round"),
            Range("elapsed", 900., 14),
            Bits("cover", 10),
            Bits("alive", 8),
            Flag("playable"),
            Num("drivers_won"),
            Num("runners_won"),
        ],
        8 => &[Num("round"), Flag("began"), Bits("winner", 2)],
        9 => &[Num("player_id"), Num("by"), Fall("death")],
        10 => &[At("position"), Range("radius", 64., 12)],
        NOTICE => &[Text("text", 256)],
        13 => &[Bits("index", 5), At("position")],
        BOWL => &[
            Range("arena_radius", 512., 16),
            Text("hook_layout", 32),
            Range("courtyard_west_lane", 64., 16),
            Text("district", 32),
            Flag("south_run"),
            Last("bowl_id", 32),
        ],
        TOYS => &[Text("map_id", 64), Ids("ids")],
        101 => &[Text("channel", 24), Text("text", 200)],
        102 => &[Bits("ask", 2)],
        _ => &[],
    }
}

fn whole(v: &Variant) -> i64 {
    v.try_to::<i64>()
        .unwrap_or_else(|_| v.try_to::<f64>().unwrap_or_default() as i64)
}

/// One message. A field past the end of `args` is written as nothing.
pub(super) fn write(kind: i64, args: &[Variant]) -> PackedByteArray {
    let mut w = Writer::new();
    let nil = Variant::nil();
    for (index, field) in row(kind).iter().enumerate() {
        let v = args.get(index).unwrap_or(&nil);
        match field {
            Num(_) => w.write_varint(whole(v).max(0)),
            Bits(_, bits) => w.write_bits(whole(v).clamp(0, (1 << bits) - 1), *bits),
            Range(_, max, bits) => {
                let n = v.try_to::<f64>().unwrap_or_else(|_| whole(v) as f64);
                w.write_float_range(n.clamp(0., *max), 0., *max, *bits);
            }
            Text(_, max) | Last(_, max) => {
                let text = if v.is_nil() {
                    String::new()
                } else {
                    v.stringify().to_string()
                };
                write_text(&mut w, &text, *max);
            }
            Flag(_) => w.write_bits(i64::from(v.booleanize()), 1),
            At(_) => {
                let at = v.try_to::<Vector3>().unwrap_or_default();
                w.write_vec3_range([at.x, at.y, at.z], -256., 256., 24);
            }
            Ids(_) => {
                let ids = v.try_to::<PackedInt64Array>().unwrap_or_default();
                let ids = &ids.as_slice()[..ids.len().min(256)];
                w.write_varint(ids.len() as i64);
                for id in ids {
                    w.write_varint((*id).max(0));
                }
            }
            Fall(_) => {
                if let Some(death) = v.try_to::<Option<Obj>>().ok().flatten() {
                    crate::gs_net::death::write_death(&mut w, &death);
                }
            }
        }
    }
    PackedByteArray::from(w.bytes)
}

/// One message by field name, with `ok` false when it was cut short. `falls` is the GSPlayerDeath script.
pub(super) fn read(kind: i64, r: &mut Reader, falls: Option<Obj>) -> VarDictionary {
    let mut out = VarDictionary::new();
    let mut ok = true;
    for field in row(kind) {
        match field {
            Num(name) => out.set(*name, r.read_varint()),
            Bits(name, bits) => out.set(*name, r.read_bits(*bits)),
            Range(name, max, bits) => out.set(*name, r.read_float_range(0., *max, *bits)),
            Text(name, max) => out.set(*name, &text(r, *max)),
            Last(name, max) => {
                ok = !r.exhausted;
                let value = text(r, *max);
                let value = if r.exhausted { GString::new() } else { value };
                out.set(*name, &value);
                out.set("ok", ok);
                return out;
            }
            Flag(name) => out.set(*name, r.read_bits(1) != 0),
            At(name) => {
                let [x, y, z] = r.read_vec3_range(-256., 256., 24);
                out.set(*name, Vector3::new(x, y, z));
            }
            Ids(name) => {
                let count = r.read_varint();
                let mut ids = PackedInt64Array::new();
                if (0..=256).contains(&count) {
                    for _ in 0..count {
                        ids.push(r.read_varint());
                    }
                } else {
                    ok = false;
                }
                out.set(*name, &ids);
            }
            Fall(name) => {
                ok = !r.exhausted;
                if ok && r.end - r.bit_pos >= 8 {
                    let death = crate::gs_net::death::read_death_with(falls.clone(), r);
                    if !r.exhausted {
                        out.set(*name, &death);
                    }
                }
                out.set("ok", ok);
                return out;
            }
        }
    }
    out.set("ok", ok && !r.exhausted);
    out
}

fn text(r: &mut Reader, max: i64) -> GString {
    PackedByteArray::from(r.read_bytes(max)).get_string_from_utf8()
}

#[godot_api(secondary)]
impl GSSimBusesNet {
    /// One message of `kind` (a request's kind is 100 and up), its fields in wire order.
    #[func]
    fn pack(&self, kind: i64, args: VarArray) -> PackedByteArray {
        let args: Vec<Variant> = args.iter_shared().collect();
        write(kind, &args)
    }

    /// The fields of one message by name, and `ok`.
    #[func]
    fn unpack(
        &self,
        kind: i64,
        body: PackedByteArray,
        falls: Option<Gd<Object>>,
    ) -> VarDictionary {
        read(kind, &mut Reader::new(body.as_slice()), falls)
    }
}
