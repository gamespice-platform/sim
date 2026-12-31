//! Zombie Zone's frequent world events on the wire (shots, hits, thrown things, movers, pushed crates): written on the
//! server, and read and passed on as the bridge's own signals on a client.

use godot::builtin::AnyArray;
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};

const POS_BITS: i64 = 24;
const SPEED_MAX: f64 = 80.0;
const SPEED_BITS: i64 = 14;
const TURN_BITS: i64 = 9;
const ID_BYTES: i64 = 64;
/// `GSEntity.STRIDE`: a number alone is under it.
const ENTITY_STRIDE: i64 = 1_000_000_000_000;
/// An octahedral normal's bits per axis, about 2 degrees. 63 levels, not 64, so an axis normal reads back exactly.
const NORMAL_BITS: i64 = 6;
const NORMAL_TOP: f64 = 62.0;
const IMPACT_MAX: usize = 12;

/// The events, in the order `configure` takes their kinds.
#[derive(Clone, Copy, PartialEq)]
enum What {
    LootMoved,
    TurretFire,
    Throw,
    Bounce,
    Landed,
    Blast,
    Mover,
    Hurt,
    Hit,
    Splat,
    Impact,
}

const ALL: [What; 11] = [
    What::LootMoved,
    What::TurretFire,
    What::Throw,
    What::Bounce,
    What::Landed,
    What::Blast,
    What::Mover,
    What::Hurt,
    What::Hit,
    What::Splat,
    What::Impact,
];

impl What {
    fn fields(self) -> &'static [&'static str] {
        match self {
            What::LootMoved => &["rows"],
            What::TurretFire => &["id", "target"],
            What::Throw => &["id", "kind", "from", "velocity"],
            What::Bounce => &["id", "at", "velocity"],
            What::Landed => &["id", "kind", "at"],
            What::Blast => &["at", "radius", "kind"],
            What::Mover => &["index", "start", "from", "dir", "locked", "side"],
            What::Hurt => &["amount", "from"],
            What::Hit => &["victim", "amount", "point", "killed", "headshot"],
            What::Splat => &["point", "normal"],
            What::Impact => &["marks"],
        }
    }

    /// The bridge's signal; a mover goes to the map.
    fn signal(self) -> &'static str {
        match self {
            What::LootMoved => "loot_moved",
            What::TurretFire => "turret_fired",
            What::Throw => "thrown",
            What::Bounce => "bounced",
            What::Landed => "landed",
            What::Blast => "blast_received",
            What::Mover => "",
            What::Hurt => "hurt_received",
            What::Hit => "hit_received",
            What::Splat => "splat_received",
            What::Impact => "impact_received",
        }
    }
}

fn sign(v: f64) -> f64 {
    if v < 0.0 { -1.0 } else { 1.0 }
}

fn put_name(w: &mut Writer, name: &StringName) {
    let name = name.to_string();
    let mut end = name.len().min(ID_BYTES as usize);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    w.write_bytes(&name.as_bytes()[..end]);
}

fn get_name(r: &mut Reader) -> StringName {
    StringName::from(String::from_utf8_lossy(&r.read_bytes(ID_BYTES)).as_ref())
}

fn put_speed(w: &mut Writer, v: Vector3) {
    w.write_vec3_range([v.x, v.y, v.z], -SPEED_MAX, SPEED_MAX, SPEED_BITS);
}

fn get_speed(r: &mut Reader) -> Vector3 {
    let v = r.read_vec3_range(-SPEED_MAX, SPEED_MAX, SPEED_BITS);
    Vector3::new(v[0], v[1], v[2])
}

fn put_normal(w: &mut Writer, normal: Vector3) {
    let n = if normal.length_squared() > 0.0001 {
        normal.normalized()
    } else {
        Vector3::UP
    };
    let (nx, ny, nz) = (n.x as f64, n.y as f64, n.z as f64);
    let whole = nx.abs() + ny.abs() + nz.abs();
    let (mut x, mut z) = (nx / whole, nz / whole);
    if ny < 0.0 {
        (x, z) = ((1.0 - z.abs()) * sign(x), (1.0 - x.abs()) * sign(z));
    }
    for v in [x, z] {
        let level = ((v * 0.5 + 0.5) * NORMAL_TOP)
            .round()
            .clamp(0.0, NORMAL_TOP);
        w.write_bits(level as i64, NORMAL_BITS);
    }
}

