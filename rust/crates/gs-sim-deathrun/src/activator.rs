//! The activators' stand-ins: walk to a button, look at it, and press while somebody is in the trap.
//!
//! What is held between ticks (the walkway point, the trap picked, how long somebody has stood in it)
//! is held here by entity id.

use crate::bot::{Button, choose_button};
use crate::walk::{Walkway, World, flat};
use gs_sim_math::{Vec3, clampf, maxf, rad_to_deg};
use std::collections::HashMap;

/// `DrPlayer.EYE_HEIGHT`.
const EYE: Vec3 = Vec3::new(0.0, 1.6, 0.0);
/// A trap's zone is asked about this much above the feet.
const WAIST: Vec3 = Vec3::new(0.0, 0.5, 0.0);
/// How much of the button's reach a stand-in walks into before it stops.
const NEAR: f64 = 0.6;
/// Less than this in a second is stuck, metres.
const STUCK: f64 = 0.4;

/// One trap as a stand-in needs it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Trap {
    /// Corner and size.
    pub zone: (Vec3, Vec3),
    /// The route point its zone's centre is nearest to.
    pub along: i32,
    /// The course's own `zone_progress`: which trap comes first.
    pub progress: i64,
    /// Whether the runners' route passes through it.
    pub touches: bool,
    pub cooldown: f64,
    pub duration: f64,
}

impl Trap {
    /// Whether it may be pressed again, last pressed at `fired` (below 0: never).
    fn ready(&self, fired: i32, tick: i64, rate: i64) -> bool {
        fired < 0
            || (self.cooldown > 0.0
                && (tick - i64::from(fired)) as f64 / rate.max(1) as f64
                    >= maxf(self.cooldown, self.duration))
    }

    /// `AABB.has_point`.
    fn holds(&self, at: Vec3) -> bool {
        let (from, size) = self.zone;
        let to = from + size;
        !(at.x < from.x
            || at.y < from.y
            || at.z < from.z
            || at.x > to.x
            || at.y > to.y
            || at.z > to.z)
    }
}

/// What every stand-in of a tick shares.
#[derive(Clone, Copy, Debug)]
pub struct Round<'a> {
    pub tick: i64,
    pub rate: i64,
    /// Before the round runs they only take a place.
    pub countdown: bool,
    pub run_speed: f64,
    pub button_reach: f64,
    /// How many ticks somebody stands in a trap before it is pressed.
    pub delay: i64,
    /// The tick each trap was last pressed.
    pub fired: &'a [i32],
    /// Everybody still running: feet, and how far along the route.
    pub runners: &'a [(Vec3, i32)],
}

#[derive(Clone, Copy, Debug)]
pub struct Body {
    pub id: i64,
    pub feet: Vec3,
    pub grounded: bool,
    /// Whether it holds the use key from the tick before.
    pub pressing: bool,
}

/// What one stand-in does this tick.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Order {
    /// Degrees; none keeps the view it has.
    pub yaw: Option<f64>,
    pub pitch: Option<f64>,
    pub forward: bool,
    pub jump: bool,
    /// The use key; none leaves it as it is.
    pub press: Option<bool>,
}

#[derive(Clone, Copy, Debug)]
struct Mind {
    /// The walkway point it stands at, -1 before the first.
    here: i64,
    /// The trap picked, and until which tick.
    goal: Option<(i64, i64)>,
    /// Since when somebody has been in the trap it stands at.
    seen: Option<i64>,
    /// Where it was, and when, to tell that it is stuck.
    mark: Option<(Vec3, i64)>,
}

impl Default for Mind {
    fn default() -> Self {
        Self {
            here: -1,
            goal: None,
            seen: None,
            mark: None,
        }
    }
}

#[derive(Default)]
pub struct Activators {
    walkway: Walkway,
    /// How near each walkway point counts as there.
    reach: Vec<f64>,
    traps: Vec<Trap>,
    /// The trap a stand-in waits at before the round, -1 without one.
    first: i64,
    minds: HashMap<i64, Mind>,
}

impl Activators {
    /// Another course. What the stand-ins hold stays: a round's start clears it.
    pub fn set_course(&mut self, walkway: Walkway, reach: Vec<f64>, traps: Vec<Trap>) {
        let mut least = 1_i64 << 30;
        self.first = if traps.is_empty() { -1 } else { 0 };
        for (i, trap) in traps.iter().enumerate() {
            if trap.touches && trap.progress >= 0 && trap.progress < least {
                least = trap.progress;
                self.first = i as i64;
            }
        }
        self.walkway = walkway;
        self.reach = reach;
        self.traps = traps;
    }

    pub fn clear(&mut self) {
        self.minds.clear();
    }

    pub fn forget(&mut self, id: i64) {
        self.minds.remove(&id);
    }

    /// The walkway point a stand-in is at, -1 for none.
    pub fn here(&self, id: i64) -> i64 {
        self.minds.get(&id).map_or(-1, |m| m.here)
    }

