//! Hide and Seek's stand-ins: everything one bot decides in one tick.
//!
//! [`Turn`] is one bot's tick. It holds what the bot knows ([`Mind`]), what its body is doing
//! ([`Me`]), what everybody's body is doing (`bodies`), the doors as they stand, and the
//! [`World`] that answers a ray or a path. [`Turn::hide`] and [`Turn::seek`] write the command
//! into [`Order`]. Nothing here knows the engine.
//!
//! A bot knows of a person only through its own eyes and ears and the beacon: no function here
//! may read another body's place except behind `nearest_seen` or a sound.

mod doorways;
mod hide;
mod seek;
mod walk;

use gs_sim_brain::aim::{Aim, AimProfile, View};
use gs_sim_brain::num::Stream;
use gs_sim_doors::state::{Body as DoorBody, Door};
use gs_sim_math::{Vec3, maxf, minf};
use gs_sim_seek::body::{Body, BodyRules};
use gs_sim_seek::places::{Search, Spot};
use gs_sim_seek::walk::Rules as WalkRules;

pub(crate) const NEVER: f64 = f64::NEG_INFINITY;
pub(crate) const UP: Vec3 = Vec3::new(0.0, 1.0, 0.0);

/// A person's shape, as `HsPlayer` has it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub eye: f64,
    pub radius: f64,
    pub height: f64,
    pub step: f64,
}

/// The bot profile's numbers this brain reads.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Profile {
    pub sight: f64,
    pub fov: f64,
    pub memory: f64,
    pub aggression: f64,
    pub map_knowledge: f64,
    pub reaction: f64,
    pub react_jitter: f64,
    pub notice: f64,
    pub aim_error: f64,
    pub aim: AimProfile,
}

/// What is the same for every bot in a tick.
#[derive(Clone, Debug)]
pub struct Scene {
    pub now: f64,
    pub dt: f64,
    pub tick: i64,
    /// 1 while the hiders hide, 2 while they are sought.
    pub phase: i64,
    pub seconds_left: f64,
    /// The share of a full step a seeker walks at while it searches.
    pub search_pace: f64,
    pub shape: Shape,
    pub profile: Profile,
    /// Whether the survey under `spots` is of the mesh the bots walk now.
    pub surveyed: bool,
    /// Whether the map was annotated: without it there is no tour.
    pub annotated: bool,
    pub spots: Vec<Spot>,
    pub sweep: Vec<Spot>,
    /// `spots` with what this round's seekers start in sight of taken off, in the same order;
    /// empty when it is not to be used.
    pub pool: Vec<Spot>,
    pub chokepoints: Vec<Vec3>,
    /// The seekers' first starts, the hiders' spawns.
    pub seeker_starts: Vec<Vec3>,
    pub hider_spawns: Vec<Vec3>,
    /// The feet of the mesh's jump links.
    pub jump_feet: Vec<Vec3>,
}

/// What the brain asks of the world. `los` is the sight ray, `corner` the walking ray (which
/// passes the doors), `head` the walking ray for a ceiling.
pub trait World {
    fn los(&mut self, a: Vec3, b: Vec3) -> bool;
    fn corner(&mut self, a: Vec3, b: Vec3) -> bool;
    fn head(&mut self, a: Vec3, b: Vec3) -> bool;
    fn nav_ready(&self) -> bool;
    fn path(&mut self, from: Vec3, to: Vec3) -> Vec<Vec3>;
    /// `at` itself when the mesh is not ready.
    fn closest(&mut self, at: Vec3) -> Vec3;
    fn joined(&mut self, a: Vec3, b: Vec3) -> bool;
    fn random_point(&mut self, stream: &mut Stream) -> Vec3;
    /// The door in reach of an aim; `None` for the game's own reach.
    fn door_for(&mut self, eye: Vec3, aim: Vec3, reach: Option<f64>) -> Option<usize>;
    /// How full this hider's taunt meter is.
    fn meter(&mut self, body: usize) -> f64;
    /// This hider taunts, once the brain is done.
    fn taunt(&mut self, body: usize);
    /// Puts a hider at a hiders' spawn; its feet and eye there.
    fn place(&mut self, body: usize, spawn: usize) -> (Vec3, Vec3);

