//! `GSSimBodySeats`: who can be hit in [`GSSimWorld`], with which boxes, vitals and standing: the whole of gs-combat's
//! `gs_combat_native_bodies.gd`.
//!
//! What the world holds stays there: a rig, vitals and standing go over again only when they changed here or the world
//! says its target was made anew. Sets that belong to no player of the table go over as guests, unrewound.
//!
//! A game's hooks (`standing`, `standing_moved`, the resolver's `team_of`, a manager or an immunity of its own) run while
//! the seats are out of their cell, so nothing here is borrowed when script runs.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;

use godot::builtin::AnyArray;
use godot::classes::{Node, Node3D};
use godot::obj::InstanceId;
use godot::prelude::*;

use super::resolve::{Obj, callable, dictionary, entry, named};
use crate::body_turns::{GSSimBodyTurns, near};
use crate::names::{held, names, read, write};
use crate::stock::Stock;
use crate::world::GSSimWorld;

const SET_ROW: usize = 20;
const BOX_ROW: usize = 24;
const GUEST_ROW: usize = 19;
/// `GSHitbox.Shape.BOX`.
const SHAPE_BOX: i64 = 1;
/// The engine's `CMP_EPSILON`.
const EPSILON: f64 = 0.00001;
/// The hit groups every resolver knows, in the order the world numbers them.
const GROUPS: [&str; 10] = [
    "generic", "head", "chest", "stomach", "arm", "leg", "neck", "hand", "foot", "knee",
];

static BASES: Stock = Stock::new("gs_combat_base.gd", &["health_of", "hitboxes_of"]);
const HEALTH_OF: u32 = 1;
const HITBOXES_OF: u32 = 2;
static SETS: Stock = Stock::new("gs_hitbox_set.gd", &["entity_owner", "hitboxes", "_prune"]);
static BOXES: Stock = Stock::new("gs_hitbox.gd", &["effective_group"]);
static HEALTHS: Stock = Stock::new("gs_health.gd", &["regen_delay_ticks"]);
static IMMUNITIES: Stock = Stock::new("gs_damage_immunity.gd", &["kinds_of"]);
static TABLES: Stock = Stock::new("gs_hit_group.gd", &["names", "multiplier"]);

names!(Own {
    // The script half.
    manager, exporter, defs, standing, standing_moved, calm, world_passes_guard, crouch_ratio,
    // The manager and its resolver.
    resolver, immunity, hit_groups, team_of, sets_revision, healths_revision, sets = "_sets", set_list = "_set_list",
    healths = "_healths", health_of, hitboxes_of, damage_type, revision, by_entity = "_by_entity", kinds_of, all,
    names, multiplier, multipliers = "_multipliers",
    // A set and its boxes.
    entity_owner, owner = "_owner", hitboxes, bounds_offset, bounds_radius, enabled, shape, radius, height,
    half_extents, damage_scale, precedence, group, effective_group, generic, stand_y, stand_h,
    // A health.
    health, max_health, overheal_cap, armour, max_armour, alive, invulnerable, invulnerable_until_tick, cannot_die,
    last_stand_health, spawn_protection_ticks, regen_delay_ticks, regen_delay_sec, tick_rate = "_tick_rate",
    last_damage_tick, damage_taken, guard_revision,
    // The defs and the world.
    type_of, type_rows, types, set_target, set_guest, set_damage_types,
});

thread_local! {
    static OWN: Own = Own::default();
}

type Row = PackedFloat64Array;

/// What the world holds for one entity.
struct Seat {
    id: i64,
    set_node: Option<Gd<Node3D>>,
    boxes: Vec<Obj>,
    owner: i64,
    health: Option<Obj>,
    was_alive: bool,
    immune: Vec<i64>,
    owed: bool,
    /// Every box is round about the body's upright axis, so where the body faces moves none of them.
    upright: bool,
    /// The rig's rows are kept until its set's revision moves.
    rig_owed: bool,
    rig_seen: i64,
    set_row: Vec<f64>,
    box_rows: Vec<f64>,
    /// The set is a plain `GSHitboxSet`: its revision tells every change.
    stock: bool,
    /// A box is off or hangs elsewhere: the world does not know such a rig.
    misfit: bool,
    /// Its place among the rigs, for a guest.
    rig_at: i64,
    /// The world holds its vitals as of `guard_seen`, and its standing as `stood`.
    told: bool,
    guard_seen: i64,
    stood: Row,
}

impl Seat {
    fn new(id: i64) -> Self {
        Self {
            id,
            set_node: None,
            boxes: Vec::new(),
            owner: 0,
            health: None,
            was_alive: false,
            immune: Vec::new(),
            owed: true,
            upright: false,
            rig_owed: true,
            rig_seen: -1,
            set_row: Vec::new(),
            box_rows: Vec::new(),
            stock: false,
            misfit: false,
            rig_at: -1,
            told: false,
            guard_seen: -1,
            stood: Row::new(),
        }
    }

    fn set_node(&self) -> Option<&Gd<Node3D>> {
        self.set_node.as_ref().filter(|s| s.is_instance_valid())
    }

    fn health(&self) -> Option<&Obj> {
        self.health.as_ref().filter(|h| h.is_instance_valid())
    }

    /// Whether it can be hit at all: a set and a health.
    fn whole(&self) -> bool {
        self.set_node().is_some() && self.health().is_some()
    }

    /// On a quiet tick, whether [`Turn::rig_stands`] would hold.
    fn rig_unmoved(&self, o: &Own) -> bool {
        self.stock
            && self
                .set_node()
                .is_some_and(|s| read::<i64>(s, &o.revision) == self.rig_seen)
            && InstanceId::try_from_i64(self.owner).is_some_and(InstanceId::lookup_validity)
    }

