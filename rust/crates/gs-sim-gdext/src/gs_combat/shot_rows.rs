//! A tick's shots as `GSSimWorld` settled them: each weapon's rounds sent once, and every outcome raised on the
//! manager's own shots, health and signals. A `GSHealth` that overrides `apply` is still asked.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use godot::builtin::AnyDictionary;
use godot::classes::{GDScript, Node, Node3D};
use godot::prelude::*;
use gs_sim_damage::{Side, side_of};

use super::resolve::{
    DAMAGE, HEALTHS, KEYS, Keys, Obj, callable, dictionary, entry, hurt, list, log_damages, named,
    vec,
};
use super::seats::GSSimBodySeats;
use crate::names::{held, names, read, write};
use crate::stock::Stock;

/// Floats per row of `GSSimWorld.fired`, `hurts` and `marks`.
const FIRED: usize = 44;
const HURT: usize = 26;
const MARK: usize = 21;
/// Refusal codes as `GSDamage.refuse` words them; 2 and 5 are finished in [`refusal`].
const REFUSALS: [&str; 11] = [
    "",
    "no damage type",
    "immune to ",
    "self damage is off",
    "friendly fire is off",
    "below the minimum of ",
    "refused by the game",
    "no health",
    "victim is already dead",
    "victim is invulnerable",
    "spawn protection",
];
const ROUNDS_REFUSED: &str = "a weapon's rounds were refused";

static SETS: Stock = Stock::new("gs_hitbox_set.gd", &[]);

names!(Own {
    bodies = "_bodies",
    coarse_neck = "neck",
    coarse_stomach = "stomach",
    coarse_chest = "chest",
    coarse_hand = "hand",
    coarse_arm = "arm",
    coarse_foot = "foot",
    coarse_knee = "knee",
    coarse_leg = "leg",
    clear,
    append,
    defs,
    handed_back,
    hit_side,
    hits,
    hurts,
    kills,
    left,
    manager,
    marks,
    material_table = "_materials",
    middle,
    mismatch,
    mismatches,
    refused_rows = "refused",
    right,
    set_rounds,
    shots,
    shots_until,
    space_key = "_space_key",
    types,
    wall_default = "_wall_default",
    wall_materials = "_wall_materials",
    wall_ricochets = "_wall_ricochets",
    walls = "_walls",
});

thread_local! {
    static OWN: Own = Own::default();
}

type Row = PackedFloat64Array;

/// What a weapon fires: the penetration row and the body cost of each hit group, both empty for a plain round.
#[derive(Clone, PartialEq)]
struct Kind {
    weapon: i64,
    pen: Row,
    zones: Row,
}

/// The resistance table every round shares: the first one's.
struct Walls {
    materials: VarDictionary,
    ricochets: PackedStringArray,
    resistance: f64,
}

/// What the world said of the last run, with each shot's first row.
#[derive(Default, Clone)]
struct Told {
    hurts: Row,
    marks: Row,
    hurt_at: HashMap<i64, usize>,
    mark_at: HashMap<i64, usize>,
    dead: HashSet<i64>,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimShotRows {
    told: RefCell<Told>,
    sent: RefCell<HashMap<i64, Kind>>,
    walls: RefCell<Option<Walls>>,
    /// Rows the script has to resolve, and why.
    dropped: RefCell<HashMap<i64, String>>,
    /// Rows whose weapon changed its kind of round since its last shot of the tick, sent when their span starts.
    fresh: RefCell<HashMap<i64, Kind>>,
    script: RefCell<Option<Gd<GDScript>>>,
}

#[godot_api]
impl GSSimShotRows {
    /// Forgets what the world was sent.
    #[func]
    pub(crate) fn reset(&self) {
        crate::calls::hit("GSSimShotRows.reset");
        self.sent.borrow_mut().clear();
        *self.walls.borrow_mut() = None;
        self.dropped.borrow_mut().clear();
        self.fresh.borrow_mut().clear();
        *self.told.borrow_mut() = Told::default();
    }

