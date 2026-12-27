//! What a map's volumes do to one rider in a tick: which pushes start, hold and end, how long a
//! sinking block has been stood on, and whether a hurt volume kills. The moves themselves are the
//! caller's (its motor sweeps the hull), so a tick that needs one is answered in two halves.

use std::collections::BTreeMap;

use super::{Hull, HullVolumes};

/// The kinds [`HullVolumes`] holds for a rider, in the order the script lists them.
pub const PUSH: usize = 0;
pub const GRAVITY: usize = 1;
pub const CONVEYOR: usize = 2;
pub const HURT: usize = 3;
pub const BLOCK: usize = 4;

/// The block under the feet has sunk; its index is [`Rider::last`].
pub const SANK: u32 = 1;
/// A lethal volume; its index is [`Rider::last`].
pub const HURTS: u32 = 2;
/// Pushes act: apply [`Rider::impulses`], [`Rider::base`] and [`Rider::carry`], then ask [`Rider::rest`].
pub const PUSHED: u32 = 4;
/// A conveyor carries: move by [`Rider::belt`], then ask [`Rider::block`] unless [`HURTS`] is set.
pub const CARRIED: u32 = 8;
/// Add [`Rider::fall`] to the upward speed.
pub const FALLS: u32 = 16;

/// Ticks of push history kept: the most a client replays.
const HISTORY: i64 = 256;

const STILL: [f32; 3] = [0.0; 3];

/// What a volume does, beside where it is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Effect {
    /// Metres per second, of a push or a conveyor.
    pub push: [f32; 3],
    /// The gravity scale, the hurt damage or the block's delay.
    pub amount: f64,
    /// A push added once, on entering; with `leave`, on leaving.
    pub once: bool,
    pub leave: bool,
}

/// The body asking, as the tick left it.
#[derive(Clone, Copy, Debug)]
pub struct Body {
    pub hull: Hull,
    pub feet: [f32; 3],
    pub radius: f64,
    /// How far beyond a block's sides the feet still stand on it.
    pub block_reach: f64,
    pub grounded: bool,
}

/// The rules of the tick.
#[derive(Clone, Copy, Debug)]
pub struct Rules {
    pub lethal: f64,
    pub gravity: f64,
    pub delta: f64,
}

/// One rider's memory of the volumes.
#[derive(Clone, Debug)]
pub struct Rider {
    /// By tick: the base push given, and the once pushes the hull was in.
    pushed: BTreeMap<i64, ([f32; 3], Vec<i32>)>,
    on: i64,
    on_time: f64,
    pub last: i64,
    /// Velocities to add in order, each taking a grounded rider off the ground when it points up.
    pub impulses: Vec<[f32; 3]>,
    /// The push to move by this tick, or zero.
    pub base: [f32; 3],
    /// The last tick's push, now the rider's own velocity, or zero.
    pub carry: [f32; 3],
    pub belt: [f32; 3],
    pub fall: f64,
}

impl Default for Rider {
    fn default() -> Self {
        Self {
            pushed: BTreeMap::new(),
            on: -1,
            on_time: 0.0,
            last: -1,
            impulses: Vec::new(),
            base: STILL,
            carry: STILL,
            belt: STILL,
            fall: 0.0,
        }
    }
}

impl Rider {
    /// Forgets the pushes and the block; the last index stays, as the script's does.
    pub fn reset(&mut self) {
        self.pushed.clear();
        self.leave_block();
    }

    /// Whether the last tick left a push to carry on or to answer for: without one, and outside every push volume,
    /// [`Rider::step`] never answers [`PUSHED`].
    pub fn holds_push(&self, tick: i64) -> bool {
        self.pushed.contains_key(&(tick - 1))
    }

    fn leave_block(&mut self) {
        self.on = -1;
        self.on_time = 0.0;
    }

