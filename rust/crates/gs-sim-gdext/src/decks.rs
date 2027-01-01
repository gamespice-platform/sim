//! `GSSimDecks`: Smash Copter's platforms and stand-ins, a tick of all of them per call.
//!
//! Only the layout is held. Every moving number is read from the script's `Deck` objects and written back to them,
//! because the game and its suites write the decks directly. Signals and collapses stay in script.

use crate::roster_tick::{field, put};
use godot::builtin::AnyArray;
use godot::prelude::*;
use gs_sim_decks::{
    Bot, Deck, Event, Living, LoadRules, Ring, Slab, StepRules, Turn, Vec2, add_load, add_prop,
    drive, normal, pose, step,
};
use gs_sim_math::Vec3;

fn vec3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

fn vector3(v: Vec3) -> Vector3 {
    Vector3::new(v.x, v.y, v.z)
}

fn vec2(v: Vector2) -> Vec2 {
    Vec2::new(v.x, v.y)
}

fn vector2(v: Vec2) -> Vector2 {
    Vector2::new(v.x, v.y)
}

fn row(at: usize) -> i32 {
    i32::try_from(at).unwrap_or(i32::MAX)
}

fn index(at: i32) -> Option<usize> {
    usize::try_from(at).ok()
}

/// The `at`th of `values`, zero past the end.
fn number(values: &PackedFloat64Array, at: usize) -> f64 {
    values.get(at).unwrap_or(0.0)
}

macro_rules! names {
    ($($n:ident),* $(,)?) => {
        /// A deck's script names, made once.
        #[allow(non_snake_case)]
        struct Names { $($n: StringName),* }
        impl Names {
            fn new() -> Self {
                Self { $($n: StringName::from(stringify!($n))),* }
            }
        }
    };
}

names! {
    state, lean, lean_velocity, sink, sink_velocity, falling_for, load_torque, load_mass, body,
    previous_normal, previous_sink, _normal, _normal_lean,
    decks, config, gravity, stiffness_scale,
    platform_stiffness, platform_inertia, platform_damping, platform_collapse_lean, fall_tip_rate,
    fall_gravity_scale, platform_fall_seconds, platform_motion_gain, run_speed, platform_load_gain,
}

/// How far above a deck a loose prop still counts as resting on it, metres.
const PROP_REACH: f64 = 1.8;

/// What `gs_sim_decks::step` marks a deck with.
const MOVED: i32 = 1;
const KEEP_LAST: i32 = 2;
const DRAWN: i32 = 4;