    /// Forgets the last run's rows.
    #[func]
    pub(crate) fn clear(&self) {
        crate::calls::hit("GSSimShotRows.clear");
        *self.told.borrow_mut() = Told::default();
    }

    /// Runs the shots from row `from` on. The row the script must resolve itself, or -1 when all are done.
    #[func]
    pub(crate) fn run(&self, mut native: Gd<Object>, mut world: Gd<Object>, from: i64) -> i64 {
        crate::calls::hit("GSSimShotRows.run");
        OWN.with(|o| {
            let stop = world.call(&o.shots, &[from.to_variant()]);
            self.ran(o, &mut native, &mut world, &stop)
        })
    }

    /// [`Self::run`] up to and without row `until`, where the world takes spans.
    #[func]
    pub(crate) fn run_span(
        &self,
        mut native: Gd<Object>,
        mut world: Gd<Object>,
        from: i64,
        until: i64,
        spans: bool,
    ) -> i64 {
        crate::calls::hit("GSSimShotRows.run_span");
        let kind = self.fresh.borrow_mut().remove(&from);
        OWN.with(|o| {
            if let Some(kind) = kind
                && !self.set_round(o, &mut world, kind)
            {
                return from;
            }
            let stop = if spans {
                world.call(&o.shots_until, &[from.to_variant(), until.to_variant()])
            } else {
                world.call(&o.shots, &[from.to_variant()])
            };
            self.ran(o, &mut native, &mut world, &stop)
        })
    }

    /// Each weapon's rounds, and proof that no listener changed a shot since the world fired it. Why the tick stays in
    /// script, or "". With `per_shot` a shot the world cannot run is dropped and the rest of the tick stays native.
    #[func]
    pub(crate) fn send_rounds(
        &self,
        mut native: Gd<Object>,
        mut world: Gd<Object>,
        fired: PackedFloat64Array,
        by_row: AnyDictionary,
        per_shot: bool,
    ) -> GString {
        crate::calls::hit("GSSimShotRows.send_rounds");
        if per_shot {
            self.dropped.borrow_mut().clear();
            self.fresh.borrow_mut().clear();
        }
        let mut rows: Vec<(i64, Obj)> = by_row
            .iter_shared()
            .filter_map(|(row, shot)| Some((row.try_to().ok()?, shot.try_to().ok()?)))
            .collect();
        if per_shot {
            rows.sort_by_key(|(row, _)| *row);
        }
        KEYS.with(|k| {
            OWN.with(|o| {
                let Some(manager) = held::<Object>(&native, &o.manager) else {
                    return "no manager".into();
                };
                let desk = Desk::of(k, o, &native, &manager);
                let mut seen: HashMap<i64, Kind> = HashMap::new();
                for (index, shot) in &rows {
                    let at = *index as usize * FIRED;
                    let Some(row) = fired.as_slice().get(at..at + FIRED) else {
                        return "a shot without a row".into();
                    };
                    let pen = desk.pen_of(k, shot);
                    if let Some(why) = self.unfit(k, o, &mut native, &desk, row, shot, pen.as_ref())
                    {
                        if per_shot {
                            self.dropped.borrow_mut().insert(*index, why.into());
                            continue;
                        }
                        return why.into();
                    }
                    let weapon = row[2] as i64;
                    let now = desk.kind(k, weapon, pen.as_ref());
                    match seen.get(&weapon) {
                        Some(last) if per_shot => {
                            if *last != now {
                                self.fresh.borrow_mut().insert(*index, now.clone());
                            }
                        }
                        Some(last) if last.pen != now.pen => {
                            return "two kinds of round from one weapon in a tick".into();
                        }
                        _ => {
                            if !self.set_round(o, &mut world, now.clone()) {
                                return ROUNDS_REFUSED.into();
                            }
                        }
                    }
                    seen.insert(weapon, now);
                }
                GString::new()
            })
        })
    }

