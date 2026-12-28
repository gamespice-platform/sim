//! What a zombie's body is doing: how fast it is drawn moving, which clip that asks for and at what rate,
//! and the hits and falls that take the clip over. No node is touched here.

use godot::prelude::*;
use gs_sim_zombie::legs::ZombieLegs;

use super::view_clips::{self as clips, Clip, Clips, anim};

const START_SPEED: f64 = 0.15;
const LADDER_RISE_MIN: f64 = 1.0;
const LADDER_RISE_MAX: f64 = 4.5;
const LADDER_FLAT_MAX: f64 = 0.8;
const LADDER_AFTER: f64 = 0.2;
const JUMP_RATE: f64 = 2.5;
const JUMP_SLOPE: f64 = 0.75;
const JUMP_AFTER: f64 = 0.12;
const KNEEL_RATE: f64 = 4.0;
const DROP_EASE: f64 = 0.1;
const SWING_PERIOD: f64 = 0.87;
const JOG_BELOW: f64 = 4.2;
const JOG_KEEP: f64 = 1.1;
const JOG_NATURAL: f64 = 3.6;
const CROUCH_NATURAL: f64 = 1.4;
/// The height every speed here was measured at.
const MADE_HEIGHT: f64 = 1.75;
/// The region number of a leg (`GSNpcGibs`' order).
const REGION_HEAD: i64 = 1;
const REGION_LEG: i64 = 4;

/// How a body died, which decides how it goes down.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Reaction {
    #[default]
    Limp,
    PowerLaunch,
    HeadshotLaunch,
    Crumple,
    FacePlant,
}

impl Reaction {
    pub fn named(name: &str) -> Self {
        match name {
            "power_launch" => Self::PowerLaunch,
            "headshot_launch" => Self::HeadshotLaunch,
            "crumple" => Self::Crumple,
            "face_plant" => Self::FacePlant,
            _ => Self::Limp,
        }
    }

    pub fn launches(self) -> bool {
        matches!(self, Self::PowerLaunch | Self::HeadshotLaunch)
    }
}

/// A death being played.
#[derive(Clone, Copy)]
pub(super) struct Death {
    pub reaction: Reaction,
    pub push: Vector3,
    pub seed: i64,
    pub region: i64,
    pub yaw_to: f64,
    pub from: Transform3D,
    pub t: f64,
}

/// The parts of a look the clips read.
#[derive(Clone, Default)]
pub(super) struct Shape {
    pub height: f64,
    pub scale: f64,
    pub common: bool,
    pub rider: bool,
    pub strangler: bool,
    pub ram: bool,
    pub shamble_below: f64,
    pub run_from: f64,
    pub cadence: f64,
    pub swing: f64,
    pub run_lean: f64,
    pub hunch: f64,
    /// The look's own clips: the asked one and the one it plays.
    pub swaps: Vec<(Clip, Clip)>,
    /// Its walk is a crawl, its attack is a lunge from one.
    pub walks_crawling: bool,
    pub lunges: bool,
    pub long_arms: bool,
}

pub(super) struct Motion {
    pub shape: Shape,
    pub variant: i64,
    pub attack_anim: i64,
    pub frame: i64,
    pub shown: f64,
    pub last_at: Option<Vector3>,
    pub last_y: f64,
    pub speed: f64,
    pub velocity: Vector3,
    pub climb: f64,
    pub rising_for: f64,
    pub airborne_for: f64,
    pub stride_phase: f64,
    pub strike_t: f64,
    pub strike_phase: f64,
    pub kneel: f64,
    pub shambles: bool,
    pub shamble: f64,
    pub stride: f64,
    pub want: Clip,
    pub want_rate: f64,
    pub paced: bool,
    pub ual: bool,
    pub clip: Option<Clip>,
    pub resume_phase: f64,
    pub prior_anim: i64,
    pub legs_gone: i64,
    /// It drags itself along this frame, which leaves a trail.
    pub drags: bool,
    pub running: bool,
    pub crawling: bool,
    pub legs_held: f64,
    pub gait_delta: f64,
    pub drop_kept: f64,
    pub lean: f64,
    pub hit_left: f64,
    pub hit_head: bool,
    pub hit_count: i64,
    pub rise_left: f64,
    pub down_left: f64,
    pub last_region: i64,
    pub flinch: f64,
    pub flinch_side: f64,
    pub flinch_region: i64,
    pub death: Option<Death>,
    pub dead_for: f64,
    pub owed: f64,
}

