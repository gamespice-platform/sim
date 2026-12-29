//! What a figure decides each step before it is posed: its movement state, the stance and hold
//! blends, the clip and its rate, and where its legs point.
//!
//! The twin of gs-player-char's `GSHumanoidFigure._step_state` and `_clip_for` with what they call:
//! `GSAnimationLocomotion.advance`, `_ease_stance`, `_end_action_if_moved`, `_gun_at_wall`,
//! `_sprint_clip_for` and `GSHumanoidLegs.update`. Order and precision are the script's: vectors in
//! `f32` as the engine's, floats in `f64` as GDScript's. The carry's and arms' own easing, which
//! read what this decides, stay with the caller. Drawing only.

use gs_sim_math::{Vec3, Xform, clampf, determinant, maxf, minf};

use crate::UP;
use crate::secondary::{move_toward, scaled, wrap_pi};

/// The movement states, numbered as the script's `GSHumanoidNativeMind.STATES`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum State {
    #[default]
    Idle,
    Walk,
    Run,
    CrouchIdle,
    CrouchWalk,
    Jump,
    Fall,
    Land,
    Climb,
    Swim,
    Dead,
}

/// What a figure plays, numbered as the script's `GSHumanoidNativeMind.CLIPS`; the last three name a
/// clip only the script knows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(i8)]
pub enum Clip {
    #[default]
    Idle,
    IdleGun,
    Walk,
    WalkGun,
    Run,
    RunGun,
    Crouch,
    CrouchWalk,
    Jump,
    Fall,
    Land,
    Death,
    Crawl,
    Sit,
    Drive,
    Climb,
    Swim,
    Sprint,
    Slide,
    ZombieIdle,
    ZombieWalk,
    AirTuck,
    /// The full-body action's clip.
    Action = -1,
    /// The rig's own propped clip.
    Propped = -2,
    /// The rig's own crawl clip.
    OwnCrawl = -3,
}

/// What the hands hold (`GSHumanoidFigure.Hold`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Hold {
    #[default]
    None,
    Gun,
    Melee,
}

/// Numbers that change when a game sets them.
#[derive(Clone, Copy, Debug)]
pub struct Tune {
    pub height: f64,
    pub sprint_speed: f64,
    pub run_clip_max_speed: f64,
    pub wall_reach: f64,
    /// The physics layers a wall probe hits; 0 looks for none.
    pub floor_mask: i64,
    pub run_speed: f64,
    pub run_exit_speed: f64,
    pub move_speed: f64,
    pub move_exit_speed: f64,
    pub air_grace: f64,
    pub jump_speed: f64,
    pub land_time: f64,
    pub land_threshold: f64,
    pub land_stride_speed: f64,
}

impl Default for Tune {
    fn default() -> Self {
        Self {
            height: 1.8,
            sprint_speed: 0.0,
            run_clip_max_speed: 0.0,
            wall_reach: 0.0,
            floor_mask: 0,
            run_speed: 4.0,
            run_exit_speed: 3.4,
            move_speed: 0.2,
            move_exit_speed: 0.1,
            air_grace: 0.08,
            jump_speed: 0.5,
            land_time: 0.15,
            land_threshold: 3.0,
            land_stride_speed: 0.0,
        }
    }
}

/// How a figure starts, stops and changes gait; all 0 (off) is the script's own rule, by speed alone.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Gait {
    /// Leaving a stand with at least this acceleration (m/s2) goes straight into the run, or the sprint while the game
    /// says so, not through a few frames of walk.
    pub start_accel: f64,
    /// While the body slows by more than this (m/s2) a sprint stays one until the run's exit speed, so a stop does not
    /// flash the run between the sprint and the walk. The walk still takes the last steps: it always has a foot down,
    /// and a run or sprint held to the stop freezes with both feet in the air.
    pub brake: f64,
    /// Below this speed (m/s) the game's `sprinting` alone is not drawn as a sprint.
    pub sprint_min: f64,
}

/// The figure's own switches, which change when a game sets them.
#[derive(Clone, Copy, Debug, Default)]
#[allow(clippy::struct_excessive_bools)]
pub struct Flags {
    pub hold: Hold,
    pub downed: bool,
    pub propped: bool,
    pub seated: bool,
    pub driving: bool,
    pub sprinting: bool,
    pub zombie_gait: bool,
    /// An overlay plays, it is one that loops, an action is named, a full-body one plays.
    pub overlay: bool,
    pub overlay_loop: bool,
    pub action: bool,
    pub action_full: bool,
    /// The gun is on the back for an emote: the hands neither carry nor hold it.
    pub slung: bool,
    /// The clip playing now is the sprint.
    pub on_sprint: bool,
    /// The figure has an animation player, and that has these clips.
    pub anim: bool,
    pub has_drive: bool,
    pub has_slide: bool,
    pub has_zombie_idle: bool,
    pub has_zombie_walk: bool,
    pub has_sprint: bool,
    /// The script leaves the clips of a body off the floor to this side ([`Mind::air_clip`]), and has the tucked one.
    pub air: bool,
    pub has_air_tuck: bool,
    /// The rig names its own propped and crawl clips.
    pub own_propped: bool,
    pub own_crawl: bool,
}