    /// Row `index`'s outcome on `shot`, applied and told as `GSCombatManager.resolve_shot` does.
    #[func]
    pub(crate) fn raise(&self, mut native: Gd<Object>, index: i64, mut shot: Gd<Object>) {
        crate::calls::hit("GSSimShotRows.raise");
        // Copies (the rows are shared, not cloned): a listener may run or clear the table.
        let (hurts, marks, hurt_at, mark_at, dead) = {
            let told = self.told.borrow();
            (
                told.hurts.clone(),
                told.marks.clone(),
                told.hurt_at.get(&index).copied(),
                told.mark_at.get(&index).copied(),
                told.dead.contains(&index),
            )
        };
        KEYS.with(|k| {
            OWN.with(|o| {
                let Some(mut manager) = held::<Object>(&native, &o.manager) else {
                    return;
                };
                if dead {
                    add(&mut manager, &k.shots_refused, 1);
                    let why = "shooter is dead".to_variant();
                    manager.emit_signal(&k.shot_refused, &[shot.to_variant(), why]);
                    return;
                }
                raise_marks(
                    k,
                    o,
                    &native,
                    &manager,
                    of(marks.as_slice(), mark_at, index, MARK),
                    &mut shot,
                );
                let mut lost: Vec<f64> = Vec::new();
                let rows = of(hurts.as_slice(), hurt_at, index, HURT);
                if !rows.is_empty() {
                    let scene = Scene::of(k, o, &native, &manager, &shot);
                    let damages = shot.get(&k.damages);
                    for r in rows.as_chunks::<HURT>().0 {
                        let Some(damage) = self.damage(k, o, &scene, r) else {
                            return;
                        };
                        damages.call(&o.append, &[damage.to_variant()]);
                        lost.push(r[22]);
                    }
                }
                // By index over what the world settled: a reflection is a row of its own there.
                for (i, native_lost) in lost.iter().enumerate() {
                    let damage = list(&shot, &k.damages)
                        .get(i)
                        .and_then(|d| d.try_to::<Obj>().ok());
                    if let Some(damage) = damage {
                        apply(k, o, &mut native, &mut manager, damage, *native_lost);
                    }
                }
                add(&mut manager, &k.shots_resolved, 1);
                add(&mut native, &o.shots, 1);
                if held::<Object>(&manager, &k.config).is_some_and(|c| read(&c, &k.trace_shots)) {
                    log_damages(k, &mut manager, &shot);
                }
                manager.emit_signal(&k.shot_resolved, &[shot.to_variant()]);
            });
        });
    }
}

impl GSSimShotRows {
    /// Why the script has to resolve this row, if it has to.
    pub(crate) fn why(&self, row: i64) -> Option<String> {
        self.dropped.borrow().get(&row).cloned()
    }

    /// Whether this row's span has to start with another kind of round.
    pub(crate) fn is_fresh(&self, row: i64) -> bool {
        self.fresh.borrow().contains_key(&row)
    }

    fn ran(&self, o: &Own, native: &mut Obj, world: &mut Obj, stop: &Variant) -> i64 {
        let hurts: Row = world.call(&o.hurts, &[]).try_to().unwrap_or_default();
        let marks: Row = world.call(&o.marks, &[]).try_to().unwrap_or_default();
        let gone: PackedInt64Array = world
            .call(&o.refused_rows, &[])
            .try_to()
            .unwrap_or_default();
        {
            let mut told = self.told.borrow_mut();
            told.hurt_at = firsts(hurts.as_slice(), HURT);
            told.mark_at = firsts(marks.as_slice(), MARK);
            told.hurts = hurts;
            told.marks = marks;
            told.dead.extend(gone.as_slice());
        }
        let stop = stop.try_to::<i64>().unwrap_or(-1);
        if stop >= 0 {
            add(native, &o.handed_back, 1);
        }
        stop
    }

