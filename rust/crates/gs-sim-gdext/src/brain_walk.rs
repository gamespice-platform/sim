//! `GSSimBotMind` walking the game's routes (`GSBotBrain._toward_route`): the road stays here,
//! the route and the ladder behind a ride are the two callables of [`GSSimBotMind::set_ways`].
//! They run while this object is bound, so they must not call back into it.

use crate::brain::{GSSimBotMind, gv, v3};
use godot::prelude::*;

use crate::any_dict;
use gs_sim_brain::climb::Climb;
use gs_sim_brain::memory::NOWHERE;
use gs_sim_brain::num::{Stream, Vec2, Vec3};
use gs_sim_brain::recall::{Pick, hunt, waypoint};
use gs_sim_brain::roam::{Guide, Ladder, arrived};
use gs_sim_brain::tricks::{Nearest, WALL_FROM, WALL_REACH, sides};

/// What a walk did that the script mirrors.
pub(crate) mod event {
    /// A route was asked for: read `road_goal`, `road_corners` and `road_rides`.
    pub const ROUTE: i64 = 64;
    /// A ride was reached: read `ride_told`.
    pub const RIDE: i64 = 128;
    /// A waypoint was picked: read `pick_told`.
    pub const PICK: i64 = 512;
    /// The end of a road that stops short of its goal was reached: the goal is not to be had.
    pub const ENDED: i64 = 1024;
}

/// The game's answers.
struct World {
    stock: Option<(InstanceId, i64)>,
    route: Callable,
    ladder: Callable,
    /// Whether the last route said `"short"`.
    short: bool,
}

fn field<T: FromGodot>(d: &VarDictionary, key: &str) -> Option<T> {
    d.get(key).and_then(|v| v.try_to_relaxed::<T>().ok())
}

impl GSSimBotMind {
    pub(crate) fn set_world(&mut self, world: &Gd<Object>, team: i64) {
        let route = Callable::from_object_method(world, "route_detail_as")
            .bindv(&varray![team].upcast_any_array());
        self.set_ways(route, Callable::from_object_method(world, "ladder"));
        self.ways.world.stock = Some((world.instance_id(), team));
    }
}

impl Guide for World {
    fn route(&mut self, from: Vec3, to: Vec3) -> Option<(Vec<Vec3>, Vec<i32>)> {
        let args = [gv(from).to_variant(), gv(to).to_variant()];
        let answer = self
            .stock
            .and_then(|(id, team)| {
                Gd::<Object>::try_from_instance_id(id)
                    .ok()
                    .map(|w| (w, team))
            })
            .and_then(|(w, team)| crate::gs_bot::world::route(&w, gv(from), gv(to), team))
            .unwrap_or_else(|| self.route.call(&args));
        let answer = any_dict::element(&answer);
        if field(&answer, "later").unwrap_or(false) {
            return None;
        }
        self.short = field(&answer, "short").unwrap_or(false);
        let points: PackedVector3Array = field(&answer, "points").unwrap_or_default();
        let rides: PackedInt32Array = field(&answer, "rides").unwrap_or_default();
        let points = points.as_slice().iter().map(|&p| v3(p)).collect();
        Some((points, rides.as_slice().to_vec()))
    }

    fn short(&self) -> bool {
        self.short
    }

