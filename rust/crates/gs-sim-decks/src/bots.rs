//! Where a stand-in walks: up its leaning deck, or in the showdown toward the nearest enemy by way of the catwalks.

use gs_sim_math::Vec3;

use crate::{Deck, STANDING, Slab, Vec2};

/// It walks rather than runs.
pub const FLAG_WALK: i32 = 1;
/// It jumps: its deck has left the pillar.
pub const FLAG_JUMP: i32 = 2;
/// It is on the showdown's ring, where the script steps it round cover.
pub const FLAG_RING: i32 = 4;

/// Somebody alive: where they are and whose side they are on.
#[derive(Clone, Copy, Debug)]
pub struct Living {
    pub at: Vec3,
    pub side: i32,
}

/// A stand-in to drive: its row among the living, the side it plays for and the deck under it.
#[derive(Clone, Copy, Debug)]
pub struct Bot {
    pub row: usize,
    pub team: i32,
    pub deck: Option<usize>,
}

/// The showdown's ground.
#[derive(Clone, Debug, Default)]
pub struct Ring {
    pub middle: Vec3,
    pub half: f64,
    /// How far out a pad begins, and the mouth of its catwalk.
    pub pad_inner: f64,
    pub pad_mouth: f64,
    /// Each arm's direction from the middle.
    arms: Vec<Vec2>,
}

impl Ring {
    /// From the pads' middles.
    #[must_use]
    pub fn new(middle: Vec3, half: f64, pad_inner: f64, pad_mouth: f64, corners: &[Vec3]) -> Self {
        let arms = corners
            .iter()
            .map(|c| Vec2::new(c.x - middle.x, c.z - middle.z).normalized())
            .collect();
        Self {
            middle,
            half,
            pad_inner,
            pad_mouth,
            arms,
        }
    }

    fn flat(&self, at: Vec3) -> Vec2 {
        Vec2::new(at.x - self.middle.x, at.z - self.middle.z)
    }

    /// `_showdown_zone`; `None` on the ring.
    fn arm(&self, at: Vec3) -> Option<Arm> {
        let flat = self.flat(at);
        if f64::from(flat.x).abs() <= self.half && f64::from(flat.y).abs() <= self.half {
            return None;
        }
        let toward = flat.normalized();
        let (mut index, mut best) = (0, f32::NEG_INFINITY);
        for (at, out) in self.arms.iter().enumerate() {
            let along = toward.dot(*out);
            if along > best {
                (index, best) = (at, along);
            }
        }
        let out = *self.arms.get(index)?;
        let s = f64::from(flat.dot(out));
        Some(Arm {
            index,
            out,
            s,
            pad: s >= self.pad_inner,
        })
    }

    fn on_arm(&self, out: Vec2, along: f64, y: f32) -> Vec3 {
        Vec3::new(
            (f64::from(self.middle.x) + f64::from(out.x) * along) as f32,
            y,
            (f64::from(self.middle.z) + f64::from(out.y) * along) as f32,
        )
    }

    /// `_showdown_goal`, and whether `from` is on the ring.
    #[must_use]
    pub fn goal(&self, from: Vec3, to: Vec3) -> (Vec3, bool) {
        let there = self.arm(to);
        let Some(here) = self.arm(from) else {
            let Some(there) = there else {
                return (to, true);
            };
            let flat = self.flat(from);
            let across = Vec2::new(there.out.y, -there.out.x);
            let along = if f64::from(flat.dot(across)).abs() < 0.8 {
                f64::from(flat.dot(there.out)) + 3.0
            } else {
                self.half - 1.5
            };
            return (self.on_arm(there.out, along, from.y), true);
        };
        let goal = match there {
            Some(there) if there.index == here.index => {
                if here.pad {
                    to
                } else {
                    let ahead = here.s + if there.s > here.s { 3.0 } else { -3.0 };
                    self.on_arm(here.out, ahead, from.y)
                }
            }
            _ if here.pad => self.on_arm(here.out, self.pad_mouth, from.y),
            _ => self.on_arm(here.out, here.s - 3.0, from.y),
        };
        (goal, false)
    }
}

struct Arm {
    index: usize,
    out: Vec2,
    s: f64,
    pad: bool,
}

/// What a stand-in does this tick. `goal` is where it heads for `enemy`, a row among the living.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Turn {
    pub walk: Vec3,
    pub flags: i32,
    pub enemy: Option<usize>,
    pub goal: Vec3,
}

/// One turn per bot. Enemies are looked for only with a `ring`, in the showdown.
#[must_use]
pub fn drive(
    slabs: &[Slab],
    decks: &[Deck],
    living: &[Living],
    bots: &[Bot],
    notice: f64,
    ring: Option<&Ring>,
) -> Vec<Turn> {
    bots.iter()
        .map(|bot| {
            let mut turn = Turn::default();
            let Some(own) = living.get(bot.row) else {
                return turn;
            };
            let under = bot.deck.and_then(|at| slabs.get(at).zip(decks.get(at)));
            if let Some((slab, deck)) = under {
                (turn.walk, turn.flags) = uphill(slab, deck, own.at, notice);
            }
            let Some(ring) = ring else {
                return turn;
            };
            turn.enemy = nearest(living, bot, own.at);
            if let Some(enemy) = turn.enemy {
                let (goal, on_ring) = ring.goal(own.at, living[enemy].at);
                turn.goal = goal;
                turn.flags |= if on_ring { FLAG_RING } else { 0 };
            }
            turn
        })
        .collect()
}

fn uphill(slab: &Slab, deck: &Deck, at: Vec3, notice: f64) -> (Vec3, i32) {
    let tilt = f64::from(deck.lean.length());
    let mut wanted = slab.centre;
    if tilt > notice {
        let lean = Vec3::new(deck.lean.x, 0.0, deck.lean.y).normalized();
        wanted = slab.centre - lean.scale(slab.half).scale(0.4);
    }
    let mut toward = wanted - at;
    toward.y = 0.0;
    let far = f64::from(toward.length());
    let mut flags = if deck.state == STANDING { 0 } else { FLAG_JUMP };
    if far <= 0.6 || far.is_nan() {
        return (Vec3::default(), flags);
    }
    if far < 3.0 || tilt > 0.1 {
        flags |= FLAG_WALK;
    }
    (toward, flags)
}

/// `_nearest_enemy`: the first of the nearest, in the players' order.
fn nearest(living: &[Living], bot: &Bot, from: Vec3) -> Option<usize> {
    let mut best = None;
    let mut closest = f32::INFINITY;
    for (row, other) in living.iter().enumerate() {
        if row == bot.row || other.side == bot.team {
            continue;
        }
        let distance = other.at.distance_to(from);
        if distance < closest {
            closest = distance;
            best = Some(row);
        }
    }
    best
}