impl Default for Motion {
    fn default() -> Self {
        Self {
            shape: Shape::default(),
            variant: 0,
            attack_anim: 0,
            frame: 0,
            shown: 0.0,
            last_at: None,
            last_y: 0.0,
            speed: 0.0,
            velocity: Vector3::ZERO,
            climb: 0.0,
            rising_for: 0.0,
            airborne_for: 0.0,
            stride_phase: 0.0,
            strike_t: 0.0,
            strike_phase: 0.0,
            kneel: 1.0,
            shambles: true,
            shamble: 0.0,
            stride: 1.0,
            want: clips::IDLE,
            want_rate: 1.0,
            paced: false,
            ual: false,
            clip: None,
            resume_phase: 0.0,
            prior_anim: -1,
            legs_gone: 0,
            drags: false,
            running: false,
            crawling: false,
            legs_held: 0.0,
            gait_delta: 0.0,
            drop_kept: 0.0,
            lean: 0.0,
            hit_left: 0.0,
            hit_head: false,
            hit_count: 0,
            rise_left: 0.0,
            down_left: 0.0,
            last_region: 0,
            flinch: 0.0,
            flinch_side: 1.0,
            flinch_region: 2,
            death: None,
            dead_for: -1.0,
            owed: 0.0,
        }
    }
}

pub(super) fn toward(from: f64, to: f64, step: f64) -> f64 {
    if (to - from).abs() <= step {
        to
    } else {
        from + (to - from).signum() * step
    }
}

fn lerp(a: f64, b: f64, w: f64) -> f64 {
    a + (b - a) * w
}

impl Motion {
    pub fn dead(a: i64) -> bool {
        a == anim::DEAD
    }

    pub fn striking(a: i64) -> bool {
        a == anim::ATTACK || a == anim::STRIKE_DOWN
    }

    fn tall(&self) -> f64 {
        self.shape.height / MADE_HEIGHT
    }

    /// Whether the body is going up a ladder.
    pub fn on_ladder(&self, a: i64) -> bool {
        self.rising_for > LADDER_AFTER && a != anim::DEAD && a != anim::LEAP
    }

    /// The metres one cycle of the legs covers.
    pub fn cycle_metres(&self, legs: &ZombieLegs) -> f64 {
        legs.cycle(self.speed, self.shape.scale, self.running, self.crawling)
    }

    /// Smooths the speed the body is drawn moving at, and tells a climb and a fall from a walk.
    pub fn track(&mut self, at: Vector3, delta: f64, legs: &ZombieLegs) {
        if let Some(last) = self.last_at
            && delta > 0.0
        {
            let mut along = at - last;
            along.y = 0.0;
            let moved = f64::from(along.length()) / delta;
            let ease = if self.speed < START_SPEED && moved > START_SPEED {
                1.0
            } else {
                (delta * 8.0).clamp(0.0, 1.0)
            };
            self.speed = lerp(self.speed, moved, ease);
            self.velocity = self.velocity.lerp(along / delta as f32, ease as f32);
            self.stride_phase += moved * delta / self.cycle_metres(legs);
            let climb = (f64::from(at.y) - self.last_y) / delta;
            self.climb = lerp(self.climb, climb, (delta * 10.0).clamp(0.0, 1.0));
            let rising = self.climb > LADDER_RISE_MIN
                && self.climb < LADDER_RISE_MAX
                && self.speed < LADDER_FLAT_MAX;
            self.rising_for = if rising { self.rising_for + delta } else { 0.0 };
            let airborne = !rising && self.climb.abs() > JUMP_RATE.max(JUMP_SLOPE * self.speed);
            self.airborne_for = if airborne {
                self.airborne_for + delta
            } else {
                0.0
            };
        }
        self.last_at = Some(at);
        self.last_y = f64::from(at.y);
    }

    /// Chooses this frame's clip and rate into `want` and `want_rate`, and carries the legs' state.
    pub fn choose(&mut self, a: i64, delta: f64, have: &Clips, legs: &ZombieLegs) {
        let striking = Self::striking(a);
        let prior = self.strike_phase;
        self.kneel = if a == anim::STRIKE_DOWN || a == anim::PIN {
            toward(self.kneel, 1.0, delta * KNEEL_RATE)
        } else {
            0.0
        };
        self.base(a);
        self.strike(striking, delta);
        if let Some(&(_, to)) = self.shape.swaps.iter().find(|(from, _)| *from == self.want) {
            self.want = to;
        }
        self.drags = self.crawls_legless(a);
        if self.drags {
            self.want = clips::CRAWL;
        }
        if striking && a != anim::STRIKE_DOWN && self.strike_phase < prior && have.has(self.want) {
            self.clip = None;
        }
        self.pace(have);
        let shambling = self.want == clips::WALK && self.shambles && a != anim::IDLE;
        self.shamble = toward(self.shamble, f64::from(u8::from(shambling)), delta * 3.0);
        self.richer(a, striking, have);
        self.react(a, striking, delta, have);
        self.carry(shambling, delta, legs);
        self.prior_anim = a;
    }

