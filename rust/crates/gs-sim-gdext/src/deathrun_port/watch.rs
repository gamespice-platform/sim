//! `GSSimDeathrunWatch`: what the server looks for in every player each tick of a round (a fall, a teleport, a trap, a
//! pit, the finish, a press of the use key), their lights and the toys they walk into. One call for the whole roster
//! answers only what happened; the game's rules for it stay in its script.

use super::{ACTIVATORS, CROUCH, CROUCHED, Names, Obj, RUNNERS, VELOCITY, side_of, vec_of};
use crate::course::GSSimZones;
use crate::roster_tick::{field, put};
use crate::traps::{GSSimTraps, out};
use godot::builtin::AnyDictionary;
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_traps::{Body, KILLED_BY_COURSE, Presses};
use std::collections::{HashMap, HashSet};

/// `DrGame.Seen`: what a row of [`GSSimDeathrunWatch::look`] says happened.
const FELL: i32 = 0;
const SENT: i32 = 1;
const TRAP: i32 = 2;
const PIT: i32 = 3;
const FINISH: i32 = 4;
const ASK: i32 = 5;

/// `DrCourseTable.FINISH_ZONE`.
const FINISH_ZONE: [i32; 1] = [2];
/// The body a player without tunables pushes with.
const RADIUS: f64 = 0.35;
const HEIGHT: f64 = 1.8;

struct Extra {
    teleported: StringName,
    ready: StringName,
    light: StringName,
    radius: StringName,
    stand: StringName,
    crouch: StringName,
    push_all: StringName,
}

