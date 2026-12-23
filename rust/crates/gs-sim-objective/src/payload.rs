//! `GSObjectivePayload`.

use gs_sim_math::{clampf, maxf};

use crate::{Area, Base, Ctx, Def, Event, People, Phase};

#[derive(Clone, Debug)]
pub struct Payload {
    pub distance: f64,
    pub floor_distance: f64,
    pub speed_level: i64,
    pub pushers: i64,
    pub pushing_team: i64,
    pub receding: bool,
    pub blocked: bool,
    pub total: f64,
    pub(crate) idle_ticks: i64,
    /// Checkpoints passed, keyed as the script keys them (four decimals).
    pub(crate) latched: Vec<String>,
    pub(crate) last_fraction: f64,
}

impl Payload {
    pub fn new(def: &Def) -> Self {
        Self {
            distance: 0.0,
            floor_distance: 0.0,
            speed_level: 0,
            pushers: 0,
            pushing_team: 0,
            receding: false,
            blocked: false,
            total: maxf(def.path_length(), 0.0001),
            idle_ticks: 0,
            latched: Vec::new(),
            last_fraction: -1.0,
        }
    }

    pub fn reset(&mut self, def: &Def) {
        *self = Self::new(def);
    }

    pub fn progress(&self) -> f64 {
        clampf(self.distance / self.total, 0.0, 1.0)
    }

    pub(crate) fn not_live(&mut self) {
        self.speed_level = 0;
        self.pushers = 0;
        self.idle_ticks = 0;
        self.receding = false;
    }

    pub(crate) fn advance(&mut self, base: &mut Base, people: People, cx: &mut Ctx) {
        let def = cx.def;
        let rules = cx.rules;
        let mut here: Area = def.area.unwrap_or_default();
        here.centre = def.point_at(self.distance);
        here.radius = def.payload_push_radius;
        let counts = people.counts_in(&here, &[]);
        let team = def.side();
        let pushing = counts.iter().find(|c| c.team == team).copied();
        self.pushers = pushing.map_or(0, |c| c.cappers);
        self.pushing_team = if self.pushers > 0 { team } else { 0 };
        self.blocked = rules.payload_defenders_block
            && counts
                .iter()
                .any(|c| c.team != team && (c.cappers > 0 || c.blockers > 0));
        let gradient = def.gradient_at(self.distance);
        let mut step = 0.0;
        if base.locked {
            self.speed_level = 0;
            self.announce(cx);
            return;
        }
        if self.pushers > 0 && !self.blocked {
            self.idle_ticks = 0;
            self.receding = false;
            let fraction = if gradient < 0 {
                1.0
            } else {
                rules.payload_fraction(self.pushers)
            };
            step = def.payload_speed * fraction;
            self.speed_level = self.pushers.min(3);
            if base.phase != Phase::Active {
                base.phase = Phase::Active;
                cx.emit(
                    Event::new("started")
                        .team(team)
                        .by(pushing.and_then(|c| c.first)),
                );
            }
        } else if self.blocked {
            self.idle_ticks = 0;
            if gradient < 0 {
                step = def.payload_speed;
                self.speed_level = 3;
            } else {
                self.speed_level = 0;
                if base.phase == Phase::Active {
                    base.phase = Phase::Contested;
                    cx.emit(Event::new("interrupted").team(team).why("blocked"));
                }
            }
        } else {
            self.idle_ticks += 1;
            let limit = if rules.overtime {
                rules.payload_recede_overtime_ticks
            } else {
                def.payload_recede_ticks
            };
            if gradient < 0 {
                step = def.payload_speed;
                self.speed_level = 3;
            } else if gradient > 0 {
                step = -def.payload_speed;
                self.speed_level = -1;
            } else if limit - self.idle_ticks <= 0 {
                if !self.receding {
                    self.receding = true;
                    cx.emit(Event::new("interrupted").team(team).why("receding"));
                }
                step = -def.payload_speed * rules.payload_recede_speed;
                self.speed_level = -1;
            } else {
                self.speed_level = 0;
            }
        }
        if step != 0.0 {
            self.distance = clampf(self.distance + step, self.floor_distance, self.total);
            self.latch(cx);
        }
        if self.distance >= self.total {
            self.speed_level = 0;
            cx.complete(base, team, pushing.and_then(|c| c.first), false);
            return;
        }
        self.announce(cx);
    }

    fn latch(&mut self, cx: &mut Ctx) {
        for &d in &cx.def.payload_checkpoints {
            if self.distance < d {
                continue;
            }
            let key = format!("{d:.4}");
            if self.latched.contains(&key) {
                continue;
            }
            self.latched.push(key);
            self.floor_distance = maxf(self.floor_distance, d);
            let team = cx.def.side();
            // `at` in the script's event is the distance; the fraction is it over the total.
            cx.out.push(Event::new("checkpoint").value(d).team(team));
        }
    }

    fn announce(&mut self, cx: &mut Ctx) {
        let f = self.progress();
        cx.announce(&mut self.last_fraction, f, 0.002, self.pushing_team);
    }
}