fn get_normal(r: &mut Reader) -> Vector3 {
    let mut x = r.read_bits(NORMAL_BITS) as f64 / NORMAL_TOP * 2.0 - 1.0;
    let mut z = r.read_bits(NORMAL_BITS) as f64 / NORMAL_TOP * 2.0 - 1.0;
    let y = 1.0 - x.abs() - z.abs();
    if y < 0.0 {
        (x, z) = ((1.0 - z.abs()) * sign(x), (1.0 - x.abs()) * sign(z));
    }
    let n = Vector3::new(x as f32, y as f32, z as f32);
    if n.length_squared() > 0.0001 {
        n.normalized()
    } else {
        Vector3::UP
    }
}

fn at<T: FromGodot>(row: &AnyArray, i: usize) -> Option<T> {
    row.get(i).and_then(|v| v.try_to_relaxed::<T>().ok())
}

fn done(w: Writer) -> PackedByteArray {
    PackedByteArray::from(w.bytes)
}

/// One per game: `configure` first, on either end.
#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct GSSimZzEvents {
    extent: f64,
    kinds: Vec<i64>,
}

impl GSSimZzEvents {
    fn put_pos(&self, w: &mut Writer, p: Vector3) {
        w.write_vec3_range([p.x, p.y, p.z], -self.extent, self.extent, POS_BITS);
    }

    fn get_pos(&self, r: &mut Reader) -> Vector3 {
        let p = r.read_vec3_range(-self.extent, self.extent, POS_BITS);
        Vector3::new(p[0], p[1], p[2])
    }

    /// The event's values, in the order of its fields. A short body leaves the reader exhausted.
    fn values(&self, what: What, r: &mut Reader) -> Vec<Variant> {
        match what {
            What::LootMoved => {
                let mut rows = VarArray::new();
                for _ in 0..r.read_varint() {
                    if r.exhausted {
                        break;
                    }
                    let id = r.read_varint();
                    let place = self.get_pos(r);
                    let q = r.read_quaternion(TURN_BITS);
                    let turn = Quaternion::new(q[0], q[1], q[2], q[3]);
                    rows.push(&varray![id, place, turn].to_variant());
                }
                vec![rows.to_variant()]
            }
            What::TurretFire => {
                vec![r.read_varint().to_variant(), self.get_pos(r).to_variant()]
            }
            What::Throw => vec![
                r.read_varint().to_variant(),
                get_name(r).to_variant(),
                self.get_pos(r).to_variant(),
                get_speed(r).to_variant(),
            ],
            What::Bounce => vec![
                r.read_varint().to_variant(),
                self.get_pos(r).to_variant(),
                get_speed(r).to_variant(),
            ],
            What::Landed => vec![
                r.read_varint().to_variant(),
                get_name(r).to_variant(),
                self.get_pos(r).to_variant(),
            ],
            What::Blast => vec![
                self.get_pos(r).to_variant(),
                r.read_float_range(0.0, 64.0, 12).to_variant(),
                get_name(r).to_variant(),
            ],
            What::Mover => vec![
                r.read_varint().to_variant(),
                r.read_varint().to_variant(),
                r.read_bits(10).to_variant(),
                (r.read_bits(2) - 1).to_variant(),
                (r.read_bits(1) == 1).to_variant(),
                (if r.read_bits(1) == 1 { 1.0f64 } else { -1.0 }).to_variant(),
            ],
            What::Hurt => vec![
                r.read_float_range(0.0, 500.0, 12).to_variant(),
                self.get_pos(r).to_variant(),
            ],
            What::Hit => vec![
                r.read_bits(32).to_variant(),
                r.read_float_range(0.0, 1000.0, 14).to_variant(),
                self.get_pos(r).to_variant(),
                (r.read_bits(1) == 1).to_variant(),
                (r.read_bits(1) == 1).to_variant(),
            ],
            What::Splat => vec![self.get_pos(r).to_variant(), get_normal(r).to_variant()],
            What::Impact => {
                let mut marks = VarArray::new();
                for _ in 0..(r.read_bits(4) as usize).min(IMPACT_MAX) {
                    let point = self.get_pos(r);
                    let normal = get_normal(r);
                    marks.push(&varray![point, normal].to_variant());
                }
                vec![marks.to_variant()]
            }
        }
    }
}

