//! `GSSimAnimGraph`: a checked `GSAnimationGraph`, read once into rows so a machine's tick looks nothing up by text.

use std::collections::HashMap;

use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;

#[derive(Clone, Copy)]
enum Op {
    Trigger,
    True,
    False,
    Over,
    Under,
    AtLeast,
    AtMost,
    Same,
    Differs,
}

impl Op {
    fn named(text: &str) -> Option<Self> {
        Some(match text {
            "trigger" => Self::Trigger,
            "true" => Self::True,
            "false" => Self::False,
            ">" => Self::Over,
            "<" => Self::Under,
            ">=" => Self::AtLeast,
            "<=" => Self::AtMost,
            "==" => Self::Same,
            "!=" => Self::Differs,
            _ => return None,
        })
    }
}

/// One condition of a transition.
pub(super) struct Cond {
    param: StringName,
    key: Variant,
    op: Op,
    value: Variant,
}

pub(super) struct State {
    pub name: StringName,
    pub clip: StringName,
    pub looped: bool,
    pub min_time: f64,
    pub speed: f64,
    /// The transitions that can leave it, highest priority first, then in the order declared.
    leaves: Vec<usize>,
}

pub(super) struct Transition {
    pub to: usize,
    when: Vec<Cond>,
    /// Below 0 for the machine's own blend time.
    pub blend: f64,
    interrupt: bool,
    exit_time: f64,
}

fn number(v: &Variant) -> f64 {
    v.try_to_relaxed().unwrap_or_default()
}

fn field(of: &AnyDictionary, key: &str) -> Variant {
    of.get(key).unwrap_or_default()
}

fn text(v: &Variant) -> StringName {
    StringName::from(&v.stringify())
}

fn same(a: &Variant, b: &Variant) -> bool {
    if matches!(a.get_type(), VariantType::FLOAT | VariantType::INT) {
        godot::global::is_equal_approx(number(a), number(b))
    } else {
        a == b
    }
}

impl Cond {
    fn read(row: &AnyDictionary) -> Option<Self> {
        let param = text(&field(row, "param"));
        Some(Self {
            key: param.to_variant(),
            param,
            op: Op::named(&field(row, "op").stringify().to_string())?,
            value: field(row, "value"),
        })
    }

    /// The trigger it waits for.
    pub(super) fn trigger(&self) -> Option<&StringName> {
        matches!(self.op, Op::Trigger).then_some(&self.param)
    }

