//! `GSObjectiveFlag`.

use gs_sim_math::{Vec3, clampf};

use crate::{Base, Ctx, Def, Event, People, Phase};

/// `GSObjectiveFlag.State`, same numbers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FlagState {
    #[default]
    Home = 0,
    Carried = 1,
    Dropped = 2,
}

/// What a touch did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Touch {
    Refused,
    Returned,
    Taken,
}

#[derive(Clone, Debug)]
pub struct Flag {
    pub state: FlagState,
    pub carrier: Option<i64>,
    pub at: Vec3,
    pub return_left: i64,
    pub captures: i64,
    pub dropper: Option<i64>,
    pub pickup_delay_left: i64,
    pub carrier_team: i64,
    pub(crate) home: Vec3,
    pub(crate) last_fraction: f64,
}

impl Flag {
    pub fn new(def: &Def) -> Self {
        let home = def.area.map_or_else(Vec3::default, |a| a.centre);
        Self {
            state: FlagState::Home,
            carrier: None,
            at: home,
            return_left: 0,
            captures: 0,
            dropper: None,
            pickup_delay_left: 0,
            carrier_team: 0,
            home,
            last_fraction: -1.0,
        }
    }

    pub fn progress(&self, def: &Def) -> f64 {
        let (FlagState::Carried, Some(target)) = (self.state, def.flag_capture_area.or(def.area))
        else {
            return 0.0;
        };
        let total = f64::from(self.home.distance_to(target.centre));
        if total <= 0.0 {
            return 0.0;
        }
        let left = f64::from(self.at.distance_to(target.centre));
        clampf(1.0 - left / total, 0.0, 1.0)
    }

    /// As the script's `_reset`, which keeps the capture count.
    pub fn reset(&mut self) {
        self.state = FlagState::Home;
        self.carrier = None;
        self.at = self.home;
        self.return_left = 0;
        self.dropper = None;
        self.pickup_delay_left = 0;
        self.carrier_team = 0;
        self.last_fraction = -1.0;
    }

    pub(crate) fn touch(
        &mut self,
        base: &mut Base,
        key: i64,
        people: People,
        cx: &mut Ctx,
    ) -> Touch {
        if base.phase.finished() {
            return Touch::Refused;
        }
        let Some(p) = people.get(key).copied() else {
            return Touch::Refused;
        };
        if p.team <= 0 {
            return Touch::Refused;
        }
        if f64::from(p.at.distance_to(self.at)) > cx.def.flag_touch_radius
            && self.state != FlagState::Carried
        {
            return Touch::Refused;
        }
        if p.team == cx.def.initial_team {
            if self.state == FlagState::Dropped && cx.def.flag_touch_returns {
                self.return_home(base, Some(key), cx);
                return Touch::Returned;
            }
            return Touch::Refused;
        }
        if self.state == FlagState::Carried || base.locked || !cx.team_allowed(p.team) {
            return Touch::Refused;
        }
        if self.dropper == Some(key) && self.pickup_delay_left > 0 {
            return Touch::Refused;
        }
        self.state = FlagState::Carried;
        self.carrier = Some(key);
        self.carrier_team = p.team;
        self.return_left = 0;
        self.at = p.at;
        base.phase = Phase::Active;
        self.last_fraction = -1.0;
        cx.emit(Event::new("started").team(p.team).by(Some(key)));
        cx.emit(Event::new("taken").by(Some(key)).team(p.team));
        Touch::Taken
    }

    pub(crate) fn drop_at(&mut self, base: &mut Base, at: Vec3, cx: &mut Ctx) -> bool {
        if self.state != FlagState::Carried {
            return false;
        }
        let was = self.carrier;
        let team = self.carrier_team;
        self.state = FlagState::Dropped;
        self.carrier = None;
        self.carrier_team = 0;
        self.at = at;
        self.return_left = cx.def.flag_return_ticks;
        self.dropper = was;
        self.pickup_delay_left = cx.def.flag_pickup_delay_ticks;
        base.phase = Phase::Idle;
        self.last_fraction = -1.0;
        cx.emit(Event::new("interrupted").team(team).why("dropped"));
        cx.emit(
            Event::new("dropped")
                .by(was)
                .at(at)
                .value(self.return_left as f64),
        );
        true
    }

    pub(crate) fn send_home(&mut self, base: &mut Base, by: Option<i64>, cx: &mut Ctx) -> bool {
        if self.state == FlagState::Home {
            return false;
        }
        self.return_home(base, by, cx);
        true
    }

    /// The script's `_send_home`. The `returned` event's `by` is who returned it.
    fn return_home(&mut self, base: &mut Base, by: Option<i64>, cx: &mut Ctx) {
        self.state = FlagState::Home;
        self.carrier = None;
        self.carrier_team = 0;
        self.at = self.home;
        self.return_left = 0;
        self.dropper = None;
        self.pickup_delay_left = 0;
        base.phase = Phase::Idle;
        self.last_fraction = -1.0;
        cx.emit(Event::new("returned").by(by));
    }

    pub(crate) fn capture(&mut self, base: &mut Base, by: Option<i64>, cx: &mut Ctx) -> bool {
        if self.state != FlagState::Carried {
            return false;
        }
        let team = self.carrier_team;
        self.captures += 1;
        cx.emit(
            Event::new("captured")
                .by(by)
                .team(team)
                .value(self.captures as f64),
        );
        self.return_home(base, by, cx);
        if cx.def.wins_round {
            cx.complete(base, team, by, false);
        } else {
            cx.emit(Event::new("completed").team(team).by(by));
        }
        true
    }

    pub(crate) fn advance(&mut self, base: &mut Base, people: People, cx: &mut Ctx) {
        match self.state {
            FlagState::Carried => {
                let Some(p) = self.carrier.and_then(|k| people.get(k)) else {
                    let at = self.at;
                    self.drop_at(base, at, cx);
                    return;
                };
                self.at = p.at;
                let f = self.progress(cx.def);
                cx.announce(&mut self.last_fraction, f, 0.005, self.carrier_team);
            }
            FlagState::Dropped => {
                self.pickup_delay_left = (self.pickup_delay_left - 1).max(0);
                self.return_left -= 1;
                if self.return_left <= 0 {
                    self.return_home(base, None, cx);
                }
            }
            FlagState::Home => {}
        }
    }
}
