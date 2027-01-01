//! `GSSimZombieBrains`: the tables every zombie of Zombie Zone thinks from, filled once a tick by the horde (survivors,
//! chase rules, barricades, ladders), and each brain's turn state and progress watch. `zz::brains` thinks from them and
//! `zz::brains_move` walks from them.

use godot::builtin::AnyDictionary;
use godot::classes::Node3D;
use godot::obj::InstanceId;
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_zombie::decide::{self, Barricade, Barricades};
use gs_sim_zombie::steer::{self, SteerIn, SteerOut, Turn, TurnProfile, Watch};
use gs_sim_zombie::{Chaser, Rules, Survivor, Who};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

/// Set once a horde gives its rules: other games' brains skip the zombie questions.
pub(crate) static THINKING: AtomicBool = AtomicBool::new(false);

/// `set_survivors` flag bits.
const ALIVE: i32 = 1;
const DOWN: i32 = 2;

/// The tick's survivor table, chase rules and map tables, and what each brain keeps between two steers.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZombieBrains {
    ids: Vec<StringName>,
    survivors: Vec<Survivor>,
    rules: Rules,
    empty: StringName,
    names: Option<Names>,
    /// The intact barricades ([method set_barricades]) and their ids.
    barricades: Barricades,
    barricade_ids: Vec<GString>,
    /// Each brain's turn and progress watch, by the brain's instance id.
    store: HashMap<i64, Stored>,
    /// The store's size at which the next put sweeps out freed brains (doubles with the store; no cap).
    sweep_at: usize,
    /// The map's ladders and how fast a zombie climbs one ([method set_ladders]).
    ladders: Vec<Aabb>,
    ladder_speed: f64,
}

/// One zombie's state held in [member GSSimZombieBrains.store]: its character's turn state and
/// tuning, and its brain's progress watch.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Stored {
    /// The character the turn belongs to.
    who: i64,
    turn: Turn,
    profile: TurnProfile,
    progress_at: Vec3,
    progress_since: f64,
    stuck_seconds: f64,
}

/// The store's first sweep size.
const SWEEP_FIRST: usize = 64;

/// The members of a character its turn state is read from, named once.
struct Names {
    peak: StringName,
    over_amt: StringName,
    over_axis: StringName,
    turns: StringName,
    view_factor: StringName,
    view_turn_deg: StringName,
    overshoot: StringName,
    seed: StringName,
}

impl Names {
    fn new() -> Self {
        let n = |s: &str| StringName::from(s);
        Self {
            peak: n("_peak_turn"),
            over_amt: n("_over_amt"),
            over_axis: n("_over_axis"),
            turns: n("_turns"),
            view_factor: n("view_factor"),
            view_turn_deg: n("view_turn_deg"),
            overshoot: n("overshoot"),
            seed: n("seed_value"),
        }
    }
}

#[inline]
pub(crate) fn v3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

#[inline]
pub(crate) fn gv(v: Vec3) -> Vector3 {
    Vector3::new(v.x, v.y, v.z)
}

/// A member read as `T`, or `None` when it is missing or another type (the caller falls back to the script).
#[inline]
fn member<T: FromGodot>(o: &Gd<Object>, name: &StringName) -> Option<T> {
    o.get(name).try_to_relaxed::<T>().ok()
}

impl GSSimZombieBrains {
    fn who(&self, name: &StringName) -> Who {
        if *name == self.empty {
            return Who::Nobody;
        }
        self.ids
            .iter()
            .position(|id| id == name)
            .map_or(Who::Unknown, Who::Is)
    }
}

