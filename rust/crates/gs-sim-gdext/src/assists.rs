//! `GSSimAssists`: the damage gs-stats' `GSStatsPoints` keeps for assists. `GSSimStatFeed` notes each hit here itself.

use godot::prelude::*;
use gs_sim_rank::assists::Assists;

/// A player's id as games write them: a number, or a name.
#[derive(Clone, PartialEq)]
pub(crate) enum Who {
    Number(i64),
    Name(StringName),
}

impl Who {
    pub(crate) fn of(id: &Variant) -> Self {
        match id.try_to::<i64>() {
            Ok(number) => Self::Number(number),
            Err(_) => Self::Name(crate::stat_feed::name_of(id)),
        }
    }

    fn id(&self) -> Variant {
        match self {
            Self::Number(number) => number.to_variant(),
            Self::Name(name) => name.to_variant(),
        }
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimAssists {
    pub(crate) hurts: Assists<Who>,
}

#[godot_api]
impl GSSimAssists {
    #[constant]
    const API: i64 = 1;

    #[func]
    fn note(&mut self, attacker: Variant, victim: Variant, amount: f64, now: f64) {
        crate::calls::hit("GSSimAssists.note");
        self.hurts
            .note(Who::of(&attacker), Who::of(&victim), amount, now);
    }

    /// Everybody but the killer who hurt the victim by at least `least`, within `window` seconds.
    #[func]
    fn helpers(
        &self,
        killer: Variant,
        victim: Variant,
        now: f64,
        least: f64,
        window: f64,
    ) -> VarArray {
        crate::calls::hit("GSSimAssists.helpers");
        self.hurts
            .helpers(&Who::of(&killer), &Who::of(&victim), now, least, window)
            .iter()
            .map(Who::id)
            .collect()
    }

    #[func]
    fn heal(&mut self, victim: Variant) {
        crate::calls::hit("GSSimAssists.heal");
        self.hurts.heal(&Who::of(&victim));
    }

    #[func]
    fn forget(&mut self, who: Variant) {
        crate::calls::hit("GSSimAssists.forget");
        self.hurts.forget(&Who::of(&who));
    }

    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimAssists.clear");
        self.hurts.clear();
    }
}