/// What the game reported of the player's movement, with the script's defaults for what it left out.
#[derive(Clone, Copy, Debug)]
#[allow(clippy::struct_excessive_bools)]
pub struct Motion {
    pub alive: bool,
    pub on_floor: bool,
    pub speed: f64,
    pub vertical: f64,
    pub crouched: bool,
    pub swimming: bool,
    pub climbing: bool,
    pub sliding: bool,
    pub crouch: Option<f64>,
    pub wall_running: bool,
    /// The game sent the wall it runs on, and that is an empty plane: it found none.
    pub no_wall: bool,
    pub has_sprinting: bool,
    pub velocity: Vec3,
}

impl Default for Motion {
    fn default() -> Self {
        Self {
            alive: true,
            on_floor: true,
            speed: 0.0,
            vertical: 0.0,
            crouched: false,
            swimming: false,
            climbing: false,
            sliding: false,
            crouch: None,
            wall_running: false,
            no_wall: false,
            has_sprinting: false,
            velocity: Vec3::new(0.0, 0.0, 0.0),
        }
    }
}

/// What only this step knows.
#[derive(Clone, Copy, Debug)]
#[allow(clippy::struct_excessive_bools)]
pub struct Now {
    /// The figure's global transform, or its own outside the tree.
    pub at: Xform,
    pub in_tree: bool,
    pub delta: f64,
    pub speed: f64,
    /// The support hand has a point to hold.
    pub grip: bool,
    /// The game named a carry style and it takes two hands.
    pub two_handed: bool,
    /// The wall run is still eased in.
    pub on_wall: bool,
}

/// What a step decided that is not kept.
#[derive(Clone, Copy, Debug, Default)]
#[allow(clippy::struct_excessive_bools)]
pub struct Out {
    /// The action ended because the body moved: the script lets go of it.
    pub stop: bool,
    /// The gun is carried in the hands.
    pub carrying: bool,
    pub pumping: bool,
    pub standing: bool,
    pub clip: Clip,
    pub rate: f64,
}

/// How long feet on the floor may last and still be the touch between two hops, in seconds.
const HOP_TOUCH: f64 = 0.05;
const SPRINT_SECONDS: f64 = 0.2;
/// Over how long the change of speed is evened out, and the longest a start may take to reach its gait, in seconds.
const ACCEL_SECONDS: f64 = 0.05;
const START_SECONDS: f64 = 0.3;
/// How far below [`Gait::sprint_min`] a sprint is let go.
const SPRINT_MIN_EXIT: f64 = 0.4;
const CLIMB_SECONDS: f64 = 0.3;
const SUPPORT_SECONDS: f64 = 0.15;
const STANCE_SECONDS: f64 = 0.25;
const WALL_EVERY: f64 = 0.12;
const WALL_HEIGHTS: [f64; 2] = [1.25, 0.85];
const WALL_YAWS: [f64; 2] = [0.45, -0.45];
const BODY: f64 = 1.8;

const MAX_TWIST: f64 = 80.0 * (std::f64::consts::PI / 180.0);
const BACK_ENTER: f64 = 105.0 * (std::f64::consts::PI / 180.0);
const BACK_EXIT: f64 = 75.0 * (std::f64::consts::PI / 180.0);
const MOVING: f64 = 0.4;
const TURN_RATE: f64 = 9.0;
const TURN_ACCEL: f64 = 220.0;

/// The script's `1.0 if on else 0.0`.
fn one(on: bool) -> f64 {
    if on { 1.0 } else { 0.0 }
}

/// One figure's movement state, blends and leg heading, kept between steps.
#[derive(Clone, Debug, Default)]
#[allow(clippy::struct_excessive_bools)]
pub struct Mind {
    pub tune: Tune,
    pub gait: Gait,
    /// How fast the standing and crouched idle clips play; 0 is the script's own, once a second.
    pub idle_rate: f64,
    pub flags: Flags,
    pub state: State,
    pub crouch_amount: f64,
    pub fold: f64,
    pub sprint: f64,
    pub climb: f64,
    pub support_weight: f64,
    pub sprint_clip: bool,
    pub twist: f64,
    pub backward: bool,
    pub along_speed: f64,
    twist_rate: f64,
    blends_seeded: bool,
    support_seeded: bool,
    wall_wait: f64,
    wall_hit: bool,
    air_time: f64,
    air_vertical: f64,
    was_on_floor: bool,
    land_left: f64,
    touch: f64,
    /// The last step's speed, none after a `resume`, and how fast it changes (m/s2), evened out.
    last_speed: Option<f64>,
    accel: f64,
    /// Seconds since the body last stood still, and what is left of the start it is in.
    moving_for: f64,
    start_left: f64,
    /// The game's `sprinting` counts, at this speed.
    sprinting: bool,
}

impl Mind {
    /// A figure standing on the floor.
    pub fn new() -> Self {
        Self {
            was_on_floor: true,
            ..Self::default()
        }
    }

    /// Takes the next step's blends as they are, not eased (`resume`).
    pub fn resume(&mut self) {
        self.blends_seeded = false;
        self.support_seeded = false;
        self.last_speed = None;
        self.accel = 0.0;
        self.start_left = 0.0;
    }

