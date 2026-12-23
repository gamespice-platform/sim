//! What a GSBotBrain does with nobody in sight: `_search` (going after or watching for a target
//! it lost), the look and choice of `_listen` (a sound or a hit), and `_pick_waypoint` (where a
//! free bot walks next). All on the mind's [`Memory`], in the script's order and precision.
//! Routes stay with the script, which asks the world for them.

use crate::aim::{Aim, View};
use crate::fight::set_move;
use crate::memory::{Memory, NOWHERE};
use crate::num::{Stream, Vec2, Vec3, scale3};

/// `GSBotBrain.GLANCE`: how long a bot that does not commit looks for what it lost.
pub const GLANCE: f64 = 1.2;
/// `GSBotBrain.HUNT_PLACE_NEAR`.
pub const HUNT_PLACE_NEAR: f64 = 6.0;
/// Places nearer than this are not worth walking to.
const FAR: f64 = 3.0;
const UP: Vec3 = Vec3::new(0.0, 1.0, 0.0);

/// What [`recall`] chose.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    /// Nothing to go after: the bot roams, and nothing changed.
    #[default]
    Roam,
    Search,
    Listen,
    /// Listening, and the script walks it toward the point (a route is the world's to give).
    ListenWalk,
}

/// What a recall changed beyond the view.
pub mod did {
    /// The grenade is thrown and gone.
    pub const THROW: u32 = 1;
    /// The place it was last seen is reached: that memory is dropped.
    pub const SEARCHED: u32 = 2;
    /// The sound and the hit are looked into: both are dropped.
    pub const HEARD_OUT: u32 = 4;
    /// The legs were set.
    pub const LEGS: u32 = 8;
}

/// One recall's inputs.
#[derive(Clone, Copy, Debug)]
pub struct Input {
    pub eye: Vec3,
    pub here: Vec3,
    /// How the target was moving when last seen.
    pub seen_vel: Vec3,
    pub now: f64,
    pub dt: f64,
    /// The profile's memory, seconds.
    pub memory: f64,
    /// Profile: prediction, turn_smooth, turn_rate.
    pub turn: [f64; 3],
}

/// What one recall decided. `legs` holds only with [`did::LEGS`], `at` with [`Kind::ListenWalk`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Recall {
    pub kind: Kind,
    pub did: u32,
    pub legs: Vec2,
}

/// `_act`'s choice between searching, listening and roaming, for a bot no goal ties down.
pub fn choose(m: &Memory, now: f64, memory: f64) -> Kind {
    let hold = |committed: bool| {
        if committed {
            memory
        } else {
            memory.min(GLANCE)
        }
    };
    if m.last_seen_pos != NOWHERE && now - m.last_seen_at <= hold(m.peeking || m.chase_lost) {
        return Kind::Search;
    }
    let noise = m.heard_at.max(m.hurt_at);
    if noise > f64::NEG_INFINITY && now - noise <= hold(m.chase_sound || m.hurt_at >= m.heard_at) {
        return Kind::Listen;
    }
    Kind::Roam
}

/// Searches or listens, whichever [`choose`] says, turning the view `v` and changing the memory.
pub fn recall(m: &mut Memory, aim: &mut Aim, v: &mut View, inp: &Input) -> Recall {
    match choose(m, inp.now, inp.memory) {
        Kind::Search => search(m, aim, v, inp),
        Kind::Listen => listen(m, aim, v, inp),
        _ => Recall::default(),
    }
}

fn look(aim: &mut Aim, v: &mut View, inp: &Input, point: Vec3) {
    let [prediction, smooth, rate] = inp.turn;
    aim.look(v, inp.eye, point, inp.dt, prediction, smooth, rate);
}

fn search(m: &mut Memory, aim: &mut Aim, v: &mut View, inp: &Input) -> Recall {
    let mut out = Recall {
        kind: Kind::Search,
        ..Recall::default()
    };
    let since = inp.now - m.lost_at;
    let drift = scale3(scale3(inp.seen_vel, since.min(1.0)), inp.turn[0]);
    let guess = m.last_seen_pos + scale3(drift, 0.5);
    let flat = Vec2::new(guess.x - inp.here.x, guess.z - inp.here.z);
    let dist = flat.length() as f64;
    if m.grenade_ready && (0.4..=3.0).contains(&since) && (6.0..=25.0).contains(&dist) {
        look(aim, v, inp, guess + scale3(UP, 1.0 + dist * 0.15));
        m.grenade_ready = false;
        out.did = did::THROW;
        return out;
    }
    if dist < 1.5 {
        m.last_seen_pos = NOWHERE;
        out.did = did::SEARCHED;
        return out;
    }
    // As in script: no direction for a spot that is no number.
    let dir = if dist > 0.01 {
        flat.div_scalar(dist)
    } else {
        Vec2::new(0.0, 0.0)
    };
    if m.peeking {
        look(aim, v, inp, guess + scale3(UP, 1.25));
        let side = if since % 1.2 < 0.6 { 1.0 } else { -1.0 };
        let on = dir.scale(if m.chase_lost { 0.6 } else { 0.0 });
        let across = Vec2::new(-dir.y, dir.x).scale(side).scale(0.8);
        out.legs = set_move(v.yaw, on + across);
        out.did = did::LEGS;
    } else if m.chase_lost {
        look(aim, v, inp, inp.eye + Vec3::new(dir.x, 0.0, dir.y));
        out.legs = set_move(v.yaw, dir);
        out.did = did::LEGS;
    } else {
        look(aim, v, inp, guess + scale3(UP, 1.25));
    }
    out
}