    pub fn set_here(&mut self, id: i64, here: i64) {
        self.minds.entry(id).or_default().here = here;
    }

    /// Nobody waits in a trap any more: a round starts.
    pub fn forget_seen(&mut self) {
        for mind in self.minds.values_mut() {
            mind.seen = None;
        }
    }

    /// One stand-in's tick.
    pub fn steer(&mut self, world: &mut impl World, round: &Round, body: &Body) -> Order {
        let mut mind = self.minds.get(&body.id).copied().unwrap_or_default();
        let order = if round.countdown {
            let mut order = Order::default();
            if self.first >= 0 {
                self.walk(
                    world,
                    round,
                    body,
                    &mut mind,
                    self.first as usize,
                    &mut order,
                );
            }
            order
        } else {
            self.activate(world, round, body, &mut mind)
        };
        self.minds.insert(body.id, mind);
        order
    }

    /// Walks one stand-in toward a trap's button, whatever it would rather do; true once it is there.
    pub fn walk_toward(
        &mut self,
        world: &mut impl World,
        round: &Round,
        body: &Body,
        trap: usize,
    ) -> (Order, bool) {
        let mut mind = self.minds.get(&body.id).copied().unwrap_or_default();
        let mut order = Order::default();
        let there = self.walk(world, round, body, &mut mind, trap, &mut order);
        self.minds.insert(body.id, mind);
        (order, there)
    }

    /// One stand-in that stands at a trap's button: where it looks and whether it presses.
    pub fn press_at(&mut self, round: &Round, body: &Body, trap: usize) -> Order {
        let mut mind = self.minds.get(&body.id).copied().unwrap_or_default();
        let mut order = Order::default();
        self.press(round, body, &mut mind, trap, &mut order);
        self.minds.insert(body.id, mind);
        order
    }

    /// The trap the runners reach first, -1 for none: where an activator waits for the start.
    pub fn first(&self) -> i64 {
        self.first
    }

    /// The trap a stand-in would go for now, -1 for none.
    pub fn target(&mut self, world: &mut impl World, round: &Round, body: &Body) -> i64 {
        let mut mind = self.minds.get(&body.id).copied().unwrap_or_default();
        let target = self.pick(world, round, body, &mut mind);
        self.minds.insert(body.id, mind);
        target
    }

    fn ready(&self, trap: usize, round: &Round) -> bool {
        self.traps.get(trap).is_some_and(|t| {
            t.ready(
                round.fired.get(trap).copied().unwrap_or(-1),
                round.tick,
                round.rate,
            )
        })
    }

    fn pick(&self, world: &mut impl World, round: &Round, body: &Body, mind: &mut Mind) -> i64 {
        if let Some((goal, until)) = mind.goal
            && round.tick < until
            && (goal < 0 || self.ready(goal as usize, round))
        {
            return goal;
        }
        if round.runners.is_empty() {
            return -1;
        }
        let ready: Vec<i32> = (0..self.traps.len())
            .filter(|&i| self.traps[i].touches && self.ready(i, round))
            .map(|i| i as i32)
            .collect();
        if ready.is_empty() {
            return -1;
        }
        let speed = maxf(round.run_speed, 0.1);
        let arrives = self
            .walkway
            .distances(world, body.feet, mind.here, &ready, speed);
        let buttons: Vec<Button> = ready
            .iter()
            .zip(arrives)
            .map(|(&i, arrive)| {
                let trap = &self.traps[i as usize];
                let (from, size) = trap.zone;
                Button {
                    trap: i,
                    centre: from + size.scale(0.5),
                    from_z: from.z,
                    along: trap.along,
                    arrive,
                }
            })
            .collect();
        let best = i64::from(choose_button(&buttons, round.runners, round.run_speed));
        let half = (round.rate / 2).max(1);
        let until = round.tick + half - (round.tick + body.id).rem_euclid(half);
        mind.goal = Some((best, until));
        best
    }

    fn activate(
        &self,
        world: &mut impl World,
        round: &Round,
        body: &Body,
        mind: &mut Mind,
    ) -> Order {
        let mut order = Order::default();
        let target = self.pick(world, round, body, mind);
        if target < 0 {
            return order;
        }
        let target = target as usize;
        order.press = Some(false);
        if self.walk(world, round, body, mind, target, &mut order) {
            self.press(round, body, mind, target, &mut order);
        }
        order
    }

    /// At a trap's button: looks at it, and presses it once somebody has been in the trap for the delay.
    fn press(&self, round: &Round, body: &Body, mind: &mut Mind, target: usize, order: &mut Order) {
        order.press = Some(false);
        let Some(&button) = self.walkway.buttons.get(target) else {
            return;
        };
        let look = button - (body.feet + EYE);
        order.yaw = Some(rad_to_deg((-f64::from(look.x)).atan2(-f64::from(look.z))));
        let rise = clampf(f64::from(look.normalized().y), -1.0, 1.0);
        order.pitch = Some(clampf(rad_to_deg(rise.asin()), -89.0, 89.0));

        let Some(trap) = self.traps.get(target) else {
            return;
        };
        if !round.runners.iter().any(|(at, _)| trap.holds(*at + WAIST)) {
            mind.seen = None;
            return;
        }
        let since = *mind.seen.get_or_insert(round.tick);
        order.press = Some(round.tick - since >= round.delay && !body.pressing);
    }