    fn set_round(&self, o: &Own, world: &mut Obj, kind: Kind) -> bool {
        if self.sent.borrow().get(&kind.weapon) == Some(&kind) {
            return true;
        }
        let taken = world.call(
            &o.set_rounds,
            &[
                kind.weapon.to_variant(),
                kind.pen.to_variant(),
                kind.zones.to_variant(),
                false.to_variant(),
            ],
        );
        if !taken.try_to::<bool>().unwrap_or(false) {
            return false;
        }
        self.sent.borrow_mut().insert(kind.weapon, kind);
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn unfit(
        &self,
        k: &Keys,
        o: &Own,
        native: &mut Obj,
        desk: &Desk,
        row: &[f64],
        shot: &Obj,
        pen: Option<&Obj>,
    ) -> Option<&'static str> {
        if read(shot, &k.deferred) || read::<i64>(shot, &k.tick) < 0 {
            return Some("a round that flies");
        }
        let origin: Vector3 = read(shot, &k.origin);
        if !as_fired(k, row, shot, origin) {
            return Some("a listener changed the shot");
        }
        let believed = desk
            .origins
            .get(read::<i64>(shot, &k.attacker))
            .and_then(|at| at.try_to::<Vector3>().ok())
            .unwrap_or(origin);
        if f64::from(believed.distance_to(origin)) > desk.max_origin_error {
            return Some("a shot from somewhere else than its shooter");
        }
        if pen.is_some_and(|pen| !self.same_walls(k, o, native, desk, pen)) {
            return Some("a round with its own table of materials");
        }
        None
    }

    /// Resistances are the world's per surface: the first round's table is everybody's.
    fn same_walls(&self, k: &Keys, o: &Own, native: &mut Obj, desk: &Desk, pen: &Obj) -> bool {
        let materials = dictionary(pen, &k.materials);
        let ricochets: PackedStringArray = read(pen, &k.ricochet_materials);
        let resistance: f64 = read(pen, &k.default_resistance);
        if let Some(walls) = self.walls.borrow().as_ref() {
            return resistance == walls.resistance
                && materials == walls.materials
                && ricochets == walls.ricochets;
        }
        let materials = materials.duplicate_shallow();
        let names: VarArray = ricochets
            .as_slice()
            .iter()
            .map(ToGodot::to_variant)
            .collect();
        // The script's `_surface` reads these.
        static PEN: Stock = Stock::new("gs_penetration.gd", &["duplicate_scaled"]);
        let scaled = if PEN.extends(pen)
            && PEN.own(pen) == 0
            && let Some(mut script) = pen.get_script()
            && let Ok(mut copy) = script.call("new", &[]).try_to::<Obj>()
        {
            let power = pen.get("power").to::<f64>() * desk.scale;
            copy.set("power", &power.to_variant());
            for key in [
                "materials",
                "default_resistance",
                "max_depth",
                "body_cost",
                "body_zones",
                "speed",
                "reference_speed",
                "min_damage",
                "max_passes",
                "ricochet_materials",
                "ricochet_angle",
                "ricochet_keep",
                "max_ricochets",
            ] {
                copy.set(key, &pen.get(key));
            }
            copy.to_variant()
        } else {
            pen.clone()
                .call(&k.duplicate_scaled, &[desk.scale.to_variant()])
        };
        native.set(&o.walls, &scaled);
        write(native, &o.wall_materials, materials.clone());
        write(native, &o.wall_ricochets, names.clone());
        write(native, &o.wall_default, resistance);
        native.get(&o.space_key).call(&o.clear, &[]);
        *self.walls.borrow_mut() = Some(Walls {
            materials,
            ricochets,
            resistance,
        });
        true
    }

