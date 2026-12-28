//! `GSObjectiveSet` and `GSObjectiveManager`: the objectives, their order, the flags' captures and the sweep.

use crate::{
    Base, Bomb, Capture, Ctx, Def, Event, Flag, FlagState, Holdout, Kind, Payload, People, Phase,
    Rescue, Rules, Touch,
};
use gs_sim_math::Vec3;

/// A kind's own state.
#[derive(Clone, Debug)]
pub enum State {
    Capture(Capture),
    Bomb(Bomb),
    Payload(Payload),
    Flag(Flag),
    Rescue(Rescue),
    Holdout(Holdout),
}

impl Default for State {
    fn default() -> Self {
        State::Capture(Capture::new(&Def::default()))
    }
}

#[derive(Clone, Debug, Default)]
pub struct Objective {
    pub def: Def,
    pub base: Base,
    pub state: State,
}

impl Objective {
    fn new(def: Def) -> Self {
        let state = match def.kind {
            Kind::Capture => State::Capture(Capture::new(&def)),
            Kind::Bomb => State::Bomb(Bomb::new(&def)),
            Kind::Payload => State::Payload(Payload::new(&def)),
            Kind::Flag => State::Flag(Flag::new(&def)),
            Kind::Rescue => State::Rescue(Rescue::new(&def)),
            Kind::Holdout => State::Holdout(Holdout::new(&def)),
        };
        let base = Base {
            phase: Phase::Idle,
            owner: def.initial_team,
            tick: 0,
            locked: false,
        };
        Self { def, base, state }
    }

    pub fn progress(&mut self) -> f64 {
        match &mut self.state {
            State::Capture(k) => k.progress(),
            State::Bomb(k) => k.progress(&self.def),
            State::Payload(k) => k.progress(),
            State::Flag(k) => k.progress(&self.def),
            State::Rescue(k) => k.progress(&self.def),
            State::Holdout(k) => k.progress(&self.def),
        }
    }

    pub fn progressing_team(&mut self) -> i64 {
        match &mut self.state {
            State::Capture(k) => k.capturing_team,
            State::Bomb(k) => k.progressing_team(&self.def),
            State::Payload(k) => k.pushing_team,
            State::Flag(k) => k.carrier_team,
            State::Rescue(_) => self.def.side(),
            State::Holdout(k) => {
                k.progress(&self.def);
                k.leader
            }
        }
    }

    fn reset(&mut self) {
        self.base.phase = Phase::Idle;
        self.base.owner = self.def.initial_team;
        self.base.locked = false;
        match &mut self.state {
            State::Capture(k) => k.reset(),
            State::Bomb(k) => k.reset(&self.def),
            State::Payload(k) => k.reset(&self.def),
            State::Flag(k) => k.reset(),
            State::Rescue(k) => k.reset(&self.def),
            State::Holdout(k) => k.reset(&self.def),
        }
    }
}

/// A game's own answer to which teams may act on an objective, in place of the set's `requires_owned`.
#[derive(Clone, Copy, Debug)]
pub struct TeamGate {
    /// Bit `t` set: team `t` may.
    pub teams: u64,
    /// The def's own teams are not looked at any more.
    pub whole: bool,
}

/// The set and the manager's own state. Every call that can say something appends it to `out`, followed by what the
/// manager says on a completion (`round_met`, `all_captured`).
#[derive(Clone, Debug, Default)]
pub struct Set {
    pub rules: Rules,
    pub objectives: Vec<Objective>,
    /// By place, where the game answers for an objective; short or `None` where it does not.
    pub team_gates: Vec<Option<TeamGate>>,
    round: Vec<usize>,
    announced_sweep: i64,
}

impl Set {
    pub fn new(rules: Rules, defs: Vec<Def>) -> Self {
        Self {
            rules,
            objectives: defs.into_iter().map(Objective::new).collect(),
            team_gates: Vec::new(),
            round: Vec::new(),
            announced_sweep: 0,
        }
    }