    /// Whether a body with both legs gone drags itself along.
    fn crawls_legless(&self, a: i64) -> bool {
        self.legs_gone >= 2
            && a != anim::DEAD
            && matches!(
                self.want,
                clips::WALK | clips::IDLE | clips::RUN | clips::RUN_ARMS | clips::UAL_IDLE
            )
    }

    fn base(&mut self, a: i64) {
        (self.want, self.want_rate) = clips::base_clip(a);
        let mut moving = matches!(a, anim::WALK | anim::RUN | anim::SHAMBLE);
        if matches!(a, anim::IDLE | anim::RAGE) && self.speed > 0.6 {
            (self.want, self.want_rate) = (clips::WALK, 1.0);
            moving = true;
        }
        if moving {
            if self.speed > 0.2 {
                if self.speed < self.shape.shamble_below {
                    self.shambles = true;
                } else if self.speed >= self.shape.run_from {
                    self.shambles = false;
                }
                self.want = if self.shambles {
                    clips::WALK
                } else {
                    clips::RUN_ARMS
                };
            } else if a == anim::RUN {
                self.want = clips::WALK;
                self.shambles = true;
            }
        }
        if a != anim::DEAD && a != anim::LEAP && self.airborne_for > JUMP_AFTER {
            self.want = clips::JUMP_IDLE;
        }
        if a == anim::ATTACK {
            let reaches = self.attack_anim == 2 || (self.attack_anim == 0 && self.variant & 8 != 0);
            if self.speed > 1.5 {
                self.want = clips::ATTACK_RUN;
            } else if self.shape.common && reaches {
                self.want = clips::ATTACK_IDLE;
            }
        }
        if self.on_ladder(a) {
            (self.want, self.want_rate) = (clips::IDLE, 1.0);
            self.shamble = 0.0;
        }
    }

    fn strike(&mut self, striking: bool, delta: f64) {
        if striking {
            self.strike_t += delta;
            self.strike_phase = (self.strike_t / SWING_PERIOD).rem_euclid(1.0);
            self.want_rate *= 0.9 + 0.1 * (self.variant & 7) as f64 / 3.5;
        } else {
            self.strike_t = 0.0;
            self.strike_phase = 0.0;
        }
    }

    /// The rate that keeps a planted foot still on the ground.
    fn pace(&mut self, have: &Clips) {
        self.paced = false;
        let Some(made) = clips::natural_speed(self.want) else {
            return;
        };
        if self.speed <= 0.2 || self.want_rate <= 0.0 {
            return;
        }
        let mut natural = made * self.tall();
        if self.want == clips::WALK && self.shambles {
            if self.ual {
                natural = 1.8 * self.tall();
            }
            let real = have.has(clips::UAL_ZOMBIE_WALK);
            let most = if real {
                1.3
            } else if self.shape.common {
                1.6
            } else {
                1.0
            };
            let cap = self.shape.cadence * most;
            self.stride = if real {
                1.0
            } else {
                (self.speed / (natural * cap))
                    .max(self.shape.swing)
                    .min(1.0)
            };
            self.want_rate = (self.speed / (natural * self.stride)).max(0.35).min(cap);
        } else {
            self.want_rate = (self.speed / natural).clamp(0.7, 1.8);
        }
        self.paced = true;
    }

    fn richer(&mut self, a: i64, striking: bool, have: &Clips) {
        self.ual = false;
        let stand = clips::upright(self.want)
            .filter(|_| a != anim::PIN && a != anim::STRIKE_DOWN && self.legs_gone < 2);
        if stand.is_none()
            && let Some(to) = clips::richer(self.want).filter(|&c| have.has(c))
        {
            self.want = to;
            if !self.paced {
                self.want_rate *= 0.85 + 0.3 * ((self.variant >> 3) & 15) as f64 / 15.0;
            }
            self.ual = true;
            if striking && to == clips::UAL_SCRATCH {
                self.want_rate = 1.8 / SWING_PERIOD;
            }
            let keep = if self.clip == Some(clips::UAL_JOG) {
                JOG_KEEP
            } else {
                1.0
            };
            if to == clips::UAL_SPRINT
                && self.speed > 0.2
                && self.speed < JOG_BELOW * keep * self.tall()
                && have.has(clips::UAL_JOG)
            {
                self.want = clips::UAL_JOG;
                self.want_rate = (self.speed / (JOG_NATURAL * self.tall())).clamp(0.7, 1.5);
            }
        }
        if let Some(to) = stand.filter(|&c| have.has(c)) {
            self.want = to;
        }
        if a == anim::CROUCH
            && self.want == clips::CRAWL
            && !self.shape.walks_crawling
            && have.has(clips::UAL_CROUCH_WALK)
        {
            self.want = clips::UAL_CROUCH_WALK;
            self.want_rate = if self.speed > 0.2 {
                (self.speed / (CROUCH_NATURAL * self.tall())).clamp(0.5, 1.6)
            } else {
                1.0
            };
        }
    }

