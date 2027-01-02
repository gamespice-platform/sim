//! Deciding a closed ballot (gs-vote `GSVoteBallot`) and reading a vote source's list. The words of an outcome
//! (`_settle`) and the tie-break rules (`_break_tie`) stay the script's.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::global::is_equal_approx;
use godot::prelude::*;

use super::{GSSimVoteTick, Obj, flag, ids, int, num, obj, real};
use crate::any_dict;

const EXTEND: &str = "__extend__";
/// `GSVoteRules.Method`.
const MAJORITY_RUNOFF: i64 = 1;
const INSTANT_RUNOFF: i64 = 2;
/// `GSVoteResult.Outcome`.
const RUNOFF: i64 = 3;
const EMPTY: i64 = 5;
/// How close two weighted counts are to be a tie.
const TIE: f64 = 0.0001;

fn name_of(value: &Variant) -> StringName {
    value.try_to::<StringName>().unwrap_or_default()
}

fn votes_of(counts: &VarDictionary, id: &StringName) -> f64 {
    counts.get(&id.to_variant()).map_or(0.0, |v| real(&v))
}

fn typed(ids: &[StringName]) -> Array<StringName> {
    ids.iter().cloned().collect()
}

fn clear(of: &Obj, name: &str) {
    of.get(name).call("clear", &[]);
}

/// The leading id over `counts`, the tie-break recorded on `result`.
fn leader(ballot: &mut Obj, counts: &VarDictionary, result: &mut Obj) -> StringName {
    let mut best = f64::NEG_INFINITY;
    let mut tied: Vec<StringName> = Vec::new();
    for id in ids(ballot, false) {
        let Some(votes) = counts.get(&id.to_variant()).map(|v| real(&v)) else {
            continue;
        };
        if votes > best + TIE {
            best = votes;
            tied = vec![id];
        } else if (votes - best).abs() <= TIE {
            tied.push(id);
        }
    }
    if tied.is_empty() {
        return StringName::default();
    }
    let extend = StringName::from(EXTEND);
    if tied.len() > 1 && tied.contains(&extend) {
        if obj(ballot, "rules").is_some_and(|rules| flag(&rules, "extend_needs_majority")) {
            tied.retain(|id| *id != extend);
        } else {
            result.set("tie_break", &"extend keeps a tie".to_variant());
            result.set("tied_ids", &typed(&tied).to_variant());
            return extend;
        }
    }
    if tied.len() == 1 {
        return tied.remove(0);
    }
    let tied = typed(&tied);
    result.set("tied_ids", &tied.duplicate_shallow().to_variant());
    name_of(&ballot.call("_break_tie", &[tied.to_variant(), result.to_variant()]))
}

fn settle(ballot: &mut Obj, result: &Obj, winner: &StringName, counts: &VarDictionary) {
    let args = [
        result.to_variant(),
        winner.to_variant(),
        counts.to_variant(),
    ];
    ballot.call("_settle", &args);
}

/// Weighted first preferences among `remaining`.
fn count_among(ballot: &Obj, remaining: &[StringName]) -> VarDictionary {
    let mut counts = VarDictionary::new();
    for id in remaining {
        counts.set(&id.to_variant(), &0.0_f64.to_variant());
    }
    let weights = any_dict::element(&ballot.get("weights"));
    for (voter, chosen) in any_dict::element(&ballot.get("ballots")).iter_shared() {
        let Ok(chosen) = chosen.try_to::<AnyArray>() else {
            continue;
        };
        let weight = weights.get(&voter).map_or(1.0, |w| real(&w));
        let first = chosen
            .iter_shared()
            .map(|id| name_of(&id))
            .find(|id| remaining.contains(id));
        if let Some(id) = first {
            let held = votes_of(&counts, &id);
            counts.set(&id.to_variant(), &(held + weight).to_variant());
        }
    }
    counts
}

/// Later on the ballot loses a tie for last.
fn last_placed(counts: &VarDictionary, remaining: &[StringName]) -> usize {
    let mut worst = f64::INFINITY;
    let mut loser = 0;
    for (index, id) in remaining.iter().enumerate() {
        let votes = votes_of(counts, id);
        if votes <= worst {
            worst = votes;
            loser = index;
        }
    }
    loser
}

fn total(counts: &VarDictionary) -> f64 {
    counts.iter_shared().map(|(_, votes)| real(&votes)).sum()
}