    /// Forgets the movement state (`GSAnimationLocomotion.forget_state`).
    pub fn forget(&mut self) {
        self.state = State::Idle;
        self.air_time = 0.0;
        self.was_on_floor = true;
        self.land_left = 0.0;
        self.touch = 0.0;
    }

    /// Only the movement state after `delta` more seconds, for a body drawn some other way; see `advance`.
    pub fn walk(&mut self, m: &Motion, delta: f64, speed: f64, hops: bool) -> State {
        self.advance(m, delta, speed, hops);
        self.state
    }

    /// How long the feet have been off the floor, in seconds.
    pub fn air_time(&self) -> f64 {
        self.air_time
    }

    /// One step. `blocked` is asked whether the straight line between two world points hits a wall,
    /// or gives `None` when there is no world to ask; only when a probe is due.
    pub fn step(
        &mut self,
        m: &Motion,
        now: &Now,
        blocked: impl FnMut(Vec3, Vec3) -> Option<bool>,
    ) -> Out {
        let (delta, speed) = (now.delta, now.speed);
        self.feel(delta, speed);
        self.advance(m, delta, speed, true);
        if self.gait.sprint_min > 0.0
            && matches!(
                self.state,
                State::Idle | State::Walk | State::CrouchIdle | State::CrouchWalk
            )
        {
            self.sprint_clip = false;
        }
        self.ease_stance(m, delta);
        let stop = self.end_action();
        let f = self.flags;
        let gun = f.hold == Hold::Gun && !(f.slung && f.action);
        let carry_sprint = if m.has_sprinting {
            self.sprinting
        } else {
            self.state == State::Run
        };
        let port = carry_sprint || self.gun_at_wall(now, blocked);
        let sprint_to = one(port && gun && !f.downed);
        self.sprint = move_toward(self.sprint, sprint_to, delta / SPRINT_SECONDS);
        let standing = !(f.downed || f.seated || f.driving)
            && !self.flags.action_full
            && self.state != State::Dead;
        let climb_to = one(self.state == State::Climb && gun && !f.downed);
        self.climb = move_toward(self.climb, climb_to, delta / CLIMB_SECONDS);
        let support_to = one(now.grip && gun && !f.downed);
        self.support_weight = move_toward(self.support_weight, support_to, delta / SUPPORT_SECONDS);
        if !self.blends_seeded {
            self.blends_seeded = true;
            self.sprint = sprint_to;
            self.climb = climb_to;
            self.ease_stance(m, f64::INFINITY);
        }
        if !self.support_seeded && gun && !f.downed && (support_to > 0.0 || now.two_handed) {
            self.support_seeded = support_to > 0.0;
            self.support_weight = 1.0;
        }
        let pumping = ((carry_sprint && m.has_sprinting)
            || (f.hold == Hold::Melee && self.state == State::Run))
            && f.hold != Hold::Gun
            && standing
            && !f.overlay
            && (matches!(self.state, State::Run | State::Walk) || now.on_wall);
        let mut out = Out {
            stop,
            carrying: gun && standing && self.state != State::Swim,
            pumping,
            standing,
            ..Out::default()
        };
        if f.anim {
            self.head_legs(&now.at, m.velocity, delta);
            (out.clip, out.rate) = self.clip_for(m, speed);
            if self.flags.air {
                (out.clip, out.rate) = self.air_clip(m, out.clip, out.rate);
            }
        }
        out
    }

    /// How the speed is changing, and whether the game's sprint is fast enough to be one ([`Gait`]).
    fn feel(&mut self, delta: f64, speed: f64) {
        let last = self.last_speed.unwrap_or(speed);
        self.last_speed = Some(speed);
        if delta > 0.0 {
            let ease = 1.0 - (-delta / ACCEL_SECONDS).exp();
            self.accel += ((speed - last) / delta - self.accel) * ease;
        }
        self.moving_for = if speed > self.tune.move_exit_speed {
            self.moving_for + delta
        } else {
            0.0
        };
        self.start_left = if self.accel < 0.0 || speed >= self.tune.run_speed {
            0.0
        } else {
            maxf(self.start_left - delta, 0.0)
        };
        let least = self.gait.sprint_min;
        let from = least - if self.sprinting { SPRINT_MIN_EXIT } else { 0.0 };
        self.sprinting =
            self.flags.sprinting && (least <= 0.0 || speed >= from || self.start_left > 0.0);
    }

    /// The body slows hard enough to keep its sprint ([`Gait::brake`]).
    fn braking(&self) -> bool {
        self.gait.brake > 0.0 && self.accel < -self.gait.brake
    }

    /// Whether leaving a stand now is the start of a run ([`Gait::start_accel`]).
    fn starts_running(&self, speed: f64) -> bool {
        self.gait.start_accel > 0.0
            && self.state == State::Idle
            && self.moving_for > 0.0
            && speed >= self.gait.start_accel * self.moving_for
    }

