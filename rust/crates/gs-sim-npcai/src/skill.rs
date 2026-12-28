//! How well one player of gs-npc-ai-director's party is doing, from what the game told the director.

/// The director's `skill_*` rules.
#[derive(Clone, Copy, Debug, Default)]
pub struct Rules {
    pub sample_seconds: f64,
    pub death_weight: f64,
    pub revive_weight: f64,
    pub kill_weight: f64,
    pub reference_load: f64,
    pub min: f64,
    pub max: f64,
    pub smoothing: f64,
    pub warmup_seconds: f64,
}

/// What a player did, for [`Skill::note`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deed {
    Death,
    Revive,
    Kill,
}

/// One player's running estimate: 1 is average, above it is stronger.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Skill {
    estimate: f64,
    observed: f64,
    since: f64,
    damage: f64,
    deaths: f64,
    revives: f64,
    kills: f64,
}

impl Default for Skill {
    fn default() -> Self {
        Self {
            estimate: 1.0,
            observed: 0.0,
            since: 0.0,
            damage: 0.0,
            deaths: 0.0,
            revives: 0.0,
            kills: 0.0,
        }
    }
}

fn lerp(from: f64, to: f64, t: f64) -> f64 {
    from + (to - from) * t
}

impl Skill {
    pub fn note(&mut self, deed: Deed) {
        match deed {
            Deed::Death => self.deaths += 1.0,
            Deed::Revive => self.revives += 1.0,
            Deed::Kill => self.kills += 1.0,
        }
    }

    /// One tick, with the health lost in it. The estimate moves once per sample.
    pub fn advance(&mut self, rules: &Rules, lost: f64, delta: f64) {
        self.damage += lost.max(0.0);
        self.observed += delta;
        self.since += delta;
        if self.since < rules.sample_seconds || self.since <= 0.0 {
            return;
        }
        let per_minute = 60.0 / self.since;
        let load = self.damage * per_minute + self.deaths * per_minute * rules.death_weight
            - self.revives * per_minute * rules.revive_weight
            - self.kills * per_minute * rules.kill_weight;
        let raw = 2.0 - load.max(0.0) / rules.reference_load.max(0.0001);
        let raw = raw.max(rules.min).min(rules.max);
        *self = Self {
            estimate: lerp(self.estimate, raw, rules.smoothing),
            observed: self.observed,
            ..Self::default()
        };
    }

    /// The share of the peak this player is worth, eased in over the warm-up.
    #[must_use]
    pub fn multiplier(&self, rules: &Rules) -> f64 {
        let known = if rules.warmup_seconds > 0.0 {
            (self.observed / rules.warmup_seconds).clamp(0.0, 1.0)
        } else {
            1.0
        };
        lerp(1.0, self.estimate, known)
            .max(rules.min)
            .min(rules.max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULES: Rules = Rules {
        sample_seconds: 1.0,
        death_weight: 1.0,
        revive_weight: 0.0,
        kill_weight: 0.0,
        reference_load: 60.0,
        min: 0.5,
        max: 2.0,
        smoothing: 1.0,
        warmup_seconds: 0.0,
    };

    #[test]
    fn an_untouched_player_reads_strong_and_a_dying_one_weak() {
        let mut strong = Skill::default();
        strong.advance(&RULES, 0.0, 1.0);
        assert!((strong.multiplier(&RULES) - 2.0).abs() < 1e-9);
        let mut weak = Skill::default();
        weak.note(Deed::Death);
        weak.note(Deed::Death);
        weak.advance(&RULES, 0.0, 1.0);
        assert!((weak.multiplier(&RULES) - 0.5).abs() < 1e-9);
    }

    #[test]
    fn nothing_moves_before_a_whole_sample() {
        let mut one = Skill::default();
        one.advance(&RULES, 1.0, 0.5);
        assert!((one.multiplier(&RULES) - 1.0).abs() < 1e-9);
    }
}
