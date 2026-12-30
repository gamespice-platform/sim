//! `GSSimMurderMinds`: every stand-in's mind, and the one call a tick that runs them.

use super::gather::{Names, Obj, Who, everybody, gv, over, v3, val};
use crate::door_state::GSSimDoorState;
use crate::doors::GSSimDoorReach;
use crate::roster_tick::{field, put};
use crate::sight::{GSSimSightRay, SightQuery};
use godot::builtin::AnyDictionary;
use godot::prelude::*;
use gs_sim_brain::{Aim, AimProfile, Stream, View, aim};
use gs_sim_crowd::round::{Person, Rules as Room, step_round};
use gs_sim_doors::Panel;
use gs_sim_doors::state::{Body, Door};
use gs_sim_math::{Vec3, clampf, wrapf};
use std::collections::HashMap;

const JUMP: i64 = 1;
const CROUCH: i64 = 2;
const SPRINT: i64 = 4;
/// How near somebody is noticed without being looked at.
const FELT: f64 = 2.0;
/// How far a walker looks along the floor for a door in the way.
const DOOR_REACH: f64 = 1.6;
/// Whom the crowd's own questions leave out.
pub(super) const IS_MURDERER: i32 = 4;
pub(super) const IS_GUN: i32 = 8;

/// What the stand-ins have done, in the order [`GSSimMurderMinds::counts`] gives them.
#[derive(Clone, Copy)]
pub(super) enum Did {
    Shot,
    Stab,
    Draw,
    Fetch,
    DoorShut,
}

/// What a stand-in is about.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Mode {
    #[default]
    None,
    Company,
    Fleeing,
    Fetching,
    Shooting,
    Tailing,
    Striking,
    Stalking,
}

impl Mode {
    fn name(self) -> &'static str {
        match self {
            Self::None => "",
            Self::Company => "company",
            Self::Fleeing => "fleeing",
            Self::Fetching => "fetching",
            Self::Shooting => "shooting",
            Self::Tailing => "tailing",
            Self::Striking => "striking",
            Self::Stalking => "stalking",
        }
    }
}

/// A door left behind that is to be pushed shut.
#[derive(Clone, Copy)]
pub(super) struct Shut {
    pub(super) index: usize,
    pub(super) until: f64,
    pub(super) count: bool,
}

/// A door worked from a spot its panel does not sweep.
#[derive(Clone, Copy)]
pub(super) struct Opening {
    pub(super) index: usize,
    pub(super) at: Vec3,
    pub(super) until: f64,
    pub(super) open: bool,
    pub(super) pressing: Option<f64>,
}

pub(super) struct Mind {
    commands: [Obj; 2],
    odd: bool,
    pub(super) view: View,
    pub(super) aim: Aim,
    pub(super) stream: Stream,
    /// Spreads the slow looks over the ticks.
    pub(super) stagger: i64,
    /// The movement modifier that holds somebody still.
    pub(super) hold: i64,
    pub(super) shooting_at: i64,
    pub(super) seen_at: f64,
    pub(super) react_at: f64,
    pub(super) engaged_at: f64,
    pub(super) goal: Option<Vec3>,
    pub(super) path: Vec<Vec3>,
    pub(super) corner: usize,
    pub(super) path_at: f64,
    pub(super) path_goal: Option<Vec3>,
    pub(super) mode: Mode,
    pub(super) mark: (Vec3, f64),
    pub(super) threat: Option<Vec3>,
    pub(super) threat_at: f64,
    pub(super) target: String,
    pub(super) target_at: f64,
    pub(super) picked_at: f64,
    pub(super) suspects: Vec<(String, f64)>,
    pub(super) said_start: bool,
    pub(super) attack: bool,
    pub(super) holster: bool,
    pub(super) use_now: bool,
    pub(super) detour: Vec<Vec3>,
    pub(super) detour_check: f64,
    pub(super) detour_door: Option<usize>,
    pub(super) detour_at: f64,
    pub(super) detour_until: f64,
    pub(super) detour_pose: f64,
    pub(super) shut: Option<Shut>,
    pub(super) opening: Option<Opening>,
    pub(super) open_check: f64,
    pub(super) shut_failed: Option<usize>,
    pub(super) shut_failed_at: f64,
    pub(super) stuck_at: Option<Vec3>,
    pub(super) stuck_count: i64,
    pub(super) sidestep_until: f64,
    pub(super) sidestep_side: f64,
    pub(super) safe_at: Option<Vec3>,
    pub(super) linger_at: Option<Vec3>,
    pub(super) linger_last: f64,
    pub(super) linger_since: f64,
    pub(super) linger_acted: f64,
    pub(super) linger_gave: bool,
    pub(super) door_through: Option<usize>,
    pub(super) door_side: Vec3,
    pub(super) shunned: Option<Vec3>,
    pub(super) shunned_until: f64,
}

