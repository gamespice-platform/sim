//! A seeker: chases who it sees, checks what it heard, and searches the rest of the map.

use gs_sim_brain::num::{deg_to_rad, lerpf};
use gs_sim_math::{Vec3, clampf, maxf, minf};
use gs_sim_seek::body::{Look, nearest_seen};
use gs_sim_seek::places::{LOOK_REACH, Search};

use crate::{Goal, NEVER, Turn, dist, flat, len, rise, turned};

const LOUD_TAUNT: f64 = 1.0;
const SHUN_COST: f64 = 200.0;
const SHUN_RADIUS: f64 = 0.8;
const TOUR_SPOTS: f64 = 12.0;
const TOUR_MIN: f64 = 4.0;
const TOUR_CHOKES: usize = 4;
const TOUR_APART: f64 = 6.0;
const LINGER_POCKET: f64 = 2.5;

impl Turn<'_> {
    /// One seeker's tick. `prey` and `place` are what an override of the script's hooks chose;
    /// nothing given asks this brain.
    pub fn seek(&mut self, prey: Option<Option<usize>>, place: Option<Goal>) {
        let at = self.me.at;
        let eye = self.me.eye;
        let now = self.scene.now;
        let p = self.scene.profile;
        self.ensure_search();
        let mut prey = prey.unwrap_or_else(|| self.visible_prey());
        if now < self.mind.chase_off_until {
            prey = None;
            self.mind.chasing = false;
        }
        if let Some(i) = prey {
            let body = self.bodies[i];
            self.mind
                .engage(self.ids[i], self.view, eye, body.eye, now, &p);
            self.mind.last_seen = body.at;
            self.mind.last_seen_at = now;
            self.mind.chasing = true;
            // One crouched and still is made out later, and later still from further off.
            let far = dist(body.at, at);
            let still = len(flat(body.velocity)) < 0.5 && body.crouch > 0.5;
            let extra = if still && far > 3.0 {
                0.5 + far * 0.06
            } else {
                0.0
            };
            if now >= self.mind.react_at + extra || body.marked {
                let engaged_at = self.mind.engaged_at;
                self.mind.aim.track(
                    &mut self.view,
                    eye,
                    body.eye,
                    body.velocity,
                    now,
                    self.scene.dt,
                    0.0,
                    engaged_at,
                    None,
                    &p.aim,
                );
                self.order.yaw = self.view.yaw;
                self.order.pitch = clampf(self.view.pitch, -89.0, 89.0);
                self.mind.sprint = true;
                self.walk_to(body.at, true, false, true);
                return;
            }
        } else if self.mind.chasing {
            if now - self.mind.last_seen_at < p.memory {
                self.mind.release();
                let last = self.mind.last_seen;
                if self.walk_to(last, true, true, true) {
                    self.hear(last, 9.0);
                    self.mind.chasing = false;
                }
                self.observe();
                return;
            }
            self.mind.chasing = false;
        }

        if let Some((heard, loud)) = self.me.heard {
            let far = dist(heard, at);
            let x = self.mind.stream.next_range_f(-1.0, 1.0);
            let z = self.mind.stream.next_range_f(-1.0, 1.0);
            let vague = heard + Vec3::new(x as f32, 0.0, z as f32).scale(far).scale(0.15);
            self.hear(vague, 7.0);
            if self.mind.stream.next_unit() < p.aggression * 0.5 || loud >= LOUD_TAUNT {
                let there = self.world.closest(vague);
                self.mind.place = Some(Goal {
                    at: there,
                    since: None,
                    picked_at: NEVER,
                    place: None,
                });
                self.mind.path.clear();
            }
        }
        if self.scene.tick % 4 == 0 {
            self.observe();
        }
        let goal = match place {
            Some(goal) => {
                self.mind.place = Some(goal);
                goal
            }
            None => self.goal_place(),
        };
        self.mind.sprint = false;
        self.walk_to(goal.at, false, true, true);
        let mut pace = self.scene.search_pace;
        if self.order.crouch {
            pace = minf(1.0, pace / maxf(self.me.crouch_scale, 0.01));
        }
        if now - self.mind.linger_since.unwrap_or(now) < LINGER_POCKET {
            self.limit(pace);
        }
        if self.mind.opening.is_some() || self.mind.shut.is_some() {
            return;
        }
        self.look_while_searching(goal.at);
    }

    fn hear(&mut self, at: Vec3, radius: f64) {
        let now = self.scene.now;
        if let Some(search) = self.mind.search.as_mut() {
            search.heard(at, now, radius);
        }
    }

    fn observe(&mut self) {
        let p = self.scene.profile;
        let world = &mut *self.world;
        if let Some(search) = self.mind.search.as_mut() {
            search.observe(
                self.me.eye,
                self.me.aim,
                p.fov,
                p.sight,
                self.scene.now,
                &mut |a, b| world.los(a, b),
            );
        }
    }

    /// The nearest hider this seeker makes out.
    pub fn visible_prey(&mut self) -> Option<usize> {
        let rules = self.sight_rules();
        let p = self.scene.profile;
        let world = &mut *self.world;
        usize::try_from(nearest_seen(
            self.bodies,
            &rules,
            p.fov,
            p.sight,
            self.me.body,
            self.me.at,
            1,
            f64::INFINITY,
            Look::Prey,
            &mut |a, b| world.los(a, b),
        ))
        .ok()
    }

    /// The places to search and the tour of the best of them, made once a round.
    pub fn ensure_search(&mut self) {
        if self.mind.search.is_some() {
            return;
        }
        let scene = self.scene;
        let at = self.me.at;
        let mut places: Vec<_> = scene.spots.iter().chain(&scene.sweep).copied().collect();
        if self.world.nav_ready() {
            let start = self.world.closest(at);
            places.retain(|s| self.world.joined(start, s.at));
        }
        let knowledge = scene.profile.map_knowledge;
        self.mind.search = Some(Search::new(places.into_iter(), knowledge));
        self.mind.tour = self.tour(at, knowledge);
    }

    /// The best hiding places and the chokepoints, nearest first from place to place.
    fn tour(&self, from: Vec3, knowledge: f64) -> Vec<Vec3> {
        let scene = self.scene;
        if !scene.annotated {
            return Vec::new();
        }
        let count = lerpf(TOUR_MIN, TOUR_SPOTS, clampf(knowledge, 0.0, 1.0)).round() as usize;
        let mut left: Vec<Vec3> = scene
            .spots
            .iter()
            .take(count)
            .map(|s| s.at)
            .chain(scene.chokepoints.iter().take(TOUR_CHOKES).copied())
            .collect();
        let mut out = Vec::with_capacity(left.len());
        let mut here = from;
        while !left.is_empty() {
            let mut best = 0;
            for i in 1..left.len() {
                if dist(here, left[i]) < dist(here, left[best]) {
                    best = i;
                }
            }
            here = left.remove(best);
            out.push(here);
        }
        out
    }

    fn tour_next(&mut self, claimed: &[Vec3]) -> Option<Vec3> {
        let now = self.scene.now;
        let at = self.me.at;
        while !self.mind.tour.is_empty() {
            let there = self.mind.tour.remove(0);
            if claimed.iter().any(|c| dist(*c, there) < TOUR_APART) {
                continue;
            }
            if self.world.nav_ready() && !self.world.joined(at, there) {
                continue;
            }
            let looked = self.mind.search.as_ref().is_some_and(|search| {
                search
                    .places
                    .iter()
                    .any(|p| dist(p.at, there) < 1.5 && now - p.seen_at < search.recheck)
            });
            if !looked {
                return Some(there);
            }
        }
        None
    }

    /// Where the search goes now: kept until reached, seen into or taking too long.
    pub fn goal_place(&mut self) -> Goal {
        let now = self.scene.now;
        let at = self.me.at;
        if let Some(goal) = self.mind.place {
            let there = dist(goal.at, at) < 1.2;
            let mut seen_at = NEVER;
            if let (Some(i), Some(search)) = (goal.place, self.mind.search.as_mut())
                && let Some(place) = search.places.get_mut(i)
            {
                if there {
                    place.seen_at = now;
                }
                seen_at = place.seen_at;
            }
            if !there && now - goal.since.unwrap_or(now) <= 25.0 && seen_at <= goal.picked_at {
                return goal;
            }
        }
        let claimed = self.claimed();
        let ready = self.world.nav_ready();
        let mut next = self.tour_next(&claimed).map(|at| (at, None));
        if next.is_none() {
            let shun = self
                .mind
                .shunned
                .filter(|_| now < self.mind.shunned_until);
            let world = &mut *self.world;
            let mut distance = |a: Vec3, b: Vec3| {
                if !ready {
                    return dist(a, b);
                }
                if !world.joined(a, b) {
                    return f64::INFINITY;
                }
                let length = world.path_length(a, b);
                let past = shun.is_some_and(|shun| {
                    world.path(a, b).iter().any(|p| {
                        len(flat(*p - shun)) < SHUN_RADIUS
                            && (f64::from(p.y) - f64::from(shun.y)).abs() < 2.0
                    })
                });
                if past { length + SHUN_COST } else { length }
            };
            if let Some(search) = self.mind.search.as_mut() {
                let stream = &mut self.mind.stream;
                let mut found = search.next(at, now, &claimed, stream, &mut distance);
                if found.is_none() {
                    // Everything looked at: look again sooner than before.
                    search.recheck = 20.0;
                    found = search.next(at, now, &claimed, stream, &mut distance);
                }
                next = found.map(|i| (search.places[i].at, Some(i)));
            }
        }
        let (there, place) = next.unwrap_or_else(|| {
            let there = if ready {
                self.world.random_point(&mut self.mind.stream)
            } else {
                at
            };
            (there, None)
        });
        let goal = Goal {
            at: there,
            since: Some(now),
            picked_at: now,
            place,
        };
        self.mind.place = Some(goal);
        self.mind.path.clear();
        goal
    }

    /// Looks into the place it walks to once near, and from side to side on the way.
    fn look_while_searching(&mut self, target: Vec3) {
        let to = flat(target - self.me.at);
        let heading = flat(self.mind.walk_dir);
        let along = len(to) < 2.0
            || len(heading) < 0.1
            || f64::from(heading.angle_to(to)) < deg_to_rad(90.0);
        if dist(self.me.at, target) < LOOK_REACH && along {
            self.look(target + rise(0.6));
            return;
        }
        let id = self.ids[self.me.body];
        let sweep = (self.scene.now * 1.3 + (id % 7) as f64).sin() * 35.0;
        if len(heading) > 0.1 {
            let dir = turned(heading.normalized(), sweep);
            self.look(self.me.eye + dir.scale(5.0));
        }
    }
}
