//! `GSObjectiveBomb`.

use gs_sim_math::{Vec3, clampf};

use crate::{Base, Ctx, Def, Event, People, Phase};

/// `GSObjectiveBomb.State`, same numbers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BombState {
    #[default]
    Held = 0,
    Dropped = 1,
    Planting = 2,
    Planted = 3,
    Defusing = 4,
    Defused = 5,
    Exploded = 6,
}

#[derive(Clone, Debug)]
pub struct Bomb {
    pub state: BombState,
    pub carrier: Option<i64>,
    pub at: Vec3,
    pub actor: Option<i64>,
    pub actor_ticks: f64,
    pub actor_total: f64,
    pub fuse_left: f64,
    pub with_kit: bool,
    pub planted_by: Option<i64>,
    pub defusing_team: i64,
    pub(crate) last_fraction: f64,
}

impl Bomb {
    pub fn new(def: &Def) -> Self {
        Self {
            state: BombState::Held,
            carrier: None,
            at: Vec3::default(),
            actor: None,
            actor_ticks: 0.0,
            actor_total: 1.0,
            fuse_left: def.bomb_fuse_ticks as f64,
            with_kit: false,
            planted_by: None,
            defusing_team: 0,
            last_fraction: -1.0,
        }
    }

    pub fn is_armed(&self) -> bool {
        matches!(self.state, BombState::Planted | BombState::Defusing)
    }

    pub fn progress(&self, def: &Def) -> f64 {
        match self.state {
            BombState::Planting | BombState::Defusing => {
                let total = if self.actor_total > 1.0 {
                    self.actor_total
                } else {
                    1.0
                };
                clampf(self.actor_ticks / total, 0.0, 1.0)
            }
            BombState::Planted => {
                let total = def.bomb_fuse_ticks.max(1) as f64;
                clampf(1.0 - self.fuse_left / total, 0.0, 1.0)
            }
            _ => 0.0,
        }
    }

    pub fn progressing_team(&self, def: &Def) -> i64 {
        match self.state {
            BombState::Planting => def.side(),
            BombState::Defusing => self.defusing_team,
            _ => 0,
        }
    }

    pub fn reset(&mut self, def: &Def) {
        *self = Self::new(def);
    }

    pub(crate) fn give_to(&mut self, base: &Base, key: i64, cx: &mut Ctx) -> bool {
        if self.is_armed() || base.phase.finished() {
            return false;
        }
        self.carrier = Some(key);
        self.state = BombState::Held;
        self.actor = None;
        self.actor_ticks = 0.0;
        cx.emit(Event::new("picked_up").by(Some(key)));
        true
    }

    pub(crate) fn drop_at(&mut self, base: &mut Base, at: Vec3, cx: &mut Ctx) -> bool {
        if self.is_armed() || base.phase.finished() {
            return false;
        }
        let was = self.carrier.take();
        self.at = at;
        if self.state == BombState::Planting {
            self.cancel(base, cx, "plant_cancelled", "dropped");
        }
        self.state = BombState::Dropped;
        cx.emit(Event::new("dropped").by(was).at(at));
        true
    }

    pub(crate) fn try_pick_up(
        &mut self,
        base: &Base,
        key: i64,
        people: People,
        cx: &mut Ctx,
    ) -> bool {
        if self.state != BombState::Dropped {
            return false;
        }
        let Some(p) = people.get(key) else {
            return false;
        };
        if p.team != cx.def.side()
            || f64::from(p.at.distance_to(self.at)) > cx.def.bomb_pickup_radius
        {
            return false;
        }
        self.give_to(base, key, cx)
    }

    pub(crate) fn begin_plant(
        &mut self,
        base: &mut Base,
        key: i64,
        people: People,
        cx: &mut Ctx,
    ) -> bool {
        let side = cx.def.side();
        if self.state != BombState::Held || self.carrier != Some(key) {
            return false;
        }
        if base.locked || !cx.team_allowed(side) {
            return false;
        }
        let area = cx.def.area.unwrap_or_default();
        if !people.get(key).is_some_and(|p| area.contains(p.at)) {
            return false;
        }
        self.state = BombState::Planting;
        base.phase = Phase::Active;
        self.actor = Some(key);
        self.actor_ticks = 0.0;
        self.actor_total = cx.def.bomb_plant_ticks.max(1) as f64;
        self.last_fraction = -1.0;
        cx.emit(Event::new("started").team(side).by(Some(key)));
        cx.emit(Event::new("plant_started").by(Some(key)));
        true
    }

    pub(crate) fn cancel_plant(&mut self, base: &mut Base, cx: &mut Ctx) {
        if self.state != BombState::Planting {
            return;
        }
        self.state = BombState::Held;
        self.cancel(base, cx, "plant_cancelled", "cancelled");
    }