    /// Whether this is still the touch between two hops, in which the air state is held: the run
    /// clip showed once a hop.
    fn hop_touch(&mut self, m: &Motion, delta: f64, speed: f64) -> bool {
        let airborne = matches!(self.state, State::Jump | State::Fall);
        // Air with no rise or fall in it was not a hop (a wall run's end).
        let hopped = self.air_vertical != 0.0;
        let touching = airborne && hopped && m.on_floor && !m.swimming && !m.climbing;
        self.touch = if touching && speed > self.tune.move_speed {
            self.touch + delta
        } else {
            0.0
        };
        self.touch > 0.0 && self.touch < HOP_TOUCH
    }

    /// The movement state after `delta` more seconds; with `hops` the air state is held over the touch between two.
    fn advance(&mut self, m: &Motion, delta: f64, speed: f64, hops: bool) {
        let t = self.tune;
        if !m.alive {
            self.state = State::Dead;
            return;
        }
        let speed = if speed.is_nan() { m.speed } else { speed };
        if hops && self.hop_touch(m, delta, speed) {
            return;
        }
        if m.swimming || m.climbing {
            self.state = if m.swimming {
                State::Swim
            } else {
                State::Climb
            };
            self.air_time = 0.0;
            return;
        }
        if m.on_floor {
            if !self.was_on_floor
                && minf(m.vertical, self.air_vertical) < -t.land_threshold
                && t.land_time > 0.0
            {
                self.land_left = t.land_time;
            }
            self.air_time = 0.0;
            self.air_vertical = 0.0;
        } else {
            self.air_time += delta;
            self.air_vertical = m.vertical;
        }
        self.was_on_floor = m.on_floor;
        if self.land_left > 0.0 {
            self.land_left -= delta;
            if self.land_left > 0.0
                && t.land_stride_speed > 0.0
                && m.on_floor
                && speed >= t.land_stride_speed
            {
                self.land_left = 0.0;
            }
            if self.land_left > 0.0 {
                self.state = State::Land;
                return;
            }
        }
        if !m.on_floor {
            if self.air_time >= t.air_grace {
                self.state = if m.vertical > t.jump_speed {
                    State::Jump
                } else {
                    State::Fall
                };
            }
            return;
        }
        if self.starts_running(speed) {
            self.start_left = START_SECONDS;
            self.sprinting = self.flags.sprinting;
        }
        let kept = self.start_left > 0.0;
        let gait = matches!(self.state, State::Walk | State::Run | State::CrouchWalk);
        let moving = speed
            > if gait {
                t.move_exit_speed
            } else {
                t.move_speed
            };
        self.state = if m.crouched {
            if moving {
                State::CrouchWalk
            } else {
                State::CrouchIdle
            }
        } else if !moving {
            State::Idle
        } else if kept
            || speed
                > if self.state == State::Run {
                    t.run_exit_speed
                } else {
                    t.run_speed
                }
        {
            State::Run
        } else {
            State::Walk
        };
    }

    fn ease_stance(&mut self, m: &Motion, delta: f64) {
        let to = m
            .crouch
            .map_or_else(|| one(m.sliding || m.crouched), |c| clampf(c, 0.0, 1.0));
        self.crouch_amount = move_toward(self.crouch_amount, to, delta / STANCE_SECONDS);
        let fold = if m.sliding {
            -0.2
        } else {
            maxf(to, if self.flags.on_sprint { 0.4 } else { 0.0 })
        };
        self.fold = move_toward(self.fold, fold, delta / STANCE_SECONDS);
    }

    /// Whether the body's movement ends the action or looping overlay playing.
    fn end_action(&mut self) -> bool {
        let f = &mut self.flags;
        if !f.action && !f.overlay_loop {
            return false;
        }
        let still = matches!(self.state, State::Idle | State::CrouchIdle);
        let moved = f.downed
            || matches!(
                self.state,
                State::Dead | State::Swim | State::Climb | State::Jump | State::Fall | State::Run
            );
        let stop = if f.action_full && !still {
            true
        } else {
            f.overlay_loop && moved
        };
        if stop {
            f.action_full = false;
            f.action = false;
        }
        stop
    }

    /// Whether a wall is so near that the gun is held up (`_gun_at_wall`).
    fn gun_at_wall(
        &mut self,
        now: &Now,
        mut blocked: impl FnMut(Vec3, Vec3) -> Option<bool>,
    ) -> bool {
        let t = &self.tune;
        if t.wall_reach <= 0.0
            || self.flags.hold != Hold::Gun
            || !now.in_tree
            || self.flags.downed
            || t.floor_mask == 0
        {
            self.wall_hit = false;
            return false;
        }
        self.wall_wait -= now.delta;
        if self.wall_wait > 0.0 {
            return self.wall_hit;
        }
        self.wall_wait = WALL_EVERY;
        let size = t.height / BODY;
        let r = &now.at.rows;
        let back = -Vec3::new(r[0].z, r[1].z, r[2].z);
        let ahead = (back - scaled(UP, back.dot(UP)))
            .normalized()
            .scale(t.wall_reach)
            .scale(size);
        let from = |h: f64| now.at.origin + Vec3::new(0.0, (h * size) as f32, 0.0);
        for h in WALL_HEIGHTS {
            match blocked(from(h), from(h) + ahead) {
                None => return false,
                Some(true) => {
                    self.wall_hit = true;
                    return true;
                }
                Some(false) => {}
            }
        }
        let chest = from(WALL_HEIGHTS[0]);
        self.wall_hit = WALL_YAWS.iter().any(|&yaw| {
            let turned = Xform::from_axis_angle(UP, yaw as f32).basis_xform(ahead);
            blocked(chest, chest + turned) == Some(true)
        });
        self.wall_hit
    }

