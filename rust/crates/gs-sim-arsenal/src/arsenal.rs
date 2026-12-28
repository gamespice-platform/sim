//! The arsenal's state, its ammo pools and its reload and switch clocks.

use crate::def::{Action, Def, Mode};
use crate::turn::{Command, Context, button};
use gs_sim_weapon::State;
use gs_sim_weapon::shot::RecoilState;

/// What the arsenal announces, in the order the script emits its signals. Weapons are slot numbers, pools are the
/// game's ammo indices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    DryUsed(i64),
    ReloadStarted(i64),
    ReloadFinished(i64, i64),
    ChargeFull(i64),
    Switched(i64, i64),
    FireMode(i64, Mode),
    Ammo(i32, i64),
    Carried,
}

/// The arsenal's own settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rules {
    /// Ticks per second the server runs at.
    pub rate: i64,
    pub max_slots: i64,
    /// Weapons one slot holds, the one shown included.
    pub slot_capacity: usize,
    pub fire_buffer_seconds: f64,
    pub auto_switch_on_empty: bool,
    /// A dry pull reloads even a weapon that does not reload itself: for a player with no reload key, a bot.
    pub reload_dry_magazine: bool,
    pub carry: Option<Carry>,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            rate: 64,
            max_slots: 8,
            slot_capacity: 1,
            fire_buffer_seconds: 0.15,
            auto_switch_on_empty: true,
            reload_dry_magazine: false,
            carry: None,
        }
    }
}

/// Carry weight, when the game limits it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Carry {
    pub capacity: f64,
}

/// `GSWeaponAmmo`: a count and a cap (0 = none) per ammo type.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pools {
    rows: Vec<(i64, i64)>,
}

impl Pools {
    fn row(&mut self, pool: i32) -> Option<&mut (i64, i64)> {
        let i = usize::try_from(pool).ok()?;
        if self.rows.len() <= i {
            self.rows.resize(i + 1, (0, 0));
        }
        self.rows.get_mut(i)
    }

    fn peek(&self, pool: i32) -> (i64, i64) {
        usize::try_from(pool)
            .ok()
            .and_then(|i| self.rows.get(i).copied())
            .unwrap_or_default()
    }

    pub fn count(&self, pool: i32) -> i64 {
        self.peek(pool).0
    }

    pub fn cap(&self, pool: i32) -> i64 {
        self.peek(pool).1
    }

    pub fn set_cap(&mut self, pool: i32, cap: i64) {
        if let Some(row) = self.row(pool) {
            row.1 = cap;
            if cap > 0 {
                row.0 = row.0.min(cap);
            }
        }
    }

    /// How many went in.
    pub fn add(&mut self, pool: i32, amount: i64) -> i64 {
        let Some(row) = self.row(pool) else { return 0 };
        if amount <= 0 {
            return 0;
        }
        let room = if row.1 > 0 {
            (row.1 - row.0).max(0)
        } else {
            amount
        };
        let added = amount.min(room);
        row.0 += added;
        added
    }

    /// How many came out.
    pub fn take(&mut self, pool: i32, amount: i64) -> i64 {
        let Some(row) = self.row(pool) else { return 0 };
        let taken = amount.clamp(0, row.0.max(0));
        row.0 -= taken;
        taken
    }

    pub fn clear(&mut self) {
        self.rows.clear();
    }

    /// Count and cap of every pool up to the last one touched.
    pub fn rows(&self) -> &[(i64, i64)] {
        &self.rows
    }

    /// Takes counts and caps as they are; a count above its cap stays, as it does in the script.
    pub fn set_rows(&mut self, rows: Vec<(i64, i64)>) {
        self.rows = rows;
    }
}

/// One carried weapon: `GSWeaponSlot` and its behaviour's own state.
#[derive(Clone, Debug)]
pub struct Slot {
    /// Index into the game's [`Def`] list.
    pub def: usize,
    pub magazine: i64,
    pub mode: i64,
    pub spread: State,
    pub recoil: RecoilState,
}