fn load_rules(rules: &PackedFloat64Array) -> LoadRules {
    LoadRules {
        motion_gain: number(rules, 0),
        run_speed: number(rules, 1),
        load_gain: number(rules, 2),
        reach: number(rules, 3),
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimDecks {
    #[init(val = Names::new())]
    k: Names,
    slabs: Vec<Slab>,
    marks: Vec<i32>,
    /// The decks as [`GSSimDecks::pull`] last read them, for the stand-ins.
    held: Vec<Deck>,
}

impl GSSimDecks {
    /// What each of `bots` does about the decks under it; empty unless the decks were pulled.
    pub(crate) fn turns(
        &self,
        living: &[Living],
        bots: &[Bot],
        notice: f64,
        ring: Option<&Ring>,
    ) -> Vec<Turn> {
        if self.held.len() != self.slabs.len() {
            return Vec::new();
        }
        drive(&self.slabs, &self.held, living, bots, notice, ring)
    }

    /// Every deck's object and numbers; `None` unless there is one for each slab.
    fn read(&self, decks: &AnyArray) -> Option<(Vec<Gd<Object>>, Vec<Deck>)> {
        if decks.len() != self.slabs.len() {
            return None;
        }
        let k = &self.k;
        let mut objects = Vec::with_capacity(decks.len());
        let mut rows = Vec::with_capacity(decks.len());
        for deck in decks.iter_shared() {
            let deck = deck.try_to::<Gd<Object>>().ok()?;
            let pair = |name| vec2(field::<Vector2>(&deck, name).unwrap_or_default());
            let one = |name| field::<f64>(&deck, name).unwrap_or(0.0);
            rows.push(Deck {
                lean: pair(&k.lean),
                state: field::<i32>(&deck, &k.state)?,
                sink: one(&k.sink),
                lean_velocity: pair(&k.lean_velocity),
                torque: pair(&k.load_torque),
                sink_velocity: one(&k.sink_velocity),
                falling_for: one(&k.falling_for),
                mass: one(&k.load_mass),
            });
            objects.push(deck);
        }
        Some((objects, rows))
    }

    fn write_loads(&self, objects: &mut [Gd<Object>], rows: &[Deck]) {
        for (object, row) in objects.iter_mut().zip(rows) {
            put(object, &self.k.load_torque, vector2(row.torque));
            put(object, &self.k.load_mass, row.mass);
        }
    }

    /// Writes one stepped deck back, and moves its body.
    fn write_step(&self, object: &mut Gd<Object>, slab: &Slab, was: &Deck, now: &Deck, mark: i32) {
        let k = &self.k;
        if mark & MOVED == 0 {
            return;
        }
        if mark & KEEP_LAST != 0 {
            put(object, &k.previous_normal, vector3(normal(was.lean)));
            put(object, &k.previous_sink, was.sink);
        }
        put(object, &k.lean, vector2(now.lean));
        put(object, &k._normal, vector3(normal(now.lean)));
        put(object, &k._normal_lean, vector2(now.lean));
        put(object, &k.lean_velocity, vector2(now.lean_velocity));
        put(object, &k.sink, now.sink);
        put(object, &k.sink_velocity, now.sink_velocity);
        put(object, &k.falling_for, now.falling_for);
        if mark & DRAWN == 0 {
            return;
        }
        if let Some(mut body) = field::<Gd<Node3D>>(object, &k.body)
            && body.is_inside_tree()
        {
            let at = pose(slab, now);
            let [x, y, z] = at.rows.map(vector3);
            body.set_global_transform(Transform3D::new(
                Basis::from_rows(x, y, z),
                vector3(at.origin),
            ));
        }
    }
}

#[godot_api]
impl GSSimDecks {
    /// Holds a field: one row per deck, `supports` two (both -1 for a deck on its own spring). Returns how many.
    #[func]
    fn set_layout(
        &mut self,
        centres: PackedVector3Array,
        halves: PackedFloat64Array,
        footprints: PackedVector2Array,
        lips: PackedVector2Array,
        supports: PackedInt32Array,
    ) -> i64 {
        crate::calls::hit("GSSimDecks.set_layout");
        self.slabs = centres
            .as_slice()
            .iter()
            .enumerate()
            .map(|(at, centre)| {
                let end = |side: usize| supports.get(at * 2 + side).and_then(index);
                Slab {
                    centre: vec3(*centre),
                    half: number(&halves, at),
                    footprint: vec2(footprints.get(at).unwrap_or_default()),
                    lips: vec2(lips.get(at).unwrap_or_default()),
                    supports: end(0).zip(end(1)).map(|(near, far)| [near, far]),
                }
            })
            .collect();
        i64::from(row(self.slabs.len()))
    }

    /// Nothing stands on any of `decks`.
    #[func]
    fn clear_loads(&self, decks: AnyArray) {
        crate::calls::hit("GSSimDecks.clear_loads");
        for deck in decks.iter_shared() {
            if let Ok(mut deck) = deck.try_to::<Gd<Object>>() {
                put(&mut deck, &self.k.load_torque, Vector2::ZERO);
                put(&mut deck, &self.k.load_mass, 0.0_f64);
            }
        }
    }

    /// One more weight on deck `at_deck`, over what is there. `rules` as [`GSSimDecks::load_all`] takes them. For a
    /// caller with a single load; the tick uses `load_all`.
    #[func]
    fn add_one(
        &self,
        decks: AnyArray,
        at_deck: i32,
        at: Vector3,
        kilos: f64,
        motion: f64,
        rules: PackedFloat64Array,
    ) {
        crate::calls::hit("GSSimDecks.add_one");
        let Some(deck) = index(at_deck).filter(|deck| *deck < self.slabs.len()) else {
            return;
        };
        let Some((mut objects, mut rows)) = self.read(&decks) else {
            return;
        };
        let rules = load_rules(&rules);
        add_load(
            &self.slabs,
            &mut rows,
            &rules,
            deck,
            vec3(at),
            kilos,
            motion,
        );
        self.write_loads(&mut objects, &rows);
    }

    /// Everything standing on the field, in place of what stood there: `rows` are `GSSimCopter.gather_loads`' five, riders
    /// on the deck they name, then props on whichever they are over. `rules` is motion gain, run speed, load gain, prop
    /// reach.
    #[func]
    fn load_all(&self, decks: AnyArray, rows: AnyArray, rules: PackedFloat64Array) {
        crate::calls::hit("GSSimDecks.load_all");
        let Some((mut objects, mut held)) = self.read(&decks) else {
            return;
        };
        for deck in &mut held {
            deck.torque = Vec2::new(0.0, 0.0);
            deck.mass = 0.0;
        }
        let rules = load_rules(&rules);
        let riders: PackedInt32Array = part(&rows, 0);
        let rider_at: PackedVector3Array = part(&rows, 1);
        let weights: PackedFloat64Array = part(&rows, 2);
        let prop_at: PackedVector3Array = part(&rows, 3);
        let prop_kilos: PackedFloat64Array = part(&rows, 4);
        let pairs = weights.as_slice().as_chunks::<2>().0;
        for ((deck, at), [kilos, speed]) in
            riders.as_slice().iter().zip(rider_at.as_slice()).zip(pairs)
        {
            if let Some(deck) = index(*deck) {
                add_load(
                    &self.slabs,
                    &mut held,
                    &rules,
                    deck,
                    vec3(*at),
                    *kilos,
                    *speed,
                );
            }
        }
        for (at, kilos) in prop_at.as_slice().iter().zip(prop_kilos.as_slice()) {
            add_prop(&self.slabs, &mut held, &rules, vec3(*at), *kilos);
        }
        self.write_loads(&mut objects, &held);
    }

    /// `load_all` for the game's platform field, whose decks and config are read here.
    #[func]
    pub(crate) fn load_field(&self, field_of: Gd<Object>, rows: AnyArray) {
        crate::calls::hit("GSSimDecks.load_field");
        let k = &self.k;
        let (Some(decks), Some(config)) = (
            field::<AnyArray>(&field_of, &k.decks),
            field::<Gd<Object>>(&field_of, &k.config),
        ) else {
            return;
        };
        let of = |name| field::<f64>(&config, name).unwrap_or(0.0);
        let rules = [
            of(&k.platform_motion_gain),
            of(&k.run_speed),
            of(&k.platform_load_gain),
            PROP_REACH,
        ];
        self.load_all(decks, rows, PackedFloat64Array::from(rules));
    }

    /// `step_all` for the game's platform field, whose decks and config are read here.
    #[func]
    pub(crate) fn step_field(&mut self, field_of: Gd<Object>, delta: f64) -> PackedInt32Array {
        crate::calls::hit("GSSimDecks.step_field");
        let k = &self.k;
        let (Some(decks), Some(config)) = (
            field::<AnyArray>(&field_of, &k.decks),
            field::<Gd<Object>>(&field_of, &k.config),
        ) else {
            return PackedInt32Array::new();
        };
        let of = |name| field::<f64>(&config, name).unwrap_or(0.0);
        let softness = field::<f64>(&field_of, &k.stiffness_scale).unwrap_or(1.0);
        let rules = [
            of(&k.platform_stiffness) * softness.max(0.01),
            of(&k.platform_inertia).max(1.0),
            of(&k.platform_damping),
            of(&k.platform_collapse_lean),
            of(&k.fall_tip_rate),
            field::<f64>(&field_of, &k.gravity).unwrap_or(0.0),
            of(&k.fall_gravity_scale),
            of(&k.platform_fall_seconds),
        ];
        self.step_all(decks, PackedFloat64Array::from(rules), delta)
    }

    /// One tick of every deck, written back onto the decks and their bodies. `rules` is stiffness, inertia, damping,
    /// collapse lean, tip rate, gravity, its scale, fall seconds. Returns what the script decides on, as (deck, what)
    /// pairs: 0 leant too far, 1 lost a support, 2 finished falling.
    #[func]
    fn step_all(
        &mut self,
        decks: AnyArray,
        rules: PackedFloat64Array,
        delta: f64,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimDecks.step_all");
        let Some((mut objects, mut rows)) = self.read(&decks) else {
            return PackedInt32Array::new();
        };
        let was: Vec<Deck> = rows
            .iter()
            .map(|deck| Deck {
                lean: deck.lean,
                sink: deck.sink,
                ..Deck::default()
            })
            .collect();
        let rules = StepRules {
            stiffness: number(&rules, 0),
            inertia: number(&rules, 1),
            damping: number(&rules, 2),
            collapse_lean: number(&rules, 3),
            tip_rate: number(&rules, 4),
            gravity: number(&rules, 5),
            gravity_scale: number(&rules, 6),
            fall_seconds: number(&rules, 7),
        };
        let mut marks = std::mem::take(&mut self.marks);
        let events = step(&self.slabs, &mut rows, &rules, delta, &mut marks);
        for (at, object) in objects.iter_mut().enumerate() {
            let mark = marks.get(at).copied().unwrap_or(0);
            self.write_step(object, &self.slabs[at], &was[at], &rows[at], mark);
        }
        self.marks = marks;
        events
            .into_iter()
            .flat_map(|event| match event {
                Event::Leant(at) => [row(at), 0],
                Event::Unsupported(at) => [row(at), 1],
                Event::Gone(at) => [row(at), 2],
            })
            .collect()
    }

    /// Reads `decks` for the stand-ins of this tick.
    #[func]
    pub(crate) fn pull(&mut self, decks: AnyArray) {
        crate::calls::hit("GSSimDecks.pull");
        self.held = self.read(&decks).map(|(_, rows)| rows).unwrap_or_default();
    }
}

/// The `at`th packed array of `rows`, empty when it is not there.
fn part<T: FromGodot + Default>(rows: &AnyArray, at: usize) -> T {
    rows.get(at)
        .and_then(|v| v.try_to_relaxed::<T>().ok())
        .unwrap_or_default()
}
