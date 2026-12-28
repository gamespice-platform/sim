//! A bot at the wheel: whom it leads, the way round what stands in the road, the street route, the run up the ramp with
//! its turns, and the backing off a wall. `Mind` is what it keeps from tick to tick; `Mind::steer` is one tick.
//!
//! Vectors are single precision in the engine's order, numbers double, as the script this came from had them.

use crate::ramp::{Ramp, Spot, near, wide};
use crate::roads::Roads;

const HORN_ALIGNMENT: f64 = 0.85;
const HALF_LANE: f64 = 4.0;
const BACK_OFF_THROTTLE: f64 = 0.9;
const STREET_REPLAN_MOVED: f64 = 6.0;
const STREET_PASSED: f64 = 3.5;
const STREET_RAMP_NEAR: f64 = 24.0;
const PARKED_ON_WAYPOINT: f64 = 1.0;
const RAMP_FACING_AWAY: f64 = 110.0;
const RAMP_TURN_APPROACH: f64 = 8.0;
const RAMP_TURN_ARRIVE: f64 = 2.0;
const RAMP_TURN_MARGIN: f64 = 0.8;
const RAMP_TURN_REACH: f64 = 8.0;
const RAMP_TURN_ACROSS: f64 = 2.5;
const RAMP_TURN_DONE: f64 = 20.0;
const RAMP_TURN_NEARLY: f64 = 2.0;
const RAMP_TURN_AGAIN: f64 = 60.0;
const RAMP_LINED_X: f64 = 1.0;
const RAMP_LINED_OFF: f64 = 35.0;
const RAMP_LINE_RADIUS: f64 = 12.0;
const RAMP_LINE_BACK_TO: f64 = 9.0;
const RAMP_LINE_COMMIT: f64 = 4.0;
const RAMP_LINE_STEEPEST: f64 = 35.0;
const RAMP_LINE_STEER: f64 = 15.0;
const RAMP_LINE_SLOW: f64 = 4.0;
const RAMP_EDGE_CHECK: f64 = 10.0;
const RAMP_EDGE_X: f64 = 1.5;
const RAMP_LEG_STILL: f64 = 0.8;
const RAMP_LEG_SETTLE: f64 = 0.2;
const RAMP_LEG_STALL: f64 = 0.6;
const RAMP_LEG_FREE: f64 = 0.4;
const RAMP_LEG_LONGEST: f64 = 3.0;
const RAMP_LEG_MOVED: f64 = 0.4;
const RAMP_TURN_GIVE_UP: f64 = 12.0;
const RAMP_TURN_REST: f64 = 8.0;
const RAMP_BACK_FROM: f64 = 110.0;
const RAMP_BACK_TO: f64 = 15.0;
const RAMP_LINED_UP: f64 = 35.0;
const RAMP_BACK_LONGEST: f64 = 2.5;
const RAMP_FORWARD_LONGEST: f64 = 1.5;
const RAMP_TURN_THROTTLE: f64 = 0.7;
/// Half a bus's length and half its width, and the clear floor its ends want.
const BUS_HALF_LENGTH: f32 = 3.2;
const BUS_HALF_ACROSS: f32 = 1.5;
/// The way up the ramp.
const UP_THE_RAMP: Spot = [0.0, 0.0, -1.0];