    /// On a quiet tick, whether [`Turn::look`] would find nothing new.
    fn settled(&self, o: &Own) -> bool {
        self.health()
            .is_some_and(|h| read::<bool>(h, &o.alive) == self.was_alive)
            && self.immune.is_empty()
            && self.rig_unmoved(o)
    }
}

/// The manager's stamps as of the last look at every seat; `tell` when nothing can change behind them.
#[derive(Default, PartialEq, Clone)]
struct Stamps {
    tell: bool,
    sets: i64,
    healths: i64,
    immunity: Option<InstanceId>,
    immunity_revision: i64,
}

struct Seats {
    order: PackedInt64Array,
    players: Vec<Seat>,
    /// Targets that are no players of the table: monsters, dummies.
    guests: Vec<Seat>,
    /// Entity id to its place among the players, and among the guests.
    player_at: HashMap<i64, usize>,
    guest_at: HashMap<i64, usize>,
    sets_seen: i64,
    ratio_sent: f64,
    turns: GSSimBodyTurns,
    stamps: Stamps,
    /// `turns` holds every target as it was last looked at, so a tick on which none moved visits no seat.
    is_held: bool,
    held_targets: i64,
    rigs_owed: bool,
    sets: Row,
    boxes: Row,
    ratios: Row,
    groups: Vec<StringName>,
    group_at: HashMap<StringName, usize>,
    scales: Vec<f64>,
    types_sent: i64,
}

impl Default for Seats {
    fn default() -> Self {
        let groups: Vec<StringName> = GROUPS.iter().map(|g| StringName::from(*g)).collect();
        Self {
            order: PackedInt64Array::new(),
            players: Vec::new(),
            guests: Vec::new(),
            player_at: HashMap::new(),
            guest_at: HashMap::new(),
            sets_seen: -1,
            ratio_sent: f64::NAN,
            turns: GSSimBodyTurns::default(),
            stamps: Stamps::default(),
            is_held: false,
            held_targets: 0,
            rigs_owed: true,
            sets: Row::new(),
            boxes: Row::new(),
            ratios: Row::new(),
            group_at: groups.iter().cloned().zip(0..).collect(),
            groups,
            scales: Vec::new(),
            types_sent: -1,
        }
    }
}

/// A set's owner as the script answers it: the kept one while it lives.
fn owner_of(o: &Own, set_node: &Gd<Node3D>) -> i64 {
    let kept = (SETS.own(set_node) & 1 == 0)
        .then(|| held::<Node>(set_node, &o.owner))
        .flatten();
    let owner = kept.or_else(|| {
        let mut set_node = set_node.clone();
        set_node
            .call(&o.entity_owner, &[])
            .try_to::<Option<Gd<Node>>>()
            .ok()
            .flatten()
    });
    owner.map_or(0, |n| n.instance_id().to_i64())
}

fn flag(on: bool) -> f64 {
    f64::from(u8::from(on))
}

fn put_transform(out: &mut [f64], t: &Transform3D) {
    for (i, r) in t.basis.rows.iter().enumerate() {
        out[i * 3] = f64::from(r.x);
        out[i * 3 + 1] = f64::from(r.y);
        out[i * 3 + 2] = f64::from(r.z);
    }
    out[9] = f64::from(t.origin.x);
    out[10] = f64::from(t.origin.y);
    out[11] = f64::from(t.origin.z);
}

fn on_axis(t: &Transform3D) -> bool {
    let y = t.basis.col_b();
    f64::from(t.origin.x).abs() < EPSILON
        && f64::from(t.origin.z).abs() < EPSILON
        && near(y.x, 0.0)
        && near(y.y, 1.0)
        && near(y.z, 0.0)
}

impl Seats {
    fn seat_mut(&mut self, id: i64) -> Option<&mut Seat> {
        if let Some(&i) = self.player_at.get(&id) {
            return self.players.get_mut(i);
        }
        self.guests.get_mut(*self.guest_at.get(&id)?)
    }

    fn owe(&mut self, id: i64) {
        if let Some(&i) = self.player_at.get(&id) {
            self.players[i].owed = true;
            self.is_held = false;
        }
    }

    fn reseat(&mut self, ids: &PackedInt64Array) {
        let mut old: HashMap<i64, Seat> = self.players.drain(..).map(|s| (s.id, s)).collect();
        for &id in ids.as_slice() {
            let mut s = old.remove(&id).unwrap_or_else(|| Seat::new(id));
            s.owed = true;
            self.players.push(s);
        }
        self.player_at = self
            .players
            .iter()
            .enumerate()
            .map(|(i, s)| (s.id, i))
            .collect();
        self.order = ids.clone();
        self.sets_seen = -1;
        self.rigs_owed = true;
    }

    fn group_number(&mut self, group: &StringName) -> usize {
        if let Some(&at) = self.group_at.get(group) {
            return at;
        }
        let at = self.groups.len();
        self.groups.push(group.clone());
        self.group_at.insert(group.clone(), at);
        at
    }

