//! `GSSimPropMinds`: every stand-in of Prop Hunt, one call a tick.
//!
//! The world is read once ([`super::gather`]), the hiders think ([`super::hider`]), the hunters'
//! senses run as one batch and then each hunter thinks ([`super::hunter`]). The script is asked
//! only for what is rare or a rule of the game: which place to hide in, taking a disguise, a path,
//! where to look next.

use super::gather::{Eyes, Furniture, Names, Obj, Who, everybody, gv, v3};
use crate::roster_tick::{field, put};
use crate::sight::{GSSimSightRay, SightQuery};
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;
use gs_sim_brain::{Aim, AimProfile, Stream, View, aim};
use gs_sim_math::{Vec3, clampf, rad_to_deg, wrapf};
use gs_sim_seek::legs::{Legs, Step};
use gs_sim_seek::{Rules, Search, Seek};
use std::collections::HashMap;

pub(super) const JUMP: i64 = 1;
pub(super) const SPRINT: i64 = 4;
pub(super) const FIRE: i64 = 32;
/// `PhGame`'s phases as the stand-ins tell them apart.
const WAITING: i64 = 0;
pub(super) const HIDING: i64 = 1;
pub(super) const SEEKING: i64 = 2;
/// How long somebody out of sight is still the same target (`GSBotAim`).
const SIGHT_GAP: f64 = 0.25;
const MEMORY: f64 = 1.5;
/// How long a taunt is worth walking to.
const TAUNT_SECONDS: f64 = 12.0;

/// How a stand-in walks a place it has chosen: standing about, on its way, there, or away from a
/// hunter.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Mode {
    #[default]
    Idle,
    Going,
    Hidden,
    Fleeing,
}

impl Mode {
    fn name(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Going => "going",
            Self::Hidden => "hidden",
            Self::Fleeing => "fleeing",
        }
    }
}

/// A place to hide, with the script's own row for it.
#[derive(Clone)]
pub(super) struct Place {
    pub(super) at: Vec3,
    pub(super) kind: String,
    pub(super) prop: i32,
    pub(super) row: AnyDictionary,
}

/// What a hunter is walking to: when it set off, when the place was picked, which place of its
/// search it is (-1 for one that is none of them).
#[derive(Clone, Copy)]
pub(super) struct Goal {
    pub(super) at: Vec3,
    pub(super) since: f64,
    pub(super) picked_at: f64,
    pub(super) index: i32,
}

/// The shot that tells a disguise from the furniture.
#[derive(Clone)]
pub(super) struct Test {
    pub(super) key: String,
    pub(super) since: f64,
    pub(super) odd: f64,
    /// The person tested, empty for a piece of furniture.
    pub(super) player: String,
    pub(super) id: i64,
    pub(super) health: f64,
    pub(super) at: Vec3,
}

/// Everything one stand-in remembers.
pub(super) struct Mind {
    commands: [Obj; 2],
    odd: bool,
    pub(super) view: View,
    pub(super) aim: Aim,
    target: i64,
    target_seen_at: f64,
    react_at: f64,
    engaged_at: f64,
    pub(super) stream: Stream,
    pub(super) legs: Legs,
    pub(super) mode: Mode,
    pub(super) spot: Option<Place>,
    pub(super) bad: Vec<i32>,
    pub(super) sprint: bool,
    pub(super) retry_at: f64,
    pub(super) retries: i64,
    pub(super) early: bool,
    pub(super) health: Option<(f64, f64)>,
    pub(super) shuffled_at: f64,
    pub(super) settled_at: f64,
    pub(super) hunter_seen_at: f64,
    pub(super) hunter_at: Option<Vec3>,
    pub(super) prey: String,
    pub(super) prey_seen_at: f64,
    pub(super) prey_at: Vec3,
    pub(super) test: Option<Test>,
    pub(super) tested_at: f64,
    /// What it doubts, in the order it first did.
    pub(super) doubt: Vec<(String, f64)>,
    pub(super) found: String,
    pub(super) found_at: f64,
    pub(super) goal: Option<Goal>,
    /// The last taunt it has answered.
    pub(super) heard: i64,
}

