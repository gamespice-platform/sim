//! What a map's volumes do to a player once its own move is done: pushes, gravity and conveyors,
//! then onto a ladder or into the water, then whether it stands in a teleport or fell out of the
//! map. The rules of Fatal Contact's `fc_map_mechanics.gd` `simulate`, the `update` of the ladder
//! and swim modes and `pit_at`, operation for operation.
//!
//! Every box is tested in list order. The script asks a grid first, whose answer is sorted and
//! misses no box that touches, so the same boxes act in the same order.

use crate::ladder::{self, LadderTun};
use crate::slide::{Aabb, Mover};
use crate::swim::{self, SwimTun};
use crate::tick::{AIR, GROUND, NOCLIP, State};
use crate::{Space, Vec3};

/// A trigger that pushes, or pushes once on entering.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Push {
    pub bounds: Aabb,
    pub push: Vec3,
    pub once: bool,
}

/// A volume with its own gravity, as a share of the usual one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gravity {
    pub bounds: Aabb,
    pub scale: f64,
}

/// A floor that carries whoever stands on it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Conveyor {
    pub bounds: Aabb,
    pub push: Vec3,
}

/// The numbers the volumes are judged by.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rules {
    /// How far under the feet a volume still touches the hull, in metres.
    pub touch_below: f64,
    /// How far the feet may be from a conveyor's top and still stand on it, in metres.
    pub stand_tolerance: f64,
    /// `tunables.gravity`.
    pub gravity: f64,
    /// The height a teleport's box is tested against.
    pub pit_body: f64,
    /// Under this height a player has fallen out of the map; -infinity for never.
    pub floor: f64,
    /// The speed into a ladder's face that takes hold of it.
    pub grab_speed: f64,
    /// Ticks after a jump off a ladder in which none is taken hold of.
    pub grab_grace: i64,
}

/// One player as the volumes find it, beside its [`State`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Visit {
    /// Where its tick started.
    pub start: Vec3,
    pub radius: f64,
    /// `state.time_since_jump`.
    pub since_jump: f64,
    /// Ticks since it last jumped off a ladder; below zero for a jump a replay has not reached.
    pub since_ladder: i64,
    /// Where the command wants to go, for a ladder taken by walking into it.
    pub wish: Vec3,
    pub delta: f64,
}

/// What a [`Places::act`] came to.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Visited {
    /// The position, velocity or mode is not what it was.
    pub changed: bool,
    /// Moves that ran out of slides (`stuck_ticks`).
    pub ran_out: i64,
    /// The first teleport the player stands in.
    pub pit: Option<usize>,
    /// It is under the map's floor, and in no teleport.
    pub fell: bool,
}

/// A map's volumes, sent once.
#[derive(Clone, Debug, Default)]
pub struct Places {
    pub rules: Rules,
    pub pushes: Vec<Push>,
    pub gravities: Vec<Gravity>,
    pub conveyors: Vec<Conveyor>,
    pub pits: Vec<Aabb>,
    /// The ladder and swim modes' tails ([`LadderTun::read`], [`SwimTun::read`]); empty for none.
    /// The ladder's hull is filled in per player.
    pub ladder: Vec<f64>,
    pub swim: Vec<f64>,
}

impl Places {
    /// `hull_at`: the hull a volume touches, for feet at `feet`.
    fn hull(&self, feet: Vec3, radius: f64, height: f64) -> Aabb {
        let below = self.rules.touch_below;
        let r = radius as f32;
        let wide = (radius * 2.0) as f32;
        Aabb {
            pos: feet - Vec3::new(r, below as f32, r),
            size: Vec3::new(wide, (height + below) as f32, wide),
        }
    }

    /// Whether nothing here acts on anyone.
    pub fn is_empty(&self) -> bool {
        self.pushes.is_empty()
            && self.gravities.is_empty()
            && self.conveyors.is_empty()
            && self.pits.is_empty()
            && self.ladder.is_empty()
            && self.swim.is_empty()
            && self.rules.floor == f64::NEG_INFINITY
    }

    /// The map's turn on one player, after its own move.
    pub fn act<S: Space>(&self, mover: &mut Mover<'_, S>, s: &mut State, v: &Visit) -> Visited {
        let was = (s.position, s.velocity, s.mode);
        let mut out = Visited::default();
        if s.mode != NOCLIP {
            self.drift(mover, s, v, &mut out);
            self.grab(s, v);
            self.wade(mover, s);
        }
        out.pit = self.pit_at(s.position);
        out.fell = out.pit.is_none() && (s.position.y as f64) < self.rules.floor;
        out.changed = was != (s.position, s.velocity, s.mode);
        out
    }

