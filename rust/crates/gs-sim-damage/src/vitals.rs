//! One body's health and armour.

use crate::damage::{Damage, Refused};
use crate::resolve::DamageType;

/// `GSHealth`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vitals {
    pub health: f64,
    pub max_health: f64,
    /// Health a heal may reach past the maximum, 0 = none.
    pub overheal_cap: f64,
    pub armour: f64,
    pub max_armour: f64,
    pub alive: bool,
    pub invulnerable: bool,
    pub invulnerable_until: i64,
    /// Never falls below [`Self::last_stand`].
    pub cannot_die: bool,
    pub last_stand: f64,
    pub spawn_protection_ticks: i64,
    pub regen_delay_ticks: i64,
    pub last_damage_tick: i64,
    /// Health lost since the last reset.
    pub damage_taken: f64,
}

impl Default for Vitals {
    fn default() -> Self {
        Self {
            health: 100.0,
            max_health: 100.0,
            overheal_cap: 0.0,
            armour: 0.0,
            max_armour: 100.0,
            alive: true,
            invulnerable: false,
            invulnerable_until: -1,
            cannot_die: false,
            last_stand: 1.0,
            spawn_protection_ticks: 0,
            regen_delay_ticks: 0,
            last_damage_tick: -1,
            damage_taken: 0.0,
        }
    }
}

impl Vitals {
    /// A new life.
    pub fn reset(&mut self, tick: i64) {
        self.health = self.max_health;
        self.armour = 0.0;
        self.alive = true;
        self.damage_taken = 0.0;
        self.last_damage_tick = tick - self.regen_delay_ticks - 1;
        self.invulnerable_until = if self.spawn_protection_ticks > 0 {
            tick + self.spawn_protection_ticks - 1
        } else {
            -1
        };
    }

    #[must_use]
    pub fn is_protected(&self, tick: i64) -> bool {
        self.invulnerable || tick <= self.invulnerable_until
    }

    /// Takes a resolved damage and writes on it what it cost.
    pub fn apply(&mut self, damage: &mut Damage, kind: Option<&DamageType>) {
        if damage.refused.is_some() {
            return;
        }
        if !self.alive {
            damage.refuse(Refused::AlreadyDead);
            return;
        }
        if self.invulnerable {
            damage.refuse(Refused::Invulnerable);
            return;
        }
        if damage.tick <= self.invulnerable_until {
            damage.refuse(Refused::SpawnProtected);
            return;
        }
        if damage.amount <= 0.0 {
            self.last_damage_tick = damage.tick;
            return;
        }
        let absorbed = self.absorb(damage.amount, kind);
        let mut to_health = (damage.amount - absorbed).max(0.0);
        if self.cannot_die {
            to_health = to_health.min((self.health - self.last_stand.max(0.1)).max(0.0));
        }
        damage.armour_absorbed = absorbed;
        damage.health_lost = to_health.min(self.health);
        self.health -= to_health;
        self.damage_taken += damage.health_lost;
        self.last_damage_tick = damage.tick;
        if self.health <= 0.0 {
            self.health = 0.0;
            self.alive = false;
            damage.lethal = true;
        }
    }

    fn absorb(&mut self, amount: f64, kind: Option<&DamageType>) -> f64 {
        let Some(kind) = kind else { return 0.0 };
        if self.armour <= 0.0 || kind.armour_share <= 0.0 || kind.armour_wear <= 0.0 {
            return 0.0;
        }
        let wanted = amount * kind.armour_share;
        let worn = self.armour.min(wanted * kind.armour_wear);
        self.armour -= worn;
        worn / kind.armour_wear
    }

    /// Returns what was healed.
    pub fn heal(&mut self, amount: f64) -> f64 {
        if !self.alive || amount <= 0.0 {
            return 0.0;
        }
        let healed = amount.min(self.max_health.max(self.overheal_cap) - self.health);
        if healed <= 0.0 {
            return 0.0;
        }
        self.health += healed;
        healed
    }

    /// Returns what was added.
    pub fn add_armour(&mut self, amount: f64) -> f64 {
        if !self.alive || amount <= 0.0 {
            return 0.0;
        }
        let added = amount.min(self.max_armour - self.armour).max(0.0);
        self.armour += added;
        added
    }
}