fn majority(ballot: &mut Obj, rules: &Obj, result: &mut Obj, counts: &VarDictionary) {
    let lead = leader(ballot, counts, result);
    let share = votes_of(counts, &lead) / total(counts).max(1.0);
    let spent = int(ballot, "runoffs_held") >= int(rules, "max_runoffs");
    if int(result, "outcome") == RUNOFF || share >= num(rules, "majority_fraction") || spent {
        let unmet = int(result, "outcome") != RUNOFF && share < num(rules, "majority_fraction");
        settle(ballot, result, &lead, counts);
        if unmet {
            let summary = result.get("summary").to::<GString>();
            let summary = format!("{summary} (no majority, and the runoffs are used up)");
            result.set("summary", &summary.to_variant());
        }
        return;
    }
    let args = [counts.to_variant()];
    let Ok(ordered) = ballot
        .call("_ordered_ids_by_count", &args)
        .try_to::<Array<StringName>>()
    else {
        return;
    };
    let ordered: Vec<StringName> = ordered.iter_shared().collect();
    let mut take = (int(rules, "runoff_options").max(0) as usize).min(ordered.len());
    // Anything tied with the last place that made it goes through too.
    while take > 0
        && take < ordered.len()
        && is_equal_approx(
            votes_of(counts, &ordered[take]),
            votes_of(counts, &ordered[take - 1]),
        )
    {
        take += 1;
    }
    let through = &ordered[..take];
    result.set("outcome", &RUNOFF.to_variant());
    result.set("runoff_ids", &typed(through).to_variant());
    let names: Vec<String> = through.iter().map(StringName::to_string).collect();
    let summary = format!("No majority — a runoff between {}.", names.join(", "));
    result.set("summary", &summary.to_variant());
}

/// Eliminates the last-placed choice until something has a majority.
fn instant_runoff(ballot: &mut Obj, rules: &Obj, result: &mut Obj) {
    let mut remaining = ids(ballot, false);
    while !remaining.is_empty() {
        let counts = count_among(ballot, &remaining);
        let round = counts.duplicate_shallow().to_variant();
        result.get("rounds").call("append", &[round]);
        // Only the settling round's tie counts.
        result.set("outcome", &EMPTY.to_variant());
        clear(result, "runoff_ids");
        clear(result, "tied_ids");
        result.set("tie_break", &"".to_variant());
        let all = total(&counts);
        let lead = leader(ballot, &counts, result);
        if all <= 0.0 {
            settle(ballot, result, &lead, &counts);
            return;
        }
        let won = votes_of(&counts, &lead) / all >= num(rules, "majority_fraction");
        if won || remaining.len() <= 2 {
            result.set("counts", &counts.to_variant());
            settle(ballot, result, &lead, &counts);
            return;
        }
        remaining.remove(last_placed(&counts, &remaining));
    }
}

#[godot_api(secondary)]
impl GSSimVoteTick {
    /// Decides `ballot` into `result` by its rules' method, from the tallied `counts`.
    #[func]
    fn decide(&self, mut ballot: Obj, mut result: Obj, counts: VarDictionary) {
        crate::calls::hit("GSSimVoteTick.decide");
        let Some(rules) = obj(&ballot, "rules") else {
            return;
        };
        match int(&rules, "method") {
            INSTANT_RUNOFF => instant_runoff(&mut ballot, &rules, &mut result),
            MAJORITY_RUNOFF => majority(&mut ballot, &rules, &mut result, &counts),
            _ => {
                let lead = leader(&mut ballot, &counts, &mut result);
                settle(&mut ballot, &result, &lead, &counts);
            }
        }
    }

    /// The leading id over `counts`, ties broken by the ballot's rule.
    #[func]
    fn leader_of(&self, mut ballot: Obj, counts: VarDictionary, mut result: Obj) -> StringName {
        crate::calls::hit("GSSimVoteTick.leader_of");
        leader(&mut ballot, &counts, &mut result)
    }

    /// The first of `choices` whose id is `id`, else null.
    #[func]
    fn find_choice(&self, choices: AnyArray, id: StringName) -> Variant {
        crate::calls::hit("GSSimVoteTick.find_choice");
        choices
            .iter_shared()
            .find(|choice| {
                choice
                    .try_to::<Obj>()
                    .is_ok_and(|c| name_of(&c.get("id")) == id)
            })
            .unwrap_or_default()
    }

    /// How many of `ballots` chose something, as opposed to abstaining.
    #[func]
    fn real_voters(&self, ballots: AnyDictionary) -> i64 {
        crate::calls::hit("GSSimVoteTick.real_voters");
        ballots
            .iter_shared()
            .filter(|(_, chosen)| chosen.try_to::<AnyArray>().is_ok_and(|c| !c.is_empty()))
            .count() as i64
    }

    /// Whether one of the written seconds in `at` is `seconds_left`.
    #[func]
    fn countdown_cued(&self, at: PackedStringArray, seconds_left: i64) -> bool {
        crate::calls::hit("GSSimVoteTick.countdown_cued");
        at.as_slice().iter().any(|entry| {
            let text = entry.to_string();
            let text = text.trim_matches(|c: char| c <= ' ');
            text.parse::<i64>()
                .is_ok_and(|second| second == seconds_left)
        })
    }

