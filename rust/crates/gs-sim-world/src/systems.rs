//! What follows the shots in a tick: stomps, a map's volumes, projectiles and pickups, in Fatal Contact's order. A
//! system without rules or members does nothing, so a game leaves one to its scripts by not filling it in.

use crate::pickups::{Gives, Pickups, Taker};
use crate::projectiles::Projectiles;
use crate::shots::{Field, Shown};
use crate::stomps::{Stomped, Stomps};
use crate::turn::{Site, World};
use crate::walls::Walls;
use crate::zones::{Hull, Zones};
use gs_sim_math::Vec3;
use gs_sim_players::state::{ALIVE, States};

/// The systems and what they answered.
#[derive(Clone, Debug, Default)]
pub struct Systems {
    pub hull: Hull,
    pub stomps: Stomps,
    pub zones: Zones,
    pub projectiles: Projectiles,
    pub pickups: Pickups,
    /// This tick's stomps that hurt.
    pub stomped: Vec<Stomped>,
}

/// What a player is short of when they step on something.
struct Needs {
    health: bool,
    ammo: bool,
}

impl Taker for Needs {
    fn wants(&self, gives: &Gives) -> bool {
        match gives {
            Gives::Health(_) => self.health,
            Gives::Ammo(_) => self.ammo,
            Gives::Points(_) | Gives::Script => true,
        }
    }
}

impl World {
    /// One tick of every system. `falls` are this tick's landings (player, speed).
    ///
    /// Clear [`Projectiles::flown`] and [`Pickups::picked`] once read.
    pub fn systems<S: Site, P: Shown, W: Walls>(
        &mut self,
        states: &mut States,
        field: &mut Field<'_, S, P, W>,
        falls: &[(i64, f64)],
        delta: f64,
    ) {
        let (site, tick) = (field.site, field.tick);
        let hull = self.systems.hull;
        self.systems.stomped =
            self.systems
                .stomps
                .step(&mut self.combat, states, site, &hull, falls, tick);
        self.systems
            .zones
            .hurts(&mut self.combat, states, site, &hull, tick);
        for slot in self.systems.zones.supplies(states, site, &hull, tick) {
            let most = states.cols(slot).map_or(0.0, |c| c[ALIVE + 2]);
            self.combat.heal(states, slot, most);
            self.refill(slot, 1.0);
        }
        self.systems
            .projectiles
            .step(&mut self.combat, states, field, delta);
        self.pick_up(states, site, tick);
    }

    /// Whether a carried weapon has room for more reserve.
    pub fn needs_ammo(&self, slot: usize) -> bool {
        self.reserves(slot).iter().any(|&(pool, cap)| {
            self.player(slot)
                .is_some_and(|p| p.arsenal.pools.count(pool) < cap)
        })
    }

    /// Gives every carried weapon `share` of a full reserve.
    pub fn refill(&mut self, slot: usize, share: f64) {
        let reserves = self.reserves(slot);
        let Some(player) = self.player_mut(slot) else {
            return;
        };
        let mut told = Vec::new();
        for (pool, cap) in reserves {
            player
                .arsenal
                .add_ammo(pool, (cap as f64 * share).ceil() as i64, &mut told);
        }
        self.events.extend(told.into_iter().map(|e| (slot, e)));
    }

    /// The pool and full reserve of every carried weapon that draws on one, in slot order.
    fn reserves(&self, slot: usize) -> Vec<(i32, i64)> {
        let Some(player) = self.player(slot) else {
            return Vec::new();
        };
        let arsenal = &player.arsenal;
        arsenal
            .order()
            .into_iter()
            .filter_map(|n| self.defs.get(arsenal.slot(n)?.def))
            .filter(|d| d.uses_ammo() && d.ammo >= 0 && !d.infinite_reserve)
            .map(|d| (d.ammo, d.reserve_cap()))
            .collect()
    }

    /// Everyone alive takes what they stand on, in roster order. What a player wants is settled before anything is
    /// given, so someone barely hurt takes both of two health drops.
    fn pick_up(&mut self, states: &mut States, site: &impl Site, tick: i64) {
        if self.systems.pickups.list.is_empty() {
            return;
        }
        self.systems.pickups.respawn(tick);
        for slot in states.roster().to_vec() {
            let (Some(row), Some(cols), Some(id)) =
                (states.cols(slot), site.cols(slot), states.id(slot))
            else {
                continue;
            };
            let at = Vec3::new(cols[0] as f32, cols[1] as f32, cols[2] as f32);
            if row[ALIVE] == 0.0 || !self.systems.pickups.near(at) {
                continue;
            }
            let needs = Needs {
                health: row[ALIVE + 1] < row[ALIVE + 2],
                ammo: self.needs_ammo(slot),
            };
            let mut from = 0;
            while let Some(index) = self.systems.pickups.under(from, at, &needs) {
                from = index + 1;
                let gives = self.systems.pickups.list[index].gives;
                self.systems.pickups.take(index, id, tick);
                match gives {
                    Gives::Health(amount) => {
                        self.combat.heal(states, slot, amount);
                    }
                    Gives::Ammo(share) => self.refill(slot, share),
                    Gives::Points(_) | Gives::Script => {}
                }
            }
        }
        self.systems.pickups.sweep_out(tick);
    }
}
