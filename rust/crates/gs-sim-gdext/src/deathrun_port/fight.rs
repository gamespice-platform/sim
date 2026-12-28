//! The fight at the end of the course: each stand-in's aim (`GSBotAim`'s, held here) at another finisher.

use crate::brain::aim_profile;
use gs_sim_brain::aim::direction;
use gs_sim_brain::{Aim, View};
use gs_sim_math::{Vec3, rad_to_deg};
use std::collections::HashMap;

/// `GSBotAim.CONTINUE_WINDOW` and `RESUME_WINDOW`.
const CONTINUE_WINDOW: f64 = 0.25;
const RESUME_WINDOW: f64 = 1.5;
/// Where on the body it aims, above the feet.
const CHEST: f32 = 1.25;

/// The fields of the difficulty after the twelve of `AimProfile`.
const MEMORY: usize = 12;
const REACTION: usize = 13;
const REACT_JITTER: usize = 14;
const NOTICE: usize = 15;
const AIM_ERROR: usize = 16;
const EYE_HEIGHT: usize = 17;
pub(super) const FIELDS: usize = 18;

/// Somebody who has reached the end and is in the round.
#[derive(Clone, Copy)]
pub(super) struct Finisher {
    pub entity: i64,
    pub side: i64,
    pub feet: Vec3,
    pub velocity: Vec3,
}

/// One stand-in's aim.
pub(super) struct Hand {
    aim: Aim,
    view: View,
    target: i64,
    seen_at: f64,
    react_at: f64,
    engaged_at: f64,
}

impl Hand {
    /// A new aim on the stream `key`, looking where the body does.
    pub fn new(key: i64, yaw: f64, pitch: f64) -> Self {
        let mut view = View::default();
        if !yaw.is_nan() {
            view.yaw = yaw;
            view.pitch = if pitch.is_nan() { 0.0 } else { pitch };
        }
        Self {
            aim: Aim::new(key),
            view,
            target: -1,
            seen_at: f64::NEG_INFINITY,
            react_at: f64::INFINITY,
            engaged_at: f64::NEG_INFINITY,
        }
    }

    /// Commits to `enemy`, turns the view onto it and says whether the trigger is down.
    fn shoot(
        &mut self,
        profile: &[f64],
        feet: Vec3,
        enemy: &Finisher,
        now: f64,
        dt: f64,
    ) -> (View, bool) {
        let eye = feet + Vec3::new(0.0, profile[EYE_HEIGHT] as f32, 0.0);
        let at = enemy.feet + Vec3::new(0.0, CHEST, 0.0);
        let same = enemy.entity == self.target;
        if !(same && now - self.seen_at <= CONTINUE_WINDOW) {
            let resumed = same && now - self.seen_at <= profile[MEMORY].min(RESUME_WINDOW);
            let off = if f64::from(eye.distance_to(at)) > 0.01 {
                let forward = direction(self.view.yaw, self.view.pitch);
                rad_to_deg(f64::from(forward.angle_to(at - eye)))
            } else {
                0.0
            };
            self.react_at = self.aim.engage(
                resumed,
                now,
                off,
                profile[REACTION],
                profile[REACT_JITTER],
                profile[NOTICE],
                profile[AIM_ERROR],
            );
            if !resumed {
                self.engaged_at = now;
            }
        }
        self.target = enemy.entity;
        self.seen_at = now;
        let aim = aim_profile(profile);
        self.aim.track(
            &mut self.view,
            eye,
            at,
            enemy.velocity,
            now,
            dt,
            0.0,
            self.engaged_at,
            None,
            &aim,
        );
        let distance = f64::from(eye.distance_to(at));
        let down = self
            .aim
            .trigger(&self.view, now, distance, self.react_at, &aim);
        (self.view, down)
    }
}

/// What a stand-in does with an enemy at `apart` metres: forward, and sideways while it holds its ground,
/// the other way each second, as a bot that stands still to shoot is a bot that is shot.
pub(super) fn close(apart: f32, second: i64) -> (f64, f64) {
    if apart > 7.0 {
        (1.0, 0.0)
    } else if apart < 3.0 {
        (-1.0, 0.0)
    } else {
        (0.0, if second % 2 == 0 { 1.0 } else { -1.0 })
    }
}

/// The nearest of `finishers` on another side than `team`, the first of two as near.
pub(super) fn nearest<'a>(
    finishers: &'a [Finisher],
    me: i64,
    team: i64,
    feet: Vec3,
) -> Option<&'a Finisher> {
    let mut best = None;
    let mut closest = f32::INFINITY;
    for other in finishers {
        if other.entity == me || other.side == team {
            continue;
        }
        let distance = other.feet.distance_to(feet);
        if distance < closest {
            closest = distance;
            best = Some(other);
        }
    }
    best
}

/// Every stand-in's aim and the difficulty they aim on.
#[derive(Default)]
pub(super) struct Hands {
    pub profile: Vec<f64>,
    /// The round's part of a new aim's seed.
    pub round: i64,
    pub held: HashMap<i64, Hand>,
}

impl Hands {
    /// None until the difficulty has been given and `entity` has an aim.
    pub fn shoot(
        &mut self,
        entity: i64,
        feet: Vec3,
        enemy: &Finisher,
        now: f64,
        dt: f64,
    ) -> Option<(View, bool)> {
        if self.profile.len() < FIELDS {
            return None;
        }
        let hand = self.held.get_mut(&entity)?;
        Some(hand.shoot(&self.profile, feet, enemy, now, dt))
    }

    /// What `entity`'s new aim is seeded with.
    pub fn seed(&self, entity: i64) -> i64 {
        self.round * 8192 + entity % 8192
    }
}