    /// Pushes, then gravity in the air or a conveyor on the ground.
    fn drift<S: Space>(
        &self,
        mover: &mut Mover<'_, S>,
        s: &mut State,
        v: &Visit,
        out: &mut Visited,
    ) {
        // The hull before any push: gravity is judged by it too.
        let hull = self.hull(s.position, v.radius, s.height);
        let before = self.hull(v.start, v.radius, s.height);
        self.push(mover, s, v, (hull, before), out);
        if s.mode != GROUND {
            if let Some(g) = self.gravities.iter().find(|g| g.bounds.intersects(&hull)) {
                let pull = (1.0 - g.scale) * self.rules.gravity * v.delta;
                s.velocity.y = (s.velocity.y as f64 + pull) as f32;
            }
        } else if let Some(c) = self
            .conveyors
            .iter()
            .find(|c| self.stands_on(&c.bounds, s.position, v.radius))
        {
            out.ran_out += displace(mover, s, c.push, v.delta) as i64;
        }
    }

    fn push<S: Space>(
        &self,
        mover: &mut Mover<'_, S>,
        s: &mut State,
        v: &Visit,
        (hull, before): (Aabb, Aabb),
        out: &mut Visited,
    ) {
        let none = Vec3::default();
        let (mut base, mut left) = (none, none);
        for p in &self.pushes {
            let inside = p.bounds.intersects(&hull);
            let was_inside = p.bounds.intersects(&before);
            if p.once {
                if inside && !was_inside {
                    s.velocity = s.velocity + p.push;
                    lift(s, p.push);
                }
                continue;
            }
            if inside {
                base = base + p.push;
            }
            if was_inside {
                left = left + p.push;
            }
        }
        if base != none {
            lift(s, base);
            out.ran_out += displace(mover, s, base, v.delta) as i64;
            // Carried out of it by its own push: the speed is the player's own from here.
            let after = self.hull(s.position, v.radius, s.height);
            if !self
                .pushes
                .iter()
                .any(|p| !p.once && p.bounds.intersects(&after))
            {
                s.velocity = s.velocity + base;
            }
        } else if left != none {
            s.velocity = s.velocity + left;
        }
    }

    fn stands_on(&self, b: &Aabb, feet: Vec3, reach: f64) -> bool {
        let end = b.pos + b.size;
        let (x, z) = (feet.x as f64, feet.z as f64);
        (feet.y as f64 - end.y as f64).abs() <= self.rules.stand_tolerance
            && x > b.pos.x as f64 - reach
            && x < end.x as f64 + reach
            && z > b.pos.z as f64 - reach
            && z < end.z as f64 + reach
    }

    /// The ladder mode's `update`: takes hold of a ladder fallen past or walked into.
    fn grab(&self, s: &mut State, v: &Visit) {
        let Some(mut t) = LadderTun::read(&self.ladder) else {
            return;
        };
        if t.mode_id < 0 || s.mode == t.mode_id {
            return;
        }
        t.radius = v.radius;
        t.height = s.height;
        let touched = t.touching(s.position);
        let Some((pos, size)) = touched.filter(|(_, size)| *size != Vec3::default()) else {
            return;
        };
        if v.since_jump < 0.15 || (0..self.rules.grab_grace).contains(&v.since_ladder) {
            return;
        }
        let flat = Vec3::new(s.velocity.x, 0.0, s.velocity.z);
        let away = ladder::away(pos, size, s.position);
        let into = -(flat.dot(away) as f64);
        let top = (pos.y + size.y) as f64;
        let pushing = -(v.wish.dot(away) as f64) > 0.5 && (s.position.y as f64) < top - 0.3;
        let falling = s.mode != GROUND && s.velocity.y < 0.0;
        if falling || into > self.rules.grab_speed || pushing {
            s.mode = t.mode_id;
            s.velocity = Vec3::default();
        }
    }

    /// The swim mode's `update`; a climber stays on its ladder.
    fn wade<S: Space>(&self, mover: &mut Mover<'_, S>, s: &mut State) {
        let Some(t) = SwimTun::read(&self.swim) else {
            return;
        };
        let climbing = LadderTun::read(&self.ladder).is_some_and(|l| l.mode_id == s.mode);
        if t.mode_id < 0 || climbing || s.mode == t.mode_id {
            return;
        }
        if swim::has_room_to_float(mover, s, &t) {
            s.mode = t.mode_id;
        }
    }

    /// `pit_at`: the first teleport the body at `feet` touches, faces included.
    pub fn pit_at(&self, feet: Vec3) -> Option<usize> {
        self.pits.iter().position(|b| {
            let end = b.pos + b.size;
            feet.x >= b.pos.x
                && feet.x <= end.x
                && feet.z >= b.pos.z
                && feet.z <= end.z
                && feet.y <= end.y
                && feet.y as f64 + self.rules.pit_body >= b.pos.y as f64
        })
    }
}

/// An upward push takes a walker off the ground.
fn lift(s: &mut State, push: Vec3) {
    if push.y > 0.0 && s.mode == GROUND {
        s.mode = AIR;
    }
}

