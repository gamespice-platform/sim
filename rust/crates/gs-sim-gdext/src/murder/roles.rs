//! What a stand-in does: innocents keep company, run and fetch the gun; whoever has the gun tails
//! the one they suspect; the murderer stalks somebody until nobody is watching.

use super::gather::{apart, flat, over};
use super::minds::{Did, IS_GUN, IS_MURDERER, Mind, Mode, Press, Scene};
use super::walk::{Gait, unit};
use crate::roster_tick::field;
use gs_sim_brain::aim;
use gs_sim_crowd::company::{Costs, knot, victim};
use gs_sim_math::{Vec3, clampf, maxf, minf, rad_to_deg};

/// Seconds left at which a murderer stops waiting for a quiet moment, and how much sooner than the
/// blood takes to dry.
const DESPERATE: f64 = 45.0;
const DESPERATE_LEAD: f64 = 20.0;
/// Suspicion enough to shoot, and what is forgotten of it a second.
const SURE: f64 = 60.0;
const FORGET: f64 = 2.0;
/// How close to a knot of people they stand, and who belongs to one, in metres.
const COMPANY: f64 = 4.0;
const KNOT: f64 = 10.0;
/// Seconds between choosing somewhere else to stand.
const REPICK: f64 = 5.0;
/// Seconds after a gun falls in which everybody near knows of it.
const HEARD: f64 = 20.0;
/// How far from a threat is far enough, in metres.
const CLEAR: f64 = 12.0;
/// Times a second somebody looks round.
const LOOKS: f64 = 4.0;

const CHEST: f64 = 1.1;

/// Floor length one, or nothing.
fn heading(from: Vec3, to: Vec3) -> Vec3 {
    unit(to - from)
}