impl Mind {
    /// A new mind from what the game's factory made: two commands, the aim's key, the stream's key,
    /// the seed and the holding modifier.
    fn made(made: &VarArray, at: Vec3, now: f64) -> Option<Self> {
        let obj = |i: usize| made.get(i)?.try_to::<Obj>().ok();
        let int = |i: usize| made.get(i)?.try_to::<i64>().ok();
        Some(Self {
            commands: [obj(0)?, obj(1)?],
            odd: false,
            view: View::default(),
            aim: Aim::new(int(2)?),
            stream: Stream::new(int(3)?, 0),
            stagger: int(4)?,
            hold: int(5)?,
            shooting_at: 0,
            seen_at: f64::NEG_INFINITY,
            react_at: f64::INFINITY,
            engaged_at: f64::NEG_INFINITY,
            goal: None,
            path: Vec::new(),
            corner: 0,
            path_at: f64::NEG_INFINITY,
            path_goal: None,
            mode: Mode::None,
            mark: (at, now),
            threat: None,
            threat_at: f64::NEG_INFINITY,
            target: String::new(),
            target_at: f64::NEG_INFINITY,
            picked_at: f64::NEG_INFINITY,
            suspects: Vec::new(),
            said_start: false,
            attack: false,
            holster: false,
            use_now: false,
            detour: Vec::new(),
            detour_check: f64::NEG_INFINITY,
            detour_door: None,
            detour_at: f64::NEG_INFINITY,
            detour_until: f64::NEG_INFINITY,
            detour_pose: 0.0,
            shut: None,
            opening: None,
            open_check: f64::NEG_INFINITY,
            shut_failed: None,
            shut_failed_at: f64::NEG_INFINITY,
            stuck_at: None,
            stuck_count: 0,
            sidestep_until: f64::NEG_INFINITY,
            sidestep_side: 1.0,
            safe_at: None,
            linger_at: None,
            linger_last: f64::NEG_INFINITY,
            linger_since: f64::NEG_INFINITY,
            linger_acted: f64::NEG_INFINITY,
            linger_gave: false,
            door_through: None,
            door_side: Vec3::default(),
            shunned: None,
            shunned_until: f64::NEG_INFINITY,
        })
    }

    /// Raises how sure this mind is about somebody, to at most 100.
    pub(super) fn suspect(&mut self, id: &str, amount: f64) {
        match self.suspects.iter_mut().find(|(who, _)| who == id) {
            Some((_, score)) => *score = clampf(score.max(amount), 0.0, 100.0),
            None => self
                .suspects
                .push((id.to_owned(), clampf(amount, 0.0, 100.0))),
        }
    }

    pub(super) fn suspicion(&self, id: &str) -> f64 {
        self.suspects
            .iter()
            .find(|(who, _)| who == id)
            .map_or(0.0, |(_, score)| *score)
    }
}

/// What a stand-in does with this tick.
#[derive(Clone, Copy, Default)]
pub(super) struct Press {
    /// Where to go on the floor, in world directions.
    pub(super) way: [f32; 2],
    pub(super) sprint: bool,
    pub(super) jump: bool,
    pub(super) crouch: bool,
}

