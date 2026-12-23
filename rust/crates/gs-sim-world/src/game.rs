//! What a game says about a damage between the rules and the limits (`GSDamageResolver.adjust`), as rows it sends when
//! they change: who is safe, whose spawn is guarded, and how much more or less somebody deals and takes.

use std::collections::HashMap;

use gs_sim_damage::{Damage, Refused, is_equal_approx};

/// One player's part.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Standing {
    /// Times what it does to others, and to itself.
    pub dealt: f64,
    /// Times what is done to it.
    pub taken: f64,
    /// Nothing hurts it.
    pub safe: bool,
    /// Its spawn is guarded before this tick; its own damage still counts.
    pub guarded_until: i64,
}

impl Default for Standing {
    fn default() -> Self {
        Self {
            dealt: 1.0,
            taken: 1.0,
            safe: false,
            guarded_until: i64::MIN,
        }
    }
}

/// The match's part, and every player's that is not the default.
#[derive(Clone, Debug, Default)]
pub struct Game {
    /// Nobody is hurt at all (a warmup).
    pub calm: bool,
    /// The world itself (attacker 0) reaches a guarded spawn.
    pub world_passes_guard: bool,
    standings: HashMap<i64, Standing>,
}

impl Game {
    /// What `player` is from now on.
    pub fn set(&mut self, player: i64, standing: Standing) {
        if standing == Standing::default() {
            self.standings.remove(&player);
        } else {
            self.standings.insert(player, standing);
        }
    }

    pub fn forget(&mut self, player: i64) {
        self.standings.remove(&player);
    }

    #[must_use]
    pub fn of(&self, player: i64) -> Standing {
        self.standings.get(&player).copied().unwrap_or_default()
    }

    /// Whether `victim`'s guarded spawn keeps this damage off (`GSSpawnProtection.blocks`).
    fn guards(&self, victim: &Standing, damage: &Damage) -> bool {
        damage.tick < victim.guarded_until
            && damage.attacker != damage.victim
            && !(damage.attacker == 0 && self.world_passes_guard)
    }

    /// The game's say over one damage, called where the script calls `adjust`.
    pub fn adjust(&self, damage: &mut Damage) {
        if damage.refused.is_some() {
            return;
        }
        let victim = self.of(damage.victim);
        if victim.safe || self.calm {
            damage.refuse(Refused::ByGame);
            return;
        }
        if self.guards(&victim, damage) {
            damage.refuse(Refused::SpawnProtected);
            return;
        }
        let scale = self.of(damage.attacker).dealt * victim.taken;
        if !is_equal_approx(scale, 1.0) {
            damage.scale_by(scale);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(attacker: i64, victim: i64, tick: i64) -> Damage {
        let mut damage = Damage::new(attacker, victim, 10.0, Some(0));
        damage.tick = tick;
        damage
    }

    #[test]
    fn a_guarded_spawn_keeps_others_off_until_its_tick() {
        let mut game = Game::default();
        let guarded = Standing {
            guarded_until: 20,
            ..Standing::default()
        };
        game.set(2, guarded);
        let refused = |game: &Game, mut d: Damage| {
            game.adjust(&mut d);
            d.refused.is_some()
        };
        assert!(refused(&game, hit(1, 2, 19)));
        assert!(!refused(&game, hit(1, 2, 20)));
        assert!(!refused(&game, hit(2, 2, 19)));
        assert!(refused(&game, hit(0, 2, 19)));
        game.world_passes_guard = true;
        assert!(!refused(&game, hit(0, 2, 19)));
    }

    #[test]
    fn scales_multiply_and_a_calm_match_hurts_nobody() {
        let mut game = Game::default();
        let dealer = Standing {
            dealt: 2.0,
            ..Standing::default()
        };
        let taker = Standing {
            taken: 1.5,
            ..Standing::default()
        };
        game.set(1, dealer);
        game.set(2, taker);
        let mut damage = hit(1, 2, 0);
        game.adjust(&mut damage);
        assert!((damage.amount - 30.0).abs() < 1e-9);
        game.calm = true;
        let mut damage = hit(1, 2, 0);
        game.adjust(&mut damage);
        assert!(damage.refused.is_some());
    }
}
