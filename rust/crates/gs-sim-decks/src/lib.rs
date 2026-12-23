//! Smash Copter's platforms: the loads on them, one tick of the lean spring, and its stand-ins' walking.
//!
//! The same bits as the game's script (`sc_platforms_physics.gd`, `sc_game_bots.gd`): vectors in `f32`, script floats
//! in `f64`, every line in the script's order. Nothing is kept between calls but the layout.

mod bots;
mod flight;
mod rules;

use gs_sim_math::{Vec3, Xform, clampf, maxf};

pub use bots::{Bot, FLAG_JUMP, FLAG_RING, FLAG_WALK, Living, Ring, Turn, drive};
pub use flight::{Act, Flight, INVERTED, OVER_CEILING, fly};
pub use rules::{Creak, carried, creak, landing, lift, rotor, stick};

/// `ScPlatforms.State`.
pub const STANDING: i32 = 0;
pub const FALLING: i32 = 1;
pub const GONE: i32 = 2;

/// A bridge resting on a bridge resting on a bridge: far past any layout, and a cycle ends.
const MAX_REST: usize = 8;

/// The engine's `Vector2`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

impl Vec2 {
    #[must_use]
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    #[must_use]
    pub fn plus(self, o: Self) -> Self {
        Self::new(self.x + o.x, self.y + o.y)
    }

    #[must_use]
    pub fn minus(self, o: Self) -> Self {
        Self::new(self.x - o.x, self.y - o.y)
    }

    /// `Vector2 * float`: the scalar rounded to `f32` first.
    #[must_use]
    pub fn scale(self, s: f64) -> Self {
        let s = s as f32;
        Self::new(self.x * s, self.y * s)
    }

    /// `Vector2 / float`, a division per component.
    #[must_use]
    pub fn over(self, s: f64) -> Self {
        let s = s as f32;
        Self::new(self.x / s, self.y / s)
    }

    #[must_use]
    pub fn dot(self, o: Self) -> f32 {
        self.x * o.x + self.y * o.y
    }

    #[must_use]
    pub fn length(self) -> f32 {
        self.dot(self).sqrt()
    }

    #[must_use]
    pub fn normalized(self) -> Self {
        let square = self.dot(self);
        if square == 0.0 {
            return self;
        }
        let length = square.sqrt();
        Self::new(self.x / length, self.y / length)
    }
}

/// What never changes about a deck while its field stands.
#[derive(Clone, Copy, Debug, Default)]
pub struct Slab {
    pub centre: Vec3,
    pub half: f64,
    pub footprint: Vec2,
    pub lips: Vec2,
    /// The two decks a bridge rests on; none for a deck on a spring of its own.
    pub supports: Option<[usize; 2]>,
}

/// What moves about a deck.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Deck {
    pub lean: Vec2,
    pub lean_velocity: Vec2,
    pub sink: f64,
    pub sink_velocity: f64,
    pub falling_for: f64,
    pub state: i32,
    pub torque: Vec2,
    pub mass: f64,
}

/// `Deck.normal()`.
#[must_use]
pub fn normal(lean: Vec2) -> Vec3 {
    Vec3::new(
        f64::from(lean.x).sin() as f32,
        1.0,
        f64::from(lean.y).sin() as f32,
    )
    .normalized()
}

fn surface_y(slab: &Slab, deck: &Deck, x: f64, z: f64) -> f64 {
    let n = normal(deck.lean);
    let height = f64::from(slab.centre.y) + deck.sink;
    if f64::from(n.y).abs() < 0.001 {
        return height;
    }
    let x = f64::from((x - f64::from(slab.centre.x)) as f32);
    let z = f64::from((z - f64::from(slab.centre.z)) as f32);
    height - (f64::from(n.x) * x + f64::from(n.z) * z) / f64::from(n.y)
}

/// The transform `_draw` puts on a deck's body.
#[must_use]
pub fn pose(slab: &Slab, deck: &Deck) -> Xform {
    let up = Vec3::new(0.0, 1.0, 0.0);
    let n = normal(deck.lean);
    let axis = up.cross(n);
    let mut out = if f64::from(axis.length()) > 0.0001 {
        Xform::from_axis_angle(axis.normalized(), up.angle_to(n))
    } else {
        Xform::IDENTITY
    };
    out.origin = slab.centre + Vec3::new(0.0, deck.sink as f32, 0.0);
    out
}