    /// The rows of one seat's rig, unturned.
    fn rig_rows(&mut self, o: &Own, s: &mut Seat, set_node: Option<Gd<Node3D>>, ratio: f64) {
        s.set_node = set_node;
        s.boxes.clear();
        s.owner = 0;
        s.misfit = false;
        s.stock = false;
        s.box_rows.clear();
        s.set_row.clear();
        s.set_row.resize(SET_ROW, 0.0);
        s.set_row[0] = s.id as f64;
        put_transform(&mut s.set_row[7..19], &Transform3D::IDENTITY);
        let Some(mut set_node) = s.set_node.clone() else {
            return;
        };
        s.owner = owner_of(o, &set_node);
        let boxes = if SETS.extends(&set_node) && SETS.own(&set_node) & 6 == 0 {
            let mut boxes = set_node.get("_hitboxes").to::<AnyArray>();
            let mut changed = false;
            for index in (0..boxes.len()).rev() {
                let live = boxes
                    .at(index)
                    .try_to::<Obj>()
                    .ok()
                    .is_some_and(|b| b.is_instance_valid());
                if !live {
                    boxes.remove(index);
                    changed = true;
                }
            }
            if changed {
                let revision = read::<i64>(&set_node, &o.revision) + 1;
                write(&mut set_node, &o.revision, revision);
            }
            boxes.to_variant()
        } else {
            set_node.call(&o.hitboxes, &[])
        };
        s.boxes = boxes
            .try_to::<AnyArray>()
            .map(|boxes| {
                boxes
                    .iter_shared()
                    .filter_map(|b| b.try_to::<Obj>().ok())
                    .collect()
            })
            .unwrap_or_default();
        s.rig_seen = read(&set_node, &o.revision);
        s.stock = plain(&set_node, "gs_hitbox_set.gd");
        let offset: Vector3 = read(&set_node, &o.bounds_offset);
        let own = set_node.get_transform();
        s.set_row[1] = s.boxes.len() as f64;
        s.set_row[2] = f64::from(offset.x);
        s.set_row[3] = f64::from(offset.y);
        s.set_row[4] = f64::from(offset.z);
        s.set_row[5] = read(&set_node, &o.bounds_radius);
        put_transform(&mut s.set_row[7..19], &own);
        let aside = (offset.x * offset.x + offset.z * offset.z).sqrt();
        s.upright = on_axis(&own) && f64::from(aside).abs() < EPSILON;
        for hitbox in s.boxes.clone() {
            let Ok(mut hitbox) = hitbox.try_cast::<Node3D>() else {
                s.misfit = true;
                continue;
            };
            let shape: i64 = read(&hitbox, &o.shape);
            let at = hitbox.get_transform();
            s.upright = s.upright && shape != SHAPE_BOX && on_axis(&at);
            let hangs = hitbox
                .get_parent()
                .is_some_and(|p| p.instance_id() == set_node.instance_id());
            s.misfit = s.misfit || !read::<bool>(&hitbox, &o.enabled) || !hangs;
            let group: StringName = if BOXES.own(&hitbox) == 0 {
                let own: StringName = read(&hitbox, &o.group);
                if own.is_empty() {
                    o.generic.clone()
                } else {
                    own
                }
            } else {
                hitbox
                    .call(&o.effective_group, &[])
                    .try_to()
                    .unwrap_or_default()
            };
            let half: Vector3 = read(&hitbox, &o.half_extents);
            let height: f64 = read(&hitbox, &o.height);
            let mut row = [0.0; BOX_ROW];
            row[0] = shape as f64;
            row[1] = read(&hitbox, &o.radius);
            row[2] = height;
            row[3] = f64::from(half.x);
            row[4] = f64::from(half.y);
            row[5] = f64::from(half.z);
            row[6] = read(&hitbox, &o.damage_scale);
            row[7] = read::<i64>(&hitbox, &o.precedence) as f64;
            row[8] = self.group_number(&group) as f64;
            row[9] = f64::NAN;
            row[10] = f64::NAN;
            if ratio.is_finite() {
                // The standing figures, noted once: a box read while its owner crouches is already short.
                if !hitbox.has_meta(&o.stand_y) {
                    let y = f64::from(at.origin.y);
                    hitbox.set_meta(&o.stand_y, &y.to_variant());
                    hitbox.set_meta(&o.stand_h, &height.to_variant());
                }
                let noted = |name: &StringName| {
                    hitbox
                        .get_meta(name)
                        .try_to_relaxed::<f64>()
                        .unwrap_or_default()
                };
                row[9] = noted(&o.stand_y);
                row[10] = noted(&o.stand_h);
            }
            put_transform(&mut row[11..23], &at);
            s.box_rows.extend_from_slice(&row);
        }
    }
}

/// Whether `of`'s script is the stock one itself, not one that extends it.
fn plain(of: &Gd<impl Inherits<Object>>, file: &str) -> bool {
    of.upcast_ref()
        .get_script()
        .is_some_and(|s| s.get_path().to_string().rsplit('/').next() == Some(file))
}

/// One call's view of the script half, its manager and the world.
struct Turn<'a> {
    o: &'a Own,
    native: Obj,
    manager: Obj,
    resolver: Option<Obj>,
    immunity: Option<Obj>,
    world: Gd<GSSimWorld>,
    standing: Option<Callable>,
    /// The manager's tables, read once and only when a seat is looked at.
    healths: OnceCell<VarDictionary>,
    sets: OnceCell<VarDictionary>,
}

impl<'a> Turn<'a> {
    fn of(o: &'a Own, native: Obj, world: Gd<GSSimWorld>) -> Option<Self> {
        let manager = held::<Object>(&native, &o.manager)?;
        let resolver = held::<Object>(&manager, &o.resolver);
        Some(Self {
            immunity: resolver.as_ref().and_then(|r| held(r, &o.immunity)),
            standing: callable(&native, &o.standing),
            o,
            native,
            manager,
            resolver,
            world,
            healths: OnceCell::new(),
            sets: OnceCell::new(),
        })
    }

