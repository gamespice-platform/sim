//! Bodies the shots meet that sit in no slot of the player table: the monsters of a horde, a dummy.
//!
//! The script owns them and says each tick with shots where they stand and how healthy they are ([`Combat::guests`]).
//! They are never moved back in time: no screen kept where they were. One that dies is out of the way of the next
//! shot, as a dead player is.

use crate::shots::{Combat, Target};
use gs_sim_damage::{Damage, Refused, Vitals};
use gs_sim_players::state::States;
use gs_sim_weapon::bullet::Xform;

/// One body outside the player table.
#[derive(Clone, Debug)]
pub struct Guest {
    pub entity: i64,
    /// 0 = in no team.
    pub team: i64,
    /// Its boxes are on.
    pub enabled: bool,
    /// Where its hitbox set stands in the world.
    pub global: Xform,
    /// All of its vitals are in [`Target::guard`]: there is no row to share them with.
    pub target: Target,
}

impl Guest {
    /// Whether a shot can meet it.
    #[must_use]
    pub fn stands(&self) -> bool {
        self.enabled && self.target.guard.alive
    }
}

impl Combat {
    #[must_use]
    pub fn guest(&self, entity: i64) -> Option<&Guest> {
        self.guests.iter().find(|g| g.entity == entity)
    }

    pub fn guest_mut(&mut self, entity: i64) -> Option<&mut Guest> {
        self.guests.iter_mut().find(|g| g.entity == entity)
    }

    /// Takes `guest`, in place of the one with its id.
    pub fn put_guest(&mut self, guest: Guest) {
        match self.guest_mut(guest.entity) {
            Some(held) => *held = guest,
            None => self.guests.push(guest),
        }
    }

    pub fn remove_guest(&mut self, entity: i64) -> bool {
        let before = self.guests.len();
        self.guests.retain(|g| g.entity != entity);
        self.guests.len() != before
    }

    /// Applies one resolved damage to a victim without a row.
    pub(crate) fn land_on_guest(&mut self, damage: &mut Damage, fired: i64) {
        let kind = damage.kind.and_then(|k| self.resolver.types.get(k));
        let guest = self.guests.iter_mut().find(|g| g.entity == damage.victim);
        let Some(guest) = guest else {
            damage.refuse(Refused::NoHealth);
            return;
        };
        let mut body: Vitals = guest.target.guard;
        body.apply(damage, kind);
        if damage.refused.is_some() {
            return;
        }
        if damage.lethal {
            guest.target.died = Some(fired);
        }
        guest.target.guard = body;
    }

    /// Entities whose vitals the script has to send: new here, or a target the table lists and nobody made one.
    #[must_use]
    pub fn stale(&self, states: &States) -> Vec<i64> {
        let players = states.roster().iter().filter_map(|&slot| {
            let told = self.target(slot).is_some_and(|t| t.told);
            (!told).then(|| states.id(slot)).flatten()
        });
        let guests = self.guests.iter().filter(|g| !g.target.told);
        players.chain(guests.map(|g| g.entity)).collect()
    }
}