    /// Where the legs point under the body (`GSHumanoidLegs.update`).
    fn head_legs(&mut self, at: &Xform, velocity: Vec3, dt: f64) {
        let det = f64::from(determinant(&at.rows));
        let local = if det.abs() < 1e-5 {
            Vec3::default()
        } else {
            at.affine_inverse().basis_xform(velocity)
        };
        let speed = f64::from((local.x * local.x + local.z * local.z).sqrt());
        let mut want = 0.0;
        self.along_speed = speed;
        if speed >= MOVING {
            let angle = f64::from(-local.x).atan2(f64::from(-local.z));
            self.backward = angle.abs() > if self.backward { BACK_EXIT } else { BACK_ENTER };
            let legs = if self.backward {
                wrap_pi(angle - std::f64::consts::PI)
            } else {
                angle
            };
            want = clampf(legs, -MAX_TWIST, MAX_TWIST);
            self.along_speed = speed * maxf((legs - want).cos(), 0.0);
        } else {
            self.backward = false;
        }
        let step = maxf(dt, 0.0);
        let gap = want - self.twist;
        let cap = minf(TURN_RATE, (2.0 * TURN_ACCEL * gap.abs()).sqrt());
        let sign = if gap == 0.0 { 0.0 } else { gap.signum() };
        self.twist_rate = move_toward(self.twist_rate, sign * cap, TURN_ACCEL * step);
        let moved = self.twist_rate * step;
        if moved.abs() >= gap.abs() {
            self.twist = want;
            self.twist_rate = 0.0;
        } else {
            self.twist += moved;
        }
    }

    /// The clip and rate of a body off the floor, from what [`Self::clip_for`] chose: a wall run whose game found no
    /// wall falls, and a crouched body tucks (`GSHumanoidFigure._tuck_in_air`).
    fn air_clip(&self, m: &Motion, clip: Clip, rate: f64) -> (Clip, f64) {
        let mut chosen = (clip, rate);
        let stride = matches!(
            clip,
            Clip::Walk | Clip::WalkGun | Clip::Run | Clip::RunGun | Clip::CrouchWalk | Clip::Sprint
        );
        if stride && m.wall_running && m.no_wall {
            chosen = match self.state {
                State::Jump => (Clip::Jump, 1.0),
                State::Fall => (Clip::Fall, 1.0),
                State::Land => (Clip::Land, 1.4),
                _ => chosen,
            };
        }
        if m.crouched && matches!(chosen.0, Clip::Jump | Clip::Fall | Clip::Land) {
            let tuck = self.flags.has_air_tuck;
            return (if tuck { Clip::AirTuck } else { Clip::Crouch }, 1.0);
        }
        chosen
    }

    /// The rate of an idle clip.
    fn idle_pace(&self) -> f64 {
        if self.idle_rate > 0.0 {
            self.idle_rate
        } else {
            1.0
        }
    }

    /// The clip for the state and its rate (`_clip_for`).
    fn clip_for(&mut self, m: &Motion, speed: f64) -> (Clip, f64) {
        let f = self.flags;
        let gun = f.hold == Hold::Gun;
        let or_gun = |with: Clip, without: Clip| if gun { with } else { without };
        let run = (
            or_gun(Clip::RunGun, Clip::Run),
            clampf(speed / 5.0, 0.7, 1.5),
        );
        if f.downed && f.propped {
            let own = if f.own_propped {
                Clip::Propped
            } else {
                or_gun(Clip::IdleGun, Clip::Idle)
            };
            return (own, 1.0);
        }
        if f.downed {
            let own = if f.own_crawl {
                Clip::OwnCrawl
            } else {
                Clip::Crawl
            };
            return (own, clampf(speed / 0.38, 0.0, 3.4));
        }
        if f.action_full {
            return (Clip::Action, 1.0);
        }
        let state = self.state;
        if f.seated && state != State::Dead {
            let drive = f.driving && f.has_drive;
            return (if drive { Clip::Drive } else { Clip::Sit }, 1.0);
        }
        if m.wall_running && matches!(state, State::Jump | State::Fall | State::Land) {
            return run;
        }
        let ground = matches!(
            state,
            State::CrouchIdle | State::CrouchWalk | State::Run | State::Walk | State::Idle
        );
        if m.sliding && ground && f.has_slide {
            return (Clip::Slide, 1.0);
        }
        if f.zombie_gait && !gun {
            match state {
                State::Idle if f.has_zombie_idle => return (Clip::ZombieIdle, 1.0),
                State::Walk if f.has_zombie_walk => {
                    return (Clip::ZombieWalk, clampf(speed / 1.3, 0.6, 1.8));
                }
                State::Run if f.has_sprint => {
                    return (Clip::Sprint, clampf(speed / 6.0, 0.7, 1.5));
                }
                _ => {}
            }
        }
        match state {
            State::Dead => (Clip::Death, 1.0),
            State::Swim => (Clip::Swim, clampf(speed / 2.5, 0.45, 1.3)),
            State::Jump => (Clip::Jump, 1.0),
            State::Fall => (Clip::Fall, 1.0),
            State::Land => (Clip::Land, 1.4),
            State::CrouchIdle => (Clip::Crouch, self.idle_pace()),
            State::CrouchWalk => (Clip::CrouchWalk, clampf(speed / 1.6, 0.5, 1.6)),
            State::Walk => {
                let limit = self.tune.sprint_speed;
                if limit > 0.0 && speed >= limit && self.sprint_clip_for(m, speed) {
                    (Clip::Sprint, 1.0)
                } else {
                    (
                        or_gun(Clip::WalkGun, Clip::Walk),
                        clampf(speed / 1.53, 0.6, 1.8),
                    )
                }
            }
            State::Run => {
                if self.sprint_clip_for(m, speed) {
                    (Clip::Sprint, 1.0)
                } else {
                    run
                }
            }
            State::Climb => (Clip::Climb, clampf(m.vertical.abs() / 2.5, 0.0, 1.2)),
            State::Idle => (or_gun(Clip::IdleGun, Clip::Idle), self.idle_pace()),
        }
    }