    /// `GSBotNav.path_length`: infinite when the way does not get there.
    fn path_length(&mut self, from: Vec3, to: Vec3) -> f64 {
        let way = self.path(from, to);
        if way.len() < 2 || dist(way[way.len() - 1], self.closest(to)) > 0.6 {
            return f64::INFINITY;
        }
        way.windows(2).map(|w| dist(w[0], w[1])).sum()
    }
}

/// What a hider is about.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    None,
    Going,
    Hidden,
    Fleeing,
}

impl Mode {
    /// The name the tools and suites read.
    pub fn name(self) -> &'static str {
        match self {
            Self::None => "",
            Self::Going => "going",
            Self::Hidden => "hidden",
            Self::Fleeing => "fleeing",
        }
    }
}

/// The place a hider holds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Held {
    pub at: Vec3,
    pub exposure: f64,
    /// Its row in the survey, unless it is only a way to run.
    pub index: Option<usize>,
}

/// Where a seeker is going.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Goal {
    pub at: Vec3,
    pub since: Option<f64>,
    pub picked_at: f64,
    /// The place of its search this is, which it crosses off on getting there.
    pub place: Option<usize>,
}

/// A door being shut behind.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shut {
    pub index: usize,
    pub until: f64,
    /// Whether it counts as a door shut behind a hider.
    pub count: bool,
}

/// A door being used from a spot clear of its swing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Opening {
    pub index: usize,
    pub at: Vec3,
    pub until: f64,
    pub open: bool,
    pub pressing: Option<f64>,
}

/// What one bot remembers.
#[derive(Clone, Debug)]
pub struct Mind {
    pub who: String,
    pub aim: Aim,
    pub stream: Stream,
    pub aim_target: i64,
    pub react_at: f64,
    pub engaged_at: f64,
    pub aim_seen_at: f64,

    pub mode: Mode,
    pub why: String,
    pub spot: Option<Held>,
    pub came_from: Option<Vec3>,
    pub threat: Option<Vec3>,
    pub threat_at: f64,
    pub moved_at: f64,
    pub heard_from: Option<Vec3>,
    pub retries: i64,
    pub retry_at: f64,
    pub sprint: bool,
    pub crouch: bool,

    pub search: Option<Search>,
    pub tour: Vec<Vec3>,
    pub place: Option<Goal>,
    pub chasing: bool,
    pub last_seen: Vec3,
    pub last_seen_at: f64,
    pub chase_off_until: f64,

    pub goal: Option<Vec3>,
    pub path: Vec<Vec3>,
    pub corner: usize,
    pub path_at: f64,
    pub walk_dir: Vec3,
    pub mark: Vec3,
    pub mark_at: f64,
    pub stuck_at: Option<Vec3>,
    pub stuck_count: i64,
    pub sidestep_until: f64,
    pub side: f64,
    pub shunned: Option<Vec3>,
    pub shunned_until: f64,
    pub linger_at: Option<Vec3>,
    pub linger_since: Option<f64>,
    pub linger_acted: Option<f64>,
    pub linger_gave: Option<f64>,
    pub linger_gave_at: f64,
    pub avoid: Vec<(Vec3, f64)>,

    pub detour: Vec<Vec3>,
    pub detour_door: Option<usize>,
    pub detour_at: f64,
    pub detour_until: f64,
    pub detour_pose: f64,
    pub detour_check: f64,
    pub shut: Option<Shut>,
    pub shut_failed: Option<(usize, f64)>,
    pub opening: Option<Opening>,
    pub open_check: f64,
    pub door_through: Option<usize>,
    pub door_side: Vec3,
}

