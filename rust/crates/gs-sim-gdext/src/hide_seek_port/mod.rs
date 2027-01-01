//! `GSSimHideTick`: the parts of Hide & Seek's stand-in tick every bot goes through (`HsBots`).
//!
//! `listen` runs once before the bots decide: who made footsteps, what each bot heard, the shout
//! of a catch near a hider, and the doorway a bot stands in. `finish` runs once after: every
//! command steps round the people beside it, and the use button is worked out. The decisions in
//! between are [`brain`].

mod brain;
mod client_effects;
mod client_frame;
mod draw;
pub(crate) mod interest;
pub(crate) mod net;
pub(crate) mod rounds;
pub(crate) mod world;

use crate::crowd_step::GSSimCrowdStep;
use crate::deathrun_port::{CROUCH, Names, Obj, VELOCITY, side_of, vec_of};
use crate::door_state::GSSimDoorState;
use crate::doors::GSSimDoorReach;
use crate::roster_tick::{field, put};
use crate::traps::{out, v3};
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;
use gs_sim_math::{Vec3, minf};

/// `HsGame`'s side of the people who hide, and of those who seek.
const HIDERS: i64 = 1;
const SEEKERS: i64 = 2;

/// How loud moving is, as a share of `bot_hearing`.
const LOUD_TAUNT: f64 = 1.0;
const LOUD_SPRINT: f64 = 0.45;
const LOUD_RUN: f64 = 0.28;
const LOUD_CROUCH: f64 = 0.06;
/// Seconds a sound is kept, and a catch startles.
const KEPT: f64 = 1.0;
const STARTLES: f64 = 0.5;
/// How far a catch startles at most.
const STARTLE_WITHIN: f64 = 15.0;

/// How near a door's panel a bot is in its doorway, flat and up.
const DOORWAY: f64 = 0.9;
const DOORWAY_UP: f64 = 2.0;
/// The least move that is walking, and how far a walking bot reaches for a door.
const WALKING: f64 = 0.1;
const REACH: f64 = 1.6;

struct Sound {
    at: Vec3,
    loud: f64,
    by: StringName,
    t: f64,
    caught: bool,
}

/// A bot's command fields and the switches of a player this class reads.
struct Keys {
    is_bot: StringName,
    max_speed: StringName,
    step: StringName,
    yaw: StringName,
}

fn flat(x: f32, z: f32) -> f64 {
    f64::from((x * x + z * z).sqrt())
}

/// What the stand-ins hear, which doorway they are in, and the end of their tick.
#[derive(GodotClass)]
#[class(base = RefCounted)]
pub struct GSSimHideTick {
    names: Names,
    keys: Keys,
    sounds: Vec<Sound>,
    panels: Vec<Vec3>,
    /// Eye heights over the feet: standing, crouched.
    eyes: [f64; 2],
}

#[godot_api]
impl IRefCounted for GSSimHideTick {
    fn init(_base: Base<RefCounted>) -> Self {
        let n = |s: &str| StringName::from(s);
        Self {
            names: Names::new(),
            keys: Keys {
                is_bot: n("is_bot"),
                max_speed: n("max_speed"),
                step: n("move"),
                yaw: n("yaw"),
            },
            sounds: Vec::new(),
            panels: Vec::new(),
            eyes: [1.6, 0.8],
        }
    }
}

impl GSSimHideTick {
    /// Everybody in the round who moves makes a sound.
    fn hear_steps(&mut self, players: &AnyDictionary, now: f64) {
        for (id, player) in players.iter_shared() {
            let (Ok(by), Ok(player)) = (
                id.try_to_relaxed::<StringName>(),
                player.try_to::<Obj>(),
            ) else {
                continue;
            };
            if !self.names.plays(&player) {
                continue;
            }
            let Some(values) = self.names.values(&player) else {
                continue;
            };
            let f = values.as_slice();
            let speed = flat(f[VELOCITY] as f32, f[VELOCITY + 2] as f32);
            if speed < 1.0 {
                continue;
            }
            let loud = if f[CROUCH] > 0.5 {
                LOUD_CROUCH
            } else if speed > self.max_speed(&player) * 1.1 {
                LOUD_SPRINT
            } else {
                LOUD_RUN
            };
            self.sounds.push(Sound {
                at: vec_of(f),
                loud,
                by,
                t: now,
                caught: false,
            });
        }
    }