/// One player's weapons.
#[derive(Clone, Debug)]
pub struct Arsenal {
    pub rules: Rules,
    pub disabled: bool,
    /// The hands work and the trigger does not: a round's freeze, where switching stays.
    pub holds_fire: bool,
    pub pools: Pools,
    /// In the order the slots were filled, as the script's dictionary keeps them.
    pub(crate) slots: Vec<(i64, Slot)>,
    pub(crate) shelf: Vec<(i64, Vec<Slot>)>,
    pub(crate) current: i64,
    pub(crate) previous: i64,
    pub(crate) next_use: i64,
    pub(crate) use_index: i64,
    pub(crate) switch_to: i64,
    pub(crate) switch_done: i64,
    pub(crate) holstering: bool,
    pub(crate) reloading: bool,
    pub(crate) reload_done: i64,
    pub(crate) burst_left: i64,
    pub(crate) charge_started: i64,
    pub(crate) charge_announced: bool,
    pub(crate) held_ticks: i64,
    pub(crate) buffer_until: i64,
}

impl Default for Arsenal {
    fn default() -> Self {
        Self::new(Rules::default())
    }
}

impl Arsenal {
    pub fn new(rules: Rules) -> Self {
        Self {
            rules,
            disabled: false,
            holds_fire: false,
            pools: Pools::default(),
            slots: Vec::new(),
            shelf: Vec::new(),
            current: 0,
            previous: 0,
            next_use: 0,
            use_index: 0,
            switch_to: 0,
            switch_done: -1,
            holstering: false,
            reloading: false,
            reload_done: -1,
            burst_left: 0,
            charge_started: -1,
            charge_announced: false,
            held_ticks: 0,
            buffer_until: -1,
        }
    }

    /// The slot number in hand; 0 = empty hand.
    pub fn current(&self) -> i64 {
        self.current
    }

    pub fn next_use(&self) -> i64 {
        self.next_use
    }

    /// Moves the use clock: `rebase_next_use`, for a shot credited to an earlier tick.
    pub fn rebase_next_use(&mut self, by: i64) {
        self.next_use += by;
    }

    pub fn is_switching(&self) -> bool {
        self.switch_done >= 0
    }

    pub fn is_reloading(&self) -> bool {
        self.reloading
    }

    pub fn slot(&self, number: i64) -> Option<&Slot> {
        self.slots
            .iter()
            .find(|(n, _)| *n == number)
            .map(|(_, s)| s)
    }

    pub(crate) fn slot_mut(&mut self, number: i64) -> Option<&mut Slot> {
        self.slots
            .iter_mut()
            .find(|(n, _)| *n == number)
            .map(|(_, s)| s)
    }

    /// The filled slot numbers, lowest first.
    pub fn order(&self) -> Vec<i64> {
        let mut out: Vec<i64> = self.slots.iter().map(|(n, _)| *n).collect();
        out.sort_unstable();
        out
    }

