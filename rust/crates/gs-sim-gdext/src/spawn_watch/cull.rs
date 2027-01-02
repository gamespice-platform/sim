//! Apply the worst verdict for each mover after the watch has sampled the crowd.
use crate::spawn_watch::GSSimSpawnWatch;
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::prelude::*;

type Obj = Gd<Object>;
const ACTIONS: [&str; 5] = [
    "fell_out_action",
    "stuck_action",
    "off_nav_action",
    "unreachable_action",
    "far_action",
];
const AFTER: [&str; 5] = [
    "",
    "stuck_after_sec",
    "off_nav_after_sec",
    "unreachable_after_sec",
    "far_after_sec",
];
const APPLY: [&str; 5] = ["", "nudge_fn", "teleport_fn", "despawn_fn", "kill_fn"];

fn num(of: &Obj, key: &str) -> f64 {
    of.get(key).try_to().unwrap_or_default()
}
fn count(owner: &Obj, table: &str, key: i64) {
    let mut values = owner.get(table).to::<VarDictionary>();
    let n = values.get(key).map_or(0, |v| v.to::<i64>());
    values.set(key, n + 1);
}

/// The action for one verdict and why there is none (empty when there is one). Books an action that is taken.
fn judge(cull: &Obj, verdict: &Obj) -> (i64, &'static str) {
    static RULES: Stock = Stock::new("gs_spawn_cull_rules.gd", &["action_for", "after_for"]);
    let Ok(mut rules) = cull.get("rules").try_to::<Obj>() else {
        return (0, "disabled");
    };
    if !rules.get("enabled").booleanize() {
        return (0, "disabled");
    }
    let exempt = rules.get("exempt_kinds").to::<PackedStringArray>();
    if exempt.contains(&verdict.get("kind").stringify()) {
        return (0, "exempt");
    }
    let category = verdict.get("category").to::<i64>();
    // A game's own rules may answer for a category themselves.
    let own = RULES.own(&rules);
    let index = usize::try_from(category)
        .ok()
        .filter(|&i| i < ACTIONS.len());
    let mut action = if own != 0 {
        let answer = rules.call("action_for", &[category.to_variant()]);
        answer.try_to_relaxed::<i64>().unwrap_or(0)
    } else {
        index.map_or(0, |i| rules.get(ACTIONS[i]).to::<i64>())
    };
    if action == 0 {
        return (0, "ignored by rule");
    }
    let after = if own != 0 {
        let answer = rules.call("after_for", &[category.to_variant()]);
        answer.try_to_relaxed::<f64>().unwrap_or(0.0)
    } else {
        index
            .filter(|&i| i > 0)
            .map_or(0.0, |i| num(&rules, AFTER[i]))
    };
    if num(verdict, "seconds") < after {
        return (0, "not yet");
    }
    let id = verdict.get("id");
    let mut all = cull.get("_state").to::<VarDictionary>();
    let mut state = all
        .get(&id)
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .unwrap_or_default();
    let at = num(verdict, "time");
    let elapsed = at - state.get("last").map_or(-1e9, |v| v.to::<f64>());
    if elapsed < num(&rules, "cooldown_sec") {
        return (0, "cooldown");
    }
    if category != 0 && rules.get("refuse_while_seen").booleanize() && matches!(action, 2 | 3) {
        let seen = cull.get("seen_fn").to::<Callable>();
        if seen.is_valid()
            && seen
                .call(&[verdict.get("position"), id.clone()])
                .booleanize()
        {
            return (0, "seen");
        }
    }
    let mut nudges = state.get("nudges").map_or(0, |v| v.to::<i64>());
    if elapsed > num(&rules, "nudge_reset_sec") {
        nudges = 0
    }
    if category == 1 && nudges < rules.get("stuck_nudges").to::<i64>() {
        action = 1;
        nudges += 1;
    }
    state.set("last", at);
    state.set("nudges", nudges);
    all.set(&id, &state);
    count(cull, "counts", action);
    count(cull, "by_category", category);
    (action, "")
}

pub(crate) fn forget(cull: &mut Obj, id: &Variant) {
    static CULL: Stock = Stock::new("gs_spawn_cull.gd", &["forget"]);
    if CULL.own(cull) != 0 {
        cull.call("forget", std::slice::from_ref(id));
        return;
    }
    cull.get("_state").to::<VarDictionary>().remove(id);
}