    fn ladder(&mut self, ride: i32) -> Option<Ladder> {
        let answer = self
            .stock
            .and_then(|(id, _)| Gd::<Object>::try_from_instance_id(id).ok())
            .and_then(|w| crate::gs_bot::world::ladder(&w, ride))
            .unwrap_or_else(|| self.ladder.call(&[ride.to_variant()]));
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
    ended: bool,
    ride: i32,
    ladder: Option<Ladder>,
    /// The world's places to roam to and the profile's map_knowledge ([`GSSimBotMind::set_places`]).
    places: Callable,
    knowledge: f64,
    /// The waypoint this call picked.
    pub(crate) picked: Option<Vec3>,
}

impl Default for Ways {
    fn default() -> Self {
        Self {
            world: World {
                stock: None,
                route: Callable::invalid(),
                ladder: Callable::invalid(),
                short: false,
            },
            open: false,
            riding: false,
            now: 0.0,
            asked: false,
            ended: false,
            ride: -1,
            ladder: None,
            places: Callable::invalid(),
            knowledge: 0.0,
            picked: None,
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
        ways.ended = false;
        ways.ride = -1;
        ways.ladder = None;
        ways.picked = None;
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
        if ways.ended {
            told |= event::ENDED;
        }
        if ways.picked.is_some() {
            told |= event::PICK;
        }
        told
    }

    /// `_pick_waypoint` for a free bot that has none, reached it or cannot, and the brain's counter after.
    /// `None`, nothing changed, when it need not or the script must pick.
    pub(crate) fn pick_place(
        &mut self,
        here: Vector3,
        to: Vector3,
        counter: i64,
    ) -> Option<(Vector3, i64)> {
        let ways = &self.ways;
        let done = arrived(v3(here), v3(to)) || self.road.ended(v3(to));
        if !ways.open || !ways.places.is_valid() || !done {
            return None;
        }
        let prey = self.prey_in(self.held.as_ref()?, v3(here))?;
        let points = if ways.places.method_name() == Some(StringName::from("waypoints"))
            && let Some(mut world) = ways.places.object()
        {
            crate::gs_bot::world::waypoints(&mut world)
        } else {
            ways.places.call(&[]).try_to::<PackedVector3Array>().ok()?
        };
        let points: Vec<_> = points.as_slice().iter().map(|&p| v3(p)).collect();
        let mut rng = Stream::new(self.brain_key, counter);
        let mut pick = waypoint(
            &mut self.memory,
            &points,
            v3(here),
            self.ways.knowledge,
            &mut rng,
        );
        if matches!(pick, Pick::Hunt) {
            pick = hunt(&points, v3(here), prey, &mut rng);
        }
        let (Pick::Known(at) | Pick::Place(at)) = pick else {
            return None;
        };
        self.ways.picked = Some(at);
        Some((gv(at), rng.counter))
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
        ways.ended |= w.ended;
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
    /// The world's `waypoints() -> PackedVector3Array` and the profile's map_knowledge, for thinks
    /// that pick their own waypoint. Like [`Self::set_ways`]' it must not call back into this mind.
    #[func]
    pub(crate) fn set_places(&mut self, places: Callable, map_knowledge: f64) {
        crate::calls::hit("GSSimBotMind.set_places");
        self.ways.places = places;
        self.ways.knowledge = map_knowledge;
    }

    /// The waypoint the last think picked and the known enemy it left (`Vector3.INF`: none).
    #[func]
    pub(crate) fn pick_told(&self) -> PackedVector3Array {
        crate::calls::hit("GSSimBotMind.pick_told");
        let picked = self.ways.picked.unwrap_or(NOWHERE);
        PackedVector3Array::from([gv(picked), gv(self.memory.known_enemy)])
    }

    /// The world's `route_detail(from, to) -> {points, rides}` and `ladder(ride) -> {box, to}`
    /// (empty for a ride the game takes itself). Call it when the world changed.
    #[func]
    pub(crate) fn set_ways(&mut self, route: Callable, ladder: Callable) {
        crate::calls::hit("GSSimBotMind.set_ways");
        self.ways.world = World {
            stock: None,
            route,
            ladder,
            short: false,
        };
    }

    /// The world's `walkable_near(at) -> Vector3`, or an empty callable for a game with none: where
    /// a batched think that marks its engagements (`think_all`) looks for cover.
    #[func]
    pub(crate) fn set_walkable(&mut self, walkable: Callable) {
        crate::calls::hit("GSSimBotMind.set_walkable");
        self.walkable = walkable;
    }

    /// The world's `wall_ahead(from, dir, reach) -> {normal, distance}` (empty: none), or an empty
    /// callable for a game with none: where a think that frees itself (option 8192) looks for a wall
    /// to run along.
    #[func]
    pub(crate) fn set_wall(&mut self, wall: Callable) {
        crate::calls::hit("GSSimBotMind.set_wall");
        self.wall = wall;
    }

    /// `GSBotTricks._find_wall`: the wall beside `here` worth running along, zero without one.
    pub(crate) fn wall_beside(&self, here: Vec3, heading: Vec2) -> [f64; 3] {
        let mut nearest = Nearest::new(heading);
        if !self.wall.is_valid() {
            return nearest.wall();
        }
        let from = gv(here + Vec3::new(0.0, WALL_FROM, 0.0)).to_variant();
        for side in sides(heading) {
            let dir = Vector3::new(side.x, 0.0, side.y).to_variant();
            let args = [from.clone(), dir, WALL_REACH.to_variant()];
            let hit = if self.wall.method_name() == Some(StringName::from("wall_ahead"))
                && let Some(mut world) = self.wall.object()
            {
                crate::gs_bot::world::wall(&mut world, from.to(), args[1].to(), WALL_REACH as f64)
            } else {
                any_dict::element(&self.wall.call(&args))
            };
            let normal: Option<Vector3> = field(&hit, "normal");
            if let (Some(normal), Some(distance)) = (normal, field::<f64>(&hit, "distance")) {
                nearest.hit(v3(normal), distance);
            }
        }
        nearest.wall()
    }

    /// `GSBotBrain._toward_route`, asking [`Self::set_ways`]' world. `riding`: a ladder ride is
    /// under way. Returns the direction x y, the corners passed and what the script mirrors (64
    /// a route was asked for, 128 a ride was reached). Empty without a world.
    #[func]
    pub(crate) fn walk_to(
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
    pub(crate) fn road_goal(&self) -> Vector3 {
        crate::calls::hit("GSSimBotMind.road_goal");
        gv(self.road.left().0)
    }

    /// The road's corners not passed yet.
    #[func]
    pub(crate) fn road_corners(&self) -> PackedVector3Array {
        crate::calls::hit("GSSimBotMind.road_corners");
        self.road.left().1.iter().map(|&p| gv(p)).collect()
    }

    /// The rides of [`Self::road_corners`].
    #[func]
    pub(crate) fn road_rides(&self) -> PackedInt32Array {
        crate::calls::hit("GSSimBotMind.road_rides");
        PackedInt32Array::from(self.road.left().2)
    }

    /// The last walk's ride: its id (-1 none) and, when a ladder ride began, the ladder's box
    /// (position, size) and where it lands.
    #[func]
    pub(crate) fn ride_told(&self) -> PackedFloat64Array {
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

/// `GSBotClimb`: one ladder ride for a caller that steers without a mind.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimBotClimb {
    climb: Climb,
}

#[godot_api]
impl GSSimBotClimb {
    /// The ladder in the box at `pos`, `size` across, landing at `to`, ridden from `since`.
    #[func]
    fn begin(&mut self, pos: Vector3, size: Vector3, to: Vector3, since: f64) {
        crate::calls::hit("GSSimBotClimb.begin");
        self.climb = Climb::new(v3(pos), v3(size), v3(to), since);
    }

    /// `GSBotClimb.step`'s answer.
    #[func]
    fn step(&mut self, at: Vector3, now: f64) -> VarDictionary {
        crate::calls::hit("GSSimBotClimb.step");
        let mut out = VarDictionary::new();
        let Some(step) = self.climb.step(v3(at), now) else {
            out.set("done", true);
            return out;
        };
        out.set("yaw", step.yaw);
        out.set("move", Vector2::new(0.0, step.forward as f32));
        out.set("jump", step.jump);
        out.set("done", false);
        out
    }
}
