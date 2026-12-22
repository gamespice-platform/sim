//! What a GSBotBrain remembers between thinks (the target, where it was last seen, pain, sounds,
//! the engagement's timers) and the steps that change it while it senses: `_notice_hurt`,
//! `_target_down`, `_lose`, the seen half of `_perceive` with `GSBotAim.engage`, and `_hear`'s
//! outcome. The script's draws in its order on the brain's stream.

use crate::aim::{Aim, direction};
use crate::hear::Heard;
use crate::num::{Stream, Vec3, rad_to_deg};

/// `GSBotAim.CONTINUE_WINDOW`: the same target seen again within this is the same look.
pub const CONTINUE_WINDOW: f64 = 0.25;
/// `GSBotAim.RESUME_WINDOW`: within this (or the memory, if shorter) the engagement resumes.
pub const RESUME_WINDOW: f64 = 1.5;

/// `Vector3.INF`, the script's "no point".
pub const NOWHERE: Vec3 = Vec3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY);

/// What one sense changed, for the script to copy.
pub mod event {
    /// A pending hit was noticed: hurt_at, hurt_from and known_enemy moved.
    pub const HURT: u32 = 1;
    /// The visible target died and is forgotten.
    pub const DOWN: u32 = 2;
    /// The target went out of sight; `PEEK`, `CHASE` and `GRENADE` hold the rolls.
    pub const LOST: u32 = 4;
    /// A body is seen: the row is the target's.
    pub const SEEN: u32 = 8;
    /// The aim drew a new reaction (a new or a resumed engagement).
    pub const REACT: u32 = 16;
    /// A new engagement; `STOP`, `CROUCH` and `COVER` hold the rolls.
    pub const ENGAGED: u32 = 32;
    /// `hesitate_until` moved.
    pub const HESITATE: u32 = 64;
    /// A sound was heard; `CHASE_SOUND` holds the roll.
    pub const HEARD: u32 = 128;
    pub const PEEK: u32 = 256;
    pub const CHASE: u32 = 512;
    pub const GRENADE: u32 = 1024;
    pub const STOP: u32 = 2048;
    pub const CROUCH: u32 = 4096;
    pub const COVER: u32 = 8192;
    pub const CHASE_SOUND: u32 = 16384;
}

/// The profile and style values sensing reads, pushed when they change.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rules {
    /// Half the field of view, degrees.
    pub half_fov: f64,
    pub sight: f64,
    pub hearing: f64,
    /// Chances with the style's bias added.
    pub stop: f64,
    pub crouch: f64,
    pub cover: f64,
    pub hesitate: f64,
    pub peek: f64,
    pub aggression: f64,
    pub grenades: f64,
    pub reaction: f64,
    pub react_jitter: f64,
    pub notice: f64,
    pub aim_error: f64,
    pub memory: f64,
}

impl Rules {
    pub const LEN: usize = 15;

    /// The fields in declaration order; `None` for a short row.
    pub fn from_row(a: &[f64]) -> Option<Self> {
        if a.len() < Self::LEN {
            return None;
        }
        Some(Self {
            half_fov: a[0],
            sight: a[1],
            hearing: a[2],
            stop: a[3],
            crouch: a[4],
            cover: a[5],
            hesitate: a[6],
            peek: a[7],
            aggression: a[8],
            grenades: a[9],
            reaction: a[10],
            react_jitter: a[11],
            notice: a[12],
            aim_error: a[13],
            memory: a[14],
        })
    }
}

/// The remembered state. Times are the think clock's seconds, minus infinity for never.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Memory {
    pub target_id: i64,
    pub visible: bool,
    pub blind_until: f64,
    /// Infinity: no hit waits to be noticed.
    pub hurt_pending_at: f64,
    pub hurt_pending_from: Vec3,
    pub hurt_at: f64,
    pub hurt_from: Vec3,
    pub heard_seq: i64,
    pub heard_at: f64,
    pub heard_pos: Vec3,
    pub chase_sound: bool,
    pub last_seen_at: f64,
    pub last_seen_pos: Vec3,
    pub lost_at: f64,
    pub peeking: bool,
    pub chase_lost: bool,
    pub grenade_ready: bool,
    pub known_enemy: Vec3,
    /// `GSBotAim.target_id` and `last_seen_at`.
    pub aim_target: i64,
    pub aim_seen_at: f64,
}

impl Default for Memory {
    fn default() -> Self {
        Self {
            target_id: -1,
            visible: false,
            blind_until: f64::NEG_INFINITY,
            hurt_pending_at: f64::INFINITY,
            hurt_pending_from: NOWHERE,
            hurt_at: f64::NEG_INFINITY,
            hurt_from: NOWHERE,
            heard_seq: 0,
            heard_at: f64::NEG_INFINITY,
            heard_pos: NOWHERE,
            chase_sound: false,
            last_seen_at: f64::NEG_INFINITY,
            last_seen_pos: NOWHERE,
            lost_at: f64::NEG_INFINITY,
            peeking: false,
            chase_lost: false,
            grenade_ready: false,
            known_enemy: NOWHERE,
            aim_target: -1,
            aim_seen_at: f64::NEG_INFINITY,
        }
    }
}