impl Scene<'_> {
    /// Looks round for a drawn weapon or blood on somebody, and forgets a little.
    pub(super) fn watch(&mut self, m: &mut Mind, me: usize) {
        let faded = FORGET * self.dt;
        let people = &self.people;
        m.suspects.retain_mut(|(id, how)| {
            *how -= faded;
            *how > 0.0 && people.iter().any(|who| who.alive && who.id == *id)
        });
        let every = ((1.0 / maxf(self.dt, 0.001)).round() / LOOKS) as i64;
        if self.people[me].murderer || (self.tick + m.stagger) % every.max(1) != 0 {
            return;
        }
        for other in 0..self.people.len() {
            let who = &self.people[other];
            if other == me || !who.there() || !(who.drawn || who.blood > 0) {
                continue;
            }
            let (id, at, drawn, blood) = (who.id.clone(), who.at, who.drawn, who.blood);
            if !self.sees(m, me, other) {
                continue;
            }
            let before = m.suspicion(&id);
            if drawn {
                if before < 100.0 {
                    self.say(me, "witness", Some(other), true);
                }
                m.suspect(&id, 100.0);
                m.threat = Some(at);
                m.threat_at = self.now;
            } else {
                let after = before + 12.0 * blood as f64;
                m.suspect(&id, after);
                if before < SURE && after >= SURE {
                    self.say(me, "blood", Some(other), false);
                }
            }
        }
    }

    fn say_first(&mut self, m: &mut Mind, me: usize, moment: &'static str) {
        if !std::mem::replace(&mut m.said_start, true) {
            self.say(me, moment, None, false);
        }
    }

    /// An innocent: runs, fetches the gun, or stands with the others.
    pub(super) fn keep_company(&mut self, m: &mut Mind, me: usize, press: &mut Press) {
        self.say_first(m, me, "start");
        if !self.flee(m, me, press) && !self.fetch_gun(m, me, press) {
            self.loiter(m, me, press, false);
        }
    }

    fn flee(&mut self, m: &mut Mind, me: usize, press: &mut Press) -> bool {
        let threat = m.threat.filter(|_| self.now - m.threat_at <= self.s.flee);
        let Some(threat) = threat else {
            if m.mode == Mode::Fleeing {
                m.mode = Mode::None;
                m.goal = None;
            }
            return false;
        };
        let at = self.people[me].at;
        let there = m
            .goal
            .is_none_or(|goal| f64::from(goal.distance_to(at)) < 1.5);
        if m.mode != Mode::Fleeing || there {
            m.mode = Mode::Fleeing;
            m.goal = Some(self.place_away_from(m, threat, at));
        }
        self.note_doorway(m, me);
        self.go(m, me, press, m.goal.unwrap_or(at), Gait::to(true));
        true
    }

    fn fetch_gun(&mut self, m: &mut Mind, me: usize, press: &mut Press) -> bool {
        let who = &self.people[me];
        let (at, eye) = (who.at, who.eye);
        if self.guns.is_empty()
            || who.gun
            || field::<bool>(&who.object, &self.k.gun_banned).unwrap_or(false)
        {
            return false;
        }
        let mut best = None;
        let mut nearest = self.s.fetch;
        for i in 0..self.guns.len() {
            let (gun, since) = self.guns[i];
            let away = f64::from(gun.distance_to(at));
            if away < nearest && (self.now - since < HEARD || self.clear(eye, over(gun, 0.2))) {
                nearest = away;
                best = Some(gun);
            }
        }
        let Some(gun) = best else { return false };
        if m.mode != Mode::Fetching {
            m.mode = Mode::Fetching;
            self.did(Did::Fetch);
        }
        m.goal = Some(gun);
        self.look(m, me, gun);
        self.go(
            m,
            me,
            press,
            gun,
            Gait {
                sprint: true,
                look: false,
                chaser: false,
            },
        );
        true
    }

    /// Stands about with people; `apart` keeps a little further off.
    fn loiter(&mut self, m: &mut Mind, me: usize, press: &mut Press, apart: bool) {
        let at = self.people[me].at;
        if self.now - m.picked_at > REPICK || m.goal.is_none() {
            m.picked_at = self.now + m.stream.next_range_f(-1.5, 1.5);
            m.mode = Mode::Company;
            m.goal = Some(match knot(&self.crowd, me, KNOT) {
                None => {
                    self.say(me, "alone", None, false);
                    self.wander_place(m, at, 30.0)
                }
                Some(crowd) => {
                    if f64::from(crowd.distance_to(at)) > 12.0 {
                        self.say(me, "group", None, false);
                    }
                    self.place_near(m, crowd, if apart { COMPANY * 2.0 } else { COMPANY })
                }
            });
        }
        let goal = m.goal.unwrap_or(at);
        let away = f64::from(goal.distance_to(at));
        if away > 1.0 {
            self.go(m, me, press, goal, Gait::to(away > 15.0));
        } else if let Some(near) = gs_sim_crowd::round::nearest(&self.crowd, at, &[me as i32]) {
            self.look(m, me, self.people[near].eye);
        }
    }

    /// Whoever has the gun: tails the one they suspect most and shoots once sure.
    pub(super) fn guard(&mut self, m: &mut Mind, me: usize, press: &mut Press) {
        self.say_first(m, me, "gun");
        let mut top: Option<(usize, f64)> = None;
        for (id, how) in &m.suspects {
            if let Some(i) = self.find(id)
                && top.is_none_or(|(_, most)| *how > most)
            {
                top = Some((i, *how));
            }
        }
        let Some((target, score)) = top.filter(|&(_, how)| how >= SURE * 0.5 && !self.blind[me])
        else {
            m.aim.release();
            m.shooting_at = 0;
            self.loiter(m, me, press, true);
            return;
        };
        let (at, eye, ready_at) = {
            let who = &self.people[me];
            (who.at, who.eye, who.ready_at)
        };
        let theirs = self.people[target].at;
        let chest = over(theirs, CHEST);
        let far = f64::from(eye.distance_to(chest));
        if score >= SURE && self.phase == 2 && self.sees(m, me, target) {
            m.mode = Mode::Shooting;
            self.aim_at(m, me, target, chest);
            m.view.pitch = clampf(m.view.pitch, -60.0, 60.0);
            if far > minf(self.s.gun_range * 0.6, 22.0) {
                let gait = Gait {
                    sprint: false,
                    look: false,
                    chaser: true,
                };
                self.walk_to(m, me, press, theirs, gait);
            }
            if ready_at <= self.now
                && far <= self.s.gun_range
                && m.aim
                    .trigger(&m.view, self.now, far, m.react_at, &self.s.aim)
            {
                m.attack = true;
                self.did(Did::Shot);
            }
            return;
        }
        m.aim.release();
        m.shooting_at = 0;
        m.mode = Mode::Tailing;
        if score >= SURE * 0.8 && m.stream.next_unit() < 0.002 {
            self.say(me, "suspect", Some(target), false);
        }
        let away = f64::from(theirs.distance_to(at));
        self.go(
            m,
            me,
            press,
            theirs,
            Gait {
                sprint: away > 10.0,
                look: true,
                chaser: true,
            },
        );
        if away < 3.0 {
            self.look(m, me, self.people[target].eye);
        }
    }

    /// Keeps the crosshair on somebody the way a person does: late at first, and never quite still.
    fn aim_at(&self, m: &mut Mind, me: usize, target: usize, chest: Vec3) {
        let (s, now) = (self.s, self.now);
        let eye = self.people[me].eye;
        let who = &self.people[target];
        // Nobody's entity is 0, so a released aim always starts afresh.
        let same = m.shooting_at == who.entity && m.shooting_at != 0;
        let gap = now - m.seen_at;
        m.seen_at = now;
        if !(same && gap <= 0.25) {
            let resumed = same && gap <= minf(s.memory, 1.5);
            let off = if eye.distance_to(chest) <= 0.01 {
                0.0
            } else {
                let forward = aim::direction(m.view.yaw, m.view.pitch);
                rad_to_deg(f64::from(forward.angle_to(chest - eye)))
            };
            m.shooting_at = who.entity;
            m.react_at = m
                .aim
                .engage(resumed, now, off, s.reaction, s.jitter, s.notice, s.error);
            if !resumed {
                m.engaged_at = now;
            }
        }
        let since = m.engaged_at;
        m.aim.track(
            &mut m.view,
            eye,
            chest,
            who.velocity,
            now,
            self.dt,
            0.0,
            since,
            None,
            &s.aim,
        );
    }

    /// Puts the knife away.
    fn put_away(&self, m: &mut Mind, me: usize) {
        if self.people[me].drawn {
            m.holster = true;
        }
    }

    /// The murderer: mixes in, picks somebody, and strikes when nobody is looking.
    pub(super) fn murder(&mut self, m: &mut Mind, me: usize, press: &mut Press) {
        self.say_first(m, me, "start");
        let hurry = maxf(DESPERATE, self.s.blood + DESPERATE_LEAD);
        let desperate = self.phase == 2 && self.left < hurry;
        if self.phase != 2 || self.blind[me] {
            self.put_away(m, me);
            self.loiter(m, me, press, false);
            return;
        }
        let kept = self
            .find(&m.target)
            .filter(|&i| self.people[i].there() && self.now - m.target_at <= 20.0);
        let target = kept.or_else(|| {
            m.target_at = self.now;
            victim(
                &self.crowd,
                &Costs::default(),
                me,
                IS_MURDERER,
                IS_GUN,
                desperate,
            )
        });
        let Some(target) = target else {
            m.target.clear();
            self.put_away(m, me);
            self.loiter(m, me, press, false);
            return;
        };
        m.target.clone_from(&self.people[target].id);
        let (at, eye, drawn, ready_at) = {
            let who = &self.people[me];
            (who.at, who.eye, who.drawn, who.ready_at)
        };
        let theirs = self.people[target].at;
        let far = apart(theirs, at);
        let witnesses = self.watched_by(me, target, eye);
        if far < 7.0 && (witnesses == 0 || desperate) {
            m.mode = Mode::Striking;
            if !drawn {
                m.holster = true;
                self.did(Did::Draw);
            }
            self.look(m, me, over(theirs, CHEST));
            let gait = Gait {
                sprint: true,
                look: false,
                chaser: true,
            };
            self.walk_to(m, me, press, theirs, gait);
            if far < self.s.melee * 0.85 && drawn && ready_at <= self.now {
                m.attack = true;
                self.did(Did::Stab);
            }
            self.unstick(m, me, press);
            return;
        }
        if !desperate {
            self.put_away(m, me);
        }
        m.mode = Mode::Stalking;
        if far > 5.0 {
            self.go(
                m,
                me,
                press,
                theirs,
                Gait {
                    sprint: far > 18.0,
                    look: true,
                    chaser: true,
                },
            );
        } else {
            self.look(m, me, self.people[target].eye);
        }
        if witnesses > 0 && m.stream.next_unit() < 0.0015 {
            self.say(me, "innocent", None, false);
        }
    }

    /// How many others near enough have a clear line to `eye`.
    fn watched_by(&mut self, me: usize, target: usize, eye: Vec3) -> usize {
        let mut count = 0;
        for i in 0..self.people.len() {
            let who = &self.people[i];
            if i == me || i == target || who.murderer || !who.there() {
                continue;
            }
            let from = who.eye;
            if f64::from(who.at.distance_to(self.people[me].at)) <= self.s.witness
                && self.clear(from, eye)
            {
                count += 1;
            }
        }
        count
    }

    /// Walks, and gets loose if it does not get anywhere.
    fn go(&mut self, m: &mut Mind, me: usize, press: &mut Press, goal: Vec3, gait: Gait) {
        self.walk_to(m, me, press, goal, gait);
        self.unstick(m, me, press);
    }

    fn any_of(m: &mut Mind, near: &[Vec3]) -> Option<Vec3> {
        let last = near.len().checked_sub(1)?;
        near.get(m.stream.next_range_i(0, last as i64) as usize)
            .copied()
    }

    /// Somewhere to go within `within` metres, or where they are.
    pub(super) fn wander_place(&self, m: &mut Mind, at: Vec3, within: f64) -> Vec3 {
        let near: Vec<Vec3> = self
            .places
            .iter()
            .copied()
            .filter(|p| (3.0..within).contains(&f64::from(p.distance_to(at))))
            .collect();
        Self::any_of(m, &near).unwrap_or(at)
    }

    fn place_near(&self, m: &mut Mind, centre: Vec3, spread: f64) -> Vec3 {
        let near: Vec<Vec3> = self
            .places
            .iter()
            .copied()
            .filter(|p| f64::from(p.distance_to(centre)) < spread && (p.y - centre.y).abs() < 2.0)
            .collect();
        Self::any_of(m, &near).unwrap_or(centre)
    }

    /// The nearest place well clear of a threat and not past it.
    fn place_away_from(&self, m: &mut Mind, threat: Vec3, at: Vec3) -> Vec3 {
        let away = heading(threat, at);
        let mut best = None;
        let mut least = f64::INFINITY;
        for &p in self.places {
            if f64::from(p.distance_to(threat)) < CLEAR
                || (flat(away).length() > 0.0 && heading(at, p).dot(away) < -0.2)
            {
                continue;
            }
            let cost = f64::from(p.distance_to(at)) + m.stream.next_range_f(0.0, 4.0);
            if cost < least {
                least = cost;
                best = Some(p);
            }
        }
        best.unwrap_or_else(|| at + away.scale(CLEAR))
    }
}