fn add(a: Spot, b: Spot) -> Spot {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn less(a: Spot, b: Spot) -> Spot {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn times(a: Spot, by: f64) -> Spot {
    let by = near(by);
    [a[0] * by, a[1] * by, a[2] * by]
}

fn dot(a: Spot, b: Spot) -> f64 {
    wide(a[0] * b[0] + a[1] * b[1] + a[2] * b[2])
}

fn square(a: Spot) -> f32 {
    a[0] * a[0] + a[1] * a[1] + a[2] * a[2]
}

fn length(a: Spot) -> f64 {
    wide(square(a).sqrt())
}

fn unit(a: Spot) -> Spot {
    let square = square(a);
    if square == 0.0 {
        return [0.0; 3];
    }
    let length = square.sqrt();
    [a[0] / length, a[1] / length, a[2] / length]
}

fn cross(a: Spot, b: Spot) -> Spot {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn flat(a: Spot) -> Spot {
    [a[0], 0.0, a[2]]
}

fn sign(of: f64) -> f64 {
    if of > 0.0 {
        1.0
    } else if of < 0.0 {
        -1.0
    } else {
        0.0
    }
}

/// 1 where `yes`, -1 where not.
fn side(yes: bool) -> f64 {
    if yes { 1.0 } else { -1.0 }
}

/// The angle whose cosine is `cosine`, in degrees.
fn degrees(cosine: f64) -> f64 {
    cosine.clamp(-1.0, 1.0).acos().to_degrees()
}

/// A bus as its body stands: `forward` and `right` are its basis's own, not flattened.
#[derive(Clone, Copy, Debug, Default)]
pub struct Bus {
    pub at: Spot,
    pub forward: Spot,
    pub right: Spot,
    pub velocity: Spot,
    pub spin: Spot,
}

impl Bus {
    fn speed(&self) -> f64 {
        length(self.velocity)
    }

    /// Its forward and right on the floor, each a metre long, or nothing for a bus on its nose.
    fn heading(&self) -> Option<(Spot, Spot)> {
        let forward = flat(self.forward);
        if length(forward) < 0.01 {
            return None;
        }
        Some((unit(forward), unit(flat(self.right))))
    }
}

/// The settings a bot drives by.
#[derive(Clone, Copy, Debug, Default)]
pub struct Knobs {
    pub top_speed: f64,
    pub aim_past: f64,
    pub horn_range: f64,
    pub steer_clearance: f64,
    pub ramp_speed: f64,
    pub ramp_leg_speed: f64,
    pub unwedge_after: f64,
    pub unwedge_seconds: f64,
    pub route_replan: f64,
    /// How much more eager and how much better at leading than a medium bot.
    pub aggression: f64,
    pub prediction: f64,
}

/// What a tick knows of the bowl.
pub struct Field<'a> {
    pub roads: &'a Roads,
    pub ramp: &'a Ramp,
    /// The bowl is a district with streets.
    pub streets: bool,
}

/// What a bot asks of the game while it steers.
pub trait Asks {
    /// The way through the streets.
    fn street(&mut self, from: Spot, to: Spot) -> Vec<Spot>;
    /// The nearest block in the lane ahead: where from, which way, how far, how far the goal is, half the lane.
    fn block(
        &mut self,
        at: Spot,
        forward: Spot,
        reach: f64,
        to_goal: f64,
        half: f64,
    ) -> Option<Spot>;
}

/// What the pedals and the wheel get.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pedals {
    pub throttle: f64,
    pub steer: f64,
    pub brake: f64,
}

/// What a bot does this tick: hold these pedals, or drive a route no faster than `speed`.
#[derive(Clone, Debug, PartialEq)]
pub enum Go {
    Hold(Pedals),
    Route { stops: Vec<Spot>, speed: f64 },
}

fn hold(throttle: f64, steer: f64) -> Option<Go> {
    Some(Go::Hold(Pedals {
        throttle,
        steer,
        brake: 0.0,
    }))
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Approach,
    Legs,
    Line,
}

/// A turn at the ramp's foot.
#[derive(Clone, Copy, Debug)]
struct Plan {
    phase: Phase,
    reverse: bool,
    settling: bool,
    held: f64,
    sense: f64,
    centre: Spot,
    age: f64,
    leg_from: Option<Spot>,
}

#[derive(Clone, Debug)]
struct Street {
    age: f64,
    to: Spot,
    path: Vec<Spot>,
}

/// What a bot keeps between ticks. `stuck` is how long its bus has asked and not moved, which the caller counts.
#[derive(Clone, Debug, Default)]
pub struct Mind {
    pub stuck: f64,
    pub back_left: f64,
    back_forward: bool,
    street: Option<Street>,
    block: Option<(Spot, f64)>,
    backing: Option<(bool, f64)>,
    turning: Option<Plan>,
    rest: f64,
}

/// How the bus stands to the ramp's line this tick.
struct Stand {
    forward: Spot,
    right: Spot,
    /// Degrees off the way up.
    off: f64,
    /// Metres before the ramp's foot.
    out: f64,
    speed: f64,
    /// Where across the line it would come straight.
    settles: f64,
    lined: bool,
}

impl Mind {
    /// A new round: everything but the street route, the block it goes round and a backing off under way.
    pub fn reset(&mut self) {
        self.stuck = 0.0;
        self.back_forward = false;
        self.backing = None;
        self.turning = None;
        self.rest = 0.0;
    }

    /// Whether it is turning at the ramp, for a tool that watches.
    pub fn is_turning(&self) -> bool {
        self.turning.is_some()
    }

    /// The street route it keeps.
    pub fn route(&self) -> &[Spot] {
        self.street.as_ref().map_or(&[], |s| &s.path)
    }

    /// One tick at the wheel after a quarry at `quarry` running at `run`. The answer, and whether to sound the horn.
    #[allow(clippy::too_many_arguments)]
    pub fn steer(
        &mut self,
        bus: &Bus,
        quarry: Spot,
        run: Spot,
        knobs: &Knobs,
        field: &Field,
        asks: &mut impl Asks,
        delta: f64,
    ) -> (Go, bool) {
        let target = add(quarry, lead(bus, quarry, run, knobs));
        let line = flat(less(target, bus.at));
        let far = length(line) > 0.5;
        let beyond = if far {
            add(target, times(unit(line), knobs.aim_past))
        } else {
            target
        };
        let horn = horn(bus, line, knobs);
        let bound = self.bound(bus, beyond, field, delta);
        let mut pace = knobs.top_speed * (1.0 + 0.4 * knobs.aggression).clamp(0.5, 1.0);
        if bound {
            pace = pace.min(knobs.ramp_speed);
        }
        let go = if field.streets && !bound {
            self.through_streets(bus, quarry, beyond, pace, knobs, asks, delta)
        } else {
            self.across_floor(bus, beyond, line, bound, pace, knobs, field, delta)
        };
        (go, horn)
    }

    #[allow(clippy::too_many_arguments)]
    fn through_streets(
        &mut self,
        bus: &Bus,
        quarry: Spot,
        beyond: Spot,
        mut pace: f64,
        knobs: &Knobs,
        asks: &mut impl Asks,
        delta: f64,
    ) -> Go {
        let mut path = self.street_path(bus, quarry, knobs, asks, delta);
        let head = path.first().copied().unwrap_or(beyond);
        let round = self.round_blocks(bus, head, beyond, &mut pace, asks);
        if round != head {
            path.insert(0, round);
        }
        let toward = path.first().copied().unwrap_or(beyond);
        if let Some(go) = self.back_off(bus, toward, knobs, delta) {
            return go;
        }
        path.push(beyond);
        Go::Route {
            stops: path,
            speed: pace,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn across_floor(
        &mut self,
        bus: &Bus,
        beyond: Spot,
        line: Spot,
        bound: bool,
        pace: f64,
        knobs: &Knobs,
        field: &Field,
        delta: f64,
    ) -> Go {
        let mut aim = field
            .ramp
            .steer_around(field.roads, bus.at, beyond, knobs.steer_clearance);
        if length(flat(less(aim, bus.at))) < PARKED_ON_WAYPOINT
            && bus.speed() < 1.0
            && length(line) > 0.5
        {
            aim = add(bus.at, times(unit(line), knobs.steer_clearance));
            aim[1] = beyond[1];
        }
        if bound {
            if let Some(go) = self.turn_round(bus, knobs, field, delta) {
                return go;
            }
            if let Some(go) = self.turn_toward(bus, aim, field.ramp, delta) {
                return go;
            }
        } else {
            if let Some(go) = self.back_off(bus, aim, knobs, delta) {
                return go;
            }
            self.backing = None;
            self.turning = None;
        }
        let mut stops = vec![aim];
        if !bound && length(flat(less(aim, beyond))) > 0.5 {
            stops.push(beyond);
        }
        Go::Route { stops, speed: pace }
    }

    /// Whether it makes for the ramp: not while it rests from a turn it gave up, nor from streets away.
    fn bound(&mut self, bus: &Bus, beyond: Spot, field: &Field, delta: f64) -> bool {
        let bound = field.ramp.bound(bus.at, beyond);
        if self.rest > 0.0 {
            self.rest -= delta;
            return false;
        }
        bound && !(field.streets && length(less(bus.at, field.ramp.foot)) > STREET_RAMP_NEAR)
    }

    /// The street route to the quarry, planned again when old or when the quarry has moved, less the corners passed.
    fn street_path(
        &mut self,
        bus: &Bus,
        quarry: Spot,
        knobs: &Knobs,
        asks: &mut impl Asks,
        delta: f64,
    ) -> Vec<Spot> {
        let mut held = self.street.take().unwrap_or(Street {
            age: f64::INFINITY,
            to: quarry,
            path: Vec::new(),
        });
        held.age += delta;
        if held.path.is_empty()
            || held.age >= knobs.route_replan
            || length(less(held.to, quarry)) > STREET_REPLAN_MOVED
        {
            held = Street {
                age: 0.0,
                to: quarry,
                path: asks.street(bus.at, quarry),
            };
        }
        let passed = held
            .path
            .iter()
            .take_while(|at| length(flat(less(**at, bus.at))) < STREET_PASSED)
            .count();
        held.path.drain(..passed);
        let path = held.path.clone();
        self.street = Some(held);
        path
    }

    /// `aim`, or the point beside the block in the lane, on the side it chose first. Slows `pace` before one.
    fn round_blocks(
        &mut self,
        bus: &Bus,
        aim: Spot,
        goal: Spot,
        pace: &mut f64,
        asks: &mut impl Asks,
    ) -> Spot {
        let forward = flat(bus.forward);
        if length(forward) < 0.01 {
            return aim;
        }
        let forward = unit(forward);
        let right = [-forward[2], 0.0, forward[0]];
        let to_goal = length(flat(less(goal, bus.at)));
        let reach = (bus.speed() * 1.2).max(12.0);
        let Some(block) = asks.block(bus.at, forward, reach, to_goal, HALF_LANE) else {
            return aim;
        };
        let ahead = dot(flat(less(block, bus.at)), forward);
        *pace = pace.min(4.0 + ahead * 0.8);
        let room = 5.0;
        let held = self
            .block
            .filter(|(at, side)| *side != 0.0 && length(less(*at, block)) <= 1.0);
        let side = match held {
            Some((_, side)) => side,
            None => {
                let left = square(less(less(block, times(right, room)), aim));
                let other = square(less(add(block, times(right, room)), aim));
                let side = side(left >= other);
                self.block = Some((block, side));
                side
            }
        };
        let mut detour = add(block, times(times(right, room), side));
        detour[1] = aim[1];
        detour
    }

    /// Backs off, or forward the next time, once the bus has stood long enough.
    fn back_off(&mut self, bus: &Bus, toward: Spot, knobs: &Knobs, delta: f64) -> Option<Go> {
        if self.stuck <= 0.0 {
            self.back_forward = false;
        }
        if self.back_left <= 0.0 {
            if self.stuck < knobs.unwedge_after {
                return None;
            }
            self.back_left = knobs.unwedge_seconds;
        }
        self.back_left -= delta;
        if self.back_left <= 0.0 {
            self.back_left = 0.0;
            if self.stuck >= knobs.unwedge_after {
                self.back_forward = !self.back_forward;
            }
            return None;
        }
        let side = side(dot(flat(bus.right), flat(less(toward, bus.at))) >= 0.0);
        if self.back_forward {
            hold(BACK_OFF_THROTTLE, side)
        } else {
            hold(-BACK_OFF_THROTTLE, -side)
        }
    }

    /// Turns the bus to `aim` in short goes back and forward while it faces too far off it.
    fn turn_toward(&mut self, bus: &Bus, aim: Spot, ramp: &Ramp, delta: f64) -> Option<Go> {
        let forward = flat(bus.forward);
        let to = flat(less(aim, bus.at));
        if length(forward) < 0.01 || length(to) < 0.5 {
            self.backing = None;
            return None;
        }
        let wanted = unit(to);
        let off = degrees(dot(wanted, unit(forward)));
        let (mut reverse, mut held) = match self.backing {
            None => {
                let limit = if ramp.lining_up(bus.at) {
                    RAMP_LINED_UP
                } else {
                    RAMP_BACK_FROM
                };
                if off < limit {
                    return None;
                }
                (true, 0.0)
            }
            Some(_) if off < RAMP_BACK_TO => {
                self.backing = None;
                return None;
            }
            Some(going) => going,
        };
        held += delta;
        if held
            > (if reverse {
                RAMP_BACK_LONGEST
            } else {
                RAMP_FORWARD_LONGEST
            })
        {
            reverse = !reverse;
            held = 0.0;
        }
        self.backing = Some((reverse, held));
        let toward = side(dot(wanted, unit(flat(bus.right))) >= 0.0);
        if reverse {
            hold(-RAMP_TURN_THROTTLE, -toward)
        } else {
            hold(RAMP_TURN_THROTTLE, toward)
        }
    }

    /// The turn at the ramp's foot: out to a clear circle, legs back and forward, then the line up.
    fn turn_round(&mut self, bus: &Bus, knobs: &Knobs, field: &Field, delta: f64) -> Option<Go> {
        let Some((forward, right)) = bus.heading() else {
            self.turning = None;
            return None;
        };
        let across = wide(bus.at[0]);
        let toward_line = if across.abs() > 0.01 {
            -sign(across)
        } else {
            0.0
        };
        let slant = (wide(forward[0]) * toward_line).atan2(-wide(forward[2]));
        let settles = across.abs() - sign(slant) * RAMP_LINE_RADIUS * (1.0 - slant.cos());
        let off = degrees(dot(forward, UP_THE_RAMP));
        let stand = Stand {
            forward,
            right,
            off,
            out: wide(bus.at[2]) - field.ramp.foot_z(),
            speed: dot(bus.velocity, forward),
            settles,
            lined: settles.abs() <= RAMP_LINED_X && off <= RAMP_LINED_OFF,
        };
        let mut plan = match self.turning {
            Some(plan) => plan,
            None => {
                let plan = begin(bus, &stand, field)?;
                self.backing = None;
                plan
            }
        };
        plan.age += delta;
        if plan.age > RAMP_TURN_GIVE_UP {
            self.turning = None;
            self.rest = RAMP_TURN_REST;
            return None;
        }
        plan.held += delta;
        if plan.phase == Phase::Approach {
            let to_centre = flat(less(plan.centre, bus.at));
            if !arrived(bus, &stand, &plan, to_centre, field.roads) {
                self.turning = Some(plan);
                let stop = field.ramp.steer_around(
                    field.roads,
                    bus.at,
                    plan.centre,
                    knobs.steer_clearance,
                );
                return Some(Go::Route {
                    stops: vec![stop],
                    speed: knobs.top_speed.min(RAMP_TURN_APPROACH),
                });
            }
            plan.begin_legs(bus.at, &stand, to_centre);
        }
        plan.next_phase(&stand);
        let pedals = if plan.phase == Phase::Line {
            plan.line(bus, &stand, knobs, field.roads)
        } else {
            Some(plan.legs(bus, &stand, knobs, field.roads))
        };
        self.turning = pedals.map(|_| plan);
        pedals.map(Go::Hold)
    }
}

/// A plan for a bus that faces away from the ramp, or that has rolled past its edge beside the line.
fn begin(bus: &Bus, stand: &Stand, field: &Field) -> Option<Plan> {
    let (phase, reverse) = if stand.off >= RAMP_FACING_AWAY {
        (Phase::Approach, false)
    } else if stand.out < 0.0
        && stand.out > -RAMP_EDGE_CHECK
        && wide(bus.at[0]).abs() > RAMP_EDGE_X
        && field.ramp.lining_up(bus.at)
        && stand.speed > 0.0
    {
        (Phase::Line, true)
    } else {
        return None;
    };
    Some(Plan {
        phase,
        reverse,
        settling: reverse && stand.speed > RAMP_LEG_STILL,
        held: 0.0,
        sense: 1.0,
        centre: field.ramp.turn_point(field.roads),
        age: 0.0,
        leg_from: None,
    })
}

fn arrived(bus: &Bus, stand: &Stand, plan: &Plan, to_centre: Spot, roads: &Roads) -> bool {
    let left = length(to_centre);
    left < RAMP_TURN_ARRIVE
        || (left < RAMP_TURN_ARRIVE * 2.0 && dot(stand.forward, to_centre) < 0.0)
        || (stand.out > wide(BUS_HALF_LENGTH) + RAMP_TURN_MARGIN
            && stand.speed > 0.5
            && !end_blocked(bus, stand, false, Some(plan.centre), roads))
}

/// Whether the end the bus goes toward would meet something, or leave the turning circle round `centre`.
fn end_blocked(
    bus: &Bus,
    stand: &Stand,
    reverse: bool,
    centre: Option<Spot>,
    roads: &Roads,
) -> bool {
    let lead = times(stand.forward, 3.2 * side(!reverse));
    let velocity = flat(bus.velocity);
    for across in [-BUS_HALF_ACROSS, 0.0, BUS_HALF_ACROSS] {
        let arm = add(lead, times(stand.right, wide(across)));
        let point = add(bus.at, arm);
        let moving = flat(add(velocity, cross(bus.spin, arm)));
        if length(moving) < 0.2 {
            continue;
        }
        let ahead = add(point, times(unit(moving), RAMP_TURN_MARGIN));
        if roads.clear_at([ahead[0], ahead[2]]) < RAMP_TURN_MARGIN {
            return true;
        }
        if let Some(centre) = centre {
            let from = flat(less(point, centre));
            if length(from) > RAMP_TURN_REACH && dot(moving, from) > 0.0 {
                return true;
            }
        }
    }
    centre.is_some_and(|centre| {
        let across = wide(bus.at[0]) - wide(centre[0]);
        across.abs() > RAMP_TURN_ACROSS && wide(velocity[0]) * across > 0.0
    })
}

impl Plan {
    /// Turns the other way along, letting the bus come to rest first.
    fn flip(&mut self) {
        self.reverse = !self.reverse;
        self.held = 0.0;
        self.settling = true;
    }

    fn begin_legs(&mut self, at: Spot, stand: &Stand, to_centre: Spot) {
        self.phase = Phase::Legs;
        self.held = 0.0;
        self.leg_from = Some(at);
        self.sense = if dot(stand.forward, UP_THE_RAMP) > -0.985 {
            side(dot(UP_THE_RAMP, stand.right) >= 0.0)
        } else {
            side(dot(to_centre, stand.right) >= 0.0)
        };
        self.reverse = if stand.speed.abs() > 0.5 {
            stand.speed < 0.0
        } else {
            dot(stand.forward, to_centre) < 0.0
        };
    }

    fn next_phase(&mut self, stand: &Stand) {
        if self.phase == Phase::Legs {
            let nearly = stand.off < RAMP_LINED_OFF && stand.settles.abs() < RAMP_TURN_NEARLY;
            if stand.off < RAMP_TURN_DONE || nearly {
                self.phase = Phase::Line;
                self.held = 0.0;
                self.settling = true;
                self.reverse = stand.out < RAMP_LINE_COMMIT && !stand.lined;
            }
        } else if stand.off > RAMP_TURN_AGAIN {
            self.phase = Phase::Legs;
            self.sense = side(dot(UP_THE_RAMP, stand.right) >= 0.0);
            self.flip();
        }
    }

    /// Up the line, or back from the foot to get on it. Nothing once the bus is on the ramp.
    fn line(&mut self, bus: &Bus, stand: &Stand, knobs: &Knobs, roads: &Roads) -> Option<Pedals> {
        if stand.out < 0.0 && !self.reverse && !self.settling {
            return None;
        }
        if !self.settling {
            let stalled = self.held > RAMP_LEG_STALL && stand.speed.abs() < 0.3;
            let change = if self.reverse {
                stand.out >= RAMP_LINE_BACK_TO
                    || (stand.out > 0.0 && end_blocked(bus, stand, true, None, roads))
                    || stalled
            } else {
                (!stand.lined && stand.out < RAMP_LINE_COMMIT) || stalled
            };
            if change {
                self.flip();
            }
        }
        let mut pedals = Pedals::default();
        if self.settling {
            pedals.brake = 1.0;
            if stand.speed.abs() < RAMP_LEG_STILL && self.held > RAMP_LEG_SETTLE {
                self.settling = false;
                self.held = 0.0;
            }
        } else if self.reverse {
            let angle = degrees(dot(UP_THE_RAMP, stand.forward));
            let toward = side(dot(UP_THE_RAMP, stand.right) >= 0.0);
            pedals.steer = -toward * (angle / 20.0).clamp(0.0, 1.0);
            if stand.speed.abs() < knobs.ramp_leg_speed {
                pedals.throttle = -1.0;
            }
        } else {
            pedals = up_the_line(bus.at, stand, knobs);
        }
        Some(pedals)
    }

    fn legs(&mut self, bus: &Bus, stand: &Stand, knobs: &Knobs, roads: &Roads) -> Pedals {
        if !self.settling {
            let stopped = self.held > RAMP_LEG_STALL && stand.speed.abs() < 0.3;
            let bounds = (self.held > RAMP_LEG_FREE).then_some(self.centre);
            let from = self.leg_from.unwrap_or(bus.at);
            let moved = length(less(bus.at, from)) > RAMP_LEG_MOVED;
            if (moved && end_blocked(bus, stand, self.reverse, bounds, roads))
                || stopped
                || self.held > RAMP_LEG_LONGEST
            {
                self.flip();
            }
        }
        let mut pedals = Pedals {
            steer: if self.reverse {
                -self.sense
            } else {
                self.sense
            },
            ..Pedals::default()
        };
        if self.settling {
            pedals.brake = 1.0;
            if stand.speed.abs() < RAMP_LEG_STILL && self.held > RAMP_LEG_SETTLE {
                self.settling = false;
                self.held = 0.0;
                self.leg_from = Some(bus.at);
            }
        } else if stand.speed.abs() < knobs.ramp_leg_speed {
            pedals.throttle = if self.reverse {
                -1.0
            } else {
                RAMP_TURN_THROTTLE
            };
        }
        pedals
    }
}

/// Forward onto the ramp's line and along it.
fn up_the_line(at: Spot, stand: &Stand, knobs: &Knobs) -> Pedals {
    let x = wide(at[0]);
    let across = (1.0 - x.abs() / RAMP_LINE_RADIUS)
        .clamp(-1.0, 1.0)
        .acos()
        .min(RAMP_LINE_STEEPEST.to_radians());
    let wanted = add(
        times(UP_THE_RAMP, across.cos()),
        times([near(-sign(x)), 0.0, 0.0], across.sin()),
    );
    let turn = degrees(dot(wanted, stand.forward));
    let toward = side(dot(wanted, stand.right) >= 0.0);
    let fast = if stand.lined {
        knobs.ramp_speed
    } else {
        RAMP_LINE_SLOW
    };
    let mut pedals = Pedals {
        steer: toward * (turn / RAMP_LINE_STEER).clamp(0.0, 1.0),
        ..Pedals::default()
    };
    if stand.speed < fast {
        pedals.throttle = RAMP_TURN_THROTTLE;
    } else if stand.speed > fast + 1.0 {
        pedals.brake = 0.5;
    }
    pedals
}

/// How far ahead of the quarry to aim: as far as it runs before the bus is there, by the bot's skill against medium's.
pub fn lead(bus: &Bus, quarry: Spot, run: Spot, knobs: &Knobs) -> Spot {
    let away = length(less(quarry, bus.at));
    let ahead = (away / knobs.top_speed.max(1.0)).min(2.0);
    times(times(flat(run), ahead), knobs.prediction)
}

fn horn(bus: &Bus, line: Spot, knobs: &Knobs) -> bool {
    let away = length(line);
    let forward = flat(bus.forward);
    away < knobs.horn_range
        && away > 0.5
        && length(forward) > 0.01
        && dot(unit(forward), unit(line)) > HORN_ALIGNMENT
}

/// What the unstick clock asks for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Free {
    #[default]
    Nothing,
    /// Break what is under the bus.
    Clear,
    /// The same, and try the hop: `Clock::hopped` is set already.
    Hop,
    /// The same, and put it back on its start line.
    Restart,
}

/// The settings of the unstick clock.
#[derive(Clone, Copy, Debug, Default)]
pub struct Patience {
    pub pinned_radius: f64,
    pub pinned_seconds: f64,
    pub break_seconds: f64,
    pub hop_seconds: f64,
    pub reset_seconds: f64,
}

/// How long a bus has gone nowhere, and how long it has lain on its roof.
#[derive(Clone, Copy, Debug, Default)]
pub struct Clock {
    pinned: Option<(Spot, f64)>,
    hopped: bool,
    inverted: f64,
}

/// How long a bus lies on its roof before it is set upright.
const UPRIGHT_AFTER: f64 = 2.0;

impl Clock {
    /// One tick of a bus asked to go (`asking`) at `at`. `stuck` is the bot's own count, held here for both.
    /// `can_hop` is whether the bus stands on its wheels: one that cannot hop still counts as having tried.
    #[allow(clippy::too_many_arguments)]
    pub fn unstick(
        &mut self,
        stuck: &mut f64,
        asking: bool,
        at: Spot,
        speed: f64,
        can_hop: bool,
        by: &Patience,
        delta: f64,
    ) -> Free {
        let pinned = match self.pinned {
            Some((from, held)) if asking && length(less(at, from)) <= by.pinned_radius => {
                (from, held + delta)
            }
            _ => (at, 0.0),
        };
        self.pinned = Some(pinned);
        let wedged = pinned.1 >= by.pinned_seconds;
        if !asking || (speed > 1.0 && !wedged) {
            *stuck = 0.0;
            self.hopped = false;
            return Free::Nothing;
        }
        *stuck += delta;
        if wedged {
            *stuck = stuck.max(by.reset_seconds);
        }
        if *stuck < by.break_seconds {
            return Free::Nothing;
        }
        if *stuck >= by.hop_seconds.min(by.reset_seconds * 0.5) && !self.hopped {
            self.hopped = true;
            if can_hop {
                return Free::Hop;
            }
        }
        if *stuck < by.reset_seconds {
            return Free::Clear;
        }
        *stuck = 0.0;
        self.pinned = None;
        Free::Restart
    }

    /// Whether a bus on its roof has lain there long enough to be set upright.
    pub fn upright(&mut self, inverted: bool, delta: f64) -> bool {
        if !inverted {
            self.inverted = 0.0;
            return false;
        }
        self.inverted += delta;
        if self.inverted < UPRIGHT_AFTER {
            return false;
        }
        self.inverted = 0.0;
        true
    }

    /// A new round.
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Open;

    impl Asks for Open {
        fn street(&mut self, _from: Spot, _to: Spot) -> Vec<Spot> {
            Vec::new()
        }
        fn block(&mut self, _: Spot, _: Spot, _: f64, _: f64, _: f64) -> Option<Spot> {
            None
        }
    }

    fn knobs() -> Knobs {
        Knobs {
            top_speed: 20.0,
            aim_past: 5.0,
            horn_range: 30.0,
            steer_clearance: 3.0,
            ramp_speed: 12.0,
            ramp_leg_speed: 4.0,
            unwedge_after: 1.0,
            unwedge_seconds: 1.5,
            route_replan: 1.0,
            aggression: 0.0,
            prediction: 0.0,
        }
    }

    #[test]
    fn open_floor_drives_past_the_quarry() {
        let roads = Roads {
            radius: 100.0,
            ..Roads::default()
        };
        let ramp = Ramp::default();
        let field = Field {
            roads: &roads,
            ramp: &ramp,
            streets: false,
        };
        let bus = Bus {
            forward: [0.0, 0.0, -1.0],
            right: [1.0, 0.0, 0.0],
            ..Bus::default()
        };
        let mut mind = Mind::default();
        let (go, horn) = mind.steer(
            &bus,
            [0.0, 0.0, -20.0],
            [0.0; 3],
            &knobs(),
            &field,
            &mut Open,
            0.02,
        );
        assert!(horn);
        assert_eq!(
            go,
            Go::Route {
                stops: vec![[0.0, 0.0, -25.0]],
                speed: 20.0
            }
        );
        mind.stuck = 2.0;
        let (go, _) = mind.steer(
            &bus,
            [0.0, 0.0, -20.0],
            [0.0; 3],
            &knobs(),
            &field,
            &mut Open,
            0.02,
        );
        assert_eq!(
            go,
            Go::Hold(Pedals {
                throttle: -0.9,
                steer: -1.0,
                brake: 0.0
            })
        );
    }

    #[test]
    fn a_stuck_bus_clears_hops_and_restarts() {
        let by = Patience {
            pinned_radius: 1.0,
            pinned_seconds: 100.0,
            break_seconds: 1.0,
            hop_seconds: 2.0,
            reset_seconds: 6.0,
        };
        let mut clock = Clock::default();
        let mut stuck = 0.0;
        let seen: Vec<Free> = (0..6)
            .map(|_| clock.unstick(&mut stuck, true, [0.0; 3], 0.0, true, &by, 1.0))
            .collect();
        assert_eq!(
            seen,
            [
                Free::Clear,
                Free::Hop,
                Free::Clear,
                Free::Clear,
                Free::Clear,
                Free::Restart
            ]
        );
    }
}