    /// The `GSDamage` of one row; `None` when gs-combat's script is gone.
    fn damage(&self, k: &Keys, o: &Own, scene: &Scene, r: &[f64]) -> Option<Obj> {
        let script = {
            let mut kept = self.script.borrow_mut();
            if kept.is_none() {
                *kept = godot::tools::try_load::<GDScript>(DAMAGE).ok();
            }
            kept.clone()
        };
        let mut damage: Obj = script?.call(&k.new, &[]).try_to().ok()?;
        let victim = r[2] as i64;
        let kind = usize::try_from(r[4] as i64)
            .ok()
            .and_then(|n| scene.types.get(n))
            .and_then(|t| t.try_to::<Obj>().ok());
        let group: StringName = scene.groups.get(r[5] as usize).cloned().unwrap_or_default();
        let point = v(r, 6);
        let direction = v(r, 9);
        write(&mut damage, &k.attacker, r[1] as i64);
        write(&mut damage, &k.victim, victim);
        write(&mut damage, &k.base_amount, r[3]);
        write(&mut damage, &k.amount, r[3]);
        if let Some(kind) = &kind {
            write(&mut damage, &k.kind, kind.clone());
        }
        write(&mut damage, &k.hit_group, group.clone());
        write(&mut damage, &k.point, point);
        write(&mut damage, &k.direction, direction);
        write(&mut damage, &k.distance, r[12]);
        damage.set(&k.weapon_id, &scene.weapon_id);
        write(&mut damage, &k.tick, r[14] as i64);
        write(&mut damage, &k.critical, r[15] != 0.0);
        let mut context: VarDictionary = read(&damage, &k.context);
        if r[16] > 0.0 {
            context.set("penetrated", r[16] as i64);
            context.set("wallbang", r[17] != 0.0);
        }
        if r[18] != 0.0 {
            context.set("ricochet", r[18] as i64);
        }
        if r[19] != 0.0 {
            context.set("reflected_from", r[19] as i64);
        }
        if r[25] != 0.0 {
            context.set("traded", true);
        }
        let met = usize::try_from(r[24] as i64)
            .ok()
            .and_then(|n| scene.met(victim, n));
        if let Some(mut met) = met {
            let limb = met.get(&k.limb);
            damage.set(&k.limb, &limb);
            static HITBOX: Stock = Stock::new("gs_hitbox.gd", &["resolve_owner"]);
            let owner = if HITBOX.extends(&met) && HITBOX.own(&met) == 0 {
                held::<Object>(&met, &k.owner).map_or_else(
                    || met.call(&k.resolve_owner, &[]),
                    |entity| entity.to_variant(),
                )
            } else {
                met.call(&k.resolve_owner, &[])
            };
            context.set("entity", &owner);
            if let Some(side) = side(k, o, &met, point, direction) {
                context.set(&o.hit_side, side);
            }
        }
        let code = r[20] as i64;
        if code > 0 {
            write(&mut damage, &k.refused, true);
            write(
                &mut damage,
                &k.refusal,
                refusal(k, scene, code, kind.as_ref()).as_str(),
            );
            write(&mut damage, &k.amount, 0.0_f64);
        }
        Some(damage)
    }
}

/// What the proofs of a tick's shots read, once.
struct Desk {
    origins: VarDictionary,
    max_origin_error: f64,
    enabled: bool,
    scale: f64,
    ricochets: bool,
    players: bool,
    /// Each hit group as the rules price it: itself with hit zones, else its coarse one.
    zones: Vec<StringName>,
}

impl Desk {
    fn of(k: &Keys, o: &Own, native: &Obj, manager: &Obj) -> Self {
        let fine = held::<Object>(manager, &k.rules).is_some_and(|rules| read(&rules, &k.hitzones));
        let zones = held::<GSSimBodySeats>(native, &o.bodies)
            .map(|bodies| bodies.bind().groups())
            .unwrap_or_default()
            .into_iter()
            .map(|g| if fine { g } else { coarse(o, g) })
            .collect();
        Self {
            origins: dictionary(manager, &k.origins),
            max_origin_error: held::<Object>(manager, &k.config)
                .map_or(0.0, |config| read(&config, &k.max_origin_error)),
            enabled: read(manager, &k.penetration_enabled),
            scale: read(manager, &k.penetration_scale),
            ricochets: read(manager, &k.ricochet_enabled),
            players: read(manager, &k.penetration_players),
            zones,
        }
    }