#[godot_api]
impl GSSimZzEvents {
    /// `kinds` are the game's numbers for: loot moved, turret fire, throw, bounce, landed, blast, mover, hurt, hit,
    /// splat, impact.
    #[func]
    fn configure(&mut self, extent: f64, kinds: PackedInt64Array) {
        self.extent = extent;
        self.kinds = kinds.to_vec();
    }

    /// Client: reads one of these events and passes it on, as the bridge's signal or to its map. False for a kind that
    /// is not one of them; a short body is dropped.
    #[func(gd_self)]
    pub(crate) fn hear(
        this: Gd<Self>,
        mut bridge: Gd<Object>,
        kind: i64,
        body: PackedByteArray,
    ) -> bool {
        crate::calls::hit("GSSimZzEvents.hear");
        let (what, values) = {
            let me = this.bind();
            let Some(slot) = me.kinds.iter().position(|k| *k == kind) else {
                return false;
            };
            let Some(&what) = ALL.get(slot) else {
                return false;
            };
            let mut r = Reader::new(body.as_slice());
            let values = me.values(what, &mut r);
            if r.exhausted {
                return true;
            }
            (what, values)
        };
        if what != What::Mover {
            bridge.emit_signal(what.signal(), &values);
            return true;
        }
        let map = bridge
            .get("game")
            .try_to::<Gd<Object>>()
            .ok()
            .and_then(|game| game.get("map").try_to::<Gd<Object>>().ok());
        if let Some(mut map) = map {
            map.call("apply_mover_state", &values);
        }
        true
    }

    /// One event's fields by name, and `ok`, false for a short body.
    #[func]
    fn read(&self, kind: i64, body: PackedByteArray, bit: i64, end: i64) -> VarDictionary {
        let mut out = VarDictionary::new();
        let what = self.kinds.iter().position(|k| *k == kind);
        let Some(&what) = what.and_then(|slot| ALL.get(slot)) else {
            out.set("ok", false);
            return out;
        };
        let mut r = Reader::at(body.as_slice(), bit, end);
        let values = self.values(what, &mut r);
        for (name, value) in what.fields().iter().zip(&values) {
            out.set(*name, value);
        }
        out.set("ok", !r.exhausted);
        out
    }

    /// Rows of `[id, at, turn]`.
    #[func]
    pub(crate) fn write_loot_moved(&self, batch: AnyArray) -> PackedByteArray {
        crate::calls::hit("GSSimZzEvents.write_loot_moved");
        let mut w = Writer::new();
        let rows: Vec<(i64, Vector3, Quaternion)> = batch
            .iter_shared()
            .filter_map(|row| {
                let row = row.try_to::<AnyArray>().ok()?;
                Some((at(&row, 0)?, at(&row, 1)?, at(&row, 2)?))
            })
            .collect();
        w.write_varint(rows.len() as i64);
        for (id, place, q) in rows {
            w.write_varint(id);
            self.put_pos(&mut w, place);
            w.write_quaternion([q.x, q.y, q.z, q.w], TURN_BITS);
        }
        done(w)
    }

    #[func]
    pub(crate) fn write_turret_fire(&self, id: i64, target: Vector3) -> PackedByteArray {
        crate::calls::hit("GSSimZzEvents.write_turret_fire");
        let mut w = Writer::new();
        w.write_varint(id);
        self.put_pos(&mut w, target);
        done(w)
    }

    #[func]
    pub(crate) fn write_throw(
        &self,
        id: i64,
        kind: StringName,
        from: Vector3,
        velocity: Vector3,
    ) -> PackedByteArray {
        crate::calls::hit("GSSimZzEvents.write_throw");
        let mut w = Writer::new();
        w.write_varint(id);
        put_name(&mut w, &kind);
        self.put_pos(&mut w, from);
        put_speed(&mut w, velocity);
        done(w)
    }

