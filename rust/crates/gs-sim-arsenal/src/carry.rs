//! What a player carries: giving, taking, dropping and cycling weapons (`gs_weapon_arsenal_carry.gd`).

use crate::arsenal::{Arsenal, Event, Slot};
use crate::def::Def;
use gs_sim_weapon::State;
use gs_sim_weapon::shot::RecoilState;

/// Why a weapon could not be given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// No such definition.
    Unknown,
    /// Its slot is past `max_slots`.
    Slot,
    Heavy,
}

/// A weapon out of the hand and on the ground.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dropped {
    pub def: usize,
    pub magazine: i64,
    pub reserve: i64,
    pub mode: i64,
}

impl Arsenal {
    fn shelf_of(&self, number: i64) -> &[Slot] {
        self.shelf
            .iter()
            .find(|(n, _)| *n == number)
            .map_or(&[], |(_, v)| v)
    }

    fn shelf_mut(&mut self, number: i64) -> &mut Vec<Slot> {
        let at = match self.shelf.iter().position(|(n, _)| *n == number) {
            Some(at) => at,
            None => {
                self.shelf.push((number, Vec::new()));
                self.shelf.len() - 1
            }
        };
        &mut self.shelf[at].1
    }

    fn put(&mut self, number: i64, slot: Slot) {
        match self.slot_mut(number) {
            Some(held) => *held = slot,
            None => self.slots.push((number, slot)),
        }
    }

    /// The weapons of a slot, the one shown first.
    pub fn weapons_in(&self, number: i64) -> impl Iterator<Item = &Slot> {
        let shown = self.slot(number);
        let behind = if shown.is_some() {
            self.shelf_of(number)
        } else {
            &[]
        };
        shown.into_iter().chain(behind)
    }

    /// Every weapon carried, slots in the order they were filled.
    pub fn carried(&self) -> impl Iterator<Item = (i64, &Slot)> {
        self.slots
            .iter()
            .flat_map(|(n, _)| self.weapons_in(*n).map(move |s| (*n, s)))
    }

    pub fn weight(&self, defs: &[Def]) -> f64 {
        let mut total = 0.0;
        for (_, s) in self.carried() {
            total += defs.get(s.def).map_or(0.0, |d| d.weight);
        }
        total
    }

    pub fn give(
        &mut self,
        defs: &[Def],
        weapon: usize,
        full: bool,
        events: &mut Vec<Event>,
    ) -> Result<(), Refused> {
        let def = defs.get(weapon).ok_or(Refused::Unknown)?;
        if def.slot > self.rules.max_slots {
            return Err(Refused::Slot);
        }
        let id = |s: &Slot| defs.get(s.def).map_or(-1, |d| d.id);
        let held = self.slot(def.slot);
        let stow = held.is_some_and(|h| id(h) != def.id)
            && self.weapons_in(def.slot).count() < self.rules.slot_capacity
            && !self.shelf_of(def.slot).iter().any(|s| id(s) == def.id);
        if let Some(carry) = self.rules.carry {
            let gone = held
                .filter(|_| !stow)
                .and_then(|h| defs.get(h.def))
                .map_or(0.0, |d| d.weight);
            if self.weight(defs) + def.weight - gone > carry.capacity && def.weight > gone {
                return Err(Refused::Heavy);
            }
        }
        if stow {
            if let Some(held) = held.cloned() {
                self.shelf_mut(def.slot).push(held);
            }
        } else if held.is_some() {
            let behind = self.shelf_mut(def.slot);
            if let Some(at) = behind.iter().position(|s| id(s) == def.id) {
                behind.remove(at);
            }
        }
        self.put(
            def.slot,
            Slot {
                def: weapon,
                magazine: if full { def.magazine } else { 0 },
                mode: 0,
                spread: State::default(),
                recoil: RecoilState::default(),
            },
        );
        if def.ammo >= 0 {
            if self.pools.cap(def.ammo) <= 0 && def.reserve_cap() > 0 {
                self.pools.set_cap(def.ammo, def.reserve_cap());
            }
            if full && def.reserve > 0 {
                self.add_ammo(def.ammo, def.reserve, events);
            }
        }
        events.push(Event::Carried);
        if self.current == 0 {
            self.force_select(def.slot, events);
        }
        Ok(())
    }

    pub fn add_ammo(&mut self, pool: i32, amount: i64, events: &mut Vec<Event>) -> i64 {
        let added = self.pools.add(pool, amount);
        if added > 0 {
            events.push(Event::Ammo(pool, self.pools.count(pool)));
        }
        added
    }

    /// Takes the shown weapon of a slot away; the next one on its shelf comes forward.
    pub fn take(&mut self, number: i64, events: &mut Vec<Event>) -> bool {
        if self.slot(number).is_none() {
            return false;
        }
        if self.current == number && self.shelf_of(number).is_empty() {
            let next = self.order().into_iter().find(|n| *n != number).unwrap_or(0);
            self.force_select(next, events);
        }
        if self.shelf_of(number).is_empty() {
            self.slots.retain(|(n, _)| *n != number);
        } else {
            let next = self.shelf_mut(number).remove(0);
            self.put(number, next);
        }
        events.push(Event::Carried);
        true
    }