    fn health_of(&self, id: i64) -> Option<Obj> {
        if BASES.own(&self.manager) & HEALTH_OF != 0 {
            let said = self
                .manager
                .clone()
                .call(&self.o.health_of, &[id.to_variant()]);
            return said.try_to::<Option<Obj>>().ok().flatten();
        }
        entry(
            self.healths
                .get_or_init(|| dictionary(&self.manager, &self.o.healths)),
            id,
        )
    }

    fn hitboxes_of(&self, id: i64) -> Option<Gd<Node3D>> {
        let set_node = if BASES.own(&self.manager) & HITBOXES_OF != 0 {
            let said = self
                .manager
                .clone()
                .call(&self.o.hitboxes_of, &[id.to_variant()]);
            said.try_to::<Option<Obj>>().ok().flatten()
        } else {
            entry(
                self.sets
                    .get_or_init(|| dictionary(&self.manager, &self.o.sets)),
                id,
            )
        };
        set_node?.try_cast().ok()
    }

    fn team_of(&self, id: i64) -> i64 {
        self.resolver
            .as_ref()
            .and_then(|r| callable(r, &self.o.team_of))
            .and_then(|f| f.call(&[id.to_variant()]).try_to_relaxed().ok())
            .unwrap_or(0)
    }

    fn immune(&self, id: i64) -> Vec<i64> {
        let o = self.o;
        let Some(immunity) = &self.immunity else {
            return Vec::new();
        };
        let kinds: Vec<StringName> = if IMMUNITIES.own(immunity) == 0 {
            let Some(kinds) = dictionary(immunity, &o.by_entity).get(id) else {
                return Vec::new();
            };
            crate::any_dict::element(&kinds)
                .keys_shared()
                .filter_map(|k| k.try_to().ok())
                .collect()
        } else {
            immunity
                .clone()
                .call(&o.kinds_of, &[id.to_variant()])
                .try_to::<AnyArray>()
                .map(|a| a.iter_shared().filter_map(|k| k.try_to().ok()).collect())
                .unwrap_or_default()
        };
        let Some(mut defs) = held::<Object>(&self.native, &o.defs) else {
            return Vec::new();
        };
        kinds
            .iter()
            .map(|kind| {
                if *kind == o.all {
                    return -1;
                }
                let kind = super::direct::kind(&mut self.manager.clone(), kind.clone());
                crate::gs_weapon::definitions::type_of(&mut defs, &kind)
            })
            .collect()
    }

    fn stamps(&self) -> Stamps {
        Stamps {
            tell: true,
            sets: read(&self.manager, &self.o.sets_revision),
            healths: read(&self.manager, &self.o.healths_revision),
            immunity: self.immunity.as_ref().map(Gd::instance_id),
            immunity_revision: self
                .immunity
                .as_ref()
                .map_or(-1, |i| read(i, &self.o.revision)),
        }
    }

    /// Every seat was just looked at. A game's own manager or immunity may answer from elsewhere, so it is asked each tick.
    fn note_stamps(&self, st: &mut Seats) {
        st.stamps = self.stamps();
        st.stamps.tell = plain(&self.manager, "gs_combat_manager.gd")
            && self
                .immunity
                .as_ref()
                .is_none_or(|i| plain(i, "gs_damage_immunity.gd"));
    }

    fn rig_stands(&self, s: &Seat) -> bool {
        let set_node = self.hitboxes_of(s.id);
        let same = set_node.as_ref().map(Gd::instance_id)
            == s.set_node.as_ref().map(Gd::instance_id_unchecked);
        match set_node {
            _ if !same => false,
            None => true,
            Some(n) => {
                read::<i64>(&n, &self.o.revision) == s.rig_seen && owner_of(self.o, &n) == s.owner
            }
        }
    }

    /// What of `s` changed since it was sent; whether the rigs are owed for it.
    fn look(&self, s: &mut Seat) -> bool {
        let mut rigs = false;
        let health = self.health_of(s.id);
        if health.as_ref().map(Gd::instance_id) != s.health.as_ref().map(Gd::instance_id_unchecked)
        {
            s.owed = true;
            // Who is asked how it stands goes over with the rigs.
            rigs = true;
        }
        if let Some(health) = &health {
            let alive: bool = read(health, &self.o.alive);
            s.owed |= alive && !s.was_alive;
            s.was_alive = alive;
        }
        s.health = health;
        if !self.rig_stands(s) {
            rigs = true;
            s.rig_owed = true;
            s.owed = true;
        }
        let immune = self.immune(s.id);
        if immune != s.immune {
            s.immune = immune;
            s.owed = true;
        }
        rigs
    }

    /// Before the orders: every entity's rig and target.
    fn seat(&mut self, st: &mut Seats, ids: &PackedInt64Array) {
        let o = self.o;
        if st.order != *ids {
            st.reseat(ids);
        }
        if read::<i64>(&self.manager, &o.sets_revision) != st.sets_seen {
            self.reseat_guests(st);
        }
        let ratio: f64 = self.crouch_ratio();
        if ratio != st.ratio_sent && !(ratio.is_nan() && st.ratio_sent.is_nan()) {
            st.is_held = false;
            st.ratio_sent = ratio;
            st.rigs_owed = true;
            st.players.iter_mut().for_each(|s| s.rig_owed = true);
        }
        let quiet = self.stamps() == st.stamps;
        if quiet && self.hold(st) && st.turns.still(false) {
            self.send_types(st);
            return;
        }
        st.is_held = false;
        let mut rigs = false;
        for s in st.players.iter_mut().chain(&mut st.guests) {
            if !quiet || !s.settled(o) {
                rigs |= self.look(s);
            }
        }
        st.rigs_owed |= rigs;
        if !quiet {
            self.note_stamps(st);
        }
        if st.rigs_owed {
            self.send_rigs(st);
        }
        for (rig, s) in st.players.iter_mut().enumerate() {
            if !s.owed || !s.whole() {
                continue;
            }
            s.told = false;
            let args = [
                s.id.to_variant(),
                (rig as i64).to_variant(),
                self.guard(s),
                immune_row(s),
            ];
            s.owed = !self.world_says(&o.set_target, &args);
        }
        self.send_guests(st);
        self.send_types(st);
    }