    #[func]
    pub(crate) fn write_bounce(
        &self,
        id: i64,
        place: Vector3,
        velocity: Vector3,
    ) -> PackedByteArray {
        crate::calls::hit("GSSimZzEvents.write_bounce");
        let mut w = Writer::new();
        w.write_varint(id);
        self.put_pos(&mut w, place);
        put_speed(&mut w, velocity);
        done(w)
    }

    #[func]
    pub(crate) fn write_landed(
        &self,
        id: i64,
        kind: StringName,
        place: Vector3,
    ) -> PackedByteArray {
        crate::calls::hit("GSSimZzEvents.write_landed");
        let mut w = Writer::new();
        w.write_varint(id);
        put_name(&mut w, &kind);
        self.put_pos(&mut w, place);
        done(w)
    }

    #[func]
    pub(crate) fn write_blast(
        &self,
        place: Vector3,
        radius: f64,
        kind: StringName,
    ) -> PackedByteArray {
        crate::calls::hit("GSSimZzEvents.write_blast");
        let mut w = Writer::new();
        self.put_pos(&mut w, place);
        w.write_float_range(radius, 0.0, 64.0, 12);
        put_name(&mut w, &kind);
        done(w)
    }

    /// `state` as the mechanics' `snapshot` gives it: start tick, start fraction, direction, locked, side.
    #[func]
    pub(crate) fn write_mover(&self, state: AnyArray, index: i64) -> PackedByteArray {
        crate::calls::hit("GSSimZzEvents.write_mover");
        let field = |i: usize| -> i64 {
            state.get(i).map_or(0, |v| {
                v.try_to::<bool>()
                    .map(i64::from)
                    .or_else(|_| v.try_to::<i64>())
                    .unwrap_or_else(|_| v.try_to::<f64>().unwrap_or(0.0) as i64)
            })
        };
        let mut w = Writer::new();
        w.write_varint(index);
        w.write_varint(field(0));
        w.write_bits(field(1).clamp(0, 1000), 10);
        w.write_bits((field(2) + 1).clamp(0, 2), 2);
        w.write_bits(field(3), 1);
        w.write_bits(field(4), 1);
        done(w)
    }

    #[func]
    pub(crate) fn write_hurt(&self, amount: f64, from: Vector3) -> PackedByteArray {
        crate::calls::hit("GSSimZzEvents.write_hurt");
        let mut w = Writer::new();
        w.write_float_range(amount, 0.0, 500.0, 12);
        self.put_pos(&mut w, from);
        done(w)
    }

    /// `victim` is sent without its entity band.
    #[func]
    pub(crate) fn write_hit(
        &self,
        victim: i64,
        amount: f64,
        point: Vector3,
        killed: bool,
        headshot: bool,
    ) -> PackedByteArray {
        crate::calls::hit("GSSimZzEvents.write_hit");
        let mut w = Writer::new();
        w.write_bits((victim % ENTITY_STRIDE).clamp(0, 0xFFFF_FFFF), 32);
        w.write_float_range(amount, 0.0, 1000.0, 14);
        self.put_pos(&mut w, point);
        w.write_bits(killed as i64, 1);
        w.write_bits(headshot as i64, 1);
        done(w)
    }

    #[func]
    pub(crate) fn write_splat(&self, point: Vector3, normal: Vector3) -> PackedByteArray {
        crate::calls::hit("GSSimZzEvents.write_splat");
        let mut w = Writer::new();
        self.put_pos(&mut w, point);
        put_normal(&mut w, normal);
        done(w)
    }

    /// Rows of `[point, normal]`; the first `IMPACT_MAX` are sent.
    #[func]
    pub(crate) fn write_impact(&self, marks: AnyArray) -> PackedByteArray {
        crate::calls::hit("GSSimZzEvents.write_impact");
        let rows: Vec<(Vector3, Vector3)> = marks
            .iter_shared()
            .take(IMPACT_MAX)
            .filter_map(|row| {
                let row = row.try_to::<AnyArray>().ok()?;
                Some((at(&row, 0)?, at(&row, 1)?))
            })
            .collect();
        let mut w = Writer::new();
        w.write_bits(rows.len() as i64, 4);
        for (point, normal) in rows {
            self.put_pos(&mut w, point);
            put_normal(&mut w, normal);
        }
        done(w)
    }
}