impl Press {
    fn buttons(self) -> i64 {
        (i64::from(self.jump) * JUMP)
            | (i64::from(self.crouch) * CROUCH)
            | (i64::from(self.sprint) * SPRINT)
    }
}

/// How good the stand-ins are, and the game's own numbers for them.
#[derive(Clone, Default)]
pub(super) struct Skill {
    pub(super) aim: AimProfile,
    pub(super) reaction: f64,
    pub(super) jitter: f64,
    pub(super) notice: f64,
    pub(super) error: f64,
    pub(super) memory: f64,
    pub(super) fov: f64,
    pub(super) sight: f64,
    pub(super) hearing: f64,
    pub(super) flee: f64,
    pub(super) fetch: f64,
    pub(super) shun: f64,
    pub(super) witness: f64,
    pub(super) gun_range: f64,
    pub(super) blood: f64,
    pub(super) melee: f64,
}

/// A line of sight through the world and the smoke, or the game script's own.
struct Sight {
    ray: Option<Gd<GSSimSightRay>>,
    query: SightQuery,
    script: Option<Obj>,
    name: StringName,
    smoke: Vec<(Vec3, f64)>,
}

impl Sight {
    fn clear(&mut self, from: Vec3, to: Vec3) -> bool {
        if let Some(script) = &mut self.script {
            return script
                .call(&self.name, &[gv(from).to_variant(), gv(to).to_variant()])
                .booleanize();
        }
        let Some(ray) = &self.ray else { return true };
        let conf = ray.bind().conf();
        conf.clear_to(&mut self.query, gv(from), gv(to))
    }

    /// The same, and no smoke between.
    fn seen(&mut self, from: Vec3, to: Vec3) -> bool {
        let along = to - from;
        let length = f64::from(along.length_squared());
        let smoked = self.smoke.iter().any(|&(centre, radius)| {
            let t = if length <= 0.0 {
                0.0
            } else {
                clampf(f64::from((centre - from).dot(along)) / length, 0.0, 1.0)
            };
            f64::from(centre.distance_to(from + along.scale(t))) <= radius
        });
        !smoked && self.clear(from, to)
    }
}

/// A line a stand-in wants to say; the game's chat decides whether it does.
struct Line {
    who: StringName,
    moment: &'static str,
    about: Option<StringName>,
    always: bool,
}

/// The longest anybody has stood by one door.
#[derive(Clone, Default)]
pub(super) struct Stuck {
    pub(super) seconds: f64,
    pub(super) at: Vec3,
    pub(super) who: StringName,
}

/// One tick as the stand-ins see it.
pub(super) struct Scene<'a> {
    pub(super) k: &'a Names,
    pub(super) people: Vec<Who>,
    pub(super) crowd: Vec<Person>,
    pub(super) blind: Vec<bool>,
    pub(super) doors: Vec<Door>,
    pub(super) body: Body,
    pub(super) panels: Vec<Panel>,
    pub(super) nav: Option<Obj>,
    pub(super) places: &'a [Vec3],
    pub(super) feet: &'a [Vec3],
    /// The guns lying about, and when each fell.
    pub(super) guns: Vec<(Vec3, f64)>,
    pub(super) s: &'a Skill,
    pub(super) tick: i64,
    pub(super) now: f64,
    pub(super) dt: f64,
    pub(super) phase: i64,
    /// Seconds left of the phase.
    pub(super) left: f64,
    pub(super) counts: [i64; 5],
    pub(super) stuck: Stuck,
    sight: Sight,
    lines: Vec<Line>,
}