impl Mind {
    fn new(first: Obj, second: Obj, aim_key: i64, stream_key: i64) -> Self {
        Self {
            commands: [first, second],
            odd: false,
            view: View::default(),
            aim: Aim::new(aim_key),
            target: -1,
            target_seen_at: f64::NEG_INFINITY,
            react_at: f64::INFINITY,
            engaged_at: f64::NEG_INFINITY,
            stream: Stream::new(stream_key, 0),
            legs: Legs::default(),
            mode: Mode::Idle,
            spot: None,
            bad: Vec::new(),
            sprint: false,
            retry_at: f64::NEG_INFINITY,
            retries: 0,
            early: false,
            health: None,
            shuffled_at: f64::NEG_INFINITY,
            settled_at: f64::NEG_INFINITY,
            hunter_seen_at: f64::NEG_INFINITY,
            hunter_at: None,
            prey: String::new(),
            prey_seen_at: f64::NEG_INFINITY,
            prey_at: Vec3::default(),
            test: None,
            tested_at: f64::NEG_INFINITY,
            doubt: Vec::new(),
            found: String::new(),
            found_at: f64::NEG_INFINITY,
            goal: None,
            heard: 0,
        }
    }

    /// Forgets who it was aiming at (`GSBotAim.forget`).
    pub(super) fn forget_target(&mut self) {
        self.aim.forget();
        self.target = -1;
        self.target_seen_at = f64::NEG_INFINITY;
    }

    pub(super) fn doubt_of(&self, key: &str) -> f64 {
        self.doubt
            .iter()
            .find(|(k, _)| k == key)
            .map_or(0.0, |(_, v)| *v)
    }

    pub(super) fn clear_doubt(&mut self, key: &str) {
        self.doubt.retain(|(k, _)| k != key);
    }
}

/// What a stand-in presses this tick.
#[derive(Clone, Copy, Default)]
pub(super) struct Press {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) yaw: f64,
    pub(super) pitch: f64,
    pub(super) buttons: i64,
}

impl Press {
    pub(super) fn stand(&mut self) {
        (self.x, self.y) = (0.0, 0.0);
    }
}

/// How good the stand-ins are: gs-bot's profile, sent now and again.
#[derive(Clone, Default)]
pub(super) struct Skill {
    pub(super) aim: AimProfile,
    reaction: f64,
    jitter: f64,
    notice: f64,
    error: f64,
    pub(super) memory: f64,
    pub(super) fov: f64,
    pub(super) sight: f64,
    map_knowledge: f64,
    aggression: f64,
    suspicion: f64,
    pub(super) relocate_seconds: f64,
    pub(super) relocate_range: f64,
    pub(super) disguise_delay: f64,
    pub(super) taunt_range: f64,
}

/// Who can see what this tick.
pub(super) struct Sight {
    ray: Option<Gd<GSSimSightRay>>,
    query: SightQuery,
    /// A subclass's own line of sight, asked instead of the ray.
    script: Option<Obj>,
    name: StringName,
}

impl Sight {
    pub(super) fn clear(&mut self, from: Vec3, to: Vec3) -> bool {
        if let Some(script) = &mut self.script {
            return script
                .call(&self.name, &[gv(from).to_variant(), gv(to).to_variant()])
                .booleanize();
        }
        let Some(ray) = &self.ray else { return true };
        let conf = ray.bind().conf();
        conf.clear_to(&mut self.query, gv(from), gv(to))
    }
}

/// The tick as every stand-in sees it.
pub(super) struct Scene<'a> {
    pub(super) k: &'a Names,
    pub(super) script: Obj,
    pub(super) nav: Option<Obj>,
    pub(super) skill: &'a Skill,
    pub(super) people: &'a [Who],
    pub(super) furniture: &'a Furniture,
    pub(super) sight: Sight,
    pub(super) now: f64,
    pub(super) dt: f64,
    pub(super) tick: i64,
    pub(super) phase: i64,
    pub(super) elapsed: f64,
    /// Where everybody means to hide, for the others to keep clear of.
    pub(super) taken: Vec<(String, Vec3)>,
}

