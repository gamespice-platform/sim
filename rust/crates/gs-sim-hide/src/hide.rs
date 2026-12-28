//! A hider: where it hides, when it moves again and which way it runs.

use gs_sim_brain::num::deg_to_rad;
use gs_sim_math::{Vec3, maxf};
use gs_sim_seek::body::{Look, nearest_seen, sees};
use gs_sim_seek::places::{Flee, Spot, choose, flee_spot};

use crate::{Held, Mode, Turn, dist, flat, len, turned};

const SPAWN_CLEAR: f64 = 14.0;
const AVOID_RADIUS: f64 = 4.0;
const AVOID_FOR: f64 = 20.0;
const LINGER_POCKET: f64 = 2.5;
const SHUN_RADIUS: f64 = 0.8;
const BUMP_FROM: f64 = 2.4;
const FREEZE_WITHIN: f64 = 9.0;
const SETTLE: f64 = 2.5;
const MARKED_SETTLE: f64 = 1.0;
const FLEE_KEEP: f64 = 2.0;
const COMING_FROM: f64 = 12.0;
const COMING_CONE: f64 = 30.0;

impl Turn<'_> {
    /// One hider's tick.
    pub fn hide(&mut self) {
        let at = self.me.at;
        let now = self.scene.now;
        if self.mind.spot.is_none() {
            if (self.scene.spots.is_empty() && !self.scene.surveyed) || now < self.mind.retry_at {
                return;
            }
            self.leave_sealed_spawn();
            self.pick_spot(&[], f64::INFINITY);
            if self.mind.spot.is_none() {
                return;
            }
        }
        if self.scene.phase == 2 {
            self.watch_for_seekers();
            let meter = self.world.meter(self.me.body);
            let clear = self
                .mind
                .threat
                .is_none_or(|threat| dist(threat, at) > 15.0);
            if meter > 0.85 && self.mind.mode == Mode::Hidden && clear {
                self.pick_spot(&[at], 14.0);
            }
            if self.mind.mode == Mode::Hidden
                && self.mind.stream.next_unit() < self.scene.dt / 300.0
                && self.mind.threat.is_none()
                && now - self.mind.threat_at > 30.0
            {
                self.world.taunt(self.me.body);
            }
        }
        let goal = self.mind.spot.map_or(at, |s| s.at);
        if self.shut_door() {
            return;
        }
        let sprint = self.mind.sprint;
        let arrived = self.walk_to(goal, sprint, true, false);
        self.note_doorway(goal);
        if arrived {
            self.mind.mode = Mode::Hidden;
            self.mind.sprint = false;
            self.order.walk = (0.0, 0.0);
            self.order.crouch = true;
            let from = self.mind.came_from.unwrap_or(at + Vec3::new(0.0, 0.0, 1.0));
            self.look(Vec3::new(from.x, self.me.eye.y, from.z));
        } else if self.mind.crouch {
            self.order.crouch = true;
        }
    }

    /// A hider seated in a pocket the seekers cannot walk to is moved to a spawn they can.
    fn leave_sealed_spawn(&mut self) {
        let count = self.scene.hider_spawns.len();
        if !self.world.nav_ready() || count == 0 || self.scene.seeker_starts.is_empty() {
            return;
        }
        let start = self.world.closest(self.scene.seeker_starts[0]);
        if self.world.joined(start, self.me.at) {
            return;
        }
        for k in 0..count {
            let i = (self.me.spawn_pick + k) % count;
            if !self.world.joined(start, self.scene.hider_spawns[i]) {
                continue;
            }
            let (feet, eye) = self.world.place(self.me.body, i);
            self.me.at = feet;
            self.me.eye = eye;
            let body = &mut self.bodies[self.me.body];
            body.at = feet;
            body.eye = eye;
            return;
        }
    }

    /// Spots, less those near a place this bot lingered at lately.
    fn without_avoided(&mut self, pool: Vec<usize>, from: &[Spot]) -> Vec<usize> {
        let now = self.scene.now;
        if let (Some(at), Some(since)) = (self.mind.linger_at, self.mind.linger_since)
            && now - since >= LINGER_POCKET
        {
            self.mind.avoid.push((at, now));
        }
        self.mind.avoid.retain(|(_, t)| now - t < AVOID_FOR);
        let extra = self.mind.avoid.len().saturating_sub(8);
        self.mind.avoid.drain(..extra);
        if self.mind.avoid.is_empty() {
            return pool;
        }
        let kept: Vec<usize> = pool
            .iter()
            .copied()
            .filter(|&i| {
                self.mind
                    .avoid
                    .iter()
                    .all(|(at, _)| len(flat(from[i].at - *at)) >= AVOID_RADIUS)
            })
            .collect();
        if kept.is_empty() { pool } else { kept }
    }

    /// Picks where to hide; `within` keeps a move short.
    pub(crate) fn pick_spot(&mut self, avoid: &[Vec3], within: f64) {
        let scene = self.scene;
        let at = self.me.at;
        let now = scene.now;
        let mut taken = self.taken();
        taken.extend_from_slice(avoid);
        let threats = &scene.seeker_starts[..scene.seeker_starts.len().min(2)];
        let left = if scene.phase == 1 {
            scene.seconds_left
        } else {
            30.0
        };
        let short = within < f64::INFINITY;
        let from: &[Spot] = if short { &scene.spots } else { &scene.pool };
        let mut pool: Vec<usize> = (0..from.len())
            .filter(|&i| !short || dist(from[i].at, at) < within)
            .collect();
        pool = self.without_avoided(pool, from);
        // A spot beside the seekers' spawn is a catch in the first seconds, however well it hides.
        let away: Vec<usize> = pool
            .iter()
            .copied()
            .filter(|&i| {
                scene
                    .seeker_starts
                    .iter()
                    .all(|s| len(flat(from[i].at - *s)) >= SPAWN_CLEAR)
            })
            .collect();
        if away.len() >= 3 {
            pool = away;
        }
        let offered: Vec<Spot> = pool.iter().map(|&i| from[i]).collect();

        let ready = self.world.nav_ready();
        let start = if ready { self.world.closest(at) } else { at };
        // Within so many metres is within so many metres of walking.
        let walk_limit = if short { within * 1.3 } else { f64::INFINITY };
        let shun = self
            .mind
            .shunned
            .filter(|_| ready && now < self.mind.shunned_until);
        let seeker_start = if ready && !threats.is_empty() {
            Some(self.world.closest(threats[0]))
        } else {
            None
        };
        let budget = maxf(left - 4.0, 8.0) * self.me.max_speed * 0.9;
        let skill = scene.profile.map_knowledge;
        let world = &mut *self.world;
        let mut chosen = choose(
            &offered,
            threats,
            &taken,
            &mut self.mind.stream,
            skill,
            &mut |spot| {
                if ready && !world.joined(start, spot) {
                    return false;
                }
                let length = if ready {
                    world.path_length(start, spot)
                } else {
                    dist(at, spot)
                };
                // Where the seekers cannot walk is a round nobody can win.
                if seeker_start.is_some_and(|s| !world.joined(s, spot)) {
                    return false;
                }
                if let Some(shun) = shun
                    && length < f64::INFINITY
                    && world.path(start, spot).iter().any(|p| {
                        len(flat(*p - shun)) < SHUN_RADIUS
                            && (f64::from(p.y) - f64::from(shun.y)).abs() < 2.0
                    })
                {
                    return false;
                }
                length < budget && length < walk_limit
            },
        );
        // Asked three times and nothing reachable from here: the best spot regardless, and the
        // walk will find its way or hop.
        if chosen.is_none() && self.mind.retries >= 3 {
            chosen = choose(
                &offered,
                threats,
                &taken,
                &mut self.mind.stream,
                skill,
                &mut |spot| seeker_start.is_none_or(|s| world.joined(s, spot)),
            );
        }
        self.mind.retries += 1;
        let Some(chosen) = chosen else {
            self.mind.spot = None;
            self.mind.retry_at = now + 1.0;
            return;
        };
        self.mind.spot = Some(Held {
            at: offered[chosen].at,
            exposure: offered[chosen].exposure,
            index: Some(pool[chosen]),
        });
        self.mind.came_from = Some(at);
        self.mind.mode = Mode::Going;
        self.mind.path.clear();
    }

    /// Whether a seeker is on its way here: seen walking at us, or heard nearer than before.
    fn seeker_coming(&mut self, nearest: Option<usize>, seen: bool) -> bool {
        let at = self.me.at;
        if let Some(i) = nearest {
            if seen {
                return false;
            }
            let other = self.bodies[i];
            let speed = flat(other.velocity);
            let to_me = flat(at - other.at);
            return dist(other.at, at) < COMING_FROM
                && len(speed) > 1.0
                && len(to_me) > 0.01
                && f64::from(speed.angle_to(to_me)) < deg_to_rad(COMING_CONE);
        }
        let Some((heard, _)) = self.me.heard else {
            return false;
        };
        let was = self.mind.heard_from;
        let near = dist(heard, at);
        if near < COMING_FROM && was.is_some_and(|w| near < dist(w, at) - 0.8) {
            return true;
        }
        self.mind.heard_from = Some(heard);
        false
    }

    /// Moves a hider that has been seen, bumped, lit by the beacon or is about to be found.
    fn watch_for_seekers(&mut self) {
        let at = self.me.at;
        let now = self.scene.now;
        let me = self.me.body;
        let p = self.scene.profile;
        let rules = self.sight_rules();
        let world = &mut *self.world;
        let nearest = usize::try_from(nearest_seen(
            self.bodies,
            &rules,
            p.fov,
            p.sight,
            me,
            at,
            2,
            p.sight,
            Look::Seekers,
            &mut |a, b| world.los(a, b),
        ))
        .ok();
        let near = nearest.map_or(f64::INFINITY, |i| dist(self.bodies[i].at, at));
        let seen = nearest.is_some_and(|i| {
            let (watcher, other) = (self.bodies[i], self.bodies[me]);
            gs_sim_seek::body::body_sees(&rules, p.fov, p.sight, &watcher, &other, &mut |a, b| {
                self.world.los(a, b)
            })
        });
        let bumping = near < BUMP_FROM;
        let marked = self.bodies[me].marked;
        let chase = marked && (nearest.is_some() || self.me.heard.is_some());

        let source = nearest
            .map(|i| self.bodies[i].at)
            .or(self.me.heard.map(|h| h.0));
        if source.is_some() {
            self.mind.threat = source;
            self.mind.threat_at = now;
        } else if now - self.mind.threat_at > p.memory + 4.0 {
            self.mind.threat = None;
        }
        if now - self.mind.moved_at < if marked { MARKED_SETTLE } else { SETTLE } {
            return;
        }
        let coming = self.seeker_coming(nearest, seen);
        let caught = self.me.caught_at;
        if caught.is_some() {
            self.mind.threat = caught;
            self.mind.threat_at = now;
        }
        if !(seen || bumping || coming || caught.is_some() || chase) {
            return;
        }
        // In its sight and close, but still and low: running is caught inside two seconds, and a
        // still crouched body is made out later. A step closer is a bump, and then it runs.
        if seen && !(bumping || chase) && self.mind.mode == Mode::Hidden && near < FREEZE_WITHIN {
            return;
        }
        let Some(threat) = self.mind.threat else {
            return;
        };
        let threat_eye = threat + crate::rise(self.scene.shape.eye);
        let in_view = self.world.los(threat_eye, self.me.eye);
        if (coming || caught.is_some()) && !(seen || bumping || chase) && in_view {
            return;
        }
        let running = seen || bumping || chase;
        let away = self.flee_spot_for(threat, threat_eye, running, chase);
        // One flight at a time: the place it is running to stays unless it now lies at the threat.
        if self.mind.mode == Mode::Fleeing
            && let Some(held) = self.mind.spot
            && len(flat(held.at - at)) > 1.5
            && len(flat(away.at - held.at)) > 2.0
            && dist(threat, held.at) > dist(threat, at) + FLEE_KEEP
        {
            self.mind.moved_at = now;
            return;
        }
        self.mind.spot = Some(away);
        self.mind.came_from = Some(threat);
        self.mind.mode = Mode::Fleeing;
        self.mind.path.clear();
        self.mind.moved_at = now;
        self.mind.sprint = running;
        self.mind.crouch = !running;
        let why = if seen {
            "seen"
        } else if bumping {
            "bump"
        } else if chase {
            "beacon"
        } else if coming {
            "coming"
        } else {
            "catch"
        };
        self.mind.why = format!("{why} {:.1}", dist(at, threat));
    }

    fn flee_spot_for(
        &mut self,
        threat: Vec3,
        threat_eye: Vec3,
        running: bool,
        chase: bool,
    ) -> Held {
        let scene = self.scene;
        let at = self.me.at;
        let taken = self.taken();
        let ready = self.world.nav_ready();
        let start = if ready { self.world.closest(at) } else { at };
        let mut runnable: Vec<usize> = Vec::new();
        for (i, spot) in scene.spots.iter().enumerate() {
            if dist(spot.at, at) <= 35.0
                && (!ready
                    || (self.world.joined(start, spot.at)
                        && self.world.path_length(start, spot.at) <= 52.5))
            {
                runnable.push(i);
            }
        }
        let runnable = self.without_avoided(runnable, &scene.spots);
        let offered: Vec<Spot> = runnable.iter().map(|&i| scene.spots[i]).collect();
        let rules = if chase {
            Flee {
                within: 35.0,
                clear: 16.0,
            }
        } else if running {
            Flee {
                within: 30.0,
                clear: 12.0,
            }
        } else {
            Flee::default()
        };
        let world = &mut *self.world;
        match flee_spot(
            &offered,
            at,
            threat,
            threat_eye,
            &taken,
            rules,
            &mut |a, b| world.los(a, b),
        ) {
            Some(i) => Held {
                at: offered[i].at,
                exposure: offered[i].exposure,
                index: Some(runnable[i]),
            },
            None => Held {
                at: self.walkable_away(threat, start),
                exposure: 1.0,
                index: None,
            },
        }
    }

    /// Somewhere further from the threat that can be walked to.
    fn walkable_away(&mut self, threat: Vec3, start: Vec3) -> Vec3 {
        let at = self.me.at;
        let base = flat(at - threat).normalized();
        if !self.world.nav_ready() || base == Vec3::ZERO {
            return self.world.closest(at + base.scale(10.0));
        }
        let mut best = at;
        let mut best_gap = dist(at, threat);
        for turn in -4..=4 {
            let dir = turned(base, f64::from(turn) * 22.5);
            for reach in [10.0, 6.0, 3.0] {
                let there = self.world.closest(at + dir.scale(reach));
                if !self.world.joined(start, there)
                    || self.world.path_length(start, there) > reach * 1.6
                {
                    continue;
                }
                let gap = dist(there, threat);
                if gap > best_gap + 1.0 {
                    best = there;
                    best_gap = gap;
                }
            }
        }
        best
    }
}