impl Scene<'_> {
    pub(super) fn did(&mut self, what: Did) {
        self.counts[what as usize] += 1;
    }

    pub(super) fn say(
        &mut self,
        me: usize,
        moment: &'static str,
        about: Option<usize>,
        always: bool,
    ) {
        self.lines.push(Line {
            who: self.people[me].name.clone(),
            moment,
            about: about.map(|i| self.people[i].name.clone()),
            always,
        });
    }

    pub(super) fn find(&self, id: &str) -> Option<usize> {
        if id.is_empty() {
            None
        } else {
            self.people.iter().position(|who| who.id == id)
        }
    }

    /// Whether nothing solid is between two points.
    pub(super) fn clear(&mut self, from: Vec3, to: Vec3) -> bool {
        self.sight.clear(from, to)
    }

    pub(super) fn sees_point(&mut self, m: &Mind, me: usize, point: Vec3) -> bool {
        let forward = aim::direction(m.view.yaw, m.view.pitch);
        let sight = &mut self.sight;
        gs_sim_seek::body::sees(
            self.people[me].eye,
            forward,
            self.s.fov,
            self.s.sight,
            point,
            &mut |a, b| sight.seen(a, b),
        )
    }

    pub(super) fn sees(&mut self, m: &Mind, me: usize, other: usize) -> bool {
        if self.blind[me] {
            return false;
        }
        let (eye, theirs) = (self.people[me].eye, self.people[other].eye);
        let chest = over(self.people[other].at, 1.0);
        if f64::from(eye.distance_to(chest)) < FELT && self.sight.seen(eye, chest) {
            return true;
        }
        self.sees_point(m, me, theirs) || self.sees_point(m, me, chest)
    }

    pub(super) fn look(&self, m: &mut Mind, me: usize, point: Vec3) {
        let p = &self.s.aim;
        let eye = self.people[me].eye;
        m.aim.look(
            &mut m.view,
            eye,
            point,
            self.dt,
            p.prediction,
            p.turn_smooth,
            p.turn_rate,
        );
    }

    /// One stand-in's tick.
    fn step(&mut self, m: &mut Mind, me: usize) {
        let mut press = Press::default();
        m.attack = false;
        m.holster = false;
        if self.phase != 0 {
            self.watch(m, me);
            if self.people[me].murderer {
                self.murder(m, me, &mut press);
            } else if self.people[me].gun {
                self.guard(m, me, &mut press);
            } else {
                self.keep_company(m, me, &mut press);
            }
        }
        self.give(m, me, press);
    }

    fn give(&mut self, m: &mut Mind, me: usize, press: Press) {
        let k = self.k;
        let way = gs_sim_brain::Vec2 {
            x: press.way[0],
            y: press.way[1],
        };
        let mut step = [0.0f32; 2];
        if way.x * way.x + way.y * way.y > 0.0001 {
            let turned = gs_sim_brain::fight::set_move(m.view.yaw, way);
            step = [turned.x, turned.y];
        }
        if step[0].hypot(step[1]) >= 0.1 {
            let room = Room {
                radius: 1.1,
                height: 1.5,
                weight: 2.0,
            };
            step = step_round(&self.crowd, &room, me, step, m.view.yaw);
        }
        let length = step[0].hypot(step[1]);
        if length > 1.0 {
            step = [step[0] / length, step[1] / length];
        }
        let wants_door = length >= 0.1 && self.wants_door(m, me, step);
        m.odd = !m.odd;
        let mut command = m.commands[usize::from(m.odd)].clone();
        put(
            &mut command,
            &StringName::from("move"),
            Vector2::new(step[0], step[1]),
        );
        put(&mut command, &k.yaw, wrapf(m.view.yaw, -180.0, 180.0));
        put(&mut command, &k.pitch, clampf(m.view.pitch, -89.0, 89.0));
        put(&mut command, &k.buttons, press.buttons());
        let who = &mut self.people[me];
        who.controller
            .call(&k.apply_command, &[command.to_variant()]);
        let held = field::<bool>(&who.object, &k.wants_holster).unwrap_or(false);
        let using = field::<bool>(&who.object, &k.wants_use).unwrap_or(false);
        put(&mut who.object, &k.wants_attack, m.attack);
        put(&mut who.object, &k.wants_holster, m.holster && !held);
        let using = if std::mem::take(&mut m.use_now) {
            !using
        } else {
            !using && wants_door
        };
        put(&mut who.object, &k.wants_use, using);
    }

    /// Whether a shut door stands where this one is walking.
    fn wants_door(&self, m: &Mind, me: usize, step: [f32; 2]) -> bool {
        if self.doors.is_empty() {
            return false;
        }
        let (sin, cos) = m.view.yaw.to_radians().sin_cos();
        let (x, y) = (f64::from(step[0]), f64::from(step[1]));
        // The move is right and back of the view: (cos, 0, -sin) and (sin, 0, cos).
        let going = Vec3::new((x * cos + y * sin) as f32, 0.0, (y * cos - x * sin) as f32);
        self.door_ahead(self.people[me].eye, going, DOOR_REACH)
            .is_some_and(|i| !self.doors[i].swing.open && !self.doors[i].swing.moving(self.tick))
    }

    /// The door an eye points at within `reach`.
    pub(super) fn door_ahead(&self, eye: Vec3, way: Vec3, reach: f64) -> Option<usize> {
        usize::try_from(gs_sim_doors::door_for(&self.panels, eye, way, reach))
            .ok()
            .filter(|&i| i < self.doors.len())
    }

    /// Somebody died at `at`: who saw it, who heard it, and whom they blame.
    fn witness(&mut self, m: &mut Mind, me: usize, victim: usize, killer: Option<usize>) {
        let at = self.people[victim].at;
        let heard = f64::from(self.people[me].at.distance_to(at)) < self.s.hearing;
        let saw_body = self.sees_point(m, me, over(at, 0.6));
        if let Some(by) = killer
            && self.people[by].alive
            && saw_body
            && self.sees(m, me, by)
        {
            let id = self.people[by].id.clone();
            m.suspect(&id, 100.0);
            m.threat = Some(self.people[by].at);
            m.threat_at = self.now;
            self.say(me, "witness", Some(by), true);
        } else if saw_body || heard {
            m.threat = Some(at);
            m.threat_at = self.now;
            let near = gs_sim_crowd::round::nearest(&self.crowd, at, &[victim as i32, me as i32]);
            if let Some(near) = near.filter(|_| saw_body)
                && f64::from(self.people[near].at.distance_to(at)) < 6.0
            {
                let id = self.people[near].id.clone();
                m.suspect(&id, 35.0);
            }
            self.say(me, "body", None, false);
        }
    }
}