    pub fn owns_everything(&self, team: i64) -> bool {
        let mut open = self.objectives.iter().filter(|o| !o.base.locked).peekable();
        open.peek().is_some() && open.all(|o| o.base.owner == team)
    }

    fn gate(&self, i: usize) -> u64 {
        let mut gate = u64::MAX;
        for (team, needed) in &self.objectives[i].def.requires_owned {
            let held = needed.iter().all(|n| {
                n.and_then(|n| self.objectives.get(n))
                    .is_some_and(|o| o.base.owner == *team)
            });
            if !held && (0..64).contains(team) {
                gate &= !(1 << team);
            }
        }
        gate
    }

    /// Runs `f` on objective `i` and then what the manager does for each thing it said.
    fn on<T>(
        &mut self,
        i: usize,
        out: &mut Vec<Event>,
        f: impl FnOnce(&mut Objective, &mut Ctx) -> T,
    ) -> Option<T> {
        if i >= self.objectives.len() {
            return None;
        }
        let own = self.team_gates.get(i).copied().flatten();
        let gate = own.map_or_else(|| self.gate(i), |g| g.teams);
        let mut said = Vec::new();
        let o = &mut self.objectives[i];
        let def = std::mem::take(&mut o.def);
        let result = f(
            o,
            &mut Ctx {
                def: &def,
                rules: &self.rules,
                gate,
                gate_only: own.is_some_and(|g| g.whole),
                out: &mut said,
            },
        );
        o.def = def;
        for mut event in said {
            event.objective = i;
            let completed = (event.what == "completed").then_some((event.team, event.by));
            out.push(event);
            let Some((team, by)) = completed else {
                continue;
            };
            let o = &self.objectives[i];
            if o.def.wins_round && o.base.phase == Phase::Complete {
                let mut met = Event::new("round_met").team(team).by(by);
                met.objective = i;
                out.push(met);
            }
            if team > 0 && self.owns_everything(team) && self.announced_sweep != team {
                self.announced_sweep = team;
                let mut swept = Event::new("all_captured").team(team);
                swept.objective = i;
                out.push(swept);
            }
        }
        Some(result)
    }

    /// One objective's tick. A host that acts on events between objectives, as the script's signal handlers do,
    /// calls this for each and then [`Set::finish_advance`].
    pub fn advance_one(&mut self, i: usize, tick: i64, people: People, out: &mut Vec<Event>) {
        let linked = self
            .objectives
            .get(i)
            .and_then(|o| o.def.holdout_owner)
            .and_then(|n| self.objectives.get(n))
            .map(|o| o.base.owner);
        self.on(i, out, |o, cx| {
            o.base.tick = tick;
            if o.base.phase.finished() {
                return;
            }
            let base = &mut o.base;
            // The def is out of `o` while the kind runs; `cx.def` is it.
            if !cx.rules.live {
                match &mut o.state {
                    State::Capture(k) => k.not_live(base, cx),
                    State::Bomb(k) => k.not_live(base, cx),
                    State::Payload(k) => k.not_live(),
                    _ => {}
                }
                return;
            }
            match &mut o.state {
                State::Capture(k) => k.advance(base, people, cx),
                State::Bomb(k) => k.advance(base, people, cx),
                State::Payload(k) => k.advance(base, people, cx),
                State::Flag(k) => k.advance(base, people, cx),
                State::Rescue(k) => k.advance(base, people, cx),
                State::Holdout(k) => k.advance(base, linked, people, cx),
            }
        });
    }