    /// A bullet's flinch, a knock-down, a rise and a death take over the clip for a moment.
    fn react(&mut self, a: i64, striking: bool, delta: f64, have: &Clips) {
        self.hit_left = (self.hit_left - delta).max(0.0);
        self.rise_left = (self.rise_left - delta).max(0.0);
        let rises = have.has(clips::UAL_LAY_TO_IDLE);
        let rise = have.rows[clips::UAL_LAY_TO_IDLE].length;
        let slow = self.speed < 0.6;
        if self.down_left > 0.0 {
            self.down_left = (self.down_left - delta).max(0.0);
            if a != anim::DEAD && have.has(clips::DEATH) {
                (self.want, self.want_rate) = (clips::DEATH, 2.0);
                if self.down_left <= 0.0 && rises {
                    self.rise_left = rise;
                }
            }
        }
        if self.hit_left > 0.0
            && self.down_left <= 0.0
            && slow
            && a != anim::DEAD
            && !striking
            && have.has(clips::UAL_HIT_HEAD)
            && have.has(clips::UAL_HIT_CHEST)
        {
            (self.want, self.want_rate) =
                clips::hit_variant(self.hit_head, self.hit_count + self.variant);
        }
        if a == anim::DEAD
            && let Some(d) = self.death
        {
            let c = Self::death_clip(&d);
            if have.has(c) {
                self.want = c;
                self.want_rate = if c == clips::UAL_DEATH { 1.6 } else { 1.0 };
            }
        }
        if self.rise_left > 0.0 && slow && rises && !striking && a != anim::DEAD {
            (self.want, self.want_rate) = (clips::UAL_LAY_TO_IDLE, 1.0);
        }
        if matches!(self.prior_anim, anim::SIT | anim::FEED | anim::CRY)
            && a != self.prior_anim
            && rises
        {
            self.rise_left = rise;
        }
    }

    fn death_clip(d: &Death) -> Clip {
        if d.reaction.launches() {
            clips::UAL_KNOCKBACK
        } else if d.region == REGION_HEAD {
            clips::UAL_DEATH
        } else if d.region == REGION_LEG || d.reaction == Reaction::FacePlant || d.seed & 1 == 0 {
            clips::DEATH
        } else {
            clips::UAL_DEATH
        }
    }

    fn carry(&mut self, shambling: bool, delta: f64, legs: &ZombieLegs) {
        let steps = self.speed > 0.2 && self.legs_gone == 0 && legs.has_legs();
        self.running = steps && clips::run_phase(self.want).is_some();
        self.crawling = steps && self.want == clips::CRAWL;
        let any = shambling || self.running || self.crawling;
        self.legs_held = if any {
            1.0
        } else {
            toward(self.legs_held, 0.0, delta * 3.0)
        };
        if self.want == clips::JUMP_IDLE || self.rising_for > LADDER_AFTER {
            self.legs_held = 0.0;
        }
        self.gait_delta = delta;
        self.drop_kept = if any {
            toward(self.drop_kept, 0.0, delta * DROP_EASE)
        } else {
            0.0
        };
        let lean = if self.running {
            self.shape.run_lean
        } else {
            0.0
        };
        self.lean = toward(self.lean, lean, delta * 3.0);
    }

    /// Where the playing clip should be for the legs' phase.
    pub fn clip_phase(&self) -> f64 {
        let ahead = self.clip.and_then(clips::run_phase).unwrap_or(0.0);
        (self.stride_phase + ahead).rem_euclid(1.0)
    }

    /// Seconds a running clip goes forward to meet the legs.
    pub fn stride_advance(&self, at: f64, length: f64) -> f64 {
        let ahead = (self.clip_phase() - at / length.max(0.01)).rem_euclid(1.0);
        if ahead < 0.75 { ahead * length } else { 0.0 }
    }

    /// A hit on `region` from `side` (above 0 the body's right).
    pub fn hit(&mut self, side: f64, head: bool, region: i64, have: &Clips) {
        self.last_region = region;
        if self.death.is_some() || self.flinch >= 0.5 {
            return;
        }
        if region == REGION_LEG
            && self.down_left <= 0.0
            && (self.hit_count + self.variant).rem_euclid(2) == 0
        {
            self.down_left = 1.4;
        }
        self.flinch = 1.0;
        self.hit_head = head;
        self.hit_count += 1;
        self.hit_left = 0.6;
        let (c, rate) = clips::hit_variant(head, self.hit_count + self.variant);
        if have.has(c) {
            self.hit_left = self.hit_left.max(have.rows[c].length / rate);
        }
        self.flinch_side = if side == 0.0 { 1.0 } else { side.signum() };
        self.flinch_region = region;
    }
}