/// The config numbers a load needs.
#[derive(Clone, Copy, Debug, Default)]
pub struct LoadRules {
    pub motion_gain: f64,
    pub run_speed: f64,
    pub load_gain: f64,
    /// How far above a surface a prop still weighs on it.
    pub reach: f64,
}

/// `begin_loads`: nothing weighs on anything.
pub fn clear_loads(decks: &mut [Deck]) {
    for deck in decks {
        deck.torque = Vec2::default();
        deck.mass = 0.0;
    }
}

/// `add_load`: a weight on deck `index` at `at`, moving at `motion` over it.
pub fn add_load(
    slabs: &[Slab],
    decks: &mut [Deck],
    rules: &LoadRules,
    index: usize,
    at: Vec3,
    kilos: f64,
    motion: f64,
) {
    lay(slabs, decks, rules, index, at, (kilos, motion), 0);
}

fn lay(
    slabs: &[Slab],
    decks: &mut [Deck],
    rules: &LoadRules,
    index: usize,
    at: Vec3,
    (kilos, motion): (f64, f64),
    depth: usize,
) {
    let (Some(slab), Some(deck)) = (slabs.get(index), decks.get_mut(index)) else {
        return;
    };
    if deck.state != STANDING || depth > MAX_REST {
        return;
    }
    if let Some([near, far]) = slab.supports {
        let (start, end) = (f64::from(slab.lips.x), f64::from(slab.lips.y));
        let length = end - start;
        let share = if length.abs() > 0.001 {
            clampf((f64::from(at.z) - start) / length, 0.0, 1.0)
        } else {
            0.5
        };
        deck.mass += kilos;
        let ends = [
            (near, slab.lips.x, kilos * (1.0 - share)),
            (far, slab.lips.y, kilos * share),
        ];
        for (support, z, part) in ends {
            let at = Vec3::new(at.x, at.y, z);
            lay(slabs, decks, rules, support, at, (part, motion), depth + 1);
        }
        return;
    }
    let offset = Vec2::new(at.x - slab.centre.x, at.z - slab.centre.z);
    let mut gain = 1.0;
    if rules.motion_gain > 0.0 && rules.run_speed > 0.0 {
        gain += rules.motion_gain * clampf(motion / rules.run_speed, 0.0, 1.6);
    }
    let torque = offset.scale(kilos).scale(gain).scale(rules.load_gain);
    deck.torque = deck.torque.plus(torque);
    deck.mass += kilos;
}

/// `index_at`: the first deck not gone whose footprint is under `at`.
#[must_use]
pub fn index_at(slabs: &[Slab], decks: &[Deck], at: Vec3) -> Option<usize> {
    let within = |a: f32, b: f32, half: f32| (f64::from(a) - f64::from(b)).abs() <= f64::from(half);
    slabs.iter().zip(decks).position(|(slab, deck)| {
        deck.state != GONE
            && within(at.x, slab.centre.x, slab.footprint.x)
            && within(at.z, slab.centre.z, slab.footprint.y)
    })
}

/// A prop's dead weight, on whichever deck it is over and near the surface of.
pub fn add_prop(slabs: &[Slab], decks: &mut [Deck], rules: &LoadRules, at: Vec3, kilos: f64) {
    let Some(index) = index_at(slabs, decks, at) else {
        return;
    };
    let surface = surface_y(
        &slabs[index],
        &decks[index],
        f64::from(at.x),
        f64::from(at.z),
    );
    let y = f64::from(at.y);
    if y >= surface - 0.6 && y <= surface + rules.reach {
        add_load(slabs, decks, rules, index, at, kilos, 0.0);
    }
}

/// The config numbers a step needs, `stiffness` already scaled for the round.
#[derive(Clone, Copy, Debug, Default)]
pub struct StepRules {
    pub stiffness: f64,
    pub inertia: f64,
    pub damping: f64,
    pub collapse_lean: f64,
    pub tip_rate: f64,
    pub gravity: f64,
    pub gravity_scale: f64,
    pub fall_seconds: f64,
}

/// What a step did to a deck: its numbers changed, its last normal and sink are to be kept, it is to be drawn.
pub const MOVED: i32 = 1;
pub const KEEP_LAST: i32 = 2;
pub const DRAWN: i32 = 4;

/// What the script does about a deck after a step, in the order the script would have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// It leant too far.
    Leant(usize),
    /// A bridge lost a deck it rests on.
    Unsupported(usize),
    /// It has finished falling.
    Gone(usize),
}

