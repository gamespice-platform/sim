//! `GSNpcAiUtility.choose`: every candidate action scored through its curves and one picked. Script runs once per input
//! reading, and for a curve or a personality whose class overrides its own function.

use std::collections::HashMap;

use godot::prelude::*;
use gs_sim_npcai::utility::{self, Curve, Product};

use crate::names::{held, names, read, write};
use crate::stock::Stock;

names!(Keys {
    config,
    cache_s,
    hysteresis_bonus,
    min_hold_s,
    personality,
    action_weights,
    shifts,
    jitter,
    npc_seed,
    inputs,
    actions,
    id,
    weight,
    considerations,
    key,
    curve,
    current,
    last_scores,
    evaluations,
    cache_hits,
    considerations_scored,
    since = "_since",
    evaluated_at = "_evaluated_at",
    kind,
    lo,
    hi,
    slope,
    exponent,
    shift,
    eval,
    weight_of,
    shift_of,
    wobble,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

static CURVE: Stock = Stock::new("gs_npc_ai_curve.gd", &["eval"]);
static PERSON: Stock = Stock::new(
    "gs_npc_ai_personality.gd",
    &["weight_of", "shift_of", "wobble"],
);
const WEIGHT_OF: u32 = 1;
const SHIFT_OF: u32 = 2;
const WOBBLE: u32 = 4;

/// Scores utility actions. It keeps nothing, so every NPC shares one.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNpcAiUtility {}

#[godot_api]
impl GSSimNpcAiUtility {
    /// The action `of` runs at `now`; `inputs` reads a consideration's key when it is valid, `of.inputs` otherwise.
    #[func]
    fn choose(&self, of: Gd<RefCounted>, now: f64, inputs: Callable) -> StringName {
        crate::calls::hit("GSSimNpcAiUtility.choose");
        KEYS.with(|k| choose(of, now, inputs, k))
    }

    /// `GSNpcAiCurve.eval`.
    #[func]
    fn eval(&self, curve: Gd<RefCounted>, x: f64, extra_shift: f64) -> f64 {
        crate::calls::hit("GSSimNpcAiUtility.eval");
        KEYS.with(|k| curve_of(&curve, k).eval(x, extra_shift))
    }

    /// `GSNpcAiPersonality.wobble`.
    #[func]
    fn wobble(&self, jitter: f64, npc_seed: i64, action: StringName) -> f64 {
        crate::calls::hit("GSSimNpcAiUtility.wobble");
        wobble(jitter, npc_seed, &action)
    }
}

fn choose(mut of: Gd<RefCounted>, now: f64, inputs: Callable, k: &Keys) -> StringName {
    let mut held_action = read::<StringName>(&of, &k.current);
    let Some(config) = held::<Object>(&of, &k.config) else {
        return held_action;
    };
    let evaluated_at = read::<f64>(&of, &k.evaluated_at);
    if now - evaluated_at <= read::<f64>(&config, &k.cache_s) && evaluated_at > f64::NEG_INFINITY {
        count(&mut of, &k.cache_hits, 1);
        return held_action;
    }
    write(&mut of, &k.evaluated_at, now);
    count(&mut of, &k.evaluations, 1);
    let reader = if inputs.is_valid() {
        Some(inputs)
    } else {
        of.get(&k.inputs)
            .try_to::<Callable>()
            .ok()
            .filter(Callable::is_valid)
    };
    let mut scores = read::<VarDictionary>(&of, &k.last_scores);
    scores.clear();

    let mut scorer = Scorer {
        person: held(&of, &k.personality).map(|p| Person::new(p, k)),
        seed: read(&of, &k.npc_seed),
        reader,
        readings: HashMap::new(),
        scored: 0,
        k,
    };
    let bonus = 1.0 + read::<f64>(&config, &k.hysteresis_bonus);
    let mut best = StringName::default();
    let mut best_score = 0.0;
    let mut held_score = 0.0;
    for action in items(&of, &k.actions) {
        let id = read::<StringName>(&action, &k.id);
        let mut score = scorer.score(&action, &id);
        scores.set(&id, score);
        let is_held = id == held_action;
        if is_held {
            held_score = score;
            score *= bonus;
        }
        // Strictly greater: a tie keeps the earlier action, and a held one wins its ties by the bonus.
        if score > best_score || (score == best_score && is_held && score > 0.0) {
            best = id;
            best_score = score;
        }
    }
    count(&mut of, &k.considerations_scored, scorer.scored);

    if best != held_action {
        let since = now - read::<f64>(&of, &k.since);
        let keeps = !held_action.is_empty() && held_score > 0.0;
        if keeps && since < read::<f64>(&config, &k.min_hold_s) {
            return held_action;
        }
        write(&mut of, &k.current, best.clone());
        write(&mut of, &k.since, now);
        held_action = best;
    }
    held_action
}

fn count(of: &mut Gd<RefCounted>, name: &StringName, more: i64) {
    let total = read::<i64>(of, name) + more;
    write(of, name, total);
}

/// The objects of a script array, typed or not.
fn items(of: &Gd<RefCounted>, name: &StringName) -> Vec<Gd<RefCounted>> {
    let Ok(list) = of.get(name).try_to::<AnyArray>() else {
        return Vec::new();
    };
    (0..list.len())
        .filter_map(|i| list.at(i).try_to::<Gd<RefCounted>>().ok())
        .collect()
}

fn curve_of(curve: &Gd<RefCounted>, k: &Keys) -> Curve {
    Curve {
        kind: read(curve, &k.kind),
        lo: read(curve, &k.lo),
        hi: read(curve, &k.hi),
        slope: read(curve, &k.slope),
        exponent: read(curve, &k.exponent),
        shift: read(curve, &k.shift),
    }
}

fn wobble(jitter: f64, seed: i64, action: &StringName) -> f64 {
    utility::wobble(jitter, seed, i64::from(action.to_variant().hash_u32()))
}

/// `GSNpcAiPersonality`, with what its class overrides.
struct Person {
    script: Gd<RefCounted>,
    own: u32,
    weights: VarDictionary,
    shifts: VarDictionary,
    jitter: f64,
}

impl Person {
    fn new(script: Gd<RefCounted>, k: &Keys) -> Self {
        Self {
            own: PERSON.own(&script),
            weights: read(&script, &k.action_weights),
            shifts: read(&script, &k.shifts),
            jitter: read(&script, &k.jitter),
            script,
        }
    }

    fn ask(&mut self, hook: &StringName, args: &[Variant]) -> f64 {
        number(&self.script.call(hook, args))
    }

    fn multiplier(&mut self, seed: i64, action: &StringName, k: &Keys) -> f64 {
        let weight = if self.own & WEIGHT_OF != 0 {
            self.ask(&k.weight_of, &[action.to_variant()])
        } else {
            self.weights.get(action).map_or(1.0, |v| number(&v))
        };
        let wobbled = if self.own & WOBBLE != 0 {
            self.ask(&k.wobble, &[seed.to_variant(), action.to_variant()])
        } else {
            wobble(self.jitter, seed, action)
        };
        weight * wobbled
    }

    fn shift(&mut self, key: &StringName, k: &Keys) -> f64 {
        if self.own & SHIFT_OF != 0 {
            self.ask(&k.shift_of, &[key.to_variant()])
        } else {
            self.shifts.get(key).map_or(0.0, |v| number(&v))
        }
    }
}

struct Scorer<'a> {
    person: Option<Person>,
    seed: i64,
    reader: Option<Callable>,
    /// Each key is read once per evaluation, whatever number of actions weigh it.
    readings: HashMap<StringName, f64>,
    scored: i64,
    k: &'a Keys,
}

impl Scorer<'_> {
    fn score(&mut self, action: &Gd<RefCounted>, id: &StringName) -> f64 {
        let k = self.k;
        let mut product = Product::default();
        for one in items(action, &k.considerations) {
            let key = read::<StringName>(&one, &k.key);
            let raw = self.reading(&key);
            let shift = self.person.as_mut().map_or(0.0, |p| p.shift(&key, k));
            let value = held::<RefCounted>(&one, &k.curve).map_or(0.0, |mut curve| {
                if CURVE.own(&curve) == 0 {
                    curve_of(&curve, k).eval(raw, shift)
                } else {
                    number(&curve.call(&k.eval, &[raw.to_variant(), shift.to_variant()]))
                }
            });
            self.scored += 1;
            product.add(value, read(&one, &k.weight));
        }
        let seed = self.seed;
        let bend = self
            .person
            .as_mut()
            .map_or(1.0, |p| p.multiplier(seed, id, k));
        product.total() * read::<f64>(action, &k.weight) * bend
    }

    fn reading(&mut self, key: &StringName) -> f64 {
        if let Some(raw) = self.readings.get(key) {
            return *raw;
        }
        let raw = self
            .reader
            .as_ref()
            .map_or(0.0, |reader| number(&reader.call(&[key.to_variant()])));
        self.readings.insert(key.clone(), raw);
        raw
    }
}

/// `float(value)`.
fn number(value: &Variant) -> f64 {
    value.try_to_relaxed::<f64>().unwrap_or_default()
}
