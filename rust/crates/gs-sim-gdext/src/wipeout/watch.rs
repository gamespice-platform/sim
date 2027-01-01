//! `GSSimWipeoutWatch`: what the server looks for in every player each tick of a Wipeout round (a knock to charge, a
//! hard landing, the water, a zone, a pickup in reach, a thrown prop meeting somebody). Each question is one call for
//! the whole roster and answers only what happened; the game's rules for it stay in its script.

use crate::course::GSSimZones;
use crate::roster_tick::{field, put};
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::Node3D;
use godot::prelude::*;
use gs_sim_math::{Vec3, clampf, maxf};

const VELOCITY: usize = 3;
const MODE: usize = 9;
const CROUCH: usize = 30;
const COLUMNS: usize = 31;
/// `GSFpsState.Mode.GROUND`.
const GROUND: f64 = 0.0;

/// `WoGame.Seen`: what a row of [`GSSimWipeoutWatch::progress`] says happened.
const KNOCKED: f64 = 0.0;
const LANDED: f64 = 1.0;
const FELL: f64 = 2.0;
const SENT: f64 = 3.0;
const CROSSED: f64 = 4.0;
const FINISHED: f64 = 5.0;

/// `WoCourseZones.Zone`.
const ZONES: [i32; 4] = [0, 1, 2, 3];

/// `progress`'s flags.
const RACING: i64 = 1;
const AUTHORITY: i64 = 2;
const OWN_ZONES: i64 = 4;

/// A thrown prop's reach from a player's middle, and how high that is over the feet, in metres.
const THROWN_REACH: f32 = 1.3;
const MIDDLE: Vector3 = Vector3::new(0.0, 0.9, 0.0);
/// The body a player without tunables pushes with.
const RADIUS: f64 = 0.35;
const HEIGHT: f64 = 1.8;

struct Names {
    controller: StringName,
    state: StringName,
    tunables: StringName,
    values: StringName,
    health: StringName,
    alive: StringName,
    watching: StringName,
    finished: StringName,
    checkpoint: StringName,
    knocks: StringName,
    knocks_seen: StringName,
    air_peak: StringName,
    radius: StringName,
    stand_height: StringName,
    crouch_height: StringName,
    in_kill: StringName,
    teleport_at: StringName,
    checkpoint_at: StringName,
    in_finish: StringName,
    weapons: StringName,
    flashlight_ready: StringName,
    player_id: StringName,
    node: StringName,
    at: Variant,
    prop: Variant,
    until: Variant,
}

impl Names {
    fn new() -> Self {
        let n = |s: &str| StringName::from(s);
        Self {
            controller: n("controller"),
            state: n("state"),
            tunables: n("tunables"),
            values: n("_f"),
            health: n("health"),
            alive: n("alive"),
            watching: n("watching"),
            finished: n("finished"),
            checkpoint: n("checkpoint"),
            knocks: n("knocks"),
            knocks_seen: n("knocks_seen"),
            air_peak: n("air_peak"),
            radius: n("radius"),
            stand_height: n("stand_height"),
            crouch_height: n("crouch_height"),
            in_kill: n("in_kill"),
            teleport_at: n("teleport_at"),
            checkpoint_at: n("checkpoint_at"),
            in_finish: n("in_finish"),
            weapons: n("weapons"),
            flashlight_ready: n("flashlight_ready"),
            player_id: n("player_id"),
            node: n("node"),
            at: GString::from("at").to_variant(),
            prop: GString::from("prop").to_variant(),
            until: GString::from("until").to_variant(),
        }
    }
}

type Obj = Gd<Object>;