    fn max_speed(&self, player: &Obj) -> f64 {
        field::<Obj>(player, &self.names.controller)
            .and_then(|c| field::<Obj>(&c, &self.names.tunables))
            .and_then(|t| field(&t, &self.keys.max_speed))
            .unwrap_or(f64::INFINITY)
    }

    /// Where the nearest sound `me` hears from `side` was made and how loud, the first of equals.
    fn heard(
        &self,
        sides: &AnyDictionary,
        me: &StringName,
        at: Vec3,
        side: i64,
        hearing: f64,
    ) -> Option<(Vec3, f64)> {
        let mut best = None;
        let mut near = f64::INFINITY;
        for sound in &self.sounds {
            let d = f64::from(at.distance_to(sound.at));
            if d <= hearing * sound.loud
                && d < near
                && sound.by != *me
                && side_of(sides, &sound.by.to_variant()) == side
            {
                near = d;
                best = Some((sound.at, sound.loud));
            }
        }
        best
    }

    /// Where the last catch near enough to startle `me` was.
    fn startled(&self, me: &StringName, at: Vec3, hearing: f64, now: f64) -> Option<Vec3> {
        let within = minf(hearing, STARTLE_WITHIN);
        self.sounds
            .iter()
            .rev()
            .find(|s| {
                s.caught
                    && f64::from(at.distance_to(s.at)) < within
                    && now - s.t < STARTLES
                    && s.by != *me
            })
            .map(|s| s.at)
    }

    /// The first door whose shut panel `at` is beside.
    fn doorway(&self, at: Vec3) -> Option<usize> {
        self.panels.iter().position(|p| {
            flat(p.x - at.x, p.z - at.z) < DOORWAY && f64::from((p.y - at.y).abs()) < DOORWAY_UP
        })
    }

    /// Whether walking `step` facing `yaw` degrees runs into a shut door in reach that is at rest.
    fn opens(
        &self,
        player: &Obj,
        step: Vector2,
        yaw: f64,
        reach: &GSSimDoorReach,
        state: &GSSimDoorState,
        tick: i64,
    ) -> bool {
        if f64::from(step.length()) < WALKING {
            return false;
        }
        let Some(values) = self.names.values(player) else {
            return false;
        };
        let f = values.as_slice();
        let crouch = f[CROUCH];
        let height = if crouch > 0.0 {
            self.eyes[0] + (self.eyes[1] - self.eyes[0]) * crouch
        } else {
            self.eyes[0]
        };
        let eyes = vec_of(f) + Vec3::new(0.0, height as f32, 0.0);
        let (sin, cos) = yaw.to_radians().sin_cos();
        let forward = Vec3::new(-sin as f32, 0.0, -cos as f32);
        let right = Vec3::new(cos as f32, 0.0, -sin as f32);
        let going =
            (forward.scale(f64::from(step.y)) + right.scale(f64::from(step.x))).normalized();
        let index = reach.door_for(out(eyes), out(going), REACH);
        usize::try_from(index)
            .ok()
            .and_then(|i| state.doors().get(i))
            .is_some_and(|door| !door.swing.open && !door.swing.moving(tick))
    }
}

#[godot_api]
impl GSSimHideTick {
    /// The eye heights of a body over its feet, standing and fully crouched.
    #[func]
    fn set_eyes(&mut self, standing: f64, crouched: f64) {
        crate::calls::hit("GSSimHideTick.set_eyes");
        self.eyes = [standing, crouched];
    }

    /// Where every door's panel is when shut, by door index.
    #[func]
    fn set_panels(&mut self, at: PackedVector3Array) {
        crate::calls::hit("GSSimHideTick.set_panels");
        self.panels = at.as_slice().iter().map(|p| v3(*p)).collect();
    }

    /// Player `by` shouted at `at`: a taunt, or (`caught`) being caught.
    #[func]
    pub(crate) fn shout(&mut self, at: Vector3, by: StringName, now: f64, caught: bool) {
        crate::calls::hit("GSSimHideTick.shout");
        self.sounds.push(Sound {
            at: v3(at),
            loud: LOUD_TAUNT,
            by,
            t: now,
            caught,
        });
    }