    /// Whether the run is drawn with the sprint clip (`_sprint_clip_for`).
    fn sprint_clip_for(&mut self, m: &Motion, speed: f64) -> bool {
        if !self.flags.has_sprint {
            return false;
        }
        let t = &self.tune;
        let mut from = if t.sprint_speed > 0.0 {
            t.sprint_speed
        } else {
            t.run_speed * 1.6
        };
        let body = t.height / BODY;
        if t.run_clip_max_speed > 0.0 {
            from = minf(from, t.run_clip_max_speed * body);
        }
        if self.sprint_clip && self.state == State::Run && self.braking() {
            return true;
        }
        let fast = speed >= from - if self.sprint_clip { 0.8 * body } else { 0.0 };
        self.sprint_clip = if m.has_sprinting {
            self.sprinting || fast
        } else {
            fast
        };
        self.sprint_clip
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f64 = 1.0 / 60.0;

    fn now(speed: f64) -> Now {
        Now {
            at: Xform::IDENTITY,
            in_tree: true,
            delta: DT,
            speed,
            grip: false,
            two_handed: false,
            on_wall: false,
        }
    }

    fn clear(_: Vec3, _: Vec3) -> Option<bool> {
        Some(false)
    }

    fn drawn() -> Mind {
        let mut mind = Mind::new();
        mind.flags.anim = true;
        mind.flags.has_sprint = true;
        mind
    }

    #[test]
    fn gaits_follow_speed_with_their_exit_speeds() {
        let mut mind = drawn();
        let m = Motion::default();
        for (speed, state, clip) in [
            (0.0, State::Idle, Clip::Idle),
            (0.15, State::Idle, Clip::Idle),
            (1.5, State::Walk, Clip::Walk),
            (0.15, State::Walk, Clip::Walk),
            (4.5, State::Run, Clip::Run),
            (3.6, State::Run, Clip::Run),
            (3.3, State::Walk, Clip::Walk),
            (7.0, State::Run, Clip::Sprint),
        ] {
            let out = mind.step(&m, &now(speed), clear);
            assert_eq!((mind.state, out.clip), (state, clip), "at {speed}");
        }
    }

    /// The clips a body plays over `speeds`, one a frame, each named once.
    fn clips(mind: &mut Mind, m: &Motion, speeds: impl Iterator<Item = f64>) -> Vec<Clip> {
        let mut seen = Vec::new();
        for speed in speeds {
            let clip = mind.step(m, &now(speed), clear).clip;
            if seen.last() != Some(&clip) {
                seen.push(clip);
            }
        }
        seen
    }

    /// `from` to `to` by `accel`, then held there for half a second.
    fn ramp(from: f64, to: f64, accel: f64) -> impl Iterator<Item = f64> {
        (1..=60).map(move |i| {
            let moved = accel * DT * f64::from(i);
            if to > from {
                (from + moved).min(to)
            } else {
                (from - moved).max(to)
            }
        })
    }

    fn natural() -> Mind {
        let mut mind = drawn();
        mind.tune.run_speed = 3.04;
        mind.tune.run_exit_speed = 2.74;
        mind.tune.sprint_speed = 4.8;
        mind.gait = Gait {
            start_accel: 20.0,
            brake: 6.0,
            sprint_min: 3.2,
        };
        mind
    }

    #[test]
    fn an_idle_plays_at_its_own_rate_and_a_walk_does_not() {
        let mut mind = drawn();
        let m = Motion::default();
        assert_eq!(mind.step(&m, &now(0.0), clear).rate, 1.0);
        let walk = mind.clone().step(&m, &now(1.5), clear).rate;
        mind.idle_rate = 0.35;
        assert_eq!(mind.step(&m, &now(0.0), clear).rate, 0.35);
        assert_eq!(mind.step(&m, &now(1.5), clear).rate, walk);
    }

    #[test]
    fn a_hard_start_goes_straight_to_its_gait_and_a_soft_one_walks() {
        let m = Motion {
            has_sprinting: true,
            ..Motion::default()
        };
        let mut run = natural();
        run.step(&m, &now(0.0), clear);
        assert_eq!(clips(&mut run, &m, ramp(0.0, 3.5, 25.0)), [Clip::Run]);
        let mut walk = natural();
        walk.step(&m, &now(0.0), clear);
        assert_eq!(clips(&mut walk, &m, ramp(0.0, 2.6, 14.0)), [Clip::Walk]);
        let mut sprint = natural();
        sprint.flags.sprinting = true;
        sprint.step(&m, &now(0.0), clear);
        assert_eq!(clips(&mut sprint, &m, ramp(0.0, 5.7, 50.0)), [Clip::Sprint]);
        // Off, every start walks first.
        let mut plain = natural();
        plain.gait = Gait::default();
        plain.step(&m, &now(0.0), clear);
        assert_eq!(
            clips(&mut plain, &m, ramp(0.0, 3.5, 25.0)),
            [Clip::Walk, Clip::Run]
        );
    }

    #[test]
    fn a_start_that_never_gets_there_walks() {
        let m = Motion::default();
        let mut mind = natural();
        mind.step(&m, &now(0.0), clear);
        // Pushed off hard and then held at a slow speed (a wall, a slope).
        let got = clips(&mut mind, &m, ramp(0.0, 1.0, 25.0));
        assert_eq!(got, [Clip::Run, Clip::Walk]);
    }

    #[test]
    fn a_stop_from_a_sprint_skips_the_run_and_ends_in_a_walk() {
        let m = Motion {
            has_sprinting: true,
            ..Motion::default()
        };
        for (from, clip) in [(3.5, Clip::Run), (5.7, Clip::Sprint)] {
            let mut mind = natural();
            assert_eq!(
                clips(&mut mind, &m, std::iter::repeat_n(from, 30)).last(),
                Some(&clip)
            );
            assert_eq!(
                clips(&mut mind, &m, ramp(from, 0.0, 17.0)),
                [clip, Clip::Walk, Clip::Idle]
            );
            let mut mind = natural();
            clips(&mut mind, &m, std::iter::repeat_n(from, 30));
            assert_eq!(
                clips(&mut mind, &m, ramp(from, 2.5, 17.0)),
                [clip, Clip::Walk]
            );
        }
    }

    #[test]
    fn a_held_sprint_key_is_not_a_sprint_at_a_walk() {
        let m = Motion {
            has_sprinting: true,
            ..Motion::default()
        };
        let mut mind = natural();
        mind.flags.sprinting = true;
        mind.flags.hold = Hold::Gun;
        clips(&mut mind, &m, std::iter::repeat_n(5.7, 30));
        assert!(mind.sprint_clip && mind.sprint > 0.99);
        // Slowly enough that no gait is held for the braking.
        clips(&mut mind, &m, ramp(5.7, 2.6, 4.0));
        assert_eq!(mind.state, State::Walk);
        assert!(!mind.sprint_clip && mind.sprint < 0.01);
    }

    #[test]
    fn a_body_off_the_floor_tucks_and_never_strides_on_nothing() {
        let play = |vertical: f64, crouched: bool, wall: Option<bool>, air: bool, tuck: bool| {
            let mut mind = drawn();
            mind.flags.air = air;
            mind.flags.has_air_tuck = tuck;
            let m = Motion {
                on_floor: false,
                vertical,
                crouched,
                wall_running: wall.is_some(),
                no_wall: wall == Some(false),
                ..Motion::default()
            };
            let mut out = Out::default();
            for _ in 0..12 {
                out = mind.step(&m, &now(5.0), clear);
            }
            (out.clip, out.rate)
        };
        assert_eq!(play(4.0, false, None, true, true), (Clip::Jump, 1.0));
        assert_eq!(play(-4.0, true, None, true, true), (Clip::AirTuck, 1.0));
        assert_eq!(play(-4.0, true, None, true, false), (Clip::Crouch, 1.0));
        assert_eq!(play(-4.0, true, None, false, true), (Clip::Fall, 1.0));
        assert_eq!(
            play(-4.0, false, Some(false), true, true),
            (Clip::Fall, 1.0)
        );
        assert_eq!(play(4.0, false, Some(false), true, true), (Clip::Jump, 1.0));
        assert_eq!(
            play(-4.0, true, Some(false), true, true),
            (Clip::AirTuck, 1.0)
        );
        assert_eq!(play(-4.0, true, Some(true), true, true), (Clip::Run, 1.0));
        assert_eq!(
            play(-4.0, false, Some(false), false, true),
            (Clip::Run, 1.0)
        );
    }

    #[test]
    fn a_landing_with_no_wall_or_crouched_is_not_a_stride() {
        for (crouched, no_wall, clip) in [
            (false, true, (Clip::Land, 1.4)),
            (true, true, (Clip::AirTuck, 1.0)),
            (false, false, (Clip::Run, 1.0)),
        ] {
            let mut mind = drawn();
            mind.flags.air = true;
            mind.flags.has_air_tuck = true;
            mind.state = State::Land;
            let m = Motion {
                wall_running: true,
                crouched,
                no_wall,
                ..Motion::default()
            };
            let was = mind.clip_for(&m, 5.0);
            assert_eq!(mind.air_clip(&m, was.0, was.1), clip);
        }
    }

    #[test]
    fn a_hard_landing_shows_and_a_soft_one_does_not() {
        for (fall, state) in [(-6.0, State::Land), (-1.0, State::Idle)] {
            let mut mind = drawn();
            let air = Motion {
                on_floor: false,
                vertical: fall,
                ..Motion::default()
            };
            mind.step(&air, &now(0.0), clear);
            assert_eq!(mind.state, State::Idle, "in the grace time");
            for _ in 0..6 {
                mind.step(&air, &now(0.0), clear);
            }
            assert_eq!(mind.state, State::Fall);
            mind.step(&Motion::default(), &now(0.0), clear);
            assert_eq!(mind.state, state);
        }
    }

    #[test]
    fn the_first_step_takes_its_blends_whole_and_later_ones_ease() {
        let mut mind = drawn();
        mind.flags.hold = Hold::Gun;
        mind.flags.sprinting = true;
        let mut m = Motion {
            crouched: true,
            has_sprinting: true,
            ..Motion::default()
        };
        mind.step(&m, &now(0.0), clear);
        assert_eq!((mind.sprint, mind.crouch_amount), (1.0, 1.0));
        m.crouched = false;
        mind.flags.sprinting = false;
        mind.step(&m, &now(0.0), clear);
        assert!((mind.sprint - (1.0 - DT / 0.2)).abs() < 1e-12);
        assert!((mind.crouch_amount - (1.0 - DT / 0.25)).abs() < 1e-12);
        mind.resume();
        mind.step(&m, &now(0.0), clear);
        assert_eq!((mind.sprint, mind.crouch_amount), (0.0, 0.0));
    }

    #[test]
    fn walls_are_probed_every_so_often_and_only_with_a_gun() {
        let mut mind = drawn();
        mind.tune.wall_reach = 0.7;
        mind.tune.floor_mask = 1;
        let mut asked = 0;
        let mut probe = |mind: &mut Mind, hit: bool| {
            mind.step(&Motion::default(), &now(0.0), |from, to| {
                asked += 1;
                assert!((from.distance_to(to) - 0.7).abs() < 1e-5);
                Some(hit)
            });
            asked
        };
        assert_eq!(probe(&mut mind, true), 0, "no gun");
        mind.flags.hold = Hold::Gun;
        assert_eq!(probe(&mut mind, true), 1);
        assert!(
            (mind.sprint - DT / 0.2).abs() < 1e-12,
            "eased, already seeded"
        );
        assert_eq!(probe(&mut mind, false), 1, "not due");
        for _ in 0..8 {
            probe(&mut mind, false);
        }
        let raised = mind.sprint;
        assert_eq!(probe(&mut mind, false), 5, "two ahead, two aside");
        assert!(mind.sprint < raised, "clear again, so it comes down");
    }

    #[test]
    fn a_slung_gun_is_not_carried() {
        let mut mind = drawn();
        mind.flags.hold = Hold::Gun;
        assert!(mind.step(&Motion::default(), &now(0.0), clear).carrying);
        (mind.flags.slung, mind.flags.action) = (true, true);
        assert!(!mind.step(&Motion::default(), &now(0.0), clear).carrying);
        // The step that ends the emote carries again, though the figure's `slung` is not pushed yet.
        mind.flags.overlay_loop = true;
        assert!(mind.step(&Motion::default(), &now(6.0), clear).stop);
        assert!(!mind.flags.action);
    }

    #[test]
    fn moving_ends_a_full_body_action_and_its_clip() {
        let mut mind = drawn();
        mind.flags.action = true;
        mind.flags.action_full = true;
        let still = mind.step(&Motion::default(), &now(0.0), clear);
        assert_eq!((still.stop, still.clip), (false, Clip::Action));
        let moved = mind.step(&Motion::default(), &now(2.0), clear);
        assert_eq!((moved.stop, moved.clip), (true, Clip::Walk));
    }

    #[test]
    fn legs_point_along_the_way_and_run_backward_past_the_side() {
        let mut mind = drawn();
        let go = |x: f32, z: f32| Motion {
            velocity: Vec3::new(x, 0.0, z),
            ..Motion::default()
        };
        for _ in 0..60 {
            mind.step(&go(-3.0, -3.0), &now(4.2), clear);
        }
        assert!((mind.twist - std::f64::consts::FRAC_PI_4).abs() < 1e-6);
        assert!(!mind.backward);
        for _ in 0..60 {
            mind.step(&go(0.0, 3.0), &now(3.0), clear);
        }
        assert!(mind.backward && mind.twist.abs() < 1e-6);
        assert!((mind.along_speed - 3.0).abs() < 1e-6);
    }

    #[test]
    fn a_downed_figure_crawls_whatever_else_it_does() {
        let mut mind = drawn();
        mind.flags.downed = true;
        mind.flags.seated = true;
        let out = mind.step(&Motion::default(), &now(0.38), clear);
        assert_eq!((out.clip, out.rate), (Clip::Crawl, 1.0));
        assert!(!out.standing);
        mind.flags.own_crawl = true;
        let own = mind.step(&Motion::default(), &now(0.38), clear);
        assert_eq!(own.clip, Clip::OwnCrawl);
    }
}
