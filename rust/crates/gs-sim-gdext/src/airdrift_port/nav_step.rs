//! The bots' route planner (`game/airdrift_bot_nav.gd`) worked inside its share of a tick: it waits for the bake and
//! runs the annotator's slices here. The script is called where one piece of work ends and the next begins, each once
//! a map.
use godot::prelude::*;

use super::nav_graph::GSSimAirdriftNav;
use crate::game_frame::{num, obj};
use crate::gs_npc_ai::annotate;
use crate::net_glue::{flag, usec, whole};
use crate::stock::Stock;

type Obj = Gd<Object>;

static PLANNER: Stock = Stock::new("airdrift_bot_nav.gd", &["step"]);

/// `airdrift_bot_nav.gd`'s `State`, in lower case, by value.
const STATES: [&str; 7] = [
    "idle",
    "baking",
    "annotating",
    "graph",
    "plan",
    "ready",
    "failed",
];
const BAKING: i64 = 1;
const ANNOTATING: i64 = 2;
const GRAPH: i64 = 3;
const PLAN: i64 = 4;

/// The slowest step of each state since it was last written to the planner, milliseconds.
#[derive(Default)]
struct Worst([Option<f64>; 7]);

impl Worst {
    fn note(&mut self, state: i64, ms: f64) {
        if let Some(worst) = usize::try_from(state)
            .ok()
            .and_then(|at| self.0.get_mut(at))
        {
            *worst = Some(worst.map_or(ms, |was| was.max(ms)));
        }
    }

    fn file(&mut self, planner: &mut Obj) {
        let Ok(mut by_phase) = planner.get("worst_by_phase").try_to::<VarDictionary>() else {
            return;
        };
        let mut slowest = num(planner, "worst_step_ms");
        for (name, worst) in STATES.iter().zip(&mut self.0) {
            let Some(ms) = worst.take() else { continue };
            let was = by_phase
                .get(*name)
                .and_then(|was| was.try_to_relaxed::<f64>().ok())
                .unwrap_or(0.0);
            by_phase.set(*name, was.max(ms));
            slowest = slowest.max(ms);
        }
        planner.set("worst_step_ms", &slowest.to_variant());
    }
}

/// Works until [param budget] microseconds are spent or there is nothing left. True while there is more.
pub(super) fn step(planner: &mut Obj, budget: i64) -> bool {
    if PLANNER.own(planner) != 0 {
        return planner.call("step", &[budget.to_variant()]).booleanize();
    }
    let deadline = usec() + budget;
    let mut worst = Worst::default();
    let mut state = whole(planner, "state");
    while (BAKING..=PLAN).contains(&state) {
        let began = usec();
        let ended = match state {
            BAKING if !flag(planner, "_baked") => break,
            BAKING => Some("_on_bake_ready"),
            ANNOTATING => {
                let Some(mut job) = obj(planner, "_job") else {
                    break;
                };
                if annotate::step(&mut job) {
                    None
                } else {
                    Some("_on_annotated")
                }
            }
            GRAPH => Some("_build_graph"),
            _ => Some("_build_plan"),
        };
        if let Some(ended) = ended {
            worst.file(planner);
            planner.call(ended, &[]);
            state = whole(planner, "state");
        }
        worst.note(state, (usec() - began) as f64 / 1000.0);
        if usec() >= deadline {
            break;
        }
    }
    worst.file(planner);
    (BAKING..=PLAN).contains(&state)
}

/// One tick of the planning `airdrift_bots.gd` [param bots] ask for, and the route handed over when it is done.
pub(super) fn plan(bots: &mut Obj) {
    let Some(mut planner) = obj(bots, "nav") else {
        bots.call("_start_nav", &[]);
        return;
    };
    if !step(&mut planner, whole(bots, "NAV_BUDGET_USEC")) {
        bots.call("_take_route", &[]);
    }
}

#[godot_api(secondary)]
impl GSSimAirdriftNav {
    /// Works on [param planner] (an `airdrift_bot_nav.gd`) until [param budget_usec] is spent or there is nothing
    /// left. True while there is more.
    #[func]
    fn step(mut planner: Gd<Object>, budget_usec: i64) -> bool {
        let _entered = crate::stock::entered(&planner, "step");
        crate::calls::hit("GSSimAirdriftNav.step");
        step(&mut planner, budget_usec)
    }
}