    fn crouch_ratio(&self) -> f64 {
        self.native
            .get(&self.o.crouch_ratio)
            .try_to_relaxed()
            .unwrap_or(f64::NAN)
    }

    fn guard(&self, s: &Seat) -> Variant {
        let mut guard = VarDictionary::new();
        let alive = s.health().is_some_and(|h| read(h, &self.o.alive));
        guard.set("alive", alive);
        guard.to_variant()
    }

    fn world_says(&mut self, method: &StringName, args: &[Variant]) -> bool {
        self.world
            .call(method, args)
            .try_to_relaxed()
            .unwrap_or(false)
    }

    /// Whether `turns` holds every target as it stands here. Not while something is still to be sent, nor for a rig or an
    /// immunity that has to be looked at each tick.
    fn hold(&self, st: &mut Seats) -> bool {
        if st.is_held || st.rigs_owed {
            return st.is_held && !st.rigs_owed;
        }
        let mut healths = VarArray::new();
        let mut numbers: Vec<i64> = Vec::new();
        st.held_targets = 0;
        let rows = st
            .players
            .iter()
            .map(|s| (s, false))
            .chain(st.guests.iter().map(|s| (s, true)));
        for (s, guest) in rows {
            let (Some(health), Some(_)) = (s.health(), s.set_node()) else {
                if guest {
                    return false;
                }
                healths.push(&Variant::nil());
                numbers.extend([0; 5]);
                continue;
            };
            if s.owed || s.rig_owed || !s.stock || s.misfit || !s.immune.is_empty() {
                return false;
            }
            let asked = s.told && !(self.standing.is_some() && s.stood.is_empty());
            healths.push(&health.to_variant());
            numbers.extend([
                i64::from(s.was_alive),
                s.rig_seen,
                s.owner,
                if asked { s.guard_seen } else { -1 },
                i64::from(guest),
            ]);
            st.held_targets += 1;
        }
        st.is_held = st.turns.hold(healths, PackedInt64Array::from(numbers));
        st.is_held
    }

    /// The sets registered beside the table's players. One that left goes at once: its id may come back as another body.
    fn reseat_guests(&mut self, st: &mut Seats) {
        st.sets_seen = read(&self.manager, &self.o.sets_revision);
        let ids: Vec<i64> = dictionary(&self.manager, &self.o.sets)
            .keys_shared()
            .filter_map(|id| id.try_to::<i64>().ok())
            .filter(|id| !st.player_at.contains_key(id))
            .collect();
        if ids.iter().copied().eq(st.guests.iter().map(|s| s.id)) {
            return;
        }
        let mut old: HashMap<i64, Seat> = st.guests.drain(..).map(|s| (s.id, s)).collect();
        for id in ids {
            st.guests
                .push(old.remove(&id).unwrap_or_else(|| Seat::new(id)));
        }
        for id in old.into_keys() {
            self.world.bind_mut().remove_guest(id);
        }
        st.guest_at = st
            .guests
            .iter()
            .enumerate()
            .map(|(i, s)| (s.id, i))
            .collect();
        st.rigs_owed = true;
    }

    fn send_guests(&mut self, st: &mut Seats) {
        if st.rigs_owed {
            return;
        }
        for s in &mut st.guests {
            if !s.owed || !s.whole() {
                continue;
            }
            s.told = false;
            let team = self.team_of(s.id);
            let args = [
                s.id.to_variant(),
                s.rig_at.to_variant(),
                team.to_variant(),
                self.guard(s),
                immune_row(s),
            ];
            s.owed = !self.world_says(&self.o.set_guest, &args);
        }
    }

    /// Guests that came or went since [`Self::seat`]: a script turn killed one, or one appeared.
    fn follow_guests(&mut self, st: &mut Seats) {
        if read::<i64>(&self.manager, &self.o.sets_revision) == st.sets_seen {
            return;
        }
        self.reseat_guests(st);
        let mut rigs = false;
        for s in &mut st.guests {
            rigs |= self.look(s);
        }
        st.rigs_owed |= rigs;
        if st.rigs_owed {
            self.send_rigs(st);
        }
        self.send_guests(st);
    }

