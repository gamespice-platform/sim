//! The clips a zombie's body plays: their names, the clip each animation starts from, and the swaps for
//! the richer library when a body has it.

use godot::classes::{Animation, AnimationPlayer, animation::TrackType};
use godot::prelude::*;

/// A clip by its place in [`Clips::rows`]; the first ones are always the constants below.
pub(super) type Clip = usize;

const KNOWN: [&str; 25] = [
    "idle",
    "walk",
    "run",
    "run_arms",
    "crawl",
    "attack",
    "attack_idle",
    "jump_idle",
    "attack_run",
    "hit",
    "death",
    "attack_stand",
    "attack_idle_stand",
    "ual_idle",
    "ual_zombie_idle",
    "ual_zombie_walk",
    "ual_sprint",
    "ual_jog",
    "ual_crouch_walk",
    "ual_zombie_scratch",
    "ual_hit_chest",
    "ual_hit_head",
    "ual_death",
    "ual_knockback",
    "ual_lay_to_idle",
];

pub(super) const IDLE: Clip = 0;
pub(super) const WALK: Clip = 1;
pub(super) const RUN: Clip = 2;
pub(super) const RUN_ARMS: Clip = 3;
pub(super) const CRAWL: Clip = 4;
pub(super) const ATTACK: Clip = 5;
pub(super) const ATTACK_IDLE: Clip = 6;
pub(super) const JUMP_IDLE: Clip = 7;
pub(super) const ATTACK_RUN: Clip = 8;
const HIT: Clip = 9;
pub(super) const DEATH: Clip = 10;
const ATTACK_STAND: Clip = 11;
const ATTACK_IDLE_STAND: Clip = 12;
pub(super) const UAL_IDLE: Clip = 13;
const UAL_ZOMBIE_IDLE: Clip = 14;
pub(super) const UAL_ZOMBIE_WALK: Clip = 15;
pub(super) const UAL_SPRINT: Clip = 16;
pub(super) const UAL_JOG: Clip = 17;
pub(super) const UAL_CROUCH_WALK: Clip = 18;
pub(super) const UAL_SCRATCH: Clip = 19;
pub(super) const UAL_HIT_CHEST: Clip = 20;
pub(super) const UAL_HIT_HEAD: Clip = 21;
pub(super) const UAL_DEATH: Clip = 22;
pub(super) const UAL_KNOCKBACK: Clip = 23;
pub(super) const UAL_LAY_TO_IDLE: Clip = 24;

/// The animation numbers a body sends (`ZzZombieBody.Anim`).
pub(super) mod anim {
    pub const IDLE: i64 = 0;
    pub const WALK: i64 = 1;
    pub const RUN: i64 = 2;
    pub const ATTACK: i64 = 3;
    pub const STAGGER: i64 = 4;
    pub const SIT: i64 = 5;
    pub const FEED: i64 = 6;
    pub const CROUCH: i64 = 7;
    pub const LEAP: i64 = 8;
    pub const PIN: i64 = 9;
    pub const VOMIT: i64 = 10;
    pub const SPIT: i64 = 11;
    pub const CHARGE: i64 = 12;
    pub const THROW: i64 = 14;
    pub const CRY: i64 = 15;
    pub const RAGE: i64 = 16;
    pub const TONGUE: i64 = 17;
    pub const DEAD: i64 = 18;
    pub const SHAMBLE: i64 = 19;
    pub const SCREAM: i64 = 21;
    pub const GRAB: i64 = 22;
    pub const STRIKE_DOWN: i64 = 24;
    pub const FLY: i64 = 25;
    pub const CHARGE_UP: i64 = 26;
    pub const DIVE: i64 = 27;
    pub const SLAM: i64 = 28;
    pub const ZAP: i64 = 29;
    pub const EAT: i64 = 30;
}

/// The clip and rate animation number `a` starts from; an unlisted one stands.
pub(super) fn base_clip(a: i64) -> (Clip, f64) {
    match a {
        1 => (WALK, 1.0),
        2 => (RUN_ARMS, 1.0),
        3 | 24 => (ATTACK, 1.25),
        4 => (HIT, 0.9),
        5 | 15 => (CRAWL, 0.0),
        6 => (CRAWL, 0.25),
        7 => (CRAWL, 1.2),
        8 => (JUMP_IDLE, 1.0),
        9 => (ATTACK, 2.0),
        10 => (ATTACK_IDLE, 1.3),
        11 => (ATTACK, 1.0),
        12 => (RUN, 1.5),
        13 => (RUN, 1.3),
        14 => (ATTACK_IDLE, 0.8),
        16 => (ATTACK_IDLE, 1.0),
        17 => (IDLE, 0.6),
        18 => (DEATH, 1.0),
        19 => (WALK, 0.7),
        20 => (CRAWL, 1.0),
        21 => (ATTACK_IDLE, 0.6),
        22 => (CRAWL, 2.2),
        23 => (WALK, 0.8),
        _ => (IDLE, 1.0),
    }
}

/// Whether animation number `a` is done standing on its feet.
pub(super) fn stands(a: i64) -> bool {
    matches!(a, 0..=4 | 10..=16 | 19 | 21..=23 | 26 | 29)
}