impl Mind {
    /// A bot's first tick, at `at`. `key` and `aim_key` start its two random streams.
    pub fn new(who: String, at: Vec3, now: f64, key: i64, aim_key: i64) -> Self {
        Self {
            who,
            aim: Aim::new(aim_key),
            stream: Stream::new(key, 0),
            aim_target: -1,
            react_at: f64::INFINITY,
            engaged_at: NEVER,
            aim_seen_at: NEVER,
            mode: Mode::None,
            why: String::new(),
            spot: None,
            came_from: None,
            threat: None,
            threat_at: NEVER,
            moved_at: NEVER,
            heard_from: None,
            retries: 0,
            retry_at: NEVER,
            sprint: false,
            crouch: false,
            search: None,
            tour: Vec::new(),
            place: None,
            chasing: false,
            last_seen: Vec3::ZERO,
            last_seen_at: NEVER,
            chase_off_until: NEVER,
            goal: None,
            path: Vec::new(),
            corner: 0,
            path_at: NEVER,
            walk_dir: Vec3::ZERO,
            mark: at,
            mark_at: now,
            stuck_at: None,
            stuck_count: 0,
            sidestep_until: NEVER,
            side: 1.0,
            shunned: None,
            shunned_until: NEVER,
            linger_at: None,
            linger_since: None,
            linger_acted: None,
            linger_gave: None,
            linger_gave_at: NEVER,
            avoid: Vec::new(),
            detour: Vec::new(),
            detour_door: None,
            detour_at: NEVER,
            detour_until: NEVER,
            detour_pose: 0.0,
            detour_check: NEVER,
            shut: None,
            shut_failed: None,
            opening: None,
            open_check: NEVER,
            door_through: None,
            door_side: Vec3::ZERO,
        }
    }

    /// `GSBotAim.engage`: a target in sight, new or resumed.
    fn engage(&mut self, id: i64, view: View, eye: Vec3, point: Vec3, now: f64, p: &Profile) {
        if id == self.aim_target && now - self.aim_seen_at <= 0.25 {
            self.aim_seen_at = now;
            return;
        }
        let resumed = id == self.aim_target && now - self.aim_seen_at <= minf(p.memory, 1.5);
        let to = point - eye;
        let off = if f64::from(to.length()) > 0.01 {
            let ahead = gs_sim_brain::aim::direction(view.yaw, view.pitch);
            gs_sim_math::rad_to_deg(f64::from(ahead.angle_to(to)))
        } else {
            0.0
        };
        self.aim_target = id;
        self.aim_seen_at = now;
        self.react_at = self.aim.engage(
            resumed,
            now,
            off,
            p.reaction,
            p.react_jitter,
            p.notice,
            p.aim_error,
        );
        if !resumed {
            self.engaged_at = now;
        }
    }

    /// `GSBotAim.release`: the target is out of sight; it may be resumed.
    fn release(&mut self) {
        self.aim.release();
    }
}

/// One bot's body this tick.
#[derive(Clone, Copy, Debug)]
pub struct Me {
    /// Its row in `bodies`.
    pub body: usize,
    pub at: Vec3,
    pub eye: Vec3,
    /// Where its view points now, before this tick's command.
    pub aim: Vec3,
    pub velocity: Vec3,
    pub grounded: bool,
    /// In the air by the controller's own mode (not a ladder, not water).
    pub airborne: bool,
    /// Held still by the game: a new seeker's freeze.
    pub held: bool,
    pub max_speed: f64,
    pub crouch_scale: f64,
    /// How tall it stands now.
    pub hull: f64,
    /// Which spawn it looks at first when its own is sealed off.
    pub spawn_pick: usize,
    /// The nearest sound it can hear this tick, and how loud.
    pub heard: Option<(Vec3, f64)>,
    /// Where somebody was caught in earshot.
    pub caught_at: Option<Vec3>,
    /// The doorway it stands in.
    pub door: Option<usize>,
}

/// A bot's command.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Order {
    pub yaw: f64,
    pub pitch: f64,
    /// Right and forward.
    pub walk: (f32, f32),
    pub jump: bool,
    pub crouch: bool,
    pub sprint: bool,
    pub use_now: bool,
}

/// The run's own numbers, which the suites read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tally {
    pub doors_shut: i64,
    pub longest_stuck: f64,
    pub longest_at: Vec3,
    pub longest_who: String,
}

/// One bot's tick.
pub struct Turn<'a> {
    pub scene: &'a Scene,
    pub doors: &'a [Door],
    pub door_body: DoorBody,
    pub bodies: &'a mut [Body],
    /// Entity ids of `bodies`.
    pub ids: &'a [i64],
    /// Every bot's mind; this one's own row is empty while it is thinking.
    pub others: &'a [Option<Mind>],
    pub me: Me,
    pub mind: &'a mut Mind,
    pub order: &'a mut Order,
    /// The aim's own view: the command clamps its pitch, this does not.
    pub view: View,
    pub tally: &'a mut Tally,
    pub world: &'a mut dyn World,
}