    pub(crate) fn def_of<'d>(&self, defs: &'d [Def], number: i64) -> Option<&'d Def> {
        defs.get(self.slot(number)?.def)
    }

    /// `_can_pay`.
    pub(crate) fn can_pay(&self, defs: &[Def], number: i64) -> bool {
        let Some(slot) = self.slot(number) else {
            return false;
        };
        let Some(def) = defs.get(slot.def) else {
            return false;
        };
        if !def.uses_ammo() {
            true
        } else if def.uses_magazine() {
            slot.magazine >= def.cost
        } else {
            def.infinite_reserve || self.pools.count(def.ammo) >= def.cost
        }
    }

    pub(crate) fn cancel_transient(&mut self) {
        self.cancel_reload();
        self.burst_left = 0;
        self.charge_started = -1;
        self.charge_announced = false;
        self.held_ticks = 0;
        self.buffer_until = -1;
    }

    /// Drops a reload where it stands: a use, or a blow with the weapon ([`crate::Bash`]).
    pub fn cancel_reload(&mut self) {
        self.reloading = false;
        self.reload_done = -1;
    }

    /// Nothing this tick reads the aim: the trigger is held and the weapon is between two uses.
    pub fn is_cooling_for(&self, defs: &[Def], command: &Command, ctx: &Context) -> bool {
        if self.disabled || self.is_switching() || ctx.posture.tick >= self.next_use {
            return false;
        }
        if command.buttons & (button::ATTACK | button::FIRE_MODE) != button::ATTACK
            || (ctx.posture.sprinting && ctx.sprint_blocks_fire)
        {
            return false;
        }
        match self.def_of(defs, self.current) {
            Some(def) if def.action != Action::Script => {
                !matches!(self.fire_mode(defs), Some(Mode::Charge | Mode::Burst))
            }
            _ => false,
        }
    }

    pub(crate) fn force_select(&mut self, number: i64, events: &mut Vec<Event>) {
        let from = self.current;
        if from == number {
            return;
        }
        if from != 0 {
            self.previous = from;
        }
        self.current = number;
        self.switch_done = -1;
        self.holstering = false;
        self.cancel_transient();
        events.push(Event::Switched(from, number));
    }

    /// Puts `number` in hand at once: `equip`, `bring_to_hand`; 0 empties the hand.
    pub fn equip(&mut self, number: i64, events: &mut Vec<Event>) -> bool {
        if number != 0 && self.slot(number).is_none() {
            return false;
        }
        self.force_select(number, events);
        true
    }

    /// Ends a switch the shooter's own end has finished, keeping the use clock: `settle_in_hand`. True when it
    /// changed something.
    pub fn settle_in_hand(&mut self, number: i64, events: &mut Vec<Event>) -> bool {
        if self.slot(number).is_none() {
            return false;
        }
        if number != self.current {
            self.force_select(number, events);
            return true;
        }
        let was = self.is_switching();
        self.switch_done = -1;
        self.holstering &= !was;
        was
    }

    /// Starts a switch: the held weapon holsters first.
    pub fn select(&mut self, defs: &[Def], number: i64, tick: i64) -> bool {
        if self.disabled
            || number == self.current
            || self.slot(number).is_none()
            || (self.is_switching() && self.switch_to == number)
        {
            return false;
        }
        let holster = self
            .def_of(defs, self.current)
            .map_or(0, |d| d.ticks(d.holster_ticks, self.rules.rate));
        self.switch_to = number;
        self.holstering = true;
        self.switch_done = tick + holster;
        self.cancel_transient();
        true
    }

    /// The next (`step` 1) or previous (-1) filled slot.
    pub fn select_step(&mut self, defs: &[Def], step: i64, tick: i64) -> bool {
        let order = self.order();
        if order.len() < 2 {
            return false;
        }
        let at = order
            .iter()
            .position(|n| *n == self.current)
            .map_or(-1, |i| i as i64);
        let to = order[(at + step).rem_euclid(order.len() as i64) as usize];
        self.select(defs, to, tick)
    }

    /// The weapon held before this one.
    pub fn select_last(&mut self, defs: &[Def], tick: i64) -> bool {
        self.slot(self.previous).is_some() && self.select(defs, self.previous, tick)
    }

    pub(crate) fn advance_switch(&mut self, defs: &[Def], tick: i64, events: &mut Vec<Event>) {
        if self.switch_done < 0 || tick < self.switch_done {
            return;
        }
        if self.holstering {
            let from = self.current;
            self.previous = from;
            self.current = self.switch_to;
            self.holstering = false;
            let deploy = self
                .def_of(defs, self.current)
                .map_or(0, |d| d.ticks(d.deploy_ticks, self.rules.rate));
            self.switch_done = tick + deploy.max(0);
            events.push(Event::Switched(from, self.current));
            return;
        }
        self.switch_done = -1;
        if self.slot(self.current).is_some() {
            self.next_use = self.next_use.max(tick);
        }
    }

    pub fn begin_reload(&mut self, defs: &[Def], tick: i64, events: &mut Vec<Event>) -> bool {
        if self.disabled || self.reloading || self.is_switching() {
            return false;
        }
        let Some(slot) = self.slot(self.current) else {
            return false;
        };
        let Some(def) = defs.get(slot.def) else {
            return false;
        };
        if !def.uses_magazine()
            || def.magazine - slot.magazine <= 0
            || (def.ammo >= 0 && self.pools.count(def.ammo) < 1)
        {
            return false;
        }
        let wait = if def.reload_per_round {
            def.reload_start_ticks
        } else {
            def.reload_ticks
        };
        self.reload_done = tick + def.ticks(wait, self.rules.rate);
        self.reloading = true;
        events.push(Event::ReloadStarted(self.current));
        true
    }

    pub(crate) fn advance_reload(&mut self, defs: &[Def], tick: i64, events: &mut Vec<Event>) {
        if !self.reloading || self.reload_done < 0 || tick < self.reload_done {
            return;
        }
        let current = self.current;
        let Some((def, had)) = self
            .slot(current)
            .and_then(|s| defs.get(s.def).map(|d| (d, s.magazine)))
        else {
            self.reloading = false;
            return;
        };
        let want = if def.reload_per_round {
            1
        } else {
            def.magazine - had
        };
        let endless = def.endless();
        let took = if endless {
            want
        } else {
            want.min(self.pools.count(def.ammo))
        };
        if took <= 0 {
            self.cancel_reload();
            return;
        }
        if !endless {
            self.pools.take(def.ammo, took);
        }
        let magazine = had + took;
        if let Some(slot) = self.slot_mut(current) {
            slot.magazine = magazine;
        }
        if def.ammo >= 0 {
            events.push(Event::Ammo(def.ammo, self.pools.count(def.ammo)));
        }
        if def.reload_per_round
            && magazine < def.magazine
            && (endless || self.pools.count(def.ammo) >= 1)
        {
            self.reload_done = tick + def.ticks(def.reload_ticks, self.rules.rate);
        } else {
            self.cancel_reload();
            events.push(Event::ReloadFinished(current, magazine));
        }
    }

    pub fn fire_mode(&self, defs: &[Def]) -> Option<Mode> {
        let slot = self.slot(self.current)?;
        Some(defs.get(slot.def)?.mode_at(slot.mode))
    }

    pub fn set_fire_mode(&mut self, defs: &[Def], mode: Mode, events: &mut Vec<Event>) -> bool {
        if self.burst_left > 0 || self.charge_started >= 0 {
            return false;
        }
        let current = self.current;
        let Some(at) = self
            .def_of(defs, current)
            .and_then(|d| d.modes.iter().position(|m| *m == mode))
        else {
            return false;
        };
        if let Some(slot) = self.slot_mut(current)
            && slot.mode != at as i64
        {
            slot.mode = at as i64;
            events.push(Event::FireMode(current, mode));
        }
        true
    }

    pub fn cycle_fire_mode(&mut self, defs: &[Def], events: &mut Vec<Event>) -> bool {
        let Some((def, at)) = self
            .slot(self.current)
            .and_then(|s| defs.get(s.def).map(|d| (d, s.mode)))
        else {
            return false;
        };
        let n = def.modes.len() as i64;
        if n < 2 {
            return false;
        }
        let next = def.modes[((at.clamp(0, n - 1) + 1) % n) as usize];
        self.set_fire_mode(defs, next, events)
    }

    /// `_charge_value`: how drawn the held weapon is; 1 when nothing is being drawn.
    pub fn charge_value(&self, defs: &[Def], number: i64, tick: i64) -> f64 {
        match self.def_of(defs, number) {
            Some(d) if self.charge_started >= 0 && d.mode == Mode::Charge => {
                d.charge_at(tick - self.charge_started, self.rules.rate)
            }
            _ => 1.0,
        }
    }
}