#[godot_api]
impl GSSimZombieBrains {
    /// The tick's survivors: [param ids], where each stands, and its flags (1 alive, 2 down), as
    /// the horde's facts. Arrays of different sizes are an error and empty the table.
    #[func]
    fn set_survivors(
        &mut self,
        ids: Array<StringName>,
        at: PackedVector3Array,
        flags: PackedInt32Array,
    ) -> bool {
        crate::calls::hit("GSSimZombieBrains.set_survivors");
        self.ids.clear();
        self.survivors.clear();
        let (at, flags) = (at.as_slice(), flags.as_slice());
        if ids.len() != at.len() || ids.len() != flags.len() {
            godot_error!(
                "GSSimZombieBrains.set_survivors: {} ids, {} positions, {} flags",
                ids.len(),
                at.len(),
                flags.len()
            );
            return false;
        }
        for (i, id) in ids.iter_shared().enumerate() {
            self.ids.push(id);
            self.survivors.push(Survivor {
                at: Vec3::new(at[i].x, at[i].y, at[i].z),
                alive: flags[i] & ALIVE != 0,
                down: flags[i] & DOWN != 0,
            });
        }
        true
    }

    /// [method set_survivors] from the horde's own table: `id -> {position, alive, down}`.
    #[func]
    pub(crate) fn feed_survivors(&mut self, survivors: AnyDictionary) {
        crate::calls::hit("GSSimZombieBrains.feed_survivors");
        self.ids.clear();
        self.survivors.clear();
        for (id, facts) in survivors.iter_shared() {
            let (Ok(id), Ok(facts)) = (
                id.try_to_relaxed::<StringName>(),
                facts.try_to::<AnyDictionary>(),
            )
            else {
                continue;
            };
            let is = |name: &str| facts.get(name).is_some_and(|value| value.booleanize());
            let at: Vector3 = facts
                .get("position")
                .and_then(|at| at.try_to().ok())
                .unwrap_or_default();
            self.ids.push(id);
            self.survivors.push(Survivor {
                at: v3(at),
                alive: is("alive"),
                down: is("down"),
            });
        }
    }

    /// The tick's chase rules: the walking and running chase speeds, whether an Angry Box is on
    /// and the share of rolls that run under it, and whether a downed survivor is struck on the ground.
    #[func]
    pub(crate) fn set_rules(
        &mut self,
        walk_speed: f64,
        run_speed: f64,
        angry: bool,
        runner_fraction: f64,
        down_attack: bool,
    ) {
        crate::calls::hit("GSSimZombieBrains.set_rules");
        THINKING.store(true, Ordering::Relaxed);
        self.rules = Rules {
            walk_speed,
            run_speed,
            angry,
            runner_fraction,
            down_attack,
        };
    }

    /// The intact barricades: [param ids] in the horde's order, each box's position and size, the grid's
    /// [param cell] in metres and the bash [param reach]. Arrays of different sizes or a cell not above zero
    /// are an error and empty the table.
    #[func]
    fn set_barricades(
        &mut self,
        ids: PackedStringArray,
        position: PackedVector3Array,
        size: PackedVector3Array,
        cell: f64,
        reach: f64,
    ) -> bool {
        crate::calls::hit("GSSimZombieBrains.set_barricades");
        self.barricades = Barricades::default();
        self.barricade_ids.clear();
        let (ids, position, size) = (ids.as_slice(), position.as_slice(), size.as_slice());
        if ids.len() != position.len() || ids.len() != size.len() {
            godot_error!(
                "GSSimZombieBrains.set_barricades: {} ids, {} positions, {} sizes",
                ids.len(),
                position.len(),
                size.len()
            );
            return false;
        }
        let boxes = position
            .iter()
            .zip(size)
            .map(|(p, s)| Barricade {
                position: v3(*p),
                size: v3(*s),
            })
            .collect();
        let Some(table) = Barricades::new(boxes, cell, reach) else {
            godot_error!("GSSimZombieBrains.set_barricades: cell {cell} is not above zero");
            return false;
        };
        self.barricades = table;
        self.barricade_ids = ids.to_vec();
        true
    }