impl Extra {
    fn new() -> Self {
        let n = |s: &str| StringName::from(s);
        Self {
            teleported: n("teleported"),
            ready: n("flashlight_ready"),
            light: n("flashlight"),
            radius: n("radius"),
            stand: n("stand_height"),
            crouch: n("crouch_height"),
            push_all: n("push_all"),
        }
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimDeathrunWatch {
    #[init(val = Names::new())]
    k: Names,
    #[init(val = Extra::new())]
    x: Extra,
    /// Who was last in which running trap's reach, and on which tick: a fall soon after is that trap's.
    credit: HashMap<i64, (i32, i64)>,
    /// Who holds the use key.
    held: HashSet<i64>,
}

#[godot_api]
impl GSSimDeathrunWatch {
    /// What the course did to everybody on `clock` (tick, tick rate), as `[seat, kind, value]` rows in the order of
    /// `players`; a seat is a place in it. `fired` is the tick each trap was last pressed on. `own` is a course whose
    /// script answers for itself: everybody left to ask is an ASK row.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn look(
        &mut self,
        players: AnyDictionary,
        sides: AnyDictionary,
        traps: Option<Gd<GSSimTraps>>,
        zones: Option<Gd<GSSimZones>>,
        fired: PackedInt32Array,
        clock: Vector2i,
        kill_height: f64,
        own: bool,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimDeathrunWatch.look");
        let tick = i64::from(clock.x);
        // [seat, kind, value], and whoever is still to be asked about as (row, entity, is a runner).
        let mut rows: Vec<[i32; 3]> = Vec::new();
        let mut asked: Vec<(usize, i64, bool)> = Vec::new();
        let mut bodies: Vec<Body> = Vec::new();
        for (seat, (id, player)) in players.iter_shared().enumerate() {
            let Ok(player) = player.try_to::<Obj>() else {
                continue;
            };
            if !self.k.plays(&player) {
                continue;
            }
            let Some(values) = self.k.values(&player) else {
                continue;
            };
            let f = values.as_slice();
            let feet = vec_of(f);
            let seat = seat as i32;
            if f64::from(feet.y) < kill_height {
                rows.push([seat, FELL, 0]);
                continue;
            }
            if self.k.at_end(&player) {
                continue;
            }
            if field::<bool>(&player, &self.x.teleported).unwrap_or(false) {
                rows.push([seat, SENT, 0]);
                continue;
            }
            rows.push([seat, ASK, 0]);
            if own {
                continue;
            }
            let runs = side_of(&sides, &id) == RUNNERS;
            asked.push((rows.len() - 1, self.k.entity(&player), runs));
            bodies.push(Body {
                feet,
                crouched: f[CROUCH] > CROUCHED,
            });
        }
        if !own {
            self.judge(
                &mut rows, &asked, &bodies, traps, zones, &fired, clock, tick,
            );
            rows.retain(|row| row[1] != ASK);
        }
        rows.iter().flatten().copied().collect()
    }

    /// Remembers that `entity` was in running trap `trap`'s reach on `tick`.
    #[func]
    fn note(&mut self, entity: i64, trap: i32, tick: i64) {
        self.credit.insert(entity, (trap, tick));
    }

    /// The trap a fall or a pit of `entity` is credited to: the last noted at most `window` ticks ago, or -1.
    #[func]
    fn credited(&self, entity: i64, tick: i64, window: i64) -> i32 {
        match self.credit.get(&entity) {
            Some((trap, noted)) if tick - noted <= window => *trap,
            _ => -1,
        }
    }

    /// Forgets one player, who left.
    #[func]
    fn forget(&mut self, entity: i64) {
        self.credit.remove(&entity);
        self.held.remove(&entity);
    }

    /// Forgets every credit, for a new round.
    #[func]
    fn clear(&mut self) {
        self.credit.clear();
    }

    /// The seats of the activators whose use key went down this tick and who may press a button.
    #[func]
    fn presses(&mut self, players: AnyDictionary, sides: AnyDictionary) -> PackedInt32Array {
        crate::calls::hit("GSSimDeathrunWatch.presses");
        let mut out = PackedInt32Array::new();
        for (seat, (id, player)) in players.iter_shared().enumerate() {
            let Ok(player) = player.try_to::<Obj>() else {
                continue;
            };
            let entity = self.k.entity(&player);
            if !field::<bool>(&player, &self.k.wants_use).unwrap_or(false) {
                self.held.remove(&entity);
                continue;
            }
            if self.held.insert(entity)
                && side_of(&sides, &id) == ACTIVATORS
                && self.k.plays(&player)
                && !self.k.at_end(&player)
            {
                out.push(seat as i32);
            }
        }
        out
    }

    /// Gives everybody whose light is not set yet the course's own (`starts`); `again` sets everybody's.
    #[func]
    fn light(&self, players: AnyDictionary, starts: bool, again: bool) {
        crate::calls::hit("GSSimDeathrunWatch.light");
        for (_, player) in players.iter_shared() {
            let Ok(mut player) = player.try_to::<Obj>() else {
                continue;
            };
            if again || !field::<bool>(&player, &self.x.ready).unwrap_or(false) {
                put(&mut player, &self.x.ready, true);
                put(&mut player, &self.x.light, starts);
            }
        }
    }

    /// Everybody playing walks against the loose toys of `toys` (a `GSPropBodyBox`), in one push.
    #[func]
    fn push_toys(&self, players: AnyDictionary, mut toys: Gd<Object>) {
        crate::calls::hit("GSSimDeathrunWatch.push_toys");
        let (mut feet, mut velocities) = (PackedVector3Array::new(), PackedVector3Array::new());
        let (mut radii, mut heights) = (PackedFloat64Array::new(), PackedFloat64Array::new());
        for (_, player) in players.iter_shared() {
            let Ok(player) = player.try_to::<Obj>() else {
                continue;
            };
            if !self.k.plays(&player) {
                continue;
            }
            let Some(values) = self.k.values(&player) else {
                continue;
            };
            let f = values.as_slice();
            let tunables = field::<Obj>(&player, &self.k.controller)
                .and_then(|c| field::<Option<Obj>>(&c, &self.k.tunables))
                .flatten();
            let (radius, height) = tunables.map_or((RADIUS, HEIGHT), |t| {
                let stand = field(&t, &self.x.stand).unwrap_or(HEIGHT);
                let crouch = field(&t, &self.x.crouch).unwrap_or(stand);
                (
                    field(&t, &self.x.radius).unwrap_or(RADIUS),
                    stand + (crouch - stand) * f[CROUCH],
                )
            });
            feet.push(out(vec_of(f)));
            velocities.push(out(vec_of(&f[VELOCITY..])));
            radii.push(radius);
            heights.push(height);
        }
        toys.call(
            &self.x.push_all,
            &[
                feet.to_variant(),
                velocities.to_variant(),
                radii.to_variant(),
                heights.to_variant(),
            ],
        );
    }
}

impl GSSimDeathrunWatch {
    /// Turns each asked row into what its body stands in, and notes whose reach it is in.
    #[allow(clippy::too_many_arguments)]
    fn judge(
        &mut self,
        rows: &mut [[i32; 3]],
        asked: &[(usize, i64, bool)],
        bodies: &[Body],
        traps: Option<Gd<GSSimTraps>>,
        zones: Option<Gd<GSSimZones>>,
        fired: &PackedInt32Array,
        clock: Vector2i,
        tick: i64,
    ) {
        if bodies.is_empty() {
            return;
        }
        let verdicts = traps.map(|traps| {
            let presses = Presses {
                fired: fired.as_slice(),
                rate: i64::from(clock.y),
            };
            traps.bind().course.watch(bodies, tick, presses)
        });
        let feet: Vec<Vec3> = bodies.iter().map(|b| b.feet).collect();
        let finish = zones.map(|zones| zones.bind().set.first_in(&feet, &FINISH_ZONE));
        for (index, (row, entity, runs)) in asked.iter().enumerate() {
            let row = &mut rows[*row];
            if let Some(verdict) = verdicts.as_ref().and_then(|v| v.get(index)) {
                if verdict.reach >= 0 {
                    self.credit.insert(*entity, (verdict.reach, tick));
                }
                if verdict.lethal >= 0 {
                    (row[1], row[2]) = (TRAP, verdict.lethal);
                    continue;
                }
                if verdict.lethal == KILLED_BY_COURSE {
                    row[1] = PIT;
                    continue;
                }
            }
            let there = finish.as_ref().and_then(|f| f.get(index));
            if *runs && there.is_some_and(|zone| *zone >= 0) {
                row[1] = FINISH;
            }
        }
    }
}