pub(crate) fn run(cull: &mut Obj, verdicts: Variant) -> i64 {
    static CULL: Stock = Stock::new("gs_spawn_cull.gd", &["process", "apply", "decide"]);
    static RULES: Stock = Stock::new("gs_spawn_cull_rules.gd", &["action_for", "after_for"]);
    let stock = cull
        .get("rules")
        .try_to::<Obj>()
        .is_ok_and(|rules| RULES.extends(&rules) && RULES.own(&rules) == 0);
    if !stock || !CULL.extends(cull) || CULL.own(cull) != 0 {
        let decisions = cull.call("process", &[verdicts]);
        return cull.call("apply", &[decisions]).to();
    }
    let Ok(verdicts) = verdicts.try_to::<AnyArray>() else {
        return 0;
    };
    let mut decisions = Vec::new();
    for (id, row) in worst(&verdicts).iter_shared() {
        let Ok(verdict) = row.try_to::<Obj>() else {
            continue;
        };
        let (action, _) = judge(cull, &verdict);
        if action > 0 {
            decisions.push((id, row, action))
        }
    }
    carry_out(cull, decisions)
}

/// The worst verdict for each mover, in the order the movers first came up.
fn worst(verdicts: &AnyArray) -> VarDictionary {
    let mut worst = VarDictionary::new();
    for row in verdicts.iter_shared() {
        let Ok(verdict) = row.try_to::<Obj>() else {
            continue;
        };
        let id = verdict.get("id");
        let old = worst.get(&id).and_then(|v| v.try_to::<Obj>().ok());
        if old
            .is_none_or(|old| verdict.get("category").to::<i64>() < old.get("category").to::<i64>())
        {
            worst.set(&id, &row);
        }
    }
    worst
}

/// Hands each decision to its host callable. How many were carried out.
fn carry_out(cull: &mut Obj, decisions: Vec<(Variant, Variant, i64)>) -> i64 {
    let mut applied = 0;
    for (id, row, action) in decisions {
        let Some(name) = APPLY.get(action as usize) else {
            continue;
        };
        let handler = cull.get(*name).to::<Callable>();
        if handler.is_valid() {
            handler.call(&[id.clone(), row]);
            applied += 1;
        }
        if matches!(action, 3 | 4) {
            forget(cull, &id)
        }
    }
    applied
}

#[godot_api(secondary)]
impl GSSimSpawnWatch {
    /// `GSSpawnCull.decide`: judges [param verdict] and writes the action and the reason into [param decision].
    #[func]
    fn cull_decide(&self, cull: Gd<Object>, verdict: Gd<Object>, mut decision: Gd<Object>) {
        crate::calls::hit("GSSimSpawnWatch.cull_decide");
        let (action, reason) = judge(&cull, &verdict);
        decision.set("action", &action.to_variant());
        decision.set("reason", &reason.to_variant());
    }

    /// `GSSpawnCull.process`: has [param cull] decide on the worst verdict of each mover. The decisions to carry out.
    #[func]
    fn cull_process(&self, mut cull: Gd<Object>, verdicts: AnyArray) -> VarArray {
        crate::calls::hit("GSSimSpawnWatch.cull_process");
        let mut out = VarArray::new();
        for (_, verdict) in worst(&verdicts).iter_shared() {
            let decision = cull.call("decide", &[verdict]);
            let acts = decision
                .try_to::<Obj>()
                .is_ok_and(|d| d.get("action").try_to_relaxed::<i64>().unwrap_or(0) != 0);
            if acts {
                out.push(&decision);
            }
        }
        out
    }

    /// `GSSpawnCull.apply`: carries [param decisions] out through the host's callables. How many ran.
    #[func]
    fn cull_apply(&self, mut cull: Gd<Object>, decisions: AnyArray) -> i64 {
        crate::calls::hit("GSSimSpawnWatch.cull_apply");
        let decisions = decisions
            .iter_shared()
            .filter_map(|d| {
                let d = d.try_to::<Obj>().ok()?;
                let action = d.get("action").try_to::<i64>().ok()?;
                (action > 0).then(|| (d.get("id"), d.get("verdict"), action))
            })
            .collect();
        carry_out(&mut cull, decisions)
    }

    /// `GSSpawnCullRules.action_for`: what [param rules] do about a category.
    #[func]
    fn cull_action(&self, rules: Gd<Object>, category: i64) -> i64 {
        crate::calls::hit("GSSimSpawnWatch.cull_action");
        usize::try_from(category)
            .ok()
            .and_then(|i| ACTIONS.get(i))
            .map_or(0, |key| rules.get(*key).to::<i64>())
    }

    /// `GSSpawnCullRules.after_for`: how many seconds a category lasts before [param rules] act.
    #[func]
    fn cull_after(&self, rules: Gd<Object>, category: i64) -> f64 {
        crate::calls::hit("GSSimSpawnWatch.cull_after");
        usize::try_from(category)
            .ok()
            .and_then(|i| AFTER.get(i))
            .filter(|key| !key.is_empty())
            .map_or(0.0, |key| num(&rules, key))
    }
}