    /// Takes every weapon away. Pools and the use clock stay, as in the script.
    pub fn clear(&mut self, events: &mut Vec<Event>) {
        self.slots.clear();
        self.shelf.clear();
        self.current = 0;
        self.previous = 0;
        self.switch_done = -1;
        self.reloading = false;
        self.burst_left = 0;
        self.charge_started = -1;
        events.push(Event::Carried);
    }

    /// The weapon of a slot leaves for the ground, with its pool when no other weapon shares it.
    pub fn drop_slot(
        &mut self,
        defs: &[Def],
        number: i64,
        events: &mut Vec<Event>,
    ) -> Option<Dropped> {
        if self.disabled {
            return None;
        }
        let held = self.slot(number)?.clone();
        let def = defs.get(held.def)?;
        let mut out = Dropped {
            def: held.def,
            magazine: held.magazine,
            reserve: 0,
            mode: held.mode,
        };
        if number == self.current {
            self.cancel_transient();
        }
        if self.shelf_of(number).is_empty() {
            self.take(number, events);
        } else {
            let next = self.shelf_mut(number).remove(0);
            self.put(number, next);
            if number == self.current {
                self.switch_to = number;
                self.holstering = false;
                self.switch_done = -1;
                events.push(Event::Switched(number, number));
            }
            events.push(Event::Carried);
        }
        if def.ammo >= 0 && !def.infinite_reserve {
            let shared = self
                .carried()
                .any(|(_, s)| defs.get(s.def).is_some_and(|d| d.ammo == def.ammo));
            if !shared {
                out.reserve = self.pools.take(def.ammo, self.pools.count(def.ammo));
                events.push(Event::Ammo(def.ammo, self.pools.count(def.ammo)));
            }
        }
        Some(out)
    }

    /// A picked up weapon's rounds and fire mode, after [`Arsenal::give`] put it in its slot.
    pub fn apply_dropped(&mut self, defs: &[Def], from: &Dropped, events: &mut Vec<Event>) {
        let Some(def) = defs.get(from.def) else {
            return;
        };
        let last_mode = (def.modes.len() as i64 - 1).max(0);
        let set = |s: &mut Slot| {
            if defs.get(s.def).is_some_and(|d| d.id == def.id) {
                s.magazine = from.magazine.clamp(0, def.magazine.max(0));
                if from.mode != 0 {
                    s.mode = from.mode.clamp(0, last_mode);
                }
            }
        };
        if let Some(shown) = self.slot_mut(def.slot) {
            set(shown);
            self.shelf_mut(def.slot).iter_mut().for_each(set);
        }
        if def.ammo >= 0 && from.reserve > 0 {
            self.add_ammo(def.ammo, from.reserve, events);
        }
        events.push(Event::Carried);
    }

    /// Brings the next weapon of the held slot forward.
    pub fn cycle_slot(&mut self, defs: &[Def], tick: i64, events: &mut Vec<Event>) -> bool {
        let current = self.current;
        if self.disabled || self.shelf_of(current).is_empty() {
            return false;
        }
        let Some(held) = self.slot(current).cloned() else {
            return false;
        };
        self.cancel_transient();
        let behind = self.shelf_mut(current);
        behind.push(held);
        let next = behind.remove(0);
        let deploy = defs
            .get(next.def)
            .map_or(0, |d| d.ticks(d.deploy_ticks, self.rules.rate));
        self.put(current, next);
        self.switch_to = current;
        self.holstering = false;
        self.switch_done = tick + deploy;
        events.push(Event::Switched(current, current));
        events.push(Event::Carried);
        true
    }

    /// Lets go of the heaviest weapons not in hand until the carry limit holds; the defs let go, in order.
    pub fn enforce_limit(&mut self, defs: &[Def], events: &mut Vec<Event>) -> Vec<usize> {
        let mut out = Vec::new();
        let Some(carry) = self.rules.carry else {
            return out;
        };
        let weight = |s: &Slot| defs.get(s.def).map_or(0.0, |d| d.weight);
        while self.weight(defs) - carry.capacity > 0.0001 {
            // (slot, place in the slot with 0 the one shown, weight, def)
            let mut worst: Option<(i64, usize, f64, usize)> = None;
            for (number, _) in &self.slots {
                for (at, s) in self.weapons_in(*number).enumerate() {
                    if (*number == self.current && at == 0)
                        || worst.is_some_and(|w| weight(s) <= w.2)
                    {
                        continue;
                    }
                    worst = Some((*number, at, weight(s), s.def));
                }
            }
            let Some((number, at, _, def)) = worst else {
                break;
            };
            out.push(def);
            if at == 0 {
                self.take(number, events);
            } else {
                self.shelf_mut(number).remove(at - 1);
                events.push(Event::Carried);
            }
        }
        out
    }
}