    /// One tick on `volumes`: the flags of what happened. With [`PUSHED`] only the pushes are
    /// answered, since they may move the body the rest asks about.
    pub fn step(&mut self, volumes: &HullVolumes, body: &Body, tick: i64, rules: &Rules) -> u32 {
        if self.push(volumes, &body.hull, tick) {
            return PUSHED;
        }
        self.rest(volumes, body, rules)
    }

    /// The pushes; true when the caller has something to apply.
    fn push(&mut self, volumes: &HullVolumes, hull: &Hull, tick: i64) -> bool {
        let pushes = volumes.of(PUSH);
        if pushes.is_empty() {
            return false;
        }
        let ids = volumes.hits(PUSH, hull);
        if ids.is_empty() && self.pushed.is_empty() {
            return false;
        }
        let effect = |i: i32| usize::try_from(i).ok().and_then(|i| pushes.get(i));
        let mut base = STILL;
        let mut once = Vec::new();
        for &i in &ids {
            let e = pushes[i as usize].effect;
            if e.once {
                once.push(i);
            } else {
                for (sum, push) in base.iter_mut().zip(e.push) {
                    *sum += push;
                }
            }
        }
        let nothing = (STILL, Vec::new());
        let (was, was_once) = self.pushed.get(&(tick - 1)).unwrap_or(&nothing);
        self.impulses.clear();
        for &i in &once {
            let e = pushes[i as usize].effect;
            if !was_once.contains(&i) && !e.leave {
                self.impulses.push(e.push);
            }
        }
        for &i in was_once {
            // The ids are the last tick's; a map change in between can leave one past the end.
            if let Some(v) = effect(i)
                && !once.contains(&i)
                && v.effect.leave
            {
                self.impulses.push(v.effect.push);
            }
        }
        self.carry = if base == STILL { *was } else { STILL };
        self.base = base;
        if base != STILL || !once.is_empty() {
            self.pushed.insert(tick, (base, once));
        } else {
            self.pushed.remove(&tick);
        }
        if self.pushed.len() as i64 > HISTORY {
            self.pushed.retain(|t, _| *t >= tick - HISTORY);
        }
        !self.impulses.is_empty() || self.base != STILL || self.carry != STILL
    }

    /// The tick after the pushes: gravity or a conveyor, then hurt, then the block. `body.hull` is
    /// the one the tick began with; the feet and the ground are as the pushes left them.
    pub fn rest(&mut self, volumes: &HullVolumes, body: &Body, rules: &Rules) -> u32 {
        let mut out = 0;
        if !body.grounded {
            if let Some(i) = volumes.first_on(GRAVITY, &body.hull, body.feet, body.radius) {
                let scale = volumes.of(GRAVITY)[i].effect.amount;
                self.fall = (1.0 - scale) * rules.gravity * rules.delta;
                out |= FALLS;
            }
        } else if let Some(i) = volumes.first_on(CONVEYOR, &body.hull, body.feet, body.radius) {
            self.belt = volumes.of(CONVEYOR)[i].effect.push;
            out |= CARRIED;
        }
        let hurt = volumes
            .of(HURT)
            .iter()
            .position(|v| v.bounds.intersects(&body.hull) && v.effect.amount >= rules.lethal);
        if let Some(i) = hurt {
            self.last = i as i64;
            self.on = -1;
            return out | HURTS;
        }
        if out & CARRIED != 0 {
            return out;
        }
        out | self.block(volumes, body, rules.delta)
    }

    /// Counts the time on the block under the feet: [`SANK`] when it has gone, else 0.
    pub fn block(&mut self, volumes: &HullVolumes, body: &Body, delta: f64) -> u32 {
        let under = if body.grounded {
            volumes.first_on(BLOCK, &body.hull, body.feet, body.block_reach)
        } else {
            None
        };
        let Some(i) = under else {
            self.leave_block();
            return 0;
        };
        if self.on != i as i64 {
            self.on = i as i64;
            self.on_time = 0.0;
        }
        self.on_time += delta;
        if self.on_time >= volumes.of(BLOCK)[i].effect.amount {
            self.last = i as i64;
            self.leave_block();
            return SANK;
        }
        0
    }
}