/// `_displace`: moves the player by `push` for this tick and leaves its own velocity alone.
fn displace<S: Space>(mover: &mut Mover<'_, S>, s: &mut State, push: Vec3, delta: f64) -> bool {
    let own = std::mem::replace(&mut s.velocity, push);
    let ran_out = swim::move_and_slide(mover, s, delta);
    s.velocity = own;
    ran_out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::slide::Tun;
    use crate::{Body, Contact, Masks};

    #[derive(Default)]
    struct Empty;

    impl Space for Empty {
        fn set_radius(&mut self, _: f32) {}
        fn set_height(&mut self, _: f32) {}
        fn set_mask(&mut self, _: i64) {}
        fn cast(&mut self, _: Vec3, _: Vec3) -> Option<(f32, f32)> {
            Some((1.0, 1.0))
        }
        fn rest(&mut self, _: Vec3) -> Option<Contact> {
            None
        }
        fn overlap(&mut self, _: Vec3) -> bool {
            false
        }
        fn ray(&mut self, _: Vec3, _: Vec3, _: i64) -> Option<Contact> {
            None
        }
    }

    const TUN: Tun = Tun {
        max_slide_iterations: 5,
        crease_slide: true,
        skin_width: 0.001,
        max_slide_planes: 5,
        step_height: 0.3429,
        radius: 0.4,
        max_slope: 0.8,
        math_checks: true,
    };

    fn cube(x: f32) -> Aabb {
        Aabb {
            pos: Vec3::new(x, 0.0, -1.0),
            size: Vec3::new(2.0, 2.0, 2.0),
        }
    }

    fn places() -> Places {
        Places {
            rules: Rules {
                touch_below: 0.04,
                stand_tolerance: 0.06,
                gravity: 20.0,
                pit_body: 1.8,
                floor: f64::NEG_INFINITY,
                grab_speed: 0.19,
                grab_grace: 32,
            },
            ..Default::default()
        }
    }

    fn act(p: &Places, s: &mut State, start: Vec3) -> Visited {
        let (mut b, mut e) = (Body::default(), Empty);
        let mut m = Mover::new(&mut b, &mut e, Masks::default(), Some(&[]), TUN);
        let v = Visit {
            start,
            radius: 0.4,
            since_jump: 1.0,
            since_ladder: 1000,
            delta: 0.1,
            ..Default::default()
        };
        p.act(&mut m, s, &v)
    }

    fn at(x: f32, mode: i64) -> State {
        State {
            position: Vec3::new(x, 0.0, 0.0),
            mode,
            height: 1.8,
            ..Default::default()
        }
    }

    #[test]
    fn a_steady_push_carries_without_giving_speed() {
        let mut p = places();
        p.pushes.push(Push {
            bounds: cube(-1.0),
            push: Vec3::new(1.0, 0.0, 0.0),
            once: false,
        });
        let mut s = at(0.0, GROUND);
        let out = act(&p, &mut s, Vec3::default());
        assert!(out.changed);
        assert!((s.position.x - 0.1).abs() < 1e-4);
        assert_eq!(s.velocity, Vec3::default());
        assert_eq!(s.mode, GROUND);
    }

    #[test]
    fn leaving_a_push_keeps_its_speed() {
        let mut p = places();
        p.pushes.push(Push {
            bounds: cube(-1.0),
            push: Vec3::new(3.0, 0.0, 0.0),
            once: false,
        });
        let mut s = at(5.0, AIR);
        act(&p, &mut s, Vec3::default());
        assert_eq!(s.velocity.x, 3.0);
    }

    #[test]
    fn a_push_once_acts_on_entering_only() {
        let mut p = places();
        p.pushes.push(Push {
            bounds: cube(-1.0),
            push: Vec3::new(0.0, 5.0, 0.0),
            once: true,
        });
        let mut s = at(0.0, GROUND);
        act(&p, &mut s, Vec3::new(9.0, 0.0, 0.0));
        assert_eq!((s.velocity.y, s.mode), (5.0, AIR));
        let mut s = at(0.0, GROUND);
        assert!(!act(&p, &mut s, Vec3::default()).changed);
    }

    #[test]
    fn gravity_acts_in_the_air_only() {
        let mut p = places();
        p.gravities.push(Gravity {
            bounds: cube(-1.0),
            scale: 0.5,
        });
        let mut s = at(0.0, AIR);
        act(&p, &mut s, Vec3::default());
        assert_eq!(s.velocity.y, 1.0);
        let mut s = at(0.0, GROUND);
        assert!(!act(&p, &mut s, Vec3::default()).changed);
    }

    #[test]
    fn a_teleport_comes_before_the_floor() {
        let mut p = places();
        p.rules.floor = 10.0;
        let out = act(&p, &mut at(0.0, GROUND), Vec3::default());
        assert!(out.fell && out.pit.is_none());
        p.pits.push(cube(-1.0));
        let out = act(&p, &mut at(0.0, GROUND), Vec3::default());
        assert_eq!((out.pit, out.fell), (Some(0), false));
    }
}