/// Every stand-in in the round. The game's script asks for one tick at a time and speaks the lines
/// the tick gives back; an overridden `_los` is still asked.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimMurderMinds {
    pub(super) k: std::rc::Rc<Names>,
    #[init(val = Callable::invalid())]
    factory: Callable,
    skill: Skill,
    minds: HashMap<String, Mind>,
    query: SightQuery,
    own_los: bool,
    places: Vec<Vec3>,
    feet: Vec<Vec3>,
    smoke: Vec<(i64, Vec3, f64, f64)>,
    smokes: i64,
    blind: HashMap<String, f64>,
    pub(super) counts: [i64; 5],
    pub(super) stuck: Stuck,
    /// The tick the settings were last asked for; `None` asks on the next one.
    pub(super) tuned_at: Option<i64>,
    /// What stops a sight ray, asked for again with the settings.
    pub(super) mask: Option<i64>,
}

/// What a mind sees by: sight rays, door states and door reach.
type Eyes = (
    Option<Gd<GSSimSightRay>>,
    Option<Gd<GSSimDoorState>>,
    Option<Gd<GSSimDoorReach>>,
);

impl GSSimMurderMinds {
    /// Builds the tick's scene, runs `work` over every stand-in in play, and returns the lines said.
    fn tick(
        &mut self,
        script: &Obj,
        eyes: Eyes,
        clock: &PackedFloat64Array,
        mut work: impl FnMut(&mut Scene, &mut Mind, usize),
    ) -> VarArray {
        let mut said = VarArray::new();
        let &[tick, dt, phase, left] = clock.as_slice() else {
            return said;
        };
        let shared = self.k.clone();
        let names: &Names = &shared;
        let Some(game) = field::<Obj>(script, &names.game) else {
            return said;
        };
        let people = everybody(names, &game);
        if !people.iter().any(|who| who.bot) {
            return said;
        }
        let now = tick * dt;
        self.smoke.retain(|&(_, _, _, until)| until > now);
        let (ray, state, reach) = eyes;
        let (doors, body) = state.map_or((Vec::new(), None), |state| {
            let state = state.bind();
            (state.doors().to_vec(), state.body())
        });
        let skill = self.skill.clone();
        let mut scene = Scene {
            k: names,
            crowd: people
                .iter()
                .map(|who| Person {
                    at: who.at,
                    active: who.there(),
                    flags: (i32::from(who.murderer) * IS_MURDERER) | (i32::from(who.gun) * IS_GUN),
                })
                .collect(),
            blind: people
                .iter()
                .map(|who| self.blind.get(&who.id).is_some_and(|&until| now < until))
                .collect(),
            people,
            // Without the body they are measured against, doors are walls.
            doors: if body.is_some() { doors } else { Vec::new() },
            body: body.unwrap_or(Body {
                radius: 0.35,
                below: 0.45,
                above: 0.95,
                look: 1.6,
            }),
            panels: reach.map_or_else(Vec::new, |reach| reach.bind().panels().to_vec()),
            nav: field::<Obj>(script, &names.nav)
                .filter(|nav| nav.clone().call(&names.is_ready, &[]).booleanize()),
            places: &self.places,
            feet: &self.feet,
            guns: field::<AnyDictionary>(&game, &names.gun_drops)
                .unwrap_or_else(crate::any_dict::no_dict)
                .values_array()
                .iter_shared()
                .filter_map(|drop| {
                    let drop = drop.try_to::<AnyDictionary>().ok()?;
                    Some((v3(val(&drop, "at")?), val(&drop, "since").unwrap_or(0.0)))
                })
                .collect(),
            s: &skill,
            tick: tick as i64,
            now,
            dt,
            phase: phase as i64,
            left,
            counts: self.counts,
            stuck: self.stuck.clone(),
            sight: Sight {
                ray,
                query: std::mem::take(&mut self.query),
                script: self.own_los.then(|| script.clone()),
                name: names._los.clone(),
                smoke: self
                    .smoke
                    .iter()
                    .map(|&(_, at, radius, _)| (at, radius))
                    .collect(),
            },
            lines: Vec::new(),
        };
        for me in 0..scene.people.len() {
            if !scene.people[me].bot {
                continue;
            }
            if !scene.people[me].there() {
                let object = &mut scene.people[me].object;
                put(object, &names.wants_attack, false);
                put(object, &names.wants_holster, false);
                continue;
            }
            let id = scene.people[me].id.clone();
            let mind = self.minds.remove(&id).or_else(|| {
                let made = self.factory.call(&[scene.people[me].object.to_variant()]);
                Mind::made(&made.try_to::<VarArray>().ok()?, scene.people[me].at, now)
            });
            let Some(mut mind) = mind else { continue };
            (mind.view.yaw, mind.view.pitch) = (scene.people[me].yaw, scene.people[me].pitch);
            work(&mut scene, &mut mind, me);
            self.minds.insert(id, mind);
        }
        for line in &scene.lines {
            let about = line.about.clone().unwrap_or_default();
            let row = varray![
                &line.who.clone(),
                &StringName::from(line.moment),
                &about,
                line.always
            ];
            said.push(&row.to_variant());
        }
        let Scene {
            sight,
            counts,
            stuck,
            ..
        } = scene;
        self.query = sight.query;
        self.counts = counts;
        self.stuck = stuck;
        said
    }
}