    /// The carrier of flag `i` where they stand on the area they score at and may: `_check_flag_captures` for one flag.
    pub fn capturer(&self, i: usize, people: People) -> Option<i64> {
        let State::Flag(flag) = &self.objectives.get(i)?.state else {
            return None;
        };
        if flag.state != FlagState::Carried {
            return None;
        }
        let team = flag.carrier_team;
        let def = &self.objectives[i].def;
        let target = if def.flag_capture_at_own_stand {
            self.objectives
                .iter()
                .find(|o| o.def.kind == Kind::Flag && o.def.initial_team == team)
                .and_then(|o| o.def.area)
        } else {
            def.flag_capture_area.or(def.area)
        }?;
        let carrier = flag.carrier?;
        if !target.contains(people.get(carrier)?.at) {
            return None;
        }
        let own_away = def.flag_requires_own_at_home
            && self.objectives.iter().enumerate().any(|(n, o)| {
                n != i
                    && o.def.initial_team == team
                    && matches!(&o.state, State::Flag(f) if f.state != FlagState::Home)
            });
        (!own_away).then_some(carrier)
    }

    /// The first of the living, in order, who takes or returns flag `i` by standing on it. Nobody who carries one does.
    pub fn touch_near(&mut self, i: usize, people: People, out: &mut Vec<Event>) -> Touch {
        let Some(Objective {
            def,
            state: State::Flag(flag),
            ..
        }) = self.objectives.get(i)
        else {
            return Touch::Refused;
        };
        let (at, reach) = (flag.at, def.flag_touch_radius);
        let near: Vec<i64> = people
            .0
            .iter()
            .filter(|p| f64::from(p.at.distance_to(at)) <= reach)
            .map(|p| p.key)
            .filter(|&key| !self.carries(key))
            .collect();
        for key in near {
            let got = self.touch(i, key, people, out);
            if !matches!(got, Touch::Refused) {
                return got;
            }
        }
        Touch::Refused
    }

    fn carries(&self, key: i64) -> bool {
        self.objectives.iter().any(|o| {
            matches!(&o.state, State::Flag(f)
                if f.state == FlagState::Carried && f.carrier == Some(key))
        })
    }

    /// The flags' captures and the sweep's release, after every objective advanced.
    pub fn finish_advance(&mut self, people: People, out: &mut Vec<Event>) {
        for i in 0..self.objectives.len() {
            if let Some(carrier) = self.capturer(i, people) {
                self.capture(i, Some(carrier), out);
            }
        }
        if self.announced_sweep != 0 && !self.owns_everything(self.announced_sweep) {
            self.announced_sweep = 0;
        }
    }

    /// `GSObjectiveManager.advance`.
    pub fn advance(&mut self, tick: i64, people: People, out: &mut Vec<Event>) {
        for i in 0..self.objectives.len() {
            self.advance_one(i, tick, people, out);
        }
        self.finish_advance(people, out);
    }

    pub fn reset(&mut self) {
        for (i, o) in self.objectives.iter_mut().enumerate() {
            o.reset();
            o.base.locked = !(self.round.is_empty() || self.round.contains(&i));
        }
        self.announced_sweep = 0;
    }

    /// `set_round`: false (and nothing changed) for a place the set does not have.
    pub fn set_round(&mut self, places: &[usize], owners: &[(usize, i64)]) -> bool {
        if places.iter().any(|&p| p >= self.objectives.len()) {
            return false;
        }
        self.round = places.to_vec();
        for (i, o) in self.objectives.iter_mut().enumerate() {
            o.base.locked = !(places.is_empty() || places.contains(&i));
        }
        for &(i, team) in owners {
            if let Some(o) = self.objectives.get_mut(i) {
                o.base.owner = team;
            }
        }
        true
    }

    fn flag<T>(
        &mut self,
        i: usize,
        out: &mut Vec<Event>,
        f: impl FnOnce(&mut Flag, &mut Base, &mut Ctx) -> T,
    ) -> Option<T> {
        self.on(i, out, |o, cx| match &mut o.state {
            State::Flag(k) => Some(f(k, &mut o.base, cx)),
            _ => None,
        })?
    }

    fn bomb<T>(
        &mut self,
        i: usize,
        out: &mut Vec<Event>,
        f: impl FnOnce(&mut Bomb, &mut Base, &mut Ctx) -> T,
    ) -> Option<T> {
        self.on(i, out, |o, cx| match &mut o.state {
            State::Bomb(k) => Some(f(k, &mut o.base, cx)),
            _ => None,
        })?
    }