impl<'a> Scene<'a> {
    /// Calls the script's own method, and gives back what it says.
    pub(super) fn ask(&mut self, method: &StringName, args: &[Variant]) -> Variant {
        self.script.call(method, args)
    }

    pub(super) fn who(&self, id: &str) -> Option<&'a Who> {
        let people = self.people;
        people.iter().find(|w| w.id == id)
    }

    fn path(&mut self, from: Vec3, to: Vec3) -> Vec<Vec3> {
        let Some(nav) = &mut self.nav else {
            return Vec::new();
        };
        nav.call(&self.k.path, &[gv(from).to_variant(), gv(to).to_variant()])
            .try_to::<PackedVector3Array>()
            .map(|p| p.as_slice().iter().map(|v| v3(*v)).collect())
            .unwrap_or_default()
    }

    /// The nearest walkable place to `at`; `at` itself without a mesh.
    pub(super) fn closest(&mut self, at: Vec3) -> Vec3 {
        let Some(nav) = &mut self.nav else { return at };
        nav.call(&self.k.closest, &[gv(at).to_variant()])
            .try_to::<Vector3>()
            .map_or(at, v3)
    }

    /// Turns to look at a point, no faster than the profile turns.
    pub(super) fn look(&self, me: &Who, mind: &mut Mind, press: &mut Press, point: Vec3) {
        let p = &self.skill.aim;
        mind.aim.look(
            &mut mind.view,
            me.eye,
            point,
            self.dt,
            p.prediction,
            p.turn_smooth,
            p.turn_rate,
        );
        press.yaw = mind.view.yaw;
        press.pitch = clampf(mind.view.pitch, -60.0, 60.0);
    }

    /// One tick of walking to `goal`; whether it is there.
    pub(super) fn walk_to(
        &mut self,
        me: &Who,
        mind: &mut Mind,
        press: &mut Press,
        goal: Vec3,
        sprint: bool,
        look: bool,
    ) -> bool {
        press.stand();
        match mind.legs.step(me.at, goal, self.now) {
            Step::Arrived => return true,
            Step::Keep => {}
            Step::Ask => {
                let path = self.path(me.at, goal);
                mind.legs.set_path(&path, me.at, goal, self.now);
            }
        }
        let corner = mind.legs.next_corner(me.at);
        if look {
            self.look(
                me,
                mind,
                press,
                Legs::look_point(me.at, corner, f64::from(me.eye.y)),
            );
        }
        (press.x, press.y) = mind.legs.stride(me.at, corner, press.yaw, self.now);
        if sprint {
            press.buttons |= SPRINT;
        }
        let before = mind.legs.stuck(me.at, self.now, me.grounded);
        if before < 0 {
            return false;
        }
        if before >= 2 {
            self.give_up(me, mind);
        } else if before % 2 == 0 && !me.disguised {
            press.buttons |= JUMP;
        } else {
            let side = if mind.stream.next_unit() < 0.5 {
                -1.0
            } else {
                1.0
            };
            mind.legs.sidestep(self.now + 0.7, side);
        }
        false
    }

    /// The place cannot be reached: another one.
    fn give_up(&mut self, me: &Who, mind: &mut Mind) {
        mind.goal = None;
        if !me.hides || mind.mode == Mode::Hidden {
            return;
        }
        if let Some(spot) = &mind.spot
            && spot.prop >= 0
        {
            mind.bad.push(spot.prop);
        }
        if mind.mode == Mode::Fleeing {
            mind.mode = Mode::Hidden;
        } else {
            self.pick_spot(me, mind, f64::INFINITY, "");
        }
    }

    /// Aims at somebody (or something) and says whether to shoot now.
    pub(super) fn shoot(
        &mut self,
        me: &Who,
        mind: &mut Mind,
        press: &mut Press,
        id: i64,
        at: Vec3,
        velocity: Vec3,
    ) -> bool {
        let (now, s) = (self.now, self.skill);
        let same = mind.target == id;
        let gap = now - mind.target_seen_at;
        mind.target_seen_at = now;
        if !(same && gap <= SIGHT_GAP) {
            let resumed = same && gap <= s.memory.min(MEMORY);
            let off = if me.eye.distance_to(at) <= 0.01 {
                0.0
            } else {
                let facing = aim::direction(mind.view.yaw, mind.view.pitch);
                rad_to_deg(f64::from(facing.angle_to(at - me.eye)))
            };
            mind.target = id;
            mind.react_at = mind
                .aim
                .engage(resumed, now, off, s.reaction, s.jitter, s.notice, s.error);
            if !resumed {
                mind.engaged_at = now;
            }
        }
        let engaged = mind.engaged_at;
        mind.aim.track(
            &mut mind.view,
            me.eye,
            at,
            velocity,
            now,
            self.dt,
            0.0,
            engaged,
            None,
            &s.aim,
        );
        press.yaw = mind.view.yaw;
        press.pitch = clampf(mind.view.pitch, -89.0, 89.0);
        let far = f64::from(me.eye.distance_to(at));
        mind.aim
            .trigger(&mind.view, now, far, mind.react_at, &s.aim)
    }
}