#[godot_api]
impl GSSimMurderMinds {
    /// `factory` makes a player's mind: two commands, the aim's key, the stream's key, the seed and
    /// the holding modifier. `own_los`: the script's `_los` is overridden and is to be asked.
    #[func]
    fn made_by(&mut self, factory: Callable, own_los: bool) {
        crate::calls::hit("GSSimMurderMinds.made_by");
        self.factory = factory;
        self.own_los = own_los;
    }

    /// Whether anybody in the game is a stand-in.
    #[func]
    pub(super) fn any_bots(&self, game: Obj) -> bool {
        crate::calls::hit("GSSimMurderMinds.any_bots");
        field::<AnyDictionary>(&game, &self.k.players).is_some_and(|players| {
            players
                .values_array()
                .iter_shared()
                .filter_map(|v| v.try_to::<Obj>().ok())
                .any(|who| field::<bool>(&who, &self.k.is_bot).unwrap_or(false))
        })
    }

    /// The bot profile and the game's numbers, in the order of [`Skill`]'s fields.
    #[func]
    fn tune(&mut self, row: PackedFloat64Array) {
        crate::calls::hit("GSSimMurderMinds.tune");
        let r = row.as_slice();
        if r.len() < 27 {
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
            hearing: r[19],
            flee: r[20],
            fetch: r[21],
            shun: r[22],
            witness: r[23],
            gun_range: r[24],
            blood: r[25],
            melee: r[26],
        };
    }