    fn send_rigs(&mut self, st: &mut Seats) {
        let ratio = self.crouch_ratio();
        let [mut sets, mut boxes, mut ratios] = [const { Vec::<f64>::new() }; 3];
        // The bodies `turns` reads, in the rigs' order. A guest's own transform goes over whole, so it is never turned.
        let mut nodes = VarArray::new();
        let mut upright: Vec<u8> = Vec::new();
        let mut players = std::mem::take(&mut st.players);
        let mut guests = std::mem::take(&mut st.guests);
        let first = players.len();
        let rows = players
            .iter_mut()
            .map(|s| (s, false))
            .chain(guests.iter_mut().map(|s| (s, true)))
            .enumerate();
        for (i, (s, guest)) in rows {
            let ratio = if guest { f64::NAN } else { ratio };
            if s.rig_owed {
                let set_node = self.hitboxes_of(s.id);
                st.rig_rows(self.o, s, set_node, ratio);
                s.rig_owed = false;
            }
            sets.extend_from_slice(&s.set_row);
            boxes.extend_from_slice(&s.box_rows);
            ratios.push(if ratio.is_finite() { ratio } else { 1.0 });
            if guest && s.rig_at != i as i64 {
                s.rig_at = i as i64;
                s.owed = true;
            }
            let node = s.set_node().filter(|_| guest || s.health().is_some());
            nodes.push(&node.map_or_else(Variant::nil, |n| n.to_variant()));
            upright.push(u8::from(guest || s.upright));
        }
        debug_assert_eq!(first, st.order.len());
        st.players = players;
        st.guests = guests;
        st.sets = Row::from(sets);
        st.boxes = Row::from(boxes);
        st.ratios = Row::from(ratios);
        st.rigs_owed = !self.set_rigs(st);
        st.is_held = false;
        st.turns.set_bodies(nodes, PackedByteArray::from(upright));
    }

    fn set_rigs(&mut self, st: &Seats) -> bool {
        self.world
            .bind_mut()
            .set_rigs(st.sets.clone(), st.boxes.clone(), st.ratios.clone())
    }

    /// The rigs again when a body with boxes beside its axis faces elsewhere than it did when they were sent.
    fn turn_rigs(&mut self, st: &mut Seats) -> bool {
        let sets = st.turns.turned(st.sets.clone());
        if sets.is_empty() {
            return true;
        }
        st.sets = sets;
        self.set_rigs(st)
    }

    /// The damage types and the hit groups' scales. The exporter sends them too, so it is told the scales.
    fn send_types(&mut self, st: &mut Seats) {
        let o = self.o;
        let table = self
            .resolver
            .as_ref()
            .and_then(|r| held::<Object>(r, &o.hit_groups));
        let mut scales = Vec::new();
        if let Some(mut table) = table {
            if TABLES.own(&table) == 0 {
                let costs = dictionary(&table, &o.multipliers);
                let mut new: Vec<StringName> = costs
                    .keys_shared()
                    .filter_map(|g| g.try_to_relaxed::<StringName>().ok())
                    .filter(|g| !st.group_at.contains_key(g))
                    .collect();
                new.sort_by_cached_key(ToString::to_string);
                for group in &new {
                    st.group_number(group);
                }
                scales.extend(st.groups.iter().map(|g| named(&costs, g).unwrap_or(1.0)));
            } else {
                let known: PackedStringArray =
                    table.call(&o.names, &[]).try_to().unwrap_or_default();
                for group in known.as_slice() {
                    st.group_number(&StringName::from(group));
                }
                scales.extend(st.groups.iter().map(|g| {
                    let scale = table.call(&o.multiplier, &[g.to_variant()]);
                    scale.try_to_relaxed::<f64>().unwrap_or(1.0)
                }));
            }
        }
        let Some(mut defs) = held::<Object>(&self.native, &o.defs) else {
            return;
        };
        let known = defs
            .get(&o.types)
            .try_to::<AnyArray>()
            .map_or(0, |t| t.len() as i64);
        if known == st.types_sent && scales == st.scales {
            return;
        }
        let sent = Row::from(scales.clone());
        if let Some(mut exporter) = held::<Object>(&self.native, &o.exporter) {
            write(&mut exporter, &o.hit_groups, sent.clone());
        }
        let rows = crate::gs_weapon::definitions::type_rows(&mut defs).to_variant();
        if self.world_says(&o.set_damage_types, &[rows, sent.to_variant()]) {
            st.types_sent = known;
            st.scales = scales;
        }
    }

