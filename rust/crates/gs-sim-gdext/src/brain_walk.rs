//! `GSSimBotMind` walking the game's routes (`GSBotBrain._toward_route`): the road stays here,
//! the route and the ladder behind a ride are the two callables of [`GSSimBotMind::set_ways`].
//! They run while this object is bound, so they must not call back into it.

use crate::brain::{GSSimBotMind, gv, v3};
use godot::prelude::*;

use crate::any_dict;
use gs_sim_brain::climb::Climb;
use gs_sim_brain::num::{Vec2, Vec3};
use gs_sim_brain::roam::{Guide, Ladder};

/// What a walk did that the script mirrors.
pub(crate) mod event {
    /// A route was asked for: read `road_goal`, `road_corners` and `road_rides`.
    pub const ROUTE: i64 = 64;
    /// A ride was reached: read `ride_told`.
    pub const RIDE: i64 = 128;
}

/// The game's answers.
struct World {
    route: Callable,
    ladder: Callable,
}

fn field<T: FromGodot>(d: &VarDictionary, key: &str) -> Option<T> {
    d.get(key).and_then(|v| v.try_to::<T>().ok())
}

impl Guide for World {
    fn route(&mut self, from: Vec3, to: Vec3) -> Option<(Vec<Vec3>, Vec<i32>)> {
        let args = [gv(from).to_variant(), gv(to).to_variant()];
        let answer = any_dict::element(&self.route.call(&args));
        if field(&answer, "later").unwrap_or(false) {
            return None;
        }
        let points: PackedVector3Array = field(&answer, "points").unwrap_or_default();
        let rides: PackedInt32Array = field(&answer, "rides").unwrap_or_default();
        let points = points.as_slice().iter().map(|&p| v3(p)).collect();
        Some((points, rides.as_slice().to_vec()))
    }

    fn ladder(&mut self, ride: i32) -> Option<Ladder> {
        let answer = self.ladder.call(&[ride.to_variant()]);
        let answer = any_dict::read(answer.try_to::<AnyDictionary>().ok()?);
        let ladder: Aabb = field(&answer, "box")?;
        Some(Ladder {
            pos: v3(ladder.position),
            size: v3(ladder.size),
            to: v3(field(&answer, "to")?),
        })
    }
}

/// The walk's inputs for this call and what it did since last told.
pub(crate) struct Ways {
    world: World,
    /// Whether this call may ask the world.
    open: bool,
    riding: bool,
    now: f64,
    asked: bool,
    ride: i32,
    ladder: Option<Ladder>,
}

impl Default for Ways {
    fn default() -> Self {
        Self {
            world: World {
                route: Callable::invalid(),
                ladder: Callable::invalid(),
            },
            open: false,
            riding: false,
            now: 0.0,
            asked: false,
            ride: -1,
            ladder: None,
        }
    }
}

impl GSSimBotMind {
    /// Lets [`Self::step_to`] ask the world until [`Self::ways_close`].
    pub(crate) fn ways_open(&mut self, open: bool, riding: bool, now: f64) {
        let ways = &mut self.ways;
        ways.open = open && ways.world.route.is_valid();
        ways.riding = riding;
        ways.now = now;
        ways.asked = false;
        ways.ride = -1;
        ways.ladder = None;
    }

    /// The [`event`]s since [`Self::ways_open`].
    pub(crate) fn ways_close(&mut self) -> i64 {
        let ways = &mut self.ways;
        ways.open = false;
        let mut told = 0;
        if ways.asked {
            told |= event::ROUTE;
        }
        if ways.ride >= 0 || ways.ladder.is_some() {
            told |= event::RIDE;
        }
        told
    }

    /// Whether this call's walk began a ladder ride.
    pub(crate) fn climbs_now(&self) -> bool {
        self.ways.ladder.is_some()
    }

    /// The flat direction from `here` to `to` along the road and the corners passed. `None`,
    /// nothing changed, when the world must be asked and may not be.
    pub(crate) fn step_to(&mut self, here: Vec3, to: Vec3) -> Option<(Vec2, usize)> {
        let ways = &mut self.ways;
        if !ways.open {
            return self.road.toward(here, to);
        }
        let w = self.road.walk(here, to, ways.riding, &mut ways.world);
        ways.asked |= w.asked;
        if w.ride >= 0 {
            ways.ride = w.ride;
        }
        if let Some(l) = w.ladder {
            ways.ladder = Some(l);
            self.climb = Climb::new(l.pos, l.size, l.to, ways.now);
        }
        Some((w.dir, w.passed))
    }
}

#[godot_api(secondary)]
impl GSSimBotMind {
    /// The world's `route_detail(from, to) -> {points, rides}` and `ladder(ride) -> {box, to}`
    /// (empty for a ride the game takes itself). Call it when the world changed.
    #[func]
    fn set_ways(&mut self, route: Callable, ladder: Callable) {
        crate::calls::hit("GSSimBotMind.set_ways");
        self.ways.world = World { route, ladder };
    }

    /// The world's `walkable_near(at) -> Vector3`, or an empty callable for a game with none: where
    /// a batched think that marks its engagements (`think_all`) looks for cover.
    #[func]
    fn set_walkable(&mut self, walkable: Callable) {
        crate::calls::hit("GSSimBotMind.set_walkable");
        self.walkable = walkable;
    }

    /// `GSBotBrain._toward_route`, asking [`Self::set_ways`]' world. `riding`: a ladder ride is
    /// under way. Returns the direction x y, the corners passed and what the script mirrors (64
    /// a route was asked for, 128 a ride was reached). Empty without a world.
    #[func]
    fn walk_to(
        &mut self,
        here: Vector3,
        to: Vector3,
        riding: bool,
        now: f64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotMind.walk_to");
        self.ways_open(true, riding, now);
        let step = if self.ways.open {
            self.step_to(v3(here), v3(to))
        } else {
            None
        };
        let told = self.ways_close();
        step.map_or_else(PackedFloat64Array::new, |(dir, passed)| {
            PackedFloat64Array::from([dir.x as f64, dir.y as f64, passed as f64, told as f64])
        })
    }

    /// Where the road leads.
    #[func]
    fn road_goal(&self) -> Vector3 {
        crate::calls::hit("GSSimBotMind.road_goal");
        gv(self.road.left().0)
    }

    /// The road's corners not passed yet.
    #[func]
    fn road_corners(&self) -> PackedVector3Array {
        crate::calls::hit("GSSimBotMind.road_corners");
        self.road.left().1.iter().map(|&p| gv(p)).collect()
    }

    /// The rides of [`Self::road_corners`].
    #[func]
    fn road_rides(&self) -> PackedInt32Array {
        crate::calls::hit("GSSimBotMind.road_rides");
        PackedInt32Array::from(self.road.left().2)
    }

    /// The last walk's ride: its id (-1 none) and, when a ladder ride began, the ladder's box
    /// (position, size) and where it lands.
    #[func]
    fn ride_told(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotMind.ride_told");
        let mut row = vec![self.ways.ride as f64];
        if let Some(l) = self.ways.ladder {
            for p in [l.pos, l.size, l.to] {
                row.extend([p.x as f64, p.y as f64, p.z as f64]);
            }
        }
        PackedFloat64Array::from(row)
    }
}