/// The point a listening bot turns to: where the last hit came from, or the last sound.
pub fn noise_at(m: &Memory) -> Vec3 {
    if m.hurt_at >= m.heard_at {
        m.hurt_from
    } else {
        m.heard_pos
    }
}

fn listen(m: &mut Memory, aim: &mut Aim, v: &mut View, inp: &Input) -> Recall {
    let mut out = Recall {
        kind: Kind::Listen,
        ..Recall::default()
    };
    let at = noise_at(m);
    if at == NOWHERE {
        return out;
    }
    look(aim, v, inp, at + scale3(UP, 1.25));
    let far = Vec2::new(at.x - inp.here.x, at.z - inp.here.z).length() as f64 > 2.0;
    if far && (m.chase_sound || m.hurt_at >= m.heard_at) {
        out.kind = Kind::ListenWalk;
    } else if !far {
        m.heard_at = f64::NEG_INFINITY;
        m.hurt_at = f64::NEG_INFINITY;
        out.did = did::HEARD_OUT;
    }
    out
}

/// What [`waypoint`] picked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pick {
    /// Nowhere is far enough.
    Nowhere,
    /// The place nearest a known enemy, whose memory is spent.
    Known(Vec3),
    Place(Vec3),
    /// The bot hunts: ask again through [`hunt`] with the nearest enemy, if any.
    Hunt,
}

fn far(points: &[Vec3], here: Vec3) -> impl Iterator<Item = Vec3> + '_ {
    points
        .iter()
        .copied()
        .filter(move |p| p.distance_to(here) as f64 > FAR)
}

/// The far place nearest `to`, the first of equals.
fn nearest(points: &[Vec3], here: Vec3, to: Vec3) -> Option<Vec3> {
    far(points, here).reduce(|best, p| {
        if p.distance_to(to) < best.distance_to(to) {
            p
        } else {
            best
        }
    })
}

/// `_pick_waypoint` up to the hunt: `knowledge` is the profile's map_knowledge.
pub fn waypoint(
    m: &mut Memory,
    points: &[Vec3],
    here: Vec3,
    knowledge: f64,
    rng: &mut Stream,
) -> Pick {
    if far(points, here).next().is_none() {
        return Pick::Nowhere;
    }
    if m.known_enemy != NOWHERE && rng.next_unit() < knowledge {
        let at = nearest(points, here, m.known_enemy).unwrap_or(NOWHERE);
        m.known_enemy = NOWHERE;
        return Pick::Known(at);
    }
    if rng.next_unit() < knowledge * 0.4 {
        return Pick::Hunt;
    }
    any_place(points, here, rng)
}

/// The rest of `_pick_waypoint` for a hunting bot: the place nearest `prey`, or the prey itself
/// where the mesh is sparse; with none alive ([`NOWHERE`]), any place.
pub fn hunt(points: &[Vec3], here: Vec3, prey: Vec3, rng: &mut Stream) -> Pick {
    if prey == NOWHERE {
        return any_place(points, here, rng);
    }
    match nearest(points, here, prey) {
        Some(p) if p.distance_to(prey) as f64 <= HUNT_PLACE_NEAR => Pick::Place(p),
        Some(_) => Pick::Place(prey),
        None => Pick::Nowhere,
    }
}