    fn rescue<T>(
        &mut self,
        i: usize,
        out: &mut Vec<Event>,
        f: impl FnOnce(&mut Rescue, &mut Base, &mut Ctx) -> T,
    ) -> Option<T> {
        self.on(i, out, |o, cx| match &mut o.state {
            State::Rescue(k) => Some(f(k, &mut o.base, cx)),
            _ => None,
        })?
    }

    pub fn touch(&mut self, i: usize, key: i64, people: People, out: &mut Vec<Event>) -> Touch {
        self.flag(i, out, |k, b, cx| k.touch(b, key, people, cx))
            .unwrap_or(Touch::Refused)
    }

    pub fn send_home(&mut self, i: usize, by: Option<i64>, out: &mut Vec<Event>) -> bool {
        self.flag(i, out, |k, b, cx| k.send_home(b, by, cx)) == Some(true)
    }

    pub fn capture(&mut self, i: usize, by: Option<i64>, out: &mut Vec<Event>) -> bool {
        self.flag(i, out, |k, b, cx| k.capture(b, by, cx)) == Some(true)
    }

    /// A flag's or a bomb's drop.
    pub fn drop_at(&mut self, i: usize, at: Vec3, out: &mut Vec<Event>) -> bool {
        let done = self.on(i, out, |o, cx| match &mut o.state {
            State::Flag(k) => k.drop_at(&mut o.base, at, cx),
            State::Bomb(k) => k.drop_at(&mut o.base, at, cx),
            _ => false,
        });
        done == Some(true)
    }

    pub fn give_to(&mut self, i: usize, key: i64, out: &mut Vec<Event>) -> bool {
        self.bomb(i, out, |k, b, cx| k.give_to(b, key, cx)) == Some(true)
    }

    pub fn try_pick_up(
        &mut self,
        i: usize,
        key: i64,
        people: People,
        out: &mut Vec<Event>,
    ) -> bool {
        self.bomb(i, out, |k, b, cx| k.try_pick_up(b, key, people, cx)) == Some(true)
    }

    pub fn begin_plant(
        &mut self,
        i: usize,
        key: i64,
        people: People,
        out: &mut Vec<Event>,
    ) -> bool {
        self.bomb(i, out, |k, b, cx| k.begin_plant(b, key, people, cx)) == Some(true)
    }

    pub fn cancel_plant(&mut self, i: usize, out: &mut Vec<Event>) {
        self.bomb(i, out, |k, b, cx| k.cancel_plant(b, cx));
    }

    pub fn begin_defuse(
        &mut self,
        i: usize,
        key: i64,
        people: People,
        with_kit: bool,
        out: &mut Vec<Event>,
    ) -> bool {
        self.bomb(i, out, |k, b, cx| {
            k.begin_defuse(b, key, people, with_kit, cx)
        }) == Some(true)
    }

    pub fn cancel_defuse(&mut self, i: usize, out: &mut Vec<Event>) {
        self.bomb(i, out, |k, b, cx| k.cancel_defuse(b, cx));
    }

    pub fn take(
        &mut self,
        i: usize,
        follower: usize,
        key: i64,
        people: People,
        out: &mut Vec<Event>,
    ) -> bool {
        self.rescue(i, out, |k, b, cx| k.take(b, follower, key, people, cx)) == Some(true)
    }

    pub fn release(&mut self, i: usize, follower: usize, out: &mut Vec<Event>) -> bool {
        self.rescue(i, out, |k, _, cx| k.release(follower, cx)) == Some(true)
    }

    pub fn lose(
        &mut self,
        i: usize,
        follower: usize,
        by: Option<i64>,
        out: &mut Vec<Event>,
    ) -> bool {
        self.rescue(i, out, |k, b, cx| k.lose(b, follower, by, cx)) == Some(true)
    }
}