/// Prop Hunt's stand-ins: hiders and hunters.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPropMinds {
    pub(super) k: std::rc::Rc<Names>,
    #[init(val = StringName::from("move"))]
    move_name: StringName,
    #[init(val = Callable::invalid())]
    factory: Callable,
    skill: Skill,
    minds: HashMap<String, Mind>,
    seek: Seek,
    eyes: Eyes,
    furniture: Furniture,
    query: SightQuery,
    /// Which turns a subclass takes itself: `_hide`, `_seek`, `_los`.
    pub(super) own: [bool; 3],
    /// How many shots have tested props and furniture.
    pub(super) tests: [i64; 2],
    /// The tick the settings were last handed over on, for [`Self::run`].
    pub(super) tuned_at: Option<i64>,
    /// The layers that stop a stand-in's sight, asked again with the settings.
    pub(super) mask: Option<i64>,
}

impl GSSimPropMinds {
    fn mind_of(&mut self, who: &Who) -> Option<Mind> {
        if let Some(mind) = self.minds.remove(&who.id) {
            return Some(mind);
        }
        let made: AnyArray = self
            .factory
            .call(&[who.object.to_variant()])
            .try_to()
            .ok()?;
        let key = |at: usize| made.get(at)?.try_to::<i64>().ok();
        Some(Mind::new(
            made.get(0)?.try_to::<Obj>().ok()?,
            made.get(1)?.try_to::<Obj>().ok()?,
            key(2)?,
            key(3)?,
        ))
    }

    /// Hands somebody what they press, on the command object that is not in use.
    fn give(&self, k: &Names, who: &Who, mind: &mut Mind, press: &Press) -> Option<()> {
        let mut controller = who.controller.clone();
        let tunables: Obj = field(&controller, &k.tunables)?;
        let low: f64 = field(&tunables, &k.pitch_min)?;
        let high: f64 = field(&tunables, &k.pitch_max)?;
        mind.odd = !mind.odd;
        let mut command = mind.commands[usize::from(mind.odd)].clone();
        let mut way = Vector2::new(press.x, press.y);
        if !way.is_finite() {
            way = Vector2::ZERO;
        }
        if way.length_squared() > 1.0 {
            way /= way.length();
        }
        let yaw = if press.yaw.is_finite() {
            wrapf(press.yaw, -180.0, 180.0)
        } else {
            0.0
        };
        let pitch = if press.pitch.is_finite() {
            clampf(press.pitch, low, high)
        } else {
            0.0
        };
        put(&mut command, &self.move_name, way);
        put(&mut command, &k.yaw, yaw);
        put(&mut command, &k.pitch, pitch);
        put(&mut command, &k.buttons, press.buttons);
        if field::<Obj>(&controller, &k.style).is_some() {
            controller.call(&k.apply_command, &[command.to_variant()]);
        } else {
            put(&mut controller, &k.current_command, command);
        }
        Some(())
    }