    pub(crate) fn begin_defuse(
        &mut self,
        base: &mut Base,
        key: i64,
        people: People,
        with_kit: bool,
        cx: &mut Ctx,
    ) -> bool {
        if !self.is_armed() {
            return false;
        }
        if self.state == BombState::Defusing && self.actor == Some(key) {
            return true;
        }
        let Some(p) = people.get(key).copied() else {
            return false;
        };
        if p.team == cx.def.side()
            || f64::from(p.at.distance_to(self.at)) > cx.def.bomb_defuse_radius
        {
            return false;
        }
        self.state = BombState::Defusing;
        base.phase = Phase::Active;
        self.defusing_team = p.team;
        self.actor = Some(key);
        self.actor_ticks = 0.0;
        self.with_kit = with_kit;
        let ticks = if with_kit {
            cx.def.bomb_defuse_kit_ticks
        } else {
            cx.def.bomb_defuse_ticks
        };
        self.actor_total = ticks.max(1) as f64;
        self.last_fraction = -1.0;
        cx.emit(Event::new("started").team(p.team).by(Some(key)));
        cx.emit(
            Event::new("defuse_started")
                .by(Some(key))
                .value(f64::from(u8::from(with_kit))),
        );
        true
    }

    pub(crate) fn cancel_defuse(&mut self, base: &mut Base, cx: &mut Ctx) {
        if self.state != BombState::Defusing {
            return;
        }
        self.state = BombState::Planted;
        self.cancel(base, cx, "defuse_cancelled", "cancelled");
    }

    fn cancel(&mut self, base: &mut Base, cx: &mut Ctx, what: &'static str, reason: &'static str) {
        let who = self.actor.take();
        self.actor_ticks = 0.0;
        self.last_fraction = -1.0;
        base.phase = Phase::Idle;
        cx.emit(Event::new(what).by(who).why(reason));
        let team = self.progressing_team(cx.def);
        cx.emit(Event::new("interrupted").team(team).why(reason));
    }

    pub(crate) fn not_live(&mut self, base: &mut Base, cx: &mut Ctx) {
        self.cancel_plant(base, cx);
        self.cancel_defuse(base, cx);
    }

    pub(crate) fn advance(&mut self, base: &mut Base, people: People, cx: &mut Ctx) {
        match self.state {
            BombState::Planting => {
                let area = cx.def.area.unwrap_or_default();
                let holds = self
                    .actor
                    .and_then(|k| people.get(k))
                    .is_some_and(|p| area.contains(p.at));
                if !holds {
                    self.state = BombState::Held;
                    self.cancel(base, cx, "plant_cancelled", "interrupted");
                    return;
                }
                self.actor_ticks += 1.0;
                if self.actor_ticks >= self.actor_total {
                    self.arm(base, cx);
                } else {
                    self.announce(cx);
                }
            }
            BombState::Planted => self.burn(base, cx),
            BombState::Defusing => {
                let radius = cx.def.bomb_defuse_radius;
                let holds = self.actor.and_then(|k| people.get(k)).is_some_and(|p| {
                    !(radius > 0.0 && f64::from(p.at.distance_to(self.at)) > radius)
                });
                if !holds {
                    self.state = BombState::Planted;
                    self.cancel(base, cx, "defuse_cancelled", "interrupted");
                    self.burn(base, cx);
                    return;
                }
                self.actor_ticks += 1.0;
                if self.actor_ticks >= self.actor_total {
                    self.defused(base, cx);
                    return;
                }
                self.burn(base, cx);
            }
            _ => {}
        }
    }

    fn arm(&mut self, base: &mut Base, cx: &mut Ctx) {
        self.at = cx.def.area.unwrap_or_default().centre;
        self.planted_by = self.actor.take();
        self.carrier = None;
        self.state = BombState::Planted;
        base.phase = Phase::Active;
        base.owner = cx.def.side();
        self.fuse_left = cx.def.bomb_fuse_ticks.max(1) as f64;
        self.actor_ticks = 0.0;
        self.last_fraction = -1.0;
        cx.emit(Event::new("planted").by(self.planted_by).at(self.at));
    }

    fn burn(&mut self, base: &mut Base, cx: &mut Ctx) {
        self.fuse_left -= 1.0;
        if self.fuse_left <= 0.0 {
            self.fuse_left = 0.0;
            self.state = BombState::Exploded;
            cx.emit(Event::new("exploded").at(self.at).by(self.planted_by));
            let side = cx.def.side();
            cx.complete(base, side, self.planted_by, false);
            return;
        }
        self.announce(cx);
    }

    fn defused(&mut self, base: &mut Base, cx: &mut Ctx) {
        let who = self.actor.take();
        self.state = BombState::Defused;
        self.actor_ticks = 0.0;
        cx.emit(
            Event::new("defused")
                .by(who)
                .value(f64::from(u8::from(self.with_kit))),
        );
        cx.complete(base, self.defusing_team, who, false);
    }

    fn announce(&mut self, cx: &mut Ctx) {
        let f = self.progress(cx.def);
        let team = self.progressing_team(cx.def);
        cx.announce(&mut self.last_fraction, f, 0.005, team);
    }
}