    /// The shot's penetration, or `None` when it goes through nothing. Its power is the unscaled one.
    fn pen_of(&self, k: &Keys, shot: &Obj) -> Option<Obj> {
        let pen = held::<Object>(shot, &k.penetration).filter(|_| self.enabled)?;
        let power: f64 = read(&pen, &k.power);
        let passes: i64 = read(&pen, &k.max_passes);
        (power > 0.0 && passes > 0 && power * self.scale > 0.0).then_some(pen)
    }

    fn kind(&self, k: &Keys, weapon: i64, pen: Option<&Obj>) -> Kind {
        let Some(pen) = pen else {
            return Kind {
                weapon,
                pen: Row::new(),
                zones: Row::new(),
            };
        };
        let float = |name: &StringName| read::<f64>(pen, name);
        let count = |name: &StringName| read::<i64>(pen, name) as f64;
        let costs = dictionary(pen, &k.body_zones);
        Kind {
            weapon,
            pen: Row::from([
                float(&k.power) * self.scale,
                float(&k.max_depth),
                float(&k.body_cost),
                float(&k.speed),
                float(&k.reference_speed),
                float(&k.min_damage),
                count(&k.max_passes),
                float(&k.ricochet_angle),
                float(&k.ricochet_keep),
                count(&k.max_ricochets),
                f64::from(u8::from(self.ricochets)),
                f64::from(u8::from(self.players)),
            ]),
            zones: self
                .zones
                .iter()
                .map(|zone| named(&costs, zone).unwrap_or(1.0))
                .collect(),
        }
    }
}

/// What a shot's damage rows name, read once per shot that hit.
struct Scene {
    types: VarArray,
    groups: Vec<StringName>,
    bodies: Option<Gd<GSSimBodySeats>>,
    minimum: f64,
    weapon_id: Variant,
}

impl Scene {
    fn of(k: &Keys, o: &Own, native: &Obj, manager: &Obj, shot: &Obj) -> Self {
        let bodies = held::<GSSimBodySeats>(native, &o.bodies);
        Self {
            types: held::<Object>(native, &o.defs)
                .map(|defs| list(&defs, &o.types))
                .unwrap_or_default(),
            groups: bodies
                .as_ref()
                .map(|b| b.bind().groups())
                .unwrap_or_default(),
            bodies,
            minimum: held::<Object>(manager, &k.rules)
                .map_or(0.0, |rules| read(&rules, &k.minimum)),
            weapon_id: shot.get(&k.weapon_id),
        }
    }

    /// Box `n` of the seat `victim` has.
    fn met(&self, victim: i64, n: usize) -> Option<Obj> {
        self.bodies.as_ref()?.bind().met(victim, n)
    }
}

/// A shot's pellets as `ray_observer` hears them: one ray each, and one more per ricochet.
struct Flight {
    tell: Option<Callable>,
    pellets: Array<Vector3>,
    origin: Vector3,
    max_range: f64,
    pellet: i64,
    from: Vector3,
    along: Vector3,
    far: f64,
}

impl Flight {
    fn to(&mut self, pellet: i64) {
        while self.pellet < pellet {
            if self.pellet >= 0 {
                self.say();
            }
            self.pellet += 1;
            if let Some(along) = self.pellets.get(self.pellet as usize) {
                self.from = self.origin;
                self.along = along;
                self.far = self.max_range;
            }
        }
    }

    fn met(&mut self, pellet: i64, point: Vector3) {
        self.to(pellet);
        self.far = f64::from(self.from.distance_to(point));
    }

    fn turned(&mut self, pellet: i64, point: Vector3, along: Vector3) {
        self.met(pellet, point);
        self.say();
        self.from = point;
        self.along = along;
        self.far = self.max_range;
    }