    /// Rigs as they stand now, and every target's vitals and standing. Why the tick stays in script, or "".
    fn send_bodies(&mut self, st: &mut Seats, ask_all: &Cell<bool>) -> &'static str {
        self.follow_guests(st);
        self.ask_stale(st);
        if st.turns.check() >= 0 {
            return "a target's body is missing, leans or is scaled";
        }
        let quiet = self.stamps() == st.stamps;
        let moved = callable(&self.native, &self.o.standing_moved);
        let none_asked = self.standing.is_none() || (moved.is_some() && !ask_all.get());
        if quiet && none_asked && self.hold(st) && st.turns.still(true) {
            if let (Some(_), Some(moved)) = (&self.standing, moved) {
                let ids: PackedInt64Array = moved.call(&[]).try_to().unwrap_or_default();
                for &id in ids.as_slice() {
                    if let Some(s) = st.seat_mut(id).filter(|s| s.whole()) {
                        self.stand(s);
                    }
                }
            }
            let targets = st.held_targets;
            return self.send_turned(st, targets);
        }
        let mut targets = 0;
        let mut is_held = st.is_held;
        let rows = st
            .players
            .iter_mut()
            .map(|s| (s, false))
            .chain(st.guests.iter_mut().map(|s| (s, true)));
        let mut why = "";
        for (s, guest) in rows {
            if !s.whole() {
                if guest {
                    why = "a hit box set without health";
                    break;
                }
                continue;
            }
            why = self.send_body(s, guest, quiet, &mut is_held);
            if !why.is_empty() {
                break;
            }
            targets += 1;
        }
        st.is_held = is_held;
        if !why.is_empty() {
            return why;
        }
        ask_all.set(false);
        self.send_turned(st, targets)
    }

    /// The rest of [`Self::send_bodies`], the same however the `targets` were looked at.
    fn send_turned(&mut self, st: &mut Seats, targets: i64) -> &'static str {
        if !self.turn_rigs(st) {
            return "the turned rigs were refused";
        }
        let sets = self.manager.get(&self.o.set_list).try_to::<AnyArray>();
        if targets != sets.map_or(0, |l| l.len() as i64) {
            return "a hit box set that is not a player's";
        }
        if !self.pose_guests(st) {
            return "a target that is no player was refused";
        }
        let calm = read(&self.native, &self.o.calm);
        let passes = read(&self.native, &self.o.world_passes_guard);
        self.world.bind_mut().set_calm(calm, passes);
        ""
    }

    fn send_body(
        &mut self,
        s: &mut Seat,
        guest: bool,
        quiet: bool,
        is_held: &mut bool,
    ) -> &'static str {
        let o = self.o;
        let stands = if quiet {
            s.rig_unmoved(o)
        } else {
            self.rig_stands(s)
        };
        if s.owed || !stands {
            return "a target changed within the tick";
        }
        let (Some(set_node), Some(health)) = (s.set_node(), s.health()) else {
            return "a target changed within the tick";
        };
        let on: bool = read(set_node, &o.enabled);
        // A guest may be alive and out of reach (burrowed, seated in a hull); a player may not.
        if on != read::<bool>(health, &o.alive) && (on || !guest) {
            return "a living target's zones are off, or a dead one's on";
        }
        if s.misfit {
            return "a hit box is off or hangs elsewhere";
        }
        if self.tell(s, is_held) {
            ""
        } else {
            "a target was refused"
        }
    }

    /// Whose vitals the world lost or never had: a target made again there, whoever did it.
    fn ask_stale(&self, st: &mut Seats) {
        let stale = self.world.bind().stale_targets();
        for &id in stale.as_slice() {
            if let Some(s) = st.seat_mut(id) {
                s.told = false;
                st.is_held = false;
            }
        }
    }

    /// `s`'s vitals and standing, when they are not what the world has. What the table or [`Self::pose_guests`] carries
    /// (alive, health, armour, the last hurt) is not looked at.
    fn tell(&mut self, s: &mut Seat, is_held: &mut bool) -> bool {
        let Some(guard) = s.health().map(|h| read::<i64>(h, &self.o.guard_revision)) else {
            return false;
        };
        if !s.told || s.guard_seen != guard {
            *is_held = false;
            if !self.send_vitals(s) {
                // The target is gone there: made again next tick.
                s.owed = true;
                return false;
            }
            if !s.told {
                s.stood = Row::new();
            }
            s.told = true;
            s.guard_seen = guard;
        }
        self.stand(s);
        true
    }

    /// The game's say over `s`: `[dealt, taken, safe, guarded until tick]`.
    fn stand(&mut self, s: &mut Seat) {
        let Some(standing) = &self.standing else {
            return;
        };
        let row: Row = standing
            .call(&[s.id.to_variant()])
            .try_to()
            .unwrap_or_default();
        if row == s.stood {
            return;
        }
        if let [dealt, taken, safe, until, ..] = *row.as_slice() {
            self.world
                .bind_mut()
                .set_standing(s.id, dealt, taken, safe != 0.0, until as i64);
        }
        s.stood = row;
    }

    fn send_vitals(&mut self, s: &Seat) -> bool {
        let o = self.o;
        let Some(h) = s.health() else {
            return false;
        };
        let float = |name: &StringName| read::<f64>(h, name);
        let count = |name: &StringName| read::<i64>(h, name) as f64;
        let is = |name: &StringName| flag(read(h, name));
        let delay = if HEALTHS.own(h) == 0 {
            (float(&o.regen_delay_sec) * count(&o.tick_rate)).round()
        } else {
            let said = h.clone().call(&o.regen_delay_ticks, &[]);
            said.try_to_relaxed().unwrap_or_default()
        };
        let row = Row::from([
            float(&o.health),
            float(&o.max_health),
            float(&o.overheal_cap),
            float(&o.armour),
            float(&o.max_armour),
            is(&o.alive),
            is(&o.invulnerable),
            count(&o.invulnerable_until_tick),
            is(&o.cannot_die),
            float(&o.last_stand_health),
            count(&o.spawn_protection_ticks),
            delay,
            count(&o.last_damage_tick),
            float(&o.damage_taken),
        ]);
        self.world.bind_mut().set_vitals(s.id, row)
    }

    /// Where the guests stand and how they are.
    fn pose_guests(&mut self, st: &Seats) -> bool {
        if st.guests.is_empty() {
            return true;
        }
        let o = self.o;
        let mut rows = vec![0.0; st.guests.len() * GUEST_ROW];
        for (s, row) in st
            .guests
            .iter()
            .zip(rows.as_chunks_mut::<GUEST_ROW>().0.iter_mut())
        {
            row[0] = s.id as f64;
            let (Some(set_node), Some(health)) = (s.set_node(), s.health()) else {
                continue;
            };
            if !set_node.is_inside_tree() {
                continue;
            }
            row[1] = self.team_of(s.id) as f64;
            row[2] = flag(read(set_node, &o.enabled));
            row[3] = flag(read(health, &o.alive));
            row[4] = read(health, &o.health);
            row[5] = read(health, &o.armour);
            row[6] = read::<i64>(health, &o.last_damage_tick) as f64;
            put_transform(&mut row[7..19], &set_node.get_global_transform());
        }
        self.world.bind_mut().pose_guests(Row::from(rows)) == st.guests.len() as i64
    }

    fn resend(&mut self, st: &mut Seats) {
        self.follow_guests(st);
        self.ask_stale(st);
        let mut is_held = st.is_held;
        for s in st.players.iter_mut().chain(&mut st.guests) {
            if s.whole() {
                self.tell(s, &mut is_held);
            }
        }
        st.is_held = is_held;
        self.turn_rigs(st);
        self.pose_guests(st);
    }
}