    /// [method set_barricades] from the horde's own table: `id -> {bounds: AABB}`. False when `cell` is not above zero.
    #[func]
    pub(crate) fn feed_barricades(
        &mut self,
        barricades: AnyDictionary,
        cell: f64,
        reach: f64,
    ) -> bool {
        crate::calls::hit("GSSimZombieBrains.feed_barricades");
        let (ids, boxes): (Vec<GString>, Vec<Barricade>) = barricades
            .iter_shared()
            .filter_map(|(id, of)| {
                let bounds: Aabb = of
                    .try_to::<AnyDictionary>()
                    .ok()?
                    .get("bounds")?
                    .try_to()
                    .ok()?;
                let barricade = Barricade {
                    position: v3(bounds.position),
                    size: v3(bounds.size),
                };
                Some((id.to_string().as_str().into(), barricade))
            })
            .unzip();
        let table = Barricades::new(boxes, cell, reach);
        let taken = table.is_some();
        self.barricades = table.unwrap_or_default();
        self.barricade_ids = if taken { ids } else { Vec::new() };
        taken
    }

    /// How many barricades [method set_barricades] holds.
    #[func]
    fn barricades(&self) -> i32 {
        crate::calls::hit("GSSimZombieBrains.barricades");
        i32::try_from(self.barricades.len()).unwrap_or(i32::MAX)
    }

    /// The barricade a zombie at `at` heading along `wish` would walk into, empty for none.
    #[func]
    fn barricade_in_way(&self, at: Vector3, wish: Vector3) -> GString {
        crate::calls::hit("GSSimZombieBrains.barricade_in_way");
        self.barred(at, wish).unwrap_or_default()
    }

    /// Zombies in the store (freed brains included until the next sweep).
    #[func]
    fn stored(&self) -> i64 {
        crate::calls::hit("GSSimZombieBrains.stored");
        self.store.len() as i64
    }

    /// The map's ladders and how fast a zombie climbs one (0 for never).
    #[func]
    pub(crate) fn set_ladders(&mut self, boxes: Array<Aabb>, speed: f64) {
        crate::calls::hit("GSSimZombieBrains.set_ladders");
        self.ladders.clear();
        self.ladders.extend(boxes.iter_shared());
        self.ladder_speed = speed;
    }

    /// Survivors in the table.
    #[func]
    fn survivors(&self) -> i32 {
        crate::calls::hit("GSSimZombieBrains.survivors");
        self.survivors.len() as i32
    }
}

/// What a decision knows about one zombie.
pub(crate) struct Hunter<'a> {
    pub(crate) forced: &'a StringName,
    pub(crate) target: &'a StringName,
    pub(crate) pace: f64,
    pub(crate) roll: f64,
    pub(crate) reach: f64,
    pub(crate) ring: f64,
    pub(crate) burning: bool,
    pub(crate) crawler: bool,
    pub(crate) swinging: bool,
    pub(crate) here: Vector3,
}

/// One steer of a zombie's body.
pub(crate) struct Walk {
    pub(crate) here: Vec3,
    pub(crate) facing: Vec3,
    pub(crate) facing_at_tick: Vector3,
    pub(crate) direction: Vec3,
    pub(crate) to: Vector3,
    pub(crate) speed: f64,
    pub(crate) delta: f64,
    pub(crate) now: f64,
}

impl GSSimZombieBrains {
    /// Whom a common chases, how, and whether it has to ask for a place first.
    pub(crate) fn chase(&self, z: &Hunter) -> decide::Decision {
        let chaser = Chaser {
            forced: self.who(z.forced),
            target: self.who(z.target),
            pace: z.pace,
            roll: z.roll,
            reach: z.reach,
            burning: z.burning,
            crawler: z.crawler,
            here: v3(z.here),
        };
        decide::decide_chase(&self.survivors, &self.rules, &chaser, z.ring, z.swinging)
    }

    /// Metres to the nearest living survivor.
    pub(crate) fn nearest(&self, at: Vector3) -> f64 {
        decide::nearest(&self.survivors, v3(at))
    }

    /// The barricade a zombie at `at` wishing `wish` is pressed against.
    pub(crate) fn barred(&self, at: Vector3, wish: Vector3) -> Option<GString> {
        let i = self.barricades.in_way(v3(at), v3(wish))?;
        self.barricade_ids.get(i).cloned()
    }

    pub(crate) fn rules(&self) -> &Rules {
        &self.rules
    }

    pub(crate) fn ladder_speed(&self) -> f64 {
        self.ladder_speed
    }