    /// Toward a trap's button by the walkway; true once it is near enough to press.
    fn walk(
        &self,
        world: &mut impl World,
        round: &Round,
        body: &Body,
        mind: &mut Mind,
        trap: usize,
        order: &mut Order,
    ) -> bool {
        let Some(&button) = self.walkway.buttons.get(trap) else {
            return true;
        };
        let stop = self.walkway.stop(trap);
        let mut goal = button;
        if stop >= 0 && mind.here != stop {
            if mind.here < 0 {
                mind.here = self.walkway.shortcut(world, body.feet, mind.here, stop);
            }
            let next = if mind.here < stop {
                mind.here + 1
            } else {
                mind.here - 1
            };
            let point = usize::try_from(next).unwrap_or(usize::MAX);
            if let Some(&at) = self.walkway.points.get(point) {
                goal = at;
                if flat(goal, body.feet) <= self.reach.get(point).copied().unwrap_or(0.0) {
                    mind.here = next;
                }
            }
        }
        let eyes = body.feet + EYE;
        if goal == button && flat(goal, eyes) <= round.button_reach * NEAR {
            return true;
        }
        let to = goal - eyes;
        order.yaw = Some(rad_to_deg((-f64::from(to.x)).atan2(-f64::from(to.z))));
        order.forward = true;
        unstick(round, body, mind, order);
        false
    }
}

/// Jumps when it has walked for a second and got nowhere.
fn unstick(round: &Round, body: &Body, mind: &mut Mind, order: &mut Order) {
    if let Some((at, since)) = mind.mark {
        if round.tick - since < round.rate {
            return;
        }
        order.jump = order.forward && body.grounded && flat(body.feet, at) < STUCK;
    }
    mind.mark = Some((body.feet, round.tick));
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Open;
    impl World for Open {
        fn clear(&mut self, _: Vec3, _: Vec3) -> bool {
            true
        }
        fn floored(&mut self, _: Vec3) -> bool {
            true
        }
    }

    fn course() -> Activators {
        let mut a = Activators::default();
        let trap = Trap {
            zone: (Vec3::new(4.0, 0.0, -1.0), Vec3::new(2.0, 2.0, 2.0)),
            touches: true,
            cooldown: 5.0,
            duration: 1.0,
            ..Trap::default()
        };
        let walkway = Walkway::new(vec![], vec![Vec3::new(0.0, 1.6, -10.0)], vec![-1]);
        a.set_course(walkway, vec![], vec![trap]);
        a
    }

    fn round<'a>(tick: i64, runners: &'a [(Vec3, i32)]) -> Round<'a> {
        Round {
            tick,
            rate: 60,
            countdown: false,
            run_speed: 6.0,
            button_reach: 2.0,
            delay: 3,
            fired: &[-1],
            runners,
        }
    }

    fn body(z: f32) -> Body {
        Body {
            id: 7,
            feet: Vec3::new(0.0, 0.0, z),
            grounded: true,
            pressing: false,
        }
    }

    #[test]
    fn walks_then_presses_after_the_delay() {
        let mut a = course();
        let inside = [(Vec3::new(5.0, 0.0, 0.0), 0)];
        let far = a.steer(&mut Open, &round(0, &inside), &body(0.0));
        assert!(far.forward && far.press == Some(false));
        assert!(far.yaw.unwrap().abs() < 1e-6);
        for tick in 1..4 {
            let near = a.steer(&mut Open, &round(tick, &inside), &body(-9.5));
            assert_eq!((near.forward, near.press), (false, Some(false)));
        }
        let press = a.steer(&mut Open, &round(4, &inside), &body(-9.5));
        assert_eq!(press.press, Some(true));
    }

    #[test]
    fn nobody_running_leaves_the_key_alone() {
        let order = course().steer(&mut Open, &round(0, &[]), &body(0.0));
        assert_eq!(order, Order::default());
    }

    #[test]
    fn a_pressed_trap_waits_for_its_cooldown() {
        let a = course();
        assert!(!a.traps[0].ready(0, 299, 60));
        assert!(a.traps[0].ready(0, 300, 60));
    }

    #[test]
    fn stuck_for_a_second_jumps() {
        let mut a = course();
        let inside = [(Vec3::new(5.0, 0.0, 0.0), 0)];
        assert!(!a.steer(&mut Open, &round(0, &inside), &body(0.0)).jump);
        assert!(!a.steer(&mut Open, &round(59, &inside), &body(0.0)).jump);
        assert!(a.steer(&mut Open, &round(60, &inside), &body(0.0)).jump);
    }
}
