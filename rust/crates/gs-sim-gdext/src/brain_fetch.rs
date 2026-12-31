//! `GSSimBotMind` fetching weapons off the floor (`GSBotPickup.step`): the errand stays here
//! between thinks, over the floor last loaded. The loadout and the sight are asked of the script
//! only when a drop is chosen; the callable must not call back into this object.

use crate::brain::{GSSimBotMind, gv, v3};
use godot::prelude::*;
use gs_sim_brain::num::Vec3;
use gs_sim_brain::pickup::{Fetch, Floor, MINE_STRIDE, Plan, Rules, STRIDE};

/// How many values [`GSSimBotMind::fetch_load`]'s marks hold.
const MARKS: usize = 4;

/// The weapons lying about, `GSBotWorld.drop_table`'s columns.
#[derive(Default)]
pub(crate) struct DropRows {
    ids: Vec<i64>,
    at: Vec<Vec3>,
    rows: Vec<f64>,
}

impl DropRows {
    /// Takes the columns; false, and empty, when they do not match.
    pub(crate) fn load(&mut self, ids: &[i64], at: &[Vector3], rows: &[f64]) -> bool {
        self.ids.clear();
        self.at.clear();
        self.rows.clear();
        if at.len() != ids.len() || rows.len() < ids.len() * STRIDE {
            return false;
        }
        self.ids.extend_from_slice(ids);
        self.at.extend(at.iter().map(|&p| v3(p)));
        self.rows.extend_from_slice(rows);
        true
    }

    /// Becomes `other`, in the memory it has.
    pub(crate) fn copy(&mut self, other: &Self) {
        self.ids.clone_from(&other.ids);
        self.at.clone_from(&other.at);
        self.rows.clone_from(&other.rows);
    }
}

/// The errand, what it is judged by and the floor.
pub(crate) struct Errand {
    pub(crate) plan: Plan,
    rules: Rules,
    pub(crate) floor: DropRows,
    asked: Callable,
    /// Whether this think looked over the floor.
    pub(crate) looked: bool,
}

impl Default for Errand {
    fn default() -> Self {
        Self {
            plan: Plan::default(),
            rules: Rules::default(),
            floor: DropRows::default(),
            asked: Callable::invalid(),
            looked: false,
        }
    }
}

impl GSSimBotMind {
    /// `GSBotPickup.step` for a quiet bot at `here`.
    pub(crate) fn fetch(&mut self, eye: Vector3, here: Vector3, now: f64) -> Option<Fetch> {
        let e = &mut self.errand;
        e.looked = true;
        let floor = Floor {
            ids: &e.floor.ids,
            at: &e.floor.at,
            rows: &e.floor.rows,
        };
        let asked = &e.asked;
        let ask = || {
            let answer: VarArray = crate::gs_bot::sync::pickup_answer(asked);
            let mine: PackedFloat64Array = answer
                .get(0)
                .and_then(|v| v.try_to().ok())
                .unwrap_or_default();
            let los: Callable = answer
                .get(1)
                .and_then(|v| v.try_to().ok())
                .unwrap_or_else(Callable::invalid);
            let from = eye.to_variant();
            let whole = mine.len() / MINE_STRIDE * MINE_STRIDE;
            (mine.as_slice()[..whole].to_vec(), move |to: Vec3| {
                los.call(&[from.clone(), gv(to).to_variant()]).booleanize()
            })
        };
        e.plan.step(&floor, &e.rules, v3(here), now, ask)
    }
}

#[godot_api(secondary)]
impl GSSimBotMind {
    /// What the errand is judged by; call it when a value changed. `on`: the bot picks weapons up
    /// (`pickup_weapons`), `through`: it need not see a drop. `asked()` answers
    /// `[loadout, sight]` when a drop is chosen: slot, value, ammo for each slot holding a
    /// dictionary, and the world's line of sight.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn set_fetch(
        &mut self,
        on: bool,
        through: bool,
        replan_every: f64,
        range: f64,
        reaction: f64,
        hold_time: f64,
        asked: Callable,
    ) {
        crate::calls::hit("GSSimBotMind.set_fetch");
        self.errand.rules = Rules {
            on,
            through,
            replan_every,
            range,
            reaction,
            hold_time,
        };
        self.errand.asked = asked;
    }

    /// The weapons lying about, `GSBotWorld.drop_table`'s columns; call it when they changed.
    /// False, with an empty floor, when the columns do not match.
    #[func]
    pub(crate) fn floor_load(
        &mut self,
        ids: PackedInt64Array,
        at: PackedVector3Array,
        rows: PackedFloat64Array,
    ) -> bool {
        crate::calls::hit("GSSimBotMind.floor_load");
        self.errand
            .floor
            .load(ids.as_slice(), at.as_slice(), rows.as_slice())
    }

    /// Takes the errand over from the script: the weapon's id (-1 none), when it was noticed,
    /// when use was pressed (under 0: not yet), the last step and the next look, then the drops
    /// left alone and until when. False, with nothing changed, for rows of another length.
    #[func]
    pub(crate) fn fetch_load(
        &mut self,
        goal: i64,
        marks: PackedFloat64Array,
        skip_ids: PackedInt64Array,
        skip_until: PackedFloat64Array,
    ) -> bool {
        crate::calls::hit("GSSimBotMind.fetch_load");
        let &[noticed_at, pressed_at, last, look_next] = marks.as_slice() else {
            godot_error!("GSSimBotMind.fetch_load: {} of {MARKS}", marks.len());
            return false;
        };
        if skip_ids.len() != skip_until.len() {
            return false;
        }
        self.errand.plan = Plan {
            goal,
            noticed_at,
            pressed_at,
            last,
            look_next,
            skip_ids: skip_ids.to_vec(),
            skip_until: skip_until.to_vec(),
        };
        true
    }

    /// The weapon being fetched, -1 for none.
    #[func]
    pub(crate) fn fetch_goal(&self) -> i64 {
        crate::calls::hit("GSSimBotMind.fetch_goal");
        self.errand.plan.goal
    }

    /// The errand's marks in [`Self::fetch_load`]'s layout.
    #[func]
    pub(crate) fn fetch_marks(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotMind.fetch_marks");
        let p = &self.errand.plan;
        PackedFloat64Array::from([p.noticed_at, p.pressed_at, p.last, p.look_next])
    }

    /// The drops left alone.
    #[func]
    pub(crate) fn fetch_skips(&self) -> PackedInt64Array {
        crate::calls::hit("GSSimBotMind.fetch_skips");
        PackedInt64Array::from(&self.errand.plan.skip_ids[..])
    }

    /// Until when, beside [`Self::fetch_skips`].
    #[func]
    pub(crate) fn fetch_skips_until(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotMind.fetch_skips_until");
        PackedFloat64Array::from(&self.errand.plan.skip_until[..])
    }
}