    /// Forgets every sound.
    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimHideTick.clear");
        self.sounds.clear();
    }

    /// What each bot in the round notices, by player id and only for a bot with something:
    /// `heard` (`{at, loud}`, the nearest sound from the other side), `caught_at` (a catch close by)
    /// and `door` (the doorway it stands in). `steps` says whether this tick has footsteps.
    #[func]
    fn listen(
        &mut self,
        players: AnyDictionary,
        sides: AnyDictionary,
        steps: bool,
        hearing: f64,
        now: f64,
    ) -> VarDictionary {
        crate::calls::hit("GSSimHideTick.listen");
        if steps {
            self.hear_steps(&players, now);
        }
        let mut all = VarDictionary::new();
        if self.sounds.is_empty() && self.panels.is_empty() {
            return all;
        }
        for (id, player) in players.iter_shared() {
            let (Ok(me), Ok(player)) = (
                id.try_to_relaxed::<StringName>(),
                player.try_to::<Obj>(),
            ) else {
                continue;
            };
            if !field::<bool>(&player, &self.keys.is_bot).unwrap_or(false)
                || !self.names.plays(&player)
            {
                continue;
            }
            let Some(values) = self.names.values(&player) else {
                continue;
            };
            let at = vec_of(values.as_slice());
            let hides = side_of(&sides, &id) == HIDERS;
            let other = if hides { SEEKERS } else { HIDERS };
            let heard = self.heard(&sides, &me, at, other, hearing);
            let caught = if hides {
                self.startled(&me, at, hearing, now)
            } else {
                None
            };
            let door = if hides { self.doorway(at) } else { None };
            if heard.is_none() && caught.is_none() && door.is_none() {
                continue;
            }
            let mut one = VarDictionary::new();
            if let Some((p, loud)) = heard {
                let mut sound = VarDictionary::new();
                sound.set("at", out(p));
                sound.set("loud", loud);
                one.set("heard", &sound);
            }
            if let Some(p) = caught {
                one.set("caught_at", out(p));
            }
            if let Some(i) = door {
                one.set("door", i as i64);
            }
            all.set(&id, &one);
        }
        all
    }

    /// Ends the bots' tick, `bots[i]` with `commands[i]`: the command steps round the people beside
    /// `slots[i]` in `crowd` (-1 or no table: as it is), and `wants_use` becomes its opposite
    /// where `presses[i]` is set, else whether the bot walks into a shut door. Then the sounds
    /// that are too old go.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn finish(
        &mut self,
        bots: AnyArray,
        commands: AnyArray,
        slots: PackedInt32Array,
        presses: PackedByteArray,
        crowd: Option<Gd<GSSimCrowdStep>>,
        reach: Option<Gd<GSSimDoorReach>>,
        doors: Option<Gd<GSSimDoorState>>,
        tick: i64,
        now: f64,
    ) {
        crate::calls::hit("GSSimHideTick.finish");
        let crowd = crowd.as_ref().map(|c| c.bind());
        let reach = reach.as_ref().map(|r| r.bind());
        let doors = doors.as_ref().map(|d| d.bind());
        let (slots, presses) = (slots.as_slice(), presses.as_slice());
        for (i, (bot, command)) in bots.iter_shared().zip(commands.iter_shared()).enumerate() {
            let (Ok(mut bot), Ok(mut command)) = (bot.try_to::<Obj>(), command.try_to::<Obj>())
            else {
                continue;
            };
            let mut step: Vector2 = field(&command, &self.keys.step).unwrap_or(Vector2::ZERO);
            let yaw: f64 = field(&command, &self.keys.yaw).unwrap_or(0.0);
            let slot = slots.get(i).copied().unwrap_or(-1);
            if let Some(crowd) = &crowd
                && slot >= 0
                && f64::from(step.length()) >= WALKING
            {
                step = crowd.step(i64::from(slot), step, yaw);
                put(&mut command, &self.keys.step, step);
            }
            let used: bool = field(&bot, &self.names.wants_use).unwrap_or(false);
            let uses = if presses.get(i).is_some_and(|&p| p != 0) {
                !used
            } else if let (false, Some(reach), Some(doors)) = (used, &reach, &doors) {
                self.opens(&bot, step, yaw, reach, doors, tick)
            } else {
                false
            };
            if uses != used {
                put(&mut bot, &self.names.wants_use, uses);
            }
        }
        self.sounds.retain(|s| now - s.t <= KEPT);
    }
}