    /// A subclass's own turn: it fills the command it is given and that is what is pressed.
    fn script_turn(
        &self,
        k: &Names,
        script: &mut Obj,
        hook: &StringName,
        who: &Who,
        mind: &mut Mind,
    ) -> Press {
        let mut command = mind.commands[usize::from(!mind.odd)].clone();
        put(&mut command, &self.move_name, Vector2::ZERO);
        put(&mut command, &k.yaw, who.yaw);
        put(&mut command, &k.pitch, who.pitch);
        put(&mut command, &k.buttons, 0_i64);
        script.call(hook, &[who.object.to_variant(), command.to_variant()]);
        let way: Vector2 = field(&command, &self.move_name).unwrap_or(Vector2::ZERO);
        Press {
            x: way.x,
            y: way.y,
            yaw: field(&command, &k.yaw).unwrap_or(who.yaw),
            pitch: field(&command, &k.pitch).unwrap_or(who.pitch),
            buttons: field(&command, &k.buttons).unwrap_or(0),
        }
    }

    fn furnish(&mut self, script: &Obj, game: &Obj) {
        let Some(map) = field::<Obj>(game, &self.k.map) else {
            return;
        };
        let kin: PackedInt32Array = field(script, &self.k._kin_near).unwrap_or_default();
        let near = kin.as_slice().to_vec();
        if let Some(pieces) = self.furniture.read(&self.k, &map, kin) {
            self.seek.set_pieces(pieces, near);
        } else {
            for (at, broken) in self.furniture.broken().into_iter().enumerate() {
                self.seek.set_broken(at, broken);
            }
        }
    }
}

#[godot_api]
impl GSSimPropMinds {
    /// `factory(player) -> [command, command, aim stream key, own stream key]` for a new stand-in;
    /// `own` says which of `_hide`, `_seek` and `_los` a subclass has.
    #[func]
    fn made_by(&mut self, factory: Callable, own: PackedInt32Array) {
        crate::calls::hit("GSSimPropMinds.made_by");
        self.factory = factory;
        for (slot, value) in self.own.iter_mut().zip(own.as_slice()) {
            *slot = *value != 0;
        }
    }

    /// The profile and the game's settings: `AimProfile`'s twelve fields in order, then reaction,
    /// jitter, notice, error, memory, fov, sight, map knowledge, aggression, suspicion (per cent),
    /// relocate seconds, relocate range, disguise delay, taunt range.
    #[func]
    fn tune(&mut self, row: PackedFloat64Array) {
        crate::calls::hit("GSSimPropMinds.tune");
        let r = row.as_slice();
        if r.len() < 26 {
            return;
        }
        self.skill = Skill {
            aim: AimProfile {
                prediction: r[0],
                track_lag: r[1],
                overshoot: r[2],
                aim_floor: r[3],
                aim_settle: r[4],
                fire_cone: r[5],
                turn_smooth: r[6],
                turn_rate: r[7],
                max_range: r[8],
                burst_range: r[9],
                burst: r[10],
                burst_pause: r[11],
            },
            reaction: r[12],
            jitter: r[13],
            notice: r[14],
            error: r[15],
            memory: r[16],
            fov: r[17],
            sight: r[18],
            map_knowledge: r[19],
            aggression: r[20],
            suspicion: r[21],
            relocate_seconds: r[22],
            relocate_range: r[23],
            disguise_delay: r[24],
            taunt_range: r[25],
        };
    }

    /// Whether any player of `game` is a stand-in: the map is surveyed only when one is.
    #[func]
    pub(super) fn any_bots(&self, game: Obj) -> bool {
        crate::calls::hit("GSSimPropMinds.any_bots");
        let Some(players) = field::<AnyDictionary>(&game, &StringName::from("players")) else {
            return false;
        };
        players.values_shared().any(|player| {
            player
                .try_to::<Obj>()
                .ok()
                .and_then(|p| field::<bool>(&p, &self.k.is_bot))
                .unwrap_or(false)
        })
    }