    /// A parameter that is missing makes it false.
    fn holds(&self, params: &AnyDictionary, live: impl Fn(&StringName) -> bool) -> bool {
        if matches!(self.op, Op::Trigger) {
            return live(&self.param);
        }
        let Some(v) = params.get(&self.key) else {
            return false;
        };
        match self.op {
            Op::Trigger => false,
            Op::True => v.booleanize(),
            Op::False => !v.booleanize(),
            Op::Over => number(&v) > number(&self.value),
            Op::Under => number(&v) < number(&self.value),
            Op::AtLeast => number(&v) >= number(&self.value),
            Op::AtMost => number(&v) <= number(&self.value),
            Op::Same => same(&v, &self.value),
            Op::Differs => !same(&v, &self.value),
        }
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimAnimGraph {
    pub(super) states: Vec<State>,
    pub(super) transitions: Vec<Transition>,
    index: HashMap<StringName, usize>,
}

impl GSSimAnimGraph {
    pub(super) fn find(&self, state: &StringName) -> Option<usize> {
        self.index.get(state).copied()
    }

    /// The first transition out of state `at` that is allowed after `time` seconds in it and whose conditions hold.
    pub(super) fn first_leaving(
        &self,
        at: usize,
        time: f64,
        params: &AnyDictionary,
        live: impl Fn(&StringName) -> bool,
    ) -> Option<&Transition> {
        let state = &self.states[at];
        state
            .leaves
            .iter()
            .map(|&i| &self.transitions[i])
            .find(|t| {
                (t.interrupt || time >= state.min_time.max(t.exit_time))
                    && t.to != at
                    && t.when.iter().all(|c| c.holds(params, &live))
            })
    }
}

impl Transition {
    /// The triggers it uses up.
    pub(super) fn triggers(&self) -> impl Iterator<Item = &StringName> {
        self.when.iter().filter_map(Cond::trigger)
    }
}

#[godot_api]
impl GSSimAnimGraph {
    /// Takes `GSAnimationGraph`'s checked rows: [param states] by name and [param transitions] in the order declared.
    #[func]
    fn load(&mut self, states: AnyDictionary, transitions: AnyArray) {
        crate::calls::hit("GSSimAnimGraph.load");
        self.states.clear();
        self.transitions.clear();
        self.index.clear();
        for (name, row) in states.iter_shared() {
            let Ok(row) = row.try_to::<AnyDictionary>() else {
                continue;
            };
            let name = text(&name);
            self.index.insert(name.clone(), self.states.len());
            self.states.push(State {
                name,
                clip: text(&field(&row, "clip")),
                looped: field(&row, "loop").booleanize(),
                min_time: number(&field(&row, "min_time")),
                speed: number(&field(&row, "speed")),
                leaves: Vec::new(),
            });
        }

        // Kept one for one with the script's rows: `leaving_rows` names them by place.
        let mut order: Vec<(i64, usize, Option<usize>)> = Vec::new();
        for (i, row) in transitions.iter_shared().enumerate() {
            let row = row
                .try_to::<AnyDictionary>()
                .unwrap_or_else(|_| VarDictionary::new().upcast_any_dictionary());
            let when = field(&row, "when").try_to::<AnyArray>().ok();
            let from = text(&field(&row, "from"));
            order.push((
                field(&row, "priority").try_to_relaxed().unwrap_or_default(),
                i,
                self.find(&from),
            ));
            self.transitions.push(Transition {
                to: self.find(&text(&field(&row, "to"))).unwrap_or(usize::MAX),
                when: when.map_or_else(Vec::new, |list| {
                    list.iter_shared()
                        .filter_map(|c| Cond::read(&c.try_to::<AnyDictionary>().ok()?))
                        .collect()
                }),
                blend: number(&field(&row, "blend")),
                interrupt: field(&row, "interrupt").booleanize(),
                exit_time: number(&field(&row, "exit_time")),
            });
        }
        order.sort_by_key(|&(priority, i, _)| (std::cmp::Reverse(priority), i));
        for (at, state) in self.states.iter_mut().enumerate() {
            state.leaves = order
                .iter()
                .filter(|(_, _, from)| from.is_none_or(|from| from == at))
                .map(|&(_, i, _)| i)
                .collect();
        }
    }

    /// The places in `load`'s transitions of those that can leave [param state], in the order they are tried.
    #[func]
    fn leaving_rows(&self, state: StringName) -> PackedInt32Array {
        crate::calls::hit("GSSimAnimGraph.leaving_rows");
        self.find(&state)
            .map(|at| self.states[at].leaves.iter().map(|&i| i as i32).collect())
            .unwrap_or_default()
    }

    /// [method leaving_rows] as the rows of [param transitions] themselves.
    #[func]
    fn leaving(&self, state: StringName, transitions: VarArray) -> VarArray {
        crate::calls::hit("GSSimAnimGraph.leaving");
        let mut out = VarArray::new();
        if let Some(at) = self.find(&state) {
            for &i in &self.states[at].leaves {
                if let Some(row) = transitions.get(i) {
                    out.push(&row);
                }
            }
        }
        out
    }

    /// One condition, `{param, op, value}`, against the parameters; [param triggers] holds the live triggers' names.
    #[func]
    fn holds(cond: AnyDictionary, params: AnyDictionary, triggers: AnyDictionary) -> bool {
        crate::calls::hit("GSSimAnimGraph.holds");
        Cond::read(&cond).is_some_and(|c| c.holds(&params, |name| triggers.contains_key(name)))
    }
}