    fn say(&self) {
        if let Some(tell) = &self.tell {
            tell.call(&[
                self.from.to_variant(),
                self.along.to_variant(),
                self.far.to_variant(),
            ]);
        }
    }
}

/// Impacts, walls gone through and ricochets, and the trace's observers told what flew.
fn raise_marks(k: &Keys, o: &Own, native: &Obj, manager: &Obj, rows: &[f64], shot: &mut Obj) {
    let Some(trace) = held::<Object>(manager, &k.trace) else {
        return;
    };
    let mut flight = Flight {
        tell: callable(&trace, &k.ray_observer),
        pellets: read(shot, &k.pellets),
        origin: read(shot, &k.origin),
        max_range: read(shot, &k.max_range),
        pellet: -1,
        from: Vector3::ZERO,
        along: Vector3::ZERO,
        far: 0.0,
    };
    if !rows.is_empty() {
        let names = list(native, &o.material_table);
        let material = |e: &[f64]| names.get(e[14] as usize).unwrap_or_default();
        let add = |to: &StringName, what: Variant| {
            shot.get(to).call(&o.append, &[what]);
        };
        for row in rows.as_chunks::<MARK>().0 {
            let e = &row[1..];
            let pellet = e[1] as i64;
            match e[0] as i64 {
                1 => {
                    add(&k.impacts, v(e, 2).to_variant());
                    flight.met(pellet, v(e, 2));
                }
                3 => {
                    let mut wall = VarDictionary::new();
                    wall.set("pellet", pellet);
                    wall.set("material", &material(e));
                    wall.set("thickness", e[15]);
                    wall.set("cost", e[16]);
                    wall.set("entry", v(e, 2));
                    wall.set("exit", v(e, 5));
                    wall.set("entry_normal", v(e, 8));
                    wall.set("exit_normal", v(e, 11));
                    wall.set("sheet", e[17] != 0.0);
                    add(&k.penetrations, wall.to_variant());
                }
                4 => {
                    let mut turn = VarDictionary::new();
                    turn.set("pellet", pellet);
                    turn.set("material", &material(e));
                    turn.set("point", v(e, 2));
                    turn.set("normal", v(e, 5));
                    turn.set("angle", e[15]);
                    turn.set("direction", v(e, 8));
                    add(&k.ricochets, turn.to_variant());
                    flight.turned(pellet, v(e, 2), v(e, 8));
                }
                _ => {}
            }
        }
    }
    flight.to(flight.pellets.len() as i64);
    let radius: f64 = read(shot, &k.splash_radius);
    if radius > 0.0
        && let Some(centre) = read::<Array<Vector3>>(shot, &k.impacts).get(0)
        && let Some(tell) = callable(&trace, &k.sphere_observer)
    {
        tell.call(&[centre.to_variant(), radius.to_variant()]);
    }
}

/// One hit the world settled, on the script's own health.
fn apply(
    k: &Keys,
    o: &Own,
    native: &mut Obj,
    manager: &mut Obj,
    mut damage: Obj,
    native_lost: f64,
) {
    if read(&damage, &k.refused) {
        return;
    }
    let victim: i64 = read(&damage, &k.victim);
    let Some(mut health) = entry(&dictionary(manager, &k.healths), victim) else {
        return;
    };
    if HEALTHS.own(&health) == 0 {
        hurt(k, &mut health, &mut damage, victim);
    } else {
        health.call("apply", &[damage.to_variant()]);
    }
    let refused: bool = read(&damage, &k.refused);
    let lost: f64 = read(&damage, &k.health_lost);
    if refused || (lost - native_lost).abs() > 0.01 {
        add(native, &o.mismatches, 1);
        let attacker: i64 = read(&damage, &k.attacker);
        let why: GString = read(&damage, &k.refusal);
        let said =
            format!("{attacker} on {victim}: world {native_lost:.3}, script {lost:.3} {why}");
        write(native, &o.mismatch, said.as_str());
    }
    if refused {
        return;
    }
    add(native, &o.hits, 1);
    manager.emit_signal(&k.damage_applied, &[damage.to_variant()]);
    if !read::<StringName>(&damage, &k.limb).is_empty() {
        static MANAGER: Stock = Stock::new("gs_combat_manager.gd", &["_emit_limb_hit"]);
        if MANAGER.extends(manager) && MANAGER.own(manager) == 0 {
            super::resolve::limb_hit(k, manager, &damage);
        } else {
            manager.call(&k.emit_limb, &[damage.to_variant()]);
        }
    }
    if read(&damage, &k.lethal) {
        add(native, &o.kills, 1);
        manager.emit_signal(
            &k.entity_killed,
            &[victim.to_variant(), damage.to_variant()],
        );
    }
}

/// Whether the shot is still the one the world fired, as `Vector3.is_equal_approx` and `is_equal_approx` say.
fn as_fired(k: &Keys, row: &[f64], shot: &Obj, origin: Vector3) -> bool {
    let near =
        |name: &StringName, at: usize| gs_sim_damage::is_equal_approx(read(shot, name), row[at]);
    let fired = v(row, 6);
    let close = |a: f32, b: f32| a == b || (a - b).abs() < (1e-5 * a.abs()).max(1e-5);
    read::<i64>(shot, &k.attacker) == row[0] as i64
        && close(origin.x, fired.x)
        && close(origin.y, fired.y)
        && close(origin.z, fired.z)
        && near(&k.damage, 12)
        && near(&k.max_range, 14)
        && read::<Array<Vector3>>(shot, &k.pellets).len() as i64 == row[26] as i64 - row[25] as i64
        && near(&k.splash_radius, 17)
        && near(&k.splash_damage, 18)
}

/// Which side of the body the round met, as the shooter sees it; `None` for a box outside a set.
fn side<'a>(
    k: &Keys,
    o: &'a Own,
    met: &Obj,
    point: Vector3,
    direction: Vector3,
) -> Option<&'a StringName> {
    let mut parent = met.clone().try_cast::<Node>().ok()?.get_parent();
    while let Some(node) = parent {
        if SETS.extends(&node) {
            let set = node.try_cast::<Node3D>().ok()?;
            let centre = set.get_global_transform() * read::<Vector3>(&set, &k.bounds_offset);
            let quarter = read::<f64>(&set, &k.bounds_radius) * 0.25;
            return Some(
                match side_of(vec(point), vec(centre), vec(direction), quarter) {
                    Side::Left => &o.left,
                    Side::Middle => &o.middle,
                    Side::Right => &o.right,
                },
            );
        }
        parent = node.get_parent();
    }
    None
}