impl Turn<'_> {
    pub(crate) fn sight_rules(&self) -> BodyRules {
        BodyRules::default()
    }

    pub(crate) fn walk_rules(&self) -> WalkRules {
        WalkRules {
            radius: self.scene.shape.radius,
            step: self.scene.shape.step,
            corner_close: 0.15,
            level: 0.9,
        }
    }

    /// Where the other hiders are going or hiding.
    pub(crate) fn taken(&self) -> Vec<Vec3> {
        self.others
            .iter()
            .flatten()
            .filter_map(|m| m.spot.map(|s| s.at))
            .collect()
    }

    /// Where the other seekers are going.
    pub(crate) fn claimed(&self) -> Vec<Vec3> {
        self.others
            .iter()
            .flatten()
            .filter_map(|m| m.place.map(|p| p.at))
            .collect()
    }

    /// Turns the view at a point, no further up or down than a walker looks.
    pub fn look(&mut self, point: Vec3) {
        let p = self.scene.profile.aim;
        self.mind.aim.look(
            &mut self.view,
            self.me.eye,
            point,
            self.scene.dt,
            p.prediction,
            p.turn_smooth,
            p.turn_rate,
        );
        self.order.yaw = self.view.yaw;
        self.order.pitch = gs_sim_math::clampf(self.view.pitch, -60.0, 60.0);
    }

    /// Walks a way at full step, whatever the view does.
    pub fn walk(&mut self, dir: Vec3) {
        let flat = flat(dir);
        self.order.walk = if len(flat) < 0.01 {
            (0.0, 0.0)
        } else {
            gs_sim_seek::legs::walk(flat, self.order.yaw)
        };
    }

    /// Whether a floor point can be stood on where it was asked for: the mesh is there, within
    /// `slack` flat and a step up or down.
    pub(crate) fn floor_at(&mut self, point: Vec3, slack: f64) -> Option<Vec3> {
        let floor = self.world.closest(point);
        let off = len(flat(floor - point));
        let rise = (f64::from(floor.y) - f64::from(self.me.at.y)).abs();
        (off <= slack && rise <= self.scene.shape.step + 0.1).then_some(floor)
    }

    /// The yardstick bot: walks to the far corner of the map and never thinks.
    pub fn legacy(&mut self, low: Vec3, high: Vec3) {
        let at = self.me.at;
        let half = (high - low).scale(0.5);
        let middle = low + half;
        let near = f64::from(at.x) + f64::from(at.z) < f64::from(middle.x) + f64::from(middle.z);
        let far = if near {
            Vec3::new(high.x, low.y, high.z)
        } else {
            low
        };
        let dir = flat(far - at);
        if len(dir) < 1.0 {
            return;
        }
        self.look(Vec3::new(far.x, self.me.eye.y, far.z));
        self.walk(dir);
        self.limit(self.scene.search_pace);
    }

    /// `Vector2.limit_length` on the step.
    pub(crate) fn limit(&mut self, pace: f64) {
        let v = gs_sim_brain::num::Vec2::new(self.order.walk.0, self.order.walk.1);
        let v = v.limit_length(pace);
        self.order.walk = (v.x, v.y);
    }
}

pub(crate) fn dist(a: Vec3, b: Vec3) -> f64 {
    f64::from(a.distance_to(b))
}

pub(crate) fn len(v: Vec3) -> f64 {
    f64::from(v.length())
}

pub(crate) fn flat(v: Vec3) -> Vec3 {
    Vec3::new(v.x, 0.0, v.z)
}

pub(crate) fn rise(y: f64) -> Vec3 {
    Vec3::new(0.0, y as f32, 0.0)
}

/// `Vector3.rotated(Vector3.UP, deg_to_rad(degrees))`.
pub(crate) fn turned(v: Vec3, degrees: f64) -> Vec3 {
    let angle = gs_sim_brain::num::deg_to_rad(degrees) as f32;
    gs_sim_math::Xform::from_axis_angle(UP, angle).basis_xform(v)
}

pub(crate) fn at_least(a: f64, b: f64) -> f64 {
    maxf(a, b)
}