/// A body the scan chose.
#[derive(Clone, Copy, Debug)]
pub struct Sighting {
    pub id: i64,
    /// Its feet and its aim point.
    pub pos: Vec3,
    pub point: Vec3,
}

/// Where the bot looks from.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub eye: Vec3,
    pub yaw: f64,
    pub pitch: f64,
}

/// What [`Memory::see`] drew: event bits, and the times that go with `REACT` and `HESITATE`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Seen {
    pub events: u32,
    pub react_at: f64,
    pub hesitate_until: f64,
}

#[inline]
fn bit(on: bool, b: u32) -> u32 {
    if on { b } else { 0 }
}

impl Memory {
    pub const LEN: usize = 30;

    /// The fields in declaration order, a point as three numbers.
    pub fn to_row(&self) -> [f64; Self::LEN] {
        let f = |b: bool| if b { 1.0 } else { 0.0 };
        let (p, h, s) = (self.hurt_pending_from, self.hurt_from, self.heard_pos);
        let (l, k) = (self.last_seen_pos, self.known_enemy);
        [
            self.target_id as f64,
            f(self.visible),
            self.blind_until,
            self.hurt_pending_at,
            p.x as f64,
            p.y as f64,
            p.z as f64,
            self.hurt_at,
            h.x as f64,
            h.y as f64,
            h.z as f64,
            self.heard_seq as f64,
            self.heard_at,
            s.x as f64,
            s.y as f64,
            s.z as f64,
            f(self.chase_sound),
            self.last_seen_at,
            l.x as f64,
            l.y as f64,
            l.z as f64,
            self.lost_at,
            f(self.peeking),
            f(self.chase_lost),
            f(self.grenade_ready),
            k.x as f64,
            k.y as f64,
            k.z as f64,
            self.aim_target as f64,
            self.aim_seen_at,
        ]
    }

    /// The inverse of [`Self::to_row`]; `None` for a short row.
    pub fn from_row(a: &[f64]) -> Option<Self> {
        if a.len() < Self::LEN {
            return None;
        }
        let p = |i: usize| Vec3::new(a[i] as f32, a[i + 1] as f32, a[i + 2] as f32);
        Some(Self {
            target_id: a[0] as i64,
            visible: a[1] != 0.0,
            blind_until: a[2],
            hurt_pending_at: a[3],
            hurt_pending_from: p(4),
            hurt_at: a[7],
            hurt_from: p(8),
            heard_seq: a[11] as i64,
            heard_at: a[12],
            heard_pos: p(13),
            chase_sound: a[16] != 0.0,
            last_seen_at: a[17],
            last_seen_pos: p(18),
            lost_at: a[21],
            peeking: a[22] != 0.0,
            chase_lost: a[23] != 0.0,
            grenade_ready: a[24] != 0.0,
            known_enemy: p(25),
            aim_target: a[28] as i64,
            aim_seen_at: a[29],
        })
    }

    /// `_notice_hurt`: pain first, then, a moment later, who did it.
    pub fn notice_hurt(&mut self, now: f64) -> u32 {
        if now < self.hurt_pending_at {
            return 0;
        }
        self.hurt_from = self.hurt_pending_from;
        self.hurt_at = now;
        self.known_enemy = self.hurt_pending_from;
        self.hurt_pending_at = f64::INFINITY;
        event::HURT
    }

    /// `_target_down`, without the style's `on_kill`.
    pub fn target_down(&mut self, aim: &mut Aim) -> u32 {
        self.target_id = -1;
        self.visible = false;
        self.last_seen_pos = NOWHERE;
        self.last_seen_at = f64::NEG_INFINITY;
        self.aim_target = -1;
        self.aim_seen_at = f64::NEG_INFINITY;
        aim.forget();
        event::DOWN
    }

    /// `_lose` when a target was visible: re-peek, go after it or throw, rolled once.
    pub fn lose(&mut self, r: &Rules, now: f64, aim: &mut Aim, rng: &mut Stream) -> u32 {
        if !self.visible {
            return 0;
        }
        self.visible = false;
        self.lost_at = now;
        self.peeking = rng.next_unit() < r.peek;
        self.chase_lost = rng.next_unit() < r.aggression;
        self.grenade_ready = rng.next_unit() < r.grenades;
        aim.release();
        event::LOST
            | bit(self.peeking, event::PEEK)
            | bit(self.chase_lost, event::CHASE)
            | bit(self.grenade_ready, event::GRENADE)
    }