    /// One tick of every stand-in. `clock` is the tick, seconds a tick, the phase, how long it has
    /// run and the round.
    #[func]
    pub(super) fn drive(
        &mut self,
        script: Obj,
        ray: Option<Gd<GSSimSightRay>>,
        clock: PackedFloat64Array,
    ) {
        crate::calls::hit("GSSimPropMinds.drive");
        let &[tick, dt, phase, elapsed, round] = clock.as_slice() else {
            return;
        };
        let Some(game) = field::<Obj>(&script, &self.k.game) else {
            return;
        };
        let people = everybody(&self.k, &game, &mut self.eyes);
        if !people.iter().any(|w| w.bot) {
            return;
        }
        let (tick, phase) = (tick as i64, phase as i64);
        if phase != WAITING {
            self.furnish(&script, &game);
        }
        let shared = self.k.clone();
        let names: &Names = &shared;
        let skill = self.skill.clone();
        let furniture = std::mem::take(&mut self.furniture);
        let nav = field::<Obj>(&script, &names.nav)
            .filter(|n| n.clone().call(&names.is_ready, &[]).booleanize());
        let mut scene = Scene {
            k: names,
            nav,
            skill: &skill,
            people: &people,
            furniture: &furniture,
            sight: Sight {
                ray,
                query: std::mem::take(&mut self.query),
                script: self.own[2].then(|| script.clone()),
                name: names._los.clone(),
            },
            script: script.clone(),
            now: tick as f64 * dt,
            dt,
            tick,
            phase,
            elapsed,
            taken: self
                .minds
                .iter()
                .filter_map(|(id, m)| Some((id.clone(), m.spot.as_ref()?.at)))
                .collect(),
        };
        let bots = |hunting: bool| {
            people.iter().filter(move |w| {
                w.bot && w.alive && !w.watching && (phase == SEEKING && !w.hides) == hunting
            })
        };
        for who in bots(false) {
            let Some(mut mind) = self.mind_of(who) else {
                continue;
            };
            (mind.view.yaw, mind.view.pitch) = (who.yaw, who.pitch);
            let mut press = Press {
                yaw: who.yaw,
                pitch: who.pitch,
                ..Press::default()
            };
            if phase != WAITING && who.hides {
                if self.own[0] {
                    press =
                        self.script_turn(names, &mut scene.script, &names._hide, who, &mut mind);
                } else {
                    scene.hide(who, &mut mind, &mut press);
                }
            }
            self.give(names, who, &mut mind, &press);
            self.minds.insert(who.id.clone(), mind);
        }
        let hunters: Vec<&Who> = bots(true).collect();
        if !hunters.is_empty() {
            let rules = Rules {
                now: scene.now,
                step: 4.0 * dt,
                base: skill.suspicion / 100.0,
                fov: skill.fov,
                sight: skill.sight,
                memory: skill.memory,
                map_knowledge: skill.map_knowledge,
                aggression: skill.aggression,
                round: round as i64,
            };
            self.hunt(&mut scene, &rules, &hunters, names);
        }
        self.query = scene.sight.query;
        self.furniture = furniture;
    }

    /// Forgets everybody and the taunts they heard.
    #[func]
    fn reset(&mut self) {
        crate::calls::hit("GSSimPropMinds.reset");
        self.minds.clear();
        self.seek.minds.clear();
        self.eyes.clear();
        self.tests = [0, 0];
        self.tuned_at = None;
    }

    #[func]
    fn forget(&mut self, id: GString) {
        crate::calls::hit("GSSimPropMinds.forget");
        let id = id.to_string();
        self.minds.remove(&id);
        self.seek.minds.remove(&id);
    }

    /// `[mode, hiding kind, hiding place, what it hunts, its prey, target entity]` of one stand-in;
    /// nothing for one that has not thought yet.
    #[func]
    fn mind(&self, id: GString) -> VarArray {
        crate::calls::hit("GSSimPropMinds.mind");
        let Some(m) = self.minds.get(&id.to_string()) else {
            return VarArray::new();
        };
        let (kind, at) = m.spot.as_ref().map_or_else(
            || (String::new(), Vec3::default()),
            |s| (s.kind.clone(), s.at),
        );
        varray![
            m.mode.name(),
            &GString::from(&kind),
            gv(at),
            m.goal.map_or(Vector3::ZERO, |g| gv(g.at)),
            &GString::from(&m.prey),
            m.target
        ]
    }

