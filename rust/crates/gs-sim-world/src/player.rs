//! What one player keeps between ticks for its turn.

use gs_sim_arsenal::{Arsenal, Def, Event, button};

/// What a player asks for this tick, from its net command or its bot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Order {
    pub buttons: i64,
    /// A weapon slot asked for by number; 0 = none.
    pub slot: i64,
    /// The move this tick was a sprint.
    pub sprinting: bool,
}

/// A player's own part of the turn. Where it stands and how it fares are the motor's and the player table's.
#[derive(Clone, Debug)]
pub struct Player {
    /// Names the player in the spread's seed and in what it fires.
    pub entity: i64,
    pub arsenal: Arsenal,
    pub order: Order,
    /// A shot the client fired earlier: the yaw and pitch it had, for the next turn only.
    pub late_aim: Option<(f64, f64)>,
    /// How many ticks ago that shot was fired, for the next turn only.
    pub late_behind: i64,
    /// The weapon ([`Def::id`]) the client says it fired, for the next turn only.
    pub fired_with: Option<i32>,
    /// Sent no command: takes no part in the next turn, and is not timed by it.
    pub sits_out: bool,
    /// Only these slots may be used while it is not empty, best first.
    pub allowed: Vec<i64>,
    /// How far up the sights are, 0..1, and the walking speed they leave.
    pub ads_progress: f64,
    pub ads_move: f64,
    /// Counts uses, for clients to notice one by.
    pub fire_seq: i64,
    /// `GSWeaponNet`'s number of the last use's kind.
    pub fire_kind: i64,
    pub(crate) previous: i64,
    pub aim_ticks: i64,
    pub(crate) bash_ready: i64,
    switch_seen: i64,
    switch_from: i64,
}

/// What a [`Player`] keeps beside its arsenal, as numbers: the buttons held last tick, ticks aimed, the tick melee is
/// ready, uses so far, the kind of the last, the sights and their speed factor, the tick the running switch was first
/// seen and the slot it left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Extras(pub [f64; 9]);

impl Extras {
    pub const LEN: usize = 9;

    pub fn from_row(row: &[f64]) -> Option<Self> {
        let row: [f64; 9] = row.try_into().ok()?;
        row.iter().all(|v| v.is_finite()).then_some(Self(row))
    }
}

impl Player {
    pub fn new(entity: i64, arsenal: Arsenal) -> Self {
        Self {
            entity,
            arsenal,
            order: Order::default(),
            late_aim: None,
            late_behind: 0,
            fired_with: None,
            sits_out: false,
            allowed: Vec::new(),
            ads_progress: 0.0,
            ads_move: 1.0,
            fire_seq: 0,
            fire_kind: 0,
            previous: 0,
            aim_ticks: 0,
            bash_ready: 0,
            switch_seen: -1,
            switch_from: -1,
        }
    }

    pub fn extras(&self) -> Extras {
        Extras([
            self.previous as f64,
            self.aim_ticks as f64,
            self.bash_ready as f64,
            self.fire_seq as f64,
            self.fire_kind as f64,
            self.ads_progress,
            self.ads_move,
            self.switch_seen as f64,
            self.switch_from as f64,
        ])
    }

    pub fn set_extras(&mut self, from: &Extras) {
        let v = &from.0;
        self.previous = v[0] as i64;
        self.aim_ticks = v[1] as i64;
        self.bash_ready = v[2] as i64;
        self.fire_seq = v[3] as i64;
        self.fire_kind = v[4] as i64;
        self.ads_progress = v[5];
        self.ads_move = v[6];
        self.switch_seen = v[7] as i64;
        self.switch_from = v[8] as i64;
    }

    /// Remembers when the switch now running began, and from which slot.
    pub(crate) fn note_switch(&mut self, tick: i64) {
        if !self.arsenal.is_switching() {
            (self.switch_seen, self.switch_from) = (-1, -1);
        } else if self.switch_seen < 0 {
            (self.switch_seen, self.switch_from) = (tick, self.arsenal.current());
        }
    }

    /// The client already fired with a weapon this side is still switching to: ends the switch, once it has run its
    /// time but for `slack` ticks. Whether it did.
    pub(crate) fn settle_fired(
        &mut self,
        defs: &[Def],
        order: &Order,
        tick: i64,
        slack: i64,
        events: &mut Vec<Event>,
    ) -> bool {
        let Some(id) = self.fired_with.take() else {
            return false;
        };
        if order.buttons & button::ATTACK == 0
            || !self.arsenal.is_switching()
            || self.switch_seen < 0
        {
            return false;
        }
        let of = |n: i64| self.arsenal.slot(n).and_then(|s| defs.get(s.def));
        let Some((slot, def)) = self
            .arsenal
            .order()
            .into_iter()
            .find_map(|n| of(n).filter(|d| d.id == id).map(|d| (n, d)))
        else {
            return false;
        };
        let current = self.arsenal.current();
        if slot != current && order.slot != slot {
            return false;
        }
        let from = if current != slot {
            current
        } else {
            self.switch_from
        };
        let rate = self.arsenal.rules.rate;
        let mut owed = def.ticks(def.deploy_ticks, rate);
        if from != slot && from >= 0 {
            owed += of(from).map_or(0, |d| d.ticks(d.holster_ticks, rate));
        }
        tick - self.switch_seen + slack >= owed && self.arsenal.settle_in_hand(slot, events)
    }
}