    /// The chosen body: `GSBotAim.engage`, a new engagement's rolls, and where it was seen.
    pub fn see(
        &mut self,
        r: &Rules,
        s: &Sighting,
        look: &Look,
        now: f64,
        aim: &mut Aim,
        rng: &mut Stream,
    ) -> Seen {
        let mut out = Seen {
            events: event::SEEN,
            ..Seen::default()
        };
        let same = s.id == self.aim_target;
        let gap = now - self.aim_seen_at;
        if !(same && gap <= CONTINUE_WINDOW) {
            let resumed = same && gap <= r.memory.min(RESUME_WINDOW);
            let off = if look.eye.distance_to(s.point) as f64 > 0.01 {
                rad_to_deg(direction(look.yaw, look.pitch).angle_to(s.point - look.eye) as f64)
            } else {
                0.0
            };
            self.aim_target = s.id;
            out.react_at = aim.engage(
                resumed,
                now,
                off,
                r.reaction,
                r.react_jitter,
                r.notice,
                r.aim_error,
            );
            out.events |= event::REACT;
            if !resumed {
                out.events |= event::ENGAGED
                    | bit(rng.next_unit() < r.stop, event::STOP)
                    | bit(rng.next_unit() < r.crouch, event::CROUCH)
                    | bit(rng.next_unit() < r.cover, event::COVER);
                if r.hesitate > 0.0 {
                    out.hesitate_until = now + r.hesitate * (0.3 + 0.7 * rng.next_unit());
                    out.events |= event::HESITATE;
                }
            }
        }
        self.aim_seen_at = now;
        self.visible = true;
        self.target_id = s.id;
        self.last_seen_pos = s.pos;
        self.last_seen_at = now;
        self.known_enemy = s.pos;
        out
    }

    /// The end of `_hear`: `newest` is the last sound listened to, `heard` what came of it.
    pub fn heard(&mut self, newest: i64, heard: Option<Heard>, now: f64) -> u32 {
        self.heard_seq = newest;
        let Some(h) = heard else {
            return 0;
        };
        self.heard_pos = h.pos;
        self.heard_at = now;
        self.chase_sound = h.chase;
        self.known_enemy = h.pos;
        event::HEARD | bit(h.chase, event::CHASE_SOUND)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules() -> Rules {
        Rules {
            stop: 1.0,
            hesitate: 0.2,
            peek: 1.0,
            reaction: 0.25,
            memory: 4.0,
            ..Rules::default()
        }
    }

    fn see(m: &mut Memory, now: f64, rng: &mut Stream) -> Seen {
        let at = Vec3::new(0.0, 0.0, -10.0);
        let s = Sighting {
            id: 7,
            pos: at,
            point: at,
        };
        let look = Look {
            eye: Vec3::new(0.0, 0.0, 0.0),
            yaw: 0.0,
            pitch: 0.0,
        };
        m.see(&rules(), &s, &look, now, &mut Aim::new(3), rng)
    }

    #[test]
    fn row_round_trips() {
        let m = Memory {
            target_id: 9,
            visible: true,
            hurt_at: 2.5,
            heard_seq: 41,
            grenade_ready: true,
            known_enemy: Vec3::new(1.0, 2.0, 3.0),
            aim_target: 9,
            ..Memory::default()
        };
        assert_eq!(Memory::from_row(&m.to_row()), Some(m));
        assert_eq!(Memory::from_row(&[0.0; 5]), None);
    }

    #[test]
    fn engages_once_then_continues_then_resumes() {
        let mut m = Memory::default();
        let mut rng = Stream::new(5, 0);
        let first = see(&mut m, 1.0, &mut rng);
        assert_eq!(rng.counter, 4);
        assert!(first.events & event::ENGAGED != 0 && first.events & event::STOP != 0);
        assert!(first.react_at > 1.0 && first.hesitate_until > 1.0);
        assert_eq!(see(&mut m, 1.2, &mut rng).events, event::SEEN);
        let again = see(&mut m, 2.2, &mut rng);
        assert_eq!(again.events, event::SEEN | event::REACT);
        assert_eq!(rng.counter, 4);
        assert!(see(&mut m, 9.0, &mut rng).events & event::ENGAGED != 0);
    }

    #[test]
    fn loses_only_a_visible_target() {
        let mut m = Memory::default();
        let mut rng = Stream::new(5, 0);
        let mut aim = Aim::new(3);
        assert_eq!(m.lose(&rules(), 1.0, &mut aim, &mut rng), 0);
        assert_eq!(rng.counter, 0);
        see(&mut m, 1.0, &mut rng);
        rng.counter = 0;
        let e = m.lose(&rules(), 1.5, &mut aim, &mut rng);
        assert_eq!(e, event::LOST | event::PEEK);
        assert_eq!((rng.counter, m.lost_at, m.target_id), (3, 1.5, 7));
    }

    #[test]
    fn a_hit_is_noticed_once() {
        let from = Vec3::new(4.0, 0.0, 0.0);
        let mut m = Memory {
            hurt_pending_at: 2.0,
            hurt_pending_from: from,
            ..Memory::default()
        };
        assert_eq!(m.notice_hurt(1.9), 0);
        assert_eq!(m.notice_hurt(2.1), event::HURT);
        assert_eq!((m.hurt_at, m.known_enemy), (2.1, from));
        assert_eq!(m.notice_hurt(3.0), 0);
    }
}