    /// The map's places to walk to, and the foot of every jump on it.
    #[func]
    fn map(&mut self, places: PackedVector3Array, feet: PackedVector3Array) {
        crate::calls::hit("GSSimMurderMinds.map");
        self.places = places.as_slice().iter().map(|&p| v3(p)).collect();
        self.feet = feet.as_slice().iter().map(|&p| v3(p)).collect();
    }

    /// One tick of every stand-in. `clock` is the tick, seconds a tick, the phase and the seconds
    /// left of it. Returns the lines they would say: who, the moment, about whom, and whether it
    /// is always said.
    #[func]
    pub(super) fn drive(
        &mut self,
        script: Obj,
        ray: Option<Gd<GSSimSightRay>>,
        doors: Option<Gd<GSSimDoorState>>,
        reach: Option<Gd<GSSimDoorReach>>,
        clock: PackedFloat64Array,
    ) -> VarArray {
        crate::calls::hit("GSSimMurderMinds.drive");
        self.tick(&script, (ray, doors, reach), &clock, |scene, mind, me| {
            scene.step(mind, me)
        })
    }

    /// Somebody died: every stand-in that saw or heard it makes up its mind. Returns lines as
    /// [`Self::drive`] does.
    #[func]
    pub(super) fn died(
        &mut self,
        script: Obj,
        ray: Option<Gd<GSSimSightRay>>,
        clock: PackedFloat64Array,
        victim: StringName,
        by: StringName,
    ) -> VarArray {
        crate::calls::hit("GSSimMurderMinds.died");
        let (victim, by) = (victim.to_string(), by.to_string());
        let said = self.tick(&script, (ray, None, None), &clock, |scene, mind, me| {
            let Some(dead) = scene.find(&victim) else {
                return;
            };
            let killer = scene.find(&by);
            if me != dead && Some(me) != killer {
                scene.witness(mind, me, dead, killer);
            }
        });
        self.minds.remove(&victim);
        said
    }

    /// Whether stand-in `me` sees `other` now.
    #[func]
    pub(super) fn sees(
        &mut self,
        script: Obj,
        ray: Option<Gd<GSSimSightRay>>,
        clock: PackedFloat64Array,
        me: StringName,
        other: StringName,
    ) -> bool {
        crate::calls::hit("GSSimMurderMinds.sees");
        let (me, other) = (me.to_string(), other.to_string());
        let mut seen = false;
        self.tick(&script, (ray, None, None), &clock, |scene, mind, i| {
            if scene.people[i].id == me
                && let Some(j) = scene.find(&other)
            {
                seen = scene.sees(mind, i, j);
            }
        });
        seen
    }