    /// The ids of the forced nominations in `entries`, each once.
    #[func]
    fn forced_nominations(&self, entries: AnyArray) -> Array<StringName> {
        crate::calls::hit("GSSimVoteTick.forced_nominations");
        let mut out: Vec<StringName> = Vec::new();
        for entry in entries.iter_shared() {
            let entry = any_dict::element(&entry);
            let forced = entry
                .get(&"forced".to_variant())
                .is_some_and(|v| v.booleanize());
            if !forced {
                continue;
            }
            let id = entry
                .get(&"id".to_variant())
                .map_or_else(StringName::default, |v| name_of(&v));
            if !out.contains(&id) {
                out.push(id);
            }
        }
        typed(&out)
    }

    /// Appends to `out` the choices `source` makes of the content index's `found` entries that it does not list.
    #[func]
    fn merge_choices(&self, mut source: Obj, found: AnyArray, out: Variant) {
        crate::calls::hit("GSSimVoteTick.merge_choices");
        let mut seen = listed_ids(&out);
        for entry in found.iter_shared() {
            let made = source.call("_choice_from_entry", &[entry]);
            let Ok(Some(choice)) = made.try_to::<Option<Obj>>() else {
                continue;
            };
            let id = name_of(&choice.get("id"));
            if !seen.contains(&id) {
                seen.push(id);
                out.clone().call("append", &[made]);
            }
        }
    }

    /// Appends to `out` the choices `listed` holds, each id once. `choice` is the `GSVoteChoice` script.
    #[func]
    fn read_choices(&self, listed: AnyArray, choice: Obj, out: Variant) {
        crate::calls::hit("GSSimVoteTick.read_choices");
        let mut seen = listed_ids(&out);
        for item in listed.iter_shared() {
            let Some(made) = choice_of(&item, &choice) else {
                continue;
            };
            let id = name_of(&made.get("id"));
            if !id.is_empty() && !seen.contains(&id) {
                seen.push(id);
                out.clone().call("append", &[made.to_variant()]);
            }
        }
    }

    /// Appends to `out` the choices of `all` that `in_rotation` keeps, in the order `order` writes, the rest after.
    #[func]
    fn rotate_choices(&self, all: AnyArray, in_rotation: Callable, order: Callable, out: Variant) {
        crate::calls::hit("GSSimVoteTick.rotate_choices");
        let kept: Vec<(StringName, Obj)> = all
            .iter_shared()
            .filter_map(|choice| choice.try_to::<Obj>().ok())
            .map(|choice| (name_of(&choice.get("id")), choice))
            .filter(|(id, _)| {
                !in_rotation.is_valid() || in_rotation.call(&[id.to_variant()]).booleanize()
            })
            .collect();
        let written = order
            .is_valid()
            .then(|| order.call(&[]))
            .and_then(|w| w.try_to::<AnyArray>().ok());
        let mut taken = vec![false; kept.len()];
        for id in written.iter().flat_map(|w| w.iter_shared()) {
            let id = StringName::from(&id.stringify());
            for (index, (held, choice)) in kept.iter().enumerate() {
                if *held == id && !taken[index] {
                    taken[index] = true;
                    out.call("append", &[choice.to_variant()]);
                }
            }
        }
        for (index, (_, choice)) in kept.iter().enumerate() {
            if !taken[index] {
                out.call("append", &[choice.to_variant()]);
            }
        }
    }
}

/// Whether `object`'s script is `script` or extends it.
fn is_a(object: &Obj, script: &Obj) -> bool {
    let wanted = script.instance_id();
    let mut held = object.get_script();
    while let Some(current) = held {
        if current.instance_id() == wanted {
            return true;
        }
        held = current.get_base_script();
    }
    false
}

/// One listed item as a choice: a choice itself, `[id, name]`, or an id. None for nothing.
fn choice_of(item: &Variant, script: &Obj) -> Option<Obj> {
    if let Ok(Some(object)) = item.try_to::<Option<Obj>>()
        && is_a(&object, script)
    {
        return Some(object);
    }
    if item.is_nil() {
        return None;
    }
    let (id, name) = match item.try_to::<AnyArray>() {
        Ok(row) if !row.is_empty() => {
            let name = row.get(1).map_or_else(GString::new, |v| v.stringify());
            (row.at(0).stringify(), name)
        }
        _ => (item.stringify(), GString::new()),
    };
    let args = [StringName::from(&id).to_variant(), name.to_variant()];
    script.clone().call("of", &args).try_to::<Obj>().ok()
}

fn listed_ids(list: &Variant) -> Vec<StringName> {
    list.try_to::<AnyArray>().map_or_else(
        |_| Vec::new(),
        |list| {
            list.iter_shared()
                .filter_map(|choice| choice.try_to::<Obj>().ok())
                .map(|choice| name_of(&choice.get("id")))
                .collect()
        },
    )
}