fn refusal(k: &Keys, scene: &Scene, code: i64, kind: Option<&Obj>) -> String {
    let said = REFUSALS[(code as usize).min(REFUSALS.len() - 1)];
    match (code, kind) {
        (2, Some(kind)) => format!("{said}{}", read::<StringName>(kind, &k.id)),
        (5, _) => format!("{said}{:.1}", scene.minimum),
        _ => said.to_owned(),
    }
}

/// `GSHitzone.coarse`.
fn coarse(o: &Own, group: StringName) -> StringName {
    if group == o.coarse_neck || group == o.coarse_stomach {
        o.coarse_chest.clone()
    } else if group == o.coarse_hand {
        o.coarse_arm.clone()
    } else if group == o.coarse_foot || group == o.coarse_knee {
        o.coarse_leg.clone()
    } else {
        group
    }
}

/// Where each shot's rows start.
fn firsts(rows: &[f64], stride: usize) -> HashMap<i64, usize> {
    let mut out = HashMap::new();
    for (n, row) in rows.chunks_exact(stride).enumerate() {
        out.entry(row[0] as i64).or_insert(n * stride);
    }
    out
}

/// Shot `index`'s rows, from `first` while they are its own.
fn of(rows: &[f64], first: Option<usize>, index: i64, stride: usize) -> &[f64] {
    let own = first.and_then(|at| rows.get(at..)).unwrap_or_default();
    let count = own
        .chunks_exact(stride)
        .take_while(|row| row[0] as i64 == index)
        .count();
    &own[..count * stride]
}

fn v(row: &[f64], at: usize) -> Vector3 {
    Vector3::new(row[at] as f32, row[at + 1] as f32, row[at + 2] as f32)
}

fn add(to: &mut Obj, name: &StringName, by: i64) {
    let sum = read::<i64>(to, name) + by;
    write(to, name, sum);
}