    /// What one stand-in is up to: `mode`, `spot` (`{kind, at}`, empty for none), `goal`, `prey` and `target`; empty for
    /// one that has not thought yet.
    #[func]
    fn thinking(&self, id: GString) -> VarDictionary {
        crate::calls::hit("GSSimPropMinds.thinking");
        let mut out = VarDictionary::new();
        let Some(m) = self.minds.get(&id.to_string()) else {
            return out;
        };
        let mut spot = VarDictionary::new();
        if let Some(place) = m.spot.as_ref().filter(|s| !s.kind.is_empty()) {
            spot.set("kind", &StringName::from(place.kind.as_str()));
            spot.set("at", gv(place.at));
        }
        out.set("mode", &StringName::from(m.mode.name()));
        out.set("spot", &spot);
        out.set("goal", m.goal.map_or(Vector3::ZERO, |g| gv(g.at)));
        out.set("prey", &StringName::from(m.prey.as_str()));
        out.set("target", m.target);
        out
    }

    /// How many shots have tested a prop and how many a piece of furniture.
    #[func]
    fn tests(&self) -> Vector2i {
        crate::calls::hit("GSSimPropMinds.tests");
        Vector2i::new(self.tests[0] as i32, self.tests[1] as i32)
    }
}

impl GSSimPropMinds {
    /// The hunters' senses in one batch, then each one's turn.
    fn hunt(&mut self, scene: &mut Scene<'_>, rules: &Rules, hunters: &[&Who], names: &Names) {
        let taunts = super::hunter::taunts(names, &scene.script, scene.now - TAUNT_SECONDS);
        let mut minds: Vec<(&Who, Mind)> = Vec::with_capacity(hunters.len());
        for who in hunters {
            if let Some(mut mind) = self.mind_of(who) {
                (mind.view.yaw, mind.view.pitch) = (who.yaw, who.pitch);
                minds.push((*who, mind));
            }
        }
        let sensed = super::hunter::sense(scene, rules, &mut self.seek, &minds, &taunts);
        // Where each one is going, for the others to go elsewhere.
        let mut goals: Vec<Option<Vec3>> =
            minds.iter().map(|(_, m)| m.goal.map(|g| g.at)).collect();
        for at in 0..minds.len() {
            let (who, mind) = &mut minds[at];
            let mut press = Press {
                yaw: who.yaw,
                pitch: who.pitch,
                ..Press::default()
            };
            if self.own[1] {
                press = self.script_turn(names, &mut scene.script, &names._seek, who, mind);
            } else if let Some(sensed) = sensed.get(at) {
                let claimed: Vec<Vec3> = goals
                    .iter()
                    .enumerate()
                    .filter(|(n, _)| *n != at)
                    .filter_map(|(_, g)| *g)
                    .collect();
                let mind_of_seek = self.seek.mind(&who.id);
                let shared = super::hunter::Shared {
                    claimed: &claimed,
                    taunts: &taunts,
                    sensed,
                };
                scene.seek(
                    who,
                    mind,
                    &mut press,
                    mind_of_seek,
                    &shared,
                    &mut self.tests,
                );
            }
            goals[at] = mind.goal.map(|g| g.at);
            self.give(names, who, mind, &press);
        }
        for (who, mind) in minds {
            self.minds.insert(who.id.clone(), mind);
        }
    }
}

/// Puts a script answer of the search (`places, last seen, recheck, look reach`) into the mirror.
pub(super) fn take_search(search: &mut Search, answer: &AnyArray, at: usize) {
    let (Some(places), Some(seen)) = (
        answer
            .get(at)
            .and_then(|v| v.try_to::<PackedVector3Array>().ok()),
        answer
            .get(at + 1)
            .and_then(|v| v.try_to::<PackedFloat64Array>().ok()),
    ) else {
        return;
    };
    let number = |n: usize| {
        answer
            .get(n)
            .and_then(|v| v.try_to_relaxed::<f64>().ok())
            .unwrap_or(0.0)
    };
    search.at = places.as_slice().iter().map(|v| v3(*v)).collect();
    search.seen_at = seen.to_vec();
    search.recheck = number(at + 2);
    search.look_reach = number(at + 3);
}
