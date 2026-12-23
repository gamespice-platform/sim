//! `GSObjectiveRescue`. Followers are named by their place in `rescue_followers`.

use gs_sim_math::{Vec3, clampf};

use crate::{Base, Ctx, Def, Event, People, Phase};

/// `GSObjectiveRescue.Follower`, same numbers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FollowerState {
    #[default]
    Waiting = 0,
    Following = 1,
    Rescued = 2,
    Lost = 3,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Follower {
    pub state: FollowerState,
    pub at: Vec3,
    pub leader: Option<i64>,
}

#[derive(Clone, Debug)]
pub struct Rescue {
    pub followers: Vec<Follower>,
    pub rescued: i64,
    pub(crate) last_fraction: f64,
}

fn waiting(def: &Def, i: usize) -> Follower {
    let at = def
        .rescue_starts
        .get(i.min(def.rescue_starts.len().saturating_sub(1)))
        .copied()
        .unwrap_or_default();
    Follower {
        state: FollowerState::Waiting,
        at,
        leader: None,
    }
}

fn of(what: &'static str, follower: usize) -> Event {
    let mut e = Event::new(what);
    e.follower = Some(follower);
    e
}

impl Rescue {
    pub fn new(def: &Def) -> Self {
        Self {
            followers: (0..def.rescue_followers).map(|i| waiting(def, i)).collect(),
            rescued: 0,
            last_fraction: -1.0,
        }
    }

    pub fn reset(&mut self, def: &Def) {
        *self = Self::new(def);
    }

    pub fn required(&self, def: &Def) -> i64 {
        if def.rescue_required > 0 {
            def.rescue_required
        } else {
            def.rescue_followers as i64
        }
    }

    pub fn remaining_possible(&self) -> i64 {
        self.followers
            .iter()
            .filter(|f| f.state != FollowerState::Lost)
            .count() as i64
    }

    pub fn progress(&self, def: &Def) -> f64 {
        let need = self.required(def);
        if need <= 0 {
            return 0.0;
        }
        clampf(self.rescued as f64 / need as f64, 0.0, 1.0)
    }

    pub(crate) fn take(
        &mut self,
        base: &mut Base,
        follower: usize,
        key: i64,
        people: People,
        cx: &mut Ctx,
    ) -> bool {
        let want = cx.def.side();
        let Some(f) = self.followers.get_mut(follower) else {
            return false;
        };
        if matches!(f.state, FollowerState::Rescued | FollowerState::Lost) {
            return false;
        }
        let Some(p) = people.get(key) else {
            return false;
        };
        if base.locked || !cx.team_allowed(p.team) || (want > 0 && p.team != want) {
            return false;
        }
        if f64::from(p.at.distance_to(f.at)) > cx.def.rescue_touch_radius {
            return false;
        }
        f.state = FollowerState::Following;
        f.leader = Some(key);
        if base.phase == Phase::Idle {
            base.phase = Phase::Active;
            cx.emit(Event::new("started").team(p.team).by(Some(key)));
        }
        cx.emit(of("following", follower).by(Some(key)));
        true
    }

    pub(crate) fn release(&mut self, follower: usize, cx: &mut Ctx) -> bool {
        let Some(f) = self.followers.get_mut(follower) else {
            return false;
        };
        if f.state != FollowerState::Following {
            return false;
        }
        f.state = FollowerState::Waiting;
        f.leader = None;
        cx.emit(of("released", follower));
        true
    }

    pub(crate) fn lose(
        &mut self,
        base: &mut Base,
        follower: usize,
        by: Option<i64>,
        cx: &mut Ctx,
    ) -> bool {
        let Some(f) = self.followers.get_mut(follower) else {
            return false;
        };
        if f.state == FollowerState::Rescued {
            return false;
        }
        f.state = FollowerState::Lost;
        f.leader = None;
        cx.emit(of("lost", follower).by(by));
        let left = self.remaining_possible();
        if left < self.required(cx.def) {
            cx.emit(Event::new("impossible").value(left as f64));
            cx.complete(base, 0, None, true);
        }
        true
    }

    pub(crate) fn advance(&mut self, base: &mut Base, people: People, cx: &mut Ctx) {
        let need = self.required(cx.def);
        for (i, f) in self.followers.iter_mut().enumerate() {
            if f.state != FollowerState::Following {
                continue;
            }
            let Some(leader) = f.leader.and_then(|k| people.get(k)) else {
                f.state = FollowerState::Waiting;
                f.leader = None;
                cx.emit(of("released", i).why("leader_gone"));
                continue;
            };
            let gap = cx.def.rescue_follow_distance;
            let away = f.at - leader.at;
            if f64::from(away.length()) > gap {
                let step = away.normalized().scale(gap);
                f.at = Vec3::new(
                    leader.at.x + step.x,
                    leader.at.y + step.y,
                    leader.at.z + step.z,
                );
            }
            if cx.def.rescue_area.is_some_and(|a| a.contains(f.at)) {
                f.state = FollowerState::Rescued;
                f.leader = None;
                self.rescued += 1;
                cx.emit(
                    of("rescued", i)
                        .by(Some(leader.key))
                        .value(self.rescued as f64),
                );
                if self.rescued >= need {
                    cx.complete(base, leader.team, Some(leader.key), false);
                    return;
                }
            }
        }
        let (f, team) = (self.progress(cx.def), cx.def.side());
        cx.announce(&mut self.last_fraction, f, 0.005, team);
    }
}