fn immune_row(s: &Seat) -> Variant {
    PackedInt64Array::from(s.immune.clone()).to_variant()
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimBodySeats {
    seats: RefCell<Seats>,
    world: RefCell<Option<Gd<GSSimWorld>>>,
    /// Every target is asked how it stands on the next tick with a shot.
    #[init(val = Cell::new(true))]
    asks_all: Cell<bool>,
    /// The seats are out with a call that may run script; who is owed meanwhile waits here.
    busy: Cell<bool>,
    late: RefCell<Vec<i64>>,
}

impl GSSimBodySeats {
    /// The hit groups by the world's numbers.
    pub(crate) fn groups(&self) -> Vec<StringName> {
        self.seats.borrow().groups.clone()
    }

    /// Box `n` of the seat `id` has, if it still stands.
    pub(crate) fn met(&self, id: i64, n: usize) -> Option<Obj> {
        let st = self.seats.borrow();
        let seat = match st.player_at.get(&id) {
            Some(&i) => st.players.get(i),
            None => st.guests.get(*st.guest_at.get(&id)?),
        }?;
        seat.boxes.get(n).filter(|b| b.is_instance_valid()).cloned()
    }

    /// `f` with the seats out of their cell, so script it runs may call back in. `None` without a manager or a world, and
    /// for a call from within another.
    fn with<R>(&self, native: Obj, f: impl FnOnce(&mut Turn, &mut Seats) -> R) -> Option<R> {
        let world = self.world.borrow().clone()?;
        OWN.with(|o| {
            let mut turn = Turn::of(o, native, world)?;
            if self.busy.replace(true) {
                return None;
            }
            let mut seats = self.seats.take();
            let out = f(&mut turn, &mut seats);
            for id in self.late.take() {
                seats.owe(id);
            }
            self.seats.replace(seats);
            self.busy.set(false);
            Some(out)
        })
    }
}

#[godot_api]
impl GSSimBodySeats {
    /// Takes the world the targets go to; false when it is none of ours.
    #[func]
    fn open(&self, world: Option<Gd<Object>>) -> bool {
        crate::calls::hit("GSSimBodySeats.open");
        let world = world.and_then(|w| w.try_cast::<GSSimWorld>().ok());
        let fits = world.is_some();
        self.world.replace(world);
        fits
    }

    /// Forgets what was sent: the world was bound to another table, or the manager is a new one.
    #[func]
    pub(crate) fn reset(&self) {
        crate::calls::hit("GSSimBodySeats.reset");
        let world = self.world.borrow().clone();
        let mut st = self.seats.borrow_mut();
        if let Some(mut world) = world {
            for s in &st.guests {
                world.bind_mut().remove_guest(s.id);
            }
        }
        st.players.clear();
        st.guests.clear();
        st.player_at.clear();
        st.guest_at.clear();
        st.order = PackedInt64Array::new();
        st.sets_seen = -1;
        st.rigs_owed = true;
        st.is_held = false;
        st.types_sent = -1;
        st.scales.clear();
        self.asks_all.set(true);
    }

    /// `standing_moved` lost track of who moved: every target is asked again.
    #[func]
    pub(crate) fn ask_all(&self) {
        crate::calls::hit("GSSimBodySeats.ask_all");
        self.asks_all.set(true);
    }

    /// The world put a fresh player in [param id]'s place: its target went with the old one.
    #[func]
    pub(crate) fn owe(&self, id: i64) {
        crate::calls::hit("GSSimBodySeats.owe");
        if self.busy.get() {
            self.late.borrow_mut().push(id);
        } else {
            self.seats.borrow_mut().owe(id);
        }
    }

    /// After the exporter's refresh and before the orders: every entity's rig and target. [param native] is the script
    /// half, whose manager, defs and hooks are read.
    #[func]
    pub(crate) fn seat(&self, native: Gd<Object>, ids: PackedInt64Array) {
        crate::calls::hit("GSSimBodySeats.seat");
        self.with(native, |turn, seats| turn.seat(seats, &ids));
    }

    /// Rigs as they stand now, and every target's vitals and standing. Why the tick's shots stay in script, or "".
    #[func]
    pub(crate) fn send_bodies(&self, native: Gd<Object>) -> GString {
        crate::calls::hit("GSSimBodySeats.send_bodies");
        self.with(native, |turn, seats| {
            turn.send_bodies(seats, &self.asks_all)
        })
        .unwrap_or("there is no world or no manager")
        .into()
    }

    /// [param id]'s health as the script has it, sent again after the script resolved a shot in between.
    #[func]
    fn send_vitals(&self, native: Gd<Object>, id: i64) -> bool {
        crate::calls::hit("GSSimBodySeats.send_vitals");
        self.with(native, |turn, seats| {
            seats.seat_mut(id).is_some_and(|s| turn.send_vitals(s))
        })
        .unwrap_or(false)
    }

    /// Every target as the script has it, before the world goes on behind a shot the script resolved.
    #[func]
    pub(crate) fn resend_vitals(&self, native: Gd<Object>) {
        crate::calls::hit("GSSimBodySeats.resend_vitals");
        self.with(native, |turn, seats| turn.resend(seats));
    }
}