fn feet_of(f: &[f64]) -> Vector3 {
    Vector3::new(f[0] as f32, f[1] as f32, f[2] as f32)
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimWipeoutWatch {
    #[init(val = Names::new())]
    k: Names,
}

impl GSSimWipeoutWatch {
    fn values(&self, player: &Obj) -> Option<PackedFloat64Array> {
        let controller: Obj = field(player, &self.k.controller)?;
        let state: Obj = field(&controller, &self.k.state)?;
        field::<PackedFloat64Array>(&state, &self.k.values).filter(|f| f.len() >= COLUMNS)
    }

    /// Alive and not in the gallery.
    fn plays(&self, player: &Obj) -> bool {
        !field::<bool>(player, &self.k.watching).unwrap_or(false)
            && field::<Option<Obj>>(player, &self.k.health)
                .flatten()
                .is_none_or(|h| field(&h, &self.k.alive).unwrap_or(true))
    }

    fn seats(
        &self,
        players: &AnyArray,
        mut picks: impl FnMut(&mut Obj) -> bool,
    ) -> PackedInt32Array {
        let found: Vec<i32> = players
            .iter_shared()
            .enumerate()
            .filter_map(|(seat, p)| picks(&mut p.try_to::<Obj>().ok()?).then_some(seat as i32))
            .collect();
        PackedInt32Array::from(found)
    }

    /// How far a player has just dropped, when it landed this tick; keeps the top of its flight.
    fn landed(&self, player: &mut Obj, f: &[f64]) -> Option<f64> {
        let peak: f64 = field(player, &self.k.air_peak)?;
        let height = f[1];
        if f[MODE] != GROUND {
            if height > peak {
                put(player, &self.k.air_peak, height);
            }
            return None;
        }
        if peak == f64::NEG_INFINITY {
            return None;
        }
        put(player, &self.k.air_peak, f64::NEG_INFINITY);
        Some(peak - height)
    }

    /// The first zone of each kind holding `feet`, as a developer's own course answers it.
    fn own_zones(&self, stage: &mut Obj, feet: Vector3) -> [i32; 4] {
        let at = [feet.to_variant()];
        let holds = |yes: Variant| if yes.booleanize() { 0 } else { -1 };
        [
            holds(stage.call(&self.k.in_kill, &at)),
            holds(stage.call(&self.k.teleport_at, &at)),
            stage
                .call(&self.k.checkpoint_at, &at)
                .try_to::<i64>()
                .map_or(-1, |c| c as i32),
            holds(stage.call(&self.k.in_finish, &at)),
        ]
    }
}

#[godot_api]
impl GSSimWipeoutWatch {
    /// What happened to [param players] this tick, as `[seat, WoGame.Seen, value]` rows in the order it is to be
    /// applied. A value is the drop in metres (LANDED), the pad (SENT) or the checkpoint (CROSSED). [param flags]: 1
    /// racing, 2 the authority, 4 [param stage] answers for its own zones.
    #[func]
    pub(super) fn progress(
        &self,
        players: AnyArray,
        stage: Option<Gd<Object>>,
        zones: Option<Gd<GSSimZones>>,
        water: f64,
        flags: i64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimWipeoutWatch.progress");
        let k = &self.k;
        let mut out: Vec<f64> = Vec::new();
        let mut stage = stage;
        for (seat, player) in players.iter_shared().enumerate() {
            let Ok(mut player) = player.try_to::<Obj>() else {
                continue;
            };
            let Some(values) = self.values(&player) else {
                continue;
            };
            let f = values.as_slice();
            let feet = feet_of(f);
            let mut say = |what: f64, value: f64| out.extend([seat as f64, what, value]);

            let knocks: i64 = field(&player, &k.knocks).unwrap_or(0);
            if knocks > field::<i64>(&player, &k.knocks_seen).unwrap_or(0) {
                put(&mut player, &k.knocks_seen, knocks);
                say(KNOCKED, 0.0);
            }
            if flags & AUTHORITY != 0
                && let Some(drop) = self.landed(&mut player, f)
                && f[1] >= water
                && drop > 0.0
            {
                say(LANDED, drop);
            }

            let held = match (&mut stage, &zones) {
                (Some(stage), _) if flags & OWN_ZONES != 0 => self.own_zones(stage, feet),
                (_, Some(zones)) => {
                    let probe = Vec3::new(feet.x, feet.y, feet.z);
                    let found = zones.bind().set.first_in(&[probe], &ZONES);
                    [found[0], found[1], found[2], found[3]]
                }
                _ => [-1; 4],
            };
            if f[1] < water || held[0] >= 0 {
                say(FELL, 0.0);
                continue;
            }
            if flags & RACING == 0 || field(&player, &k.finished).unwrap_or(false) {
                continue;
            }
            if held[1] >= 0 {
                say(SENT, f64::from(held[1]));
                continue;
            }
            if i64::from(held[2]) > field::<i64>(&player, &k.checkpoint).unwrap_or(-1) {
                say(CROSSED, f64::from(held[2]));
            }
            if held[3] >= 0 {
                say(FINISHED, 0.0);
            }
        }
        PackedFloat64Array::from(out)
    }

    /// Whether every one of [param players] is off the course, over the line or in the gallery; false for nobody.
    #[func]
    pub(crate) fn all_across(&self, players: AnyArray) -> bool {
        crate::calls::hit("GSSimWipeoutWatch.all_across");
        !players.is_empty()
            && players.iter_shared().all(|p| {
                p.try_to::<Obj>().is_ok_and(|p| {
                    field(&p, &self.k.finished).unwrap_or(false)
                        || field(&p, &self.k.watching).unwrap_or(false)
                })
            })
    }

    /// How many of [param players] are alive and not in the gallery.
    #[func]
    pub(crate) fn up(&self, players: AnyArray) -> i64 {
        crate::calls::hit("GSSimWipeoutWatch.up");
        players
            .iter_shared()
            .filter(|p| p.try_to::<Obj>().is_ok_and(|p| self.plays(&p)))
            .count() as i64
    }

    /// How many are up on each side that has anybody up. [param sides] is each player id's side, 0 for none.
    #[func]
    pub(crate) fn up_by_side(&self, players: AnyArray, sides: AnyDictionary) -> VarDictionary {
        crate::calls::hit("GSSimWipeoutWatch.up_by_side");
        let mut standing = VarDictionary::new();
        for player in players.iter_shared() {
            let Ok(player) = player.try_to::<Obj>() else {
                continue;
            };
            if !self.plays(&player) {
                continue;
            }
            let side = sides
                .get(&player.get(&self.k.player_id))
                .and_then(|side| side.try_to_relaxed::<i64>().ok())
                .unwrap_or(0);
            let before = standing
                .get(side)
                .and_then(|count| count.try_to_relaxed::<i64>().ok())
                .unwrap_or(0);
            standing.set(side, before + 1);
        }
        standing
    }

    /// The seats of those on the course who hold no weapons.
    #[func]
    pub(super) fn unarmed(&self, players: AnyArray) -> PackedInt32Array {
        crate::calls::hit("GSSimWipeoutWatch.unarmed");
        self.seats(&players, |p| {
            !field::<bool>(p, &self.k.watching).unwrap_or(false)
                && field::<Obj>(p, &self.k.weapons).is_none()
        })
    }

    /// The seats whose light the stage has yet to set, marked as set. [param again] asks for everybody's.
    #[func]
    pub(super) fn unlit(&self, players: AnyArray, again: bool) -> PackedInt32Array {
        crate::calls::hit("GSSimWipeoutWatch.unlit");
        self.seats(&players, |p| {
            let due = again || !field(p, &self.k.flashlight_ready).unwrap_or(false);
            if due {
                put(p, &self.k.flashlight_ready, true);
            }
            due
        })
    }

    /// Who stands within [param reach] of which of [param pickups] (each a dictionary with an `at`): `[seat, place in
    /// pickups]` pairs, a player's in the pickups' order.
    #[func]
    pub(super) fn reached(
        &self,
        players: AnyArray,
        pickups: AnyArray,
        reach: f64,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimWipeoutWatch.reached");
        let spots: Vec<Option<Vector3>> = pickups
            .iter_shared()
            .map(|p| {
                p.try_to::<AnyDictionary>()
                    .ok()?
                    .get(&self.k.at)?
                    .try_to()
                    .ok()
            })
            .collect();
        let mut out: Vec<i32> = Vec::new();
        for (seat, player) in players.iter_shared().enumerate() {
            let Ok(player) = player.try_to::<Obj>() else {
                continue;
            };
            if !self.plays(&player) {
                continue;
            }
            let Some(values) = self.values(&player) else {
                continue;
            };
            let feet = feet_of(values.as_slice());
            for (i, spot) in spots.iter().enumerate() {
                if spot.is_some_and(|at| f64::from(feet.distance_to(at)) <= reach) {
                    out.extend([seat as i32, i as i32]);
                }
            }
        }
        PackedInt32Array::from(out)
    }

    /// What the props of [param thrown] (instance id to `{"prop", "until"}`) meet at [param tick]: `[gone, hits]`.
    /// `gone` holds the ids whose prop is removed or past `until`, for the game to forget; `hits` is `[seat, id]` pairs,
    /// one for each player a prop moving at [param pace] or faster is touching, in the table's order.
    #[func]
    pub(super) fn thrown(
        &self,
        players: AnyArray,
        thrown: AnyDictionary,
        tick: i64,
        pace: f64,
    ) -> VarArray {
        crate::calls::hit("GSSimWipeoutWatch.thrown");
        let k = &self.k;
        let mut middles: Option<Vec<(i64, Vector3)>> = None;
        let (mut gone, mut hits) = (PackedInt64Array::new(), PackedInt64Array::new());
        for (id, record) in crate::any_dict::read(thrown).iter_shared() {
            let (Ok(id), Ok(record)) = (id.try_to::<i64>(), record.try_to::<AnyDictionary>())
            else {
                continue;
            };
            let prop = record.get(&k.prop).and_then(|v| v.try_to::<Obj>().ok());
            let until = record.get(&k.until).and_then(|v| v.try_to::<i64>().ok());
            let node = prop
                .filter(|p| field(p, &k.alive).unwrap_or(false))
                .map(|p| p.get(&k.node))
                .filter(|_| until.is_some_and(|until| tick <= until));
            let Some(node) = node else {
                gone.push(id);
                continue;
            };
            // A freed node, or a prop that is not a rigid body, meets nobody.
            let Ok(body) = node.try_to::<Gd<godot::classes::RigidBody3D>>() else {
                continue;
            };
            if f64::from(body.get_linear_velocity().length()) < pace {
                continue;
            }
            let at = body.upcast_ref::<Node3D>().get_global_position();
            let middles = middles.get_or_insert_with(|| {
                players
                    .iter_shared()
                    .enumerate()
                    .filter_map(|(seat, p)| {
                        let p = p.try_to::<Obj>().ok()?;
                        if !self.plays(&p) {
                            return None;
                        }
                        Some((seat as i64, feet_of(self.values(&p)?.as_slice()) + MIDDLE))
                    })
                    .collect()
            });
            for (seat, middle) in middles.iter() {
                if middle.distance_to(at) <= THROWN_REACH {
                    hits.push(*seat);
                    hits.push(id);
                }
            }
        }
        varray![&gone, &hits]
    }

    /// Everybody playing walks against the loose toys of [param toys] (a `GSPropBodyBox`), in one push.
    #[func]
    pub(super) fn push_toys(&self, players: AnyArray, mut toys: Gd<Object>) {
        crate::calls::hit("GSSimWipeoutWatch.push_toys");
        let k = &self.k;
        let (mut feet, mut velocities) = (Vec::new(), Vec::new());
        let (mut radii, mut heights) = (Vec::new(), Vec::new());
        for player in players.iter_shared() {
            let Ok(player) = player.try_to::<Obj>() else {
                continue;
            };
            if !self.plays(&player) {
                continue;
            }
            let Some(values) = self.values(&player) else {
                continue;
            };
            let f = values.as_slice();
            let tunables = field::<Obj>(&player, &k.controller)
                .and_then(|c| field::<Option<Obj>>(&c, &k.tunables))
                .flatten();
            let (radius, height) = tunables.map_or((RADIUS, HEIGHT), |t| {
                let stand = field(&t, &k.stand_height).unwrap_or(HEIGHT);
                let crouch = field(&t, &k.crouch_height).unwrap_or(stand);
                let low = clampf(f[CROUCH], 0.0, 1.0);
                (
                    field(&t, &k.radius).unwrap_or(RADIUS),
                    maxf(stand + (crouch - stand) * low, 0.0),
                )
            });
            feet.push(feet_of(f));
            velocities.push(feet_of(&f[VELOCITY..]));
            radii.push(radius);
            heights.push(height);
        }
        if feet.is_empty() {
            return;
        }
        crate::toy_box::push_all(
            &mut toys,
            &PackedVector3Array::from(feet),
            &PackedVector3Array::from(velocities),
            &PackedFloat64Array::from(radii),
            &PackedFloat64Array::from(heights),
        );
    }
}
