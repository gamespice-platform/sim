//! Apply the worst verdict for each mover after the watch has sampled the crowd.
use crate::stock::Stock;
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

fn action(cull: &Obj, verdict: &Obj) -> i64 {
    let Ok(rules) = cull.get("rules").try_to::<Obj>() else {
        return 0;
    };
    if !rules.get("enabled").booleanize() {
        return 0;
    }
    let exempt = rules.get("exempt_kinds").to::<PackedStringArray>();
    if exempt.contains(&verdict.get("kind").stringify()) {
        return 0;
    }
    let category = verdict.get("category").to::<i64>();
    if !(0..5).contains(&category) {
        return 0;
    }
    let index = category as usize;
    let mut action = rules.get(ACTIONS[index]).to::<i64>();
    if action == 0 || (index > 0 && num(verdict, "seconds") < num(&rules, AFTER[index])) {
        return 0;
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
        return 0;
    }
    if category != 0 && rules.get("refuse_while_seen").booleanize() && matches!(action, 2 | 3) {
        let seen = cull.get("seen_fn").to::<Callable>();
        if seen.is_valid()
            && seen
                .call(&[verdict.get("position"), id.clone()])
                .booleanize()
        {
            return 0;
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
    all.set(&id, state);
    count(cull, "counts", action);
    count(cull, "by_category", category);
    action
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
            worst.set(&id, row);
        }
    }
    let mut decisions = Vec::new();
    for (id, row) in worst.iter_shared() {
        let Ok(verdict) = row.try_to::<Obj>() else {
            continue;
        };
        let action = action(cull, &verdict);
        if action > 0 {
            decisions.push((id, row, action))
        }
    }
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