    /// Smoke at `centre` until `until`; its number.
    #[func]
    fn add_smoke(&mut self, centre: Vector3, radius: f64, until: f64) -> i64 {
        crate::calls::hit("GSSimMurderMinds.add_smoke");
        self.smokes += 1;
        self.smoke.push((self.smokes, v3(centre), radius, until));
        self.smokes
    }

    /// Blinds somebody until `until`, or keeps them blind if that is later.
    #[func]
    fn blind_until(&mut self, id: GString, until: f64) {
        crate::calls::hit("GSSimMurderMinds.blind_until");
        let end = self
            .blind
            .entry(id.to_string())
            .or_insert(f64::NEG_INFINITY);
        *end = end.max(until);
    }

    #[func]
    fn is_blind(&self, id: GString, now: f64) -> bool {
        crate::calls::hit("GSSimMurderMinds.is_blind");
        self.blind
            .get(&id.to_string())
            .is_some_and(|&until| now < until)
    }

    /// Shots, stabs, draws, guns fetched and doors shut since the last reset.
    #[func]
    fn counts(&self) -> PackedInt64Array {
        crate::calls::hit("GSSimMurderMinds.counts");
        PackedInt64Array::from(&self.counts[..])
    }

    /// The longest anybody stood by one open door: seconds, where, and who.
    #[func]
    fn longest_stuck(&self) -> VarArray {
        crate::calls::hit("GSSimMurderMinds.longest_stuck");
        varray![
            self.stuck.seconds,
            gv(self.stuck.at),
            &self.stuck.who.clone()
        ]
    }

    /// What one stand-in is about, for a status line: `mode`, `goal`, `target`, `suspects`, `stuck`,
    /// `path`. Empty for nobody.
    #[func]
    fn mind(&self, id: GString) -> VarDictionary {
        crate::calls::hit("GSSimMurderMinds.mind");
        let mut out = VarDictionary::new();
        let Some(m) = self.minds.get(&id.to_string()) else {
            return out;
        };
        let mut suspects = VarDictionary::new();
        for (who, score) in &m.suspects {
            suspects.set(&StringName::from(who.as_str()), *score);
        }
        out.set("mode", &StringName::from(m.mode.name()));
        out.set(
            "goal",
            m.goal.map_or(
                Vector3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY),
                gv,
            ),
        );
        out.set("target", &StringName::from(m.target.as_str()));
        out.set("suspects", &suspects);
        out.set("stuck", m.stuck_count);
        out.set(
            "path",
            &m.path
                .iter()
                .map(|&p| gv(p))
                .collect::<PackedVector3Array>(),
        );
        out.set("corner", m.corner as i64);
        out
    }

    /// Sends a stand-in to [param goal], past its opening thoughts, until [param until] seconds of the game's clock.
    #[func]
    fn send(&mut self, id: GString, goal: Vector3, until: f64) {
        crate::calls::hit("GSSimMurderMinds.send");
        let Some(m) = self.minds.get_mut(&id.to_string()) else {
            godot_error!("GSSimMurderMinds.send: no mind for {id}");
            return;
        };
        m.said_start = true;
        m.goal = Some(v3(goal));
        m.mode = Mode::Company;
        m.picked_at = until;
    }

    #[func]
    fn forget(&mut self, id: GString) {
        crate::calls::hit("GSSimMurderMinds.forget");
        self.minds.remove(&id.to_string());
    }

    /// A new round: every mind, the smoke and the blindings are gone. The counts run on.
    #[func]
    fn reset(&mut self) {
        crate::calls::hit("GSSimMurderMinds.reset");
        self.minds.clear();
        self.smoke.clear();
        self.blind.clear();
        self.counts[Did::DoorShut as usize] = 0;
        self.stuck = Stuck::default();
        self.tuned_at = None;
    }
}