    pub(crate) fn ladders(&self) -> &[Aabb] {
        &self.ladders
    }

    /// The turn and the progress watch of the brain `key`, read off its character the first time (and again when it is
    /// given another).
    fn entry(&mut self, key: i64, character: &Gd<Object>, stuck_seconds: f64) -> Option<Stored> {
        let who = character.instance_id().to_i64();
        if let Some(e) = self.store.get(&key)
            && e.who == who
        {
            return Some(*e);
        }
        let (turn, profile) = turn_of(self.names.get_or_insert_with(Names::new), character)?;
        if self.store.len() >= self.sweep_at.max(SWEEP_FIRST) {
            self.store.retain(|&id, _| {
                Gd::<Object>::try_from_instance_id(InstanceId::from_i64(id)).is_ok()
            });
            self.sweep_at = self.store.len() * 2;
        }
        let e = Stored {
            who,
            turn,
            profile,
            progress_at: v3(Vector3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY)),
            progress_since: 0.0,
            stuck_seconds,
        };
        self.store.insert(key, e);
        Some(e)
    }

    /// Turns and walks the brain `key` one step; `rough` when its path can be left for a straight walk once it is stuck.
    pub(crate) fn walk(
        &mut self,
        key: i64,
        character: &Gd<Object>,
        stuck_seconds: f64,
        w: &Walk,
        rough: bool,
    ) -> Option<SteerOut> {
        let e = self.entry(key, character, stuck_seconds)?;
        let mut turn = e.turn;
        let out = steer::steer(
            &mut turn,
            &e.profile,
            &SteerIn {
                here: w.here,
                facing: w.facing,
                facing_at_tick: v3(w.facing_at_tick),
                direction: w.direction,
                to: v3(w.to),
                speed: w.speed,
                delta: w.delta,
                now: w.now,
                progress_at: e.progress_at,
                progress_since: e.progress_since,
                stuck_seconds: e.stuck_seconds,
            },
        );
        if out.steered {
            let mut kept = e;
            kept.turn = turn;
            if out.watch == Watch::Reset || (rough && out.watch == Watch::Stuck) {
                kept.progress_at = w.here;
                kept.progress_since = w.now;
            }
            self.store.insert(key, kept);
        }
        Some(out)
    }

    /// Turns the brain `key` toward `direction`: the point its body is to look at, if it turns.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn face(
        &mut self,
        key: i64,
        character: &Gd<Object>,
        stuck_seconds: f64,
        (here, facing): (Vec3, Vec3),
        facing_at_tick: Vector3,
        direction: Vector3,
        delta: f64,
    ) -> Option<Option<Vec3>> {
        let mut e = self.entry(key, character, stuck_seconds)?;
        let look = steer::face(
            &mut e.turn,
            &e.profile,
            here,
            facing,
            v3(facing_at_tick),
            v3(direction),
            delta,
        );
        self.store.insert(key, e);
        Some(look)
    }
}

/// Where `body` stands and faces.
pub(crate) fn pose(body: &Gd<Node3D>) -> (Vec3, Vec3) {
    let xf = body.get_global_transform();
    let r = &xf.basis.rows;
    (
        v3(xf.origin),
        -Vec3::new(r[0].z, r[1].z, r[2].z).normalized(),
    )
}

/// A character's turn state and tuning, as `GSNpcAiCharacter` keeps them; `None` when one is missing.
fn turn_of(names: &Names, character: &Gd<Object>) -> Option<(Turn, TurnProfile)> {
    Some((
        Turn {
            peak: member::<f64>(character, &names.peak)?,
            over_amt: member::<f64>(character, &names.over_amt)?,
            over_axis: v3(member::<Vector3>(character, &names.over_axis)?),
            turns: member::<i64>(character, &names.turns)?,
        },
        TurnProfile {
            view_factor: member::<f64>(character, &names.view_factor)?,
            view_turn_deg: member::<f64>(character, &names.view_turn_deg)?,
            overshoot: member::<f64>(character, &names.overshoot)?,
            seed: member::<i64>(character, &names.seed)?,
        },
    ))
}