fn any_place(points: &[Vec3], here: Vec3, rng: &mut Stream) -> Pick {
    let n = far(points, here).count() as i64;
    if n == 0 {
        return Pick::Nowhere;
    }
    let i = rng.next_range_i(0, n - 1);
    far(points, here)
        .nth(i as usize)
        .map_or(Pick::Nowhere, Pick::Place)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(now: f64) -> Input {
        Input {
            eye: Vec3::new(0.0, 1.6, 0.0),
            here: Vec3::new(0.0, 0.0, 0.0),
            seen_vel: Vec3::new(0.0, 0.0, 0.0),
            now,
            dt: 0.05,
            memory: 5.0,
            turn: [0.5, 0.6, 360.0],
        }
    }

    fn lost(at: Vec3) -> Memory {
        Memory {
            last_seen_pos: at,
            last_seen_at: 10.0,
            lost_at: 10.0,
            chase_lost: true,
            ..Memory::default()
        }
    }

    #[test]
    fn an_empty_memory_roams_untouched() {
        let mut m = Memory::default();
        let mut v = View::default();
        let r = recall(&mut m, &mut Aim::new(1), &mut v, &input(1.0));
        assert_eq!(r, Recall::default());
        assert_eq!(m, Memory::default());
        assert_eq!((v.yaw, v.pitch), (0.0, 0.0));
    }

    #[test]
    fn a_chase_walks_on_and_gives_up_at_the_place() {
        let mut m = lost(Vec3::new(0.0, 0.0, -10.0));
        let mut v = View::default();
        let r = recall(&mut m, &mut Aim::new(1), &mut v, &input(10.2));
        assert_eq!((r.kind, r.did), (Kind::Search, did::LEGS));
        assert!(r.legs.y > 0.9);
        let mut m = lost(Vec3::new(0.0, 0.0, -1.0));
        let r = recall(&mut m, &mut Aim::new(1), &mut v, &input(10.2));
        assert_eq!(r.did, did::SEARCHED);
        assert_eq!(m.last_seen_pos, NOWHERE);
    }

    #[test]
    fn a_body_that_is_nowhere_does_not_poison_the_legs() {
        for peeking in [false, true] {
            let mut m = lost(Vec3::new(0.0, 0.0, -10.0));
            m.peeking = peeking;
            let mut inp = input(10.2);
            inp.here.x = f32::NAN;
            let r = recall(&mut m, &mut Aim::new(1), &mut View::default(), &inp);
            assert_eq!((r.kind, r.did), (Kind::Search, did::LEGS));
            assert_eq!((r.legs.x, r.legs.y), (0.0, 0.0), "peeking {peeking}");
        }
    }

    #[test]
    fn a_grenade_is_thrown_once() {
        let mut m = lost(Vec3::new(0.0, 0.0, -10.0));
        m.grenade_ready = true;
        let mut v = View::default();
        let mut aim = Aim::new(1);
        assert_eq!(
            recall(&mut m, &mut aim, &mut v, &input(10.5)).did,
            did::THROW
        );
        assert!(!m.grenade_ready);
        assert_eq!(
            recall(&mut m, &mut aim, &mut v, &input(10.6)).did,
            did::LEGS
        );
    }

    #[test]
    fn an_uncommitted_bot_only_glances() {
        let mut m = lost(Vec3::new(0.0, 0.0, -10.0));
        m.chase_lost = false;
        assert_eq!(choose(&m, 11.2, 5.0), Kind::Search);
        assert_eq!(choose(&m, 11.3, 5.0), Kind::Roam);
    }

    #[test]
    fn a_hit_is_walked_to_and_a_near_sound_is_dropped() {
        let mut m = Memory {
            hurt_at: 10.0,
            hurt_from: Vec3::new(5.0, 0.0, 0.0),
            ..Memory::default()
        };
        let mut v = View::default();
        let mut aim = Aim::new(1);
        let r = recall(&mut m, &mut aim, &mut v, &input(10.5));
        assert_eq!(r.kind, Kind::ListenWalk);
        m.hurt_from = Vec3::new(1.0, 0.0, 0.0);
        let r = recall(&mut m, &mut aim, &mut v, &input(10.6));
        assert_eq!((r.kind, r.did), (Kind::Listen, did::HEARD_OUT));
        assert_eq!(choose(&m, 10.7, 5.0), Kind::Roam);
    }

    #[test]
    fn a_waypoint_goes_to_the_known_enemy_once() {
        let here = Vec3::new(0.0, 0.0, 0.0);
        let places = [
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(10.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 10.0),
        ];
        let mut m = Memory {
            known_enemy: Vec3::new(0.0, 0.0, 12.0),
            ..Memory::default()
        };
        let mut rng = Stream::new(3, 0);
        assert_eq!(
            waypoint(&mut m, &places, here, 1.0, &mut rng),
            Pick::Known(places[2])
        );
        assert_eq!((m.known_enemy, rng.counter), (NOWHERE, 1));
        assert_eq!(
            waypoint(&mut m, &places[..1], here, 1.0, &mut rng),
            Pick::Nowhere
        );
        assert_eq!(rng.counter, 1);
        // No knowledge: one draw against the hunt, one for the place.
        let got = waypoint(&mut m, &places, here, 0.0, &mut rng);
        assert!(got == Pick::Place(places[1]) || got == Pick::Place(places[2]));
        assert_eq!(rng.counter, 3);
    }

    #[test]
    fn a_hunt_ends_at_a_near_place_or_the_prey() {
        let here = Vec3::new(0.0, 0.0, 0.0);
        let places = [Vec3::new(10.0, 0.0, 0.0)];
        let mut rng = Stream::new(3, 0);
        let near = Vec3::new(12.0, 0.0, 0.0);
        let off = Vec3::new(40.0, 0.0, 0.0);
        assert_eq!(hunt(&places, here, near, &mut rng), Pick::Place(places[0]));
        assert_eq!(hunt(&places, here, off, &mut rng), Pick::Place(off));
        assert_eq!(rng.counter, 0);
        assert_eq!(
            hunt(&places, here, NOWHERE, &mut rng),
            Pick::Place(places[0])
        );
        assert_eq!(rng.counter, 1);
    }
}