/// `step`: springs and falls first, then the bridges on what those left. Marks what it did to each deck in `marks`.
pub fn step(
    slabs: &[Slab],
    decks: &mut [Deck],
    rules: &StepRules,
    delta: f64,
    marks: &mut Vec<i32>,
) -> Vec<Event> {
    let count = slabs.len().min(decks.len());
    let mut events = Vec::new();
    marks.clear();
    marks.resize(decks.len(), 0);
    for index in 0..count {
        let deck = &mut decks[index];
        match deck.state {
            STANDING if slabs[index].supports.is_none() => {
                marks[index] = MOVED | KEEP_LAST;
                stand(deck, rules, delta);
                if f64::from(deck.lean.length()) >= rules.collapse_lean {
                    deck.state = FALLING;
                    events.push(Event::Leant(index));
                } else {
                    marks[index] |= DRAWN;
                }
            }
            FALLING => {
                marks[index] = MOVED | DRAWN;
                fall(deck, rules, delta);
                if deck.falling_for >= rules.fall_seconds {
                    deck.state = GONE;
                    events.push(Event::Gone(index));
                }
            }
            _ => {}
        }
    }
    for index in 0..count {
        let Some([near, far]) = slabs[index].supports else {
            continue;
        };
        if decks[index].state != STANDING {
            continue;
        }
        let up = |at: usize| at < count && decks[at].state == STANDING;
        if !up(near) || !up(far) {
            decks[index].state = FALLING;
            events.push(Event::Unsupported(index));
            continue;
        }
        decks[index] = rest(slabs, decks, index, [near, far], delta);
        marks[index] = MOVED | KEEP_LAST | DRAWN;
    }
    events
}

fn stand(deck: &mut Deck, rules: &StepRules, delta: f64) {
    let push = deck
        .torque
        .over(rules.inertia)
        .minus(deck.lean.scale(rules.stiffness))
        .minus(deck.lean_velocity.scale(rules.damping));
    deck.lean_velocity = deck.lean_velocity.plus(push.scale(delta));
    deck.lean = deck.lean.plus(deck.lean_velocity.scale(delta));

    let rest = -deck.mass / rules.inertia;
    let mut push = (rest - deck.sink) * rules.stiffness * 2.4;
    push -= deck.sink_velocity * rules.damping * 2.0;
    deck.sink_velocity += push * delta;
    deck.sink = clampf(deck.sink + deck.sink_velocity * delta, -0.6, 0.6);
}

fn fall(deck: &mut Deck, rules: &StepRules, delta: f64) {
    deck.falling_for += delta;
    let axis = if f64::from(deck.lean.length()) > 0.001 {
        deck.lean.normalized()
    } else {
        Vec2::new(1.0, 0.0)
    };
    deck.lean = deck.lean.plus(axis.scale(rules.tip_rate).scale(delta));
    deck.sink_velocity -= rules.gravity * rules.gravity_scale * delta;
    deck.sink += deck.sink_velocity * delta;
}

/// A bridge laid on the lips of the two decks it rests on.
fn rest(slabs: &[Slab], decks: &[Deck], index: usize, ends: [usize; 2], delta: f64) -> Deck {
    let slab = &slabs[index];
    let mut deck = decks[index];
    let [near, far] = ends;
    let (start, end) = (f64::from(slab.lips.x), f64::from(slab.lips.y));
    let x = f64::from(slab.centre.x);
    let high = surface_y(&slabs[near], &decks[near], x, start);
    let low = surface_y(&slabs[far], &decks[far], x, end);
    let length = maxf(end - start, 0.001);
    let middle = (start + end) * 0.5;
    let pitch = clampf((high - low) / length, -1.0, 1.0);
    let roll = (f64::from(decks[near].lean.x) + f64::from(decks[far].lean.x)) * 0.5;
    let (was_lean, was_sink) = (deck.lean, deck.sink);
    deck.lean = Vec2::new(roll as f32, pitch.asin() as f32);
    deck.sink =
        (high + low) * 0.5 - f64::from(slab.centre.y) + pitch * (middle - f64::from(slab.centre.z));
    deck.lean_velocity = deck.lean.minus(was_lean).over(delta);
    deck.sink_velocity = (deck.sink - was_sink) / delta;
    deck
}

#[cfg(test)]
mod tests;