/// Whether `c` starts over at its end.
pub(super) fn loops(c: Clip) -> bool {
    matches!(
        c,
        IDLE | WALK
            | RUN
            | RUN_ARMS
            | CRAWL
            | ATTACK_IDLE
            | JUMP_IDLE
            | ATTACK_RUN
            | ATTACK_IDLE_STAND
            | UAL_IDLE
            | UAL_ZOMBIE_IDLE
            | UAL_ZOMBIE_WALK
            | UAL_SPRINT
            | UAL_JOG
            | UAL_CROUCH_WALK
    )
}

/// The richer library's clip for a made one.
pub(super) fn richer(c: Clip) -> Option<Clip> {
    match c {
        IDLE => Some(UAL_ZOMBIE_IDLE),
        WALK => Some(UAL_ZOMBIE_WALK),
        RUN_ARMS => Some(UAL_SPRINT),
        ATTACK => Some(UAL_SCRATCH),
        HIT => Some(UAL_HIT_CHEST),
        _ => None,
    }
}

/// The upright made swing for one that bows.
pub(super) fn upright(c: Clip) -> Option<Clip> {
    match c {
        ATTACK => Some(ATTACK_STAND),
        ATTACK_IDLE => Some(ATTACK_IDLE_STAND),
        _ => None,
    }
}

/// Where in its cycle a running clip has its left foot landing.
pub(super) fn run_phase(c: Clip) -> Option<f64> {
    match c {
        UAL_JOG => Some(0.93),
        UAL_SPRINT => Some(0.96),
        RUN_ARMS | RUN | ATTACK_RUN => Some(0.58),
        _ => None,
    }
}

/// The speed a moving clip was made at, for a body 1.75 m tall.
pub(super) fn natural_speed(c: Clip) -> Option<f64> {
    match c {
        WALK => Some(1.3),
        RUN | RUN_ARMS => Some(5.0),
        CRAWL => Some(1.2),
        _ => None,
    }
}

/// The hit clip and rate for the `n`th hit.
pub(super) fn hit_variant(head: bool, n: i64) -> (Clip, f64) {
    match (head, n.rem_euclid(3)) {
        (true, 2) => (UAL_HIT_CHEST, 1.4),
        (true, _) => (UAL_HIT_HEAD, 1.0),
        (false, 0) => (UAL_HIT_CHEST, 1.0),
        (false, 1) => (UAL_HIT_CHEST, 1.5),
        (false, _) => (UAL_HIT_CHEST, 1.25),
    }
}

/// One clip as a body's player has it.
pub(super) struct Row {
    pub name: StringName,
    /// The name with its library.
    pub path: StringName,
    pub has: bool,
    pub length: f64,
    animation: Option<Gd<Animation>>,
    /// The pelvis track and its mean over the clip, once asked for.
    pelvis: Option<(i32, Vector3)>,
}

/// Every clip a body can be asked for.
#[derive(Default)]
pub(super) struct Clips {
    pub rows: Vec<Row>,
}

impl Clips {
    pub fn new(player: &Gd<AnimationPlayer>) -> Self {
        let mut out = Self::default();
        for name in KNOWN {
            out.add(player, &StringName::from(name));
        }
        out
    }

    /// The place of `name`, added when it is new.
    pub fn add(&mut self, player: &Gd<AnimationPlayer>, name: &StringName) -> Clip {
        if let Some(i) = self.rows.iter().position(|r| r.name == *name) {
            return i;
        }
        let path = StringName::from(&format!("zz/{name}"));
        let animation = if player.has_animation(&path) {
            player.get_animation(&path)
        } else {
            None
        };
        self.rows.push(Row {
            name: name.clone(),
            path,
            has: animation.is_some(),
            length: animation
                .as_ref()
                .map_or(0.0, |a| f64::from(a.get_length())),
            animation,
            pelvis: None,
        });
        self.rows.len() - 1
    }

    pub fn has(&self, c: Clip) -> bool {
        self.rows.get(c).is_some_and(|r| r.has)
    }

    /// Where clip `c` holds the pelvis `bone` at `at`, and its mean over the clip; `rest` for a clip that
    /// does not move it.
    pub fn pelvis(&mut self, c: Clip, bone: &str, at: f64, rest: Vector3) -> (Vector3, Vector3) {
        let Some(row) = self.rows.get_mut(c) else {
            return (rest, rest);
        };
        let Some(animation) = row.animation.as_ref() else {
            return (rest, rest);
        };
        let (track, mean) = *row
            .pelvis
            .get_or_insert_with(|| measure(animation, bone, rest));
        if track < 0 {
            return (rest, mean);
        }
        (animation.position_track_interpolate(track, at), mean)
    }
}

const SAMPLES: i32 = 16;

fn measure(animation: &Gd<Animation>, bone: &str, rest: Vector3) -> (i32, Vector3) {
    let ending = format!(":{bone}");
    let track = (0..animation.get_track_count()).find(|&t| {
        animation.track_get_type(t) == TrackType::POSITION_3D
            && animation.track_get_path(t).to_string().ends_with(&ending)
    });
    let Some(track) = track else {
        return (-1, rest);
    };
    let length = f64::from(animation.get_length());
    let mut sum = Vector3::ZERO;
    for k in 0..SAMPLES {
        let at = length * f64::from(k) / f64::from(SAMPLES);
        sum += animation.position_track_interpolate(track, at);
    }
    (track, sum / SAMPLES as f32)
}
