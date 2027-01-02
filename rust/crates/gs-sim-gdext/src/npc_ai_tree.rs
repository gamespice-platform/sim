//! `GSSimNpcAiTree`: one NPC's behaviour tree walked natively ([`gs_sim_npcai::tree`]).
//!
//! The script nodes stay the tree a game builds and reads. This holds a plan of them: every stock node runs here
//! ([`rules`] has the decorators, the parallel, the random selector and the utility gate), so a think crosses into script
//! once per callable. A class a game wrote is one opaque step: its own script `tick` and `abort` run, with everything
//! below it. Where such a class calls the stock `_tick`, [`GSSimNpcAiTree::step`] runs that one node.
//!
//! `is_running` and `last_status` are written to a script node when they change. `_running_child` is written by
//! [`GSSimNpcAiTree::hand_over`], which a script `tick` or `abort` of a planned node calls first; the walk then reads
//! all three back before it goes on. Every method takes `&self`, so a callable may call back in during a walk.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

mod plan;
mod rules;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use godot::prelude::*;
use gs_sim_npcai::tree::{Host, Kind, Node as Step, Status, Tree};

use rules::Rule;

#[cfg(feature = "npc_ai_think")]
use crate::gs_npc_ai::game_leaf;

/// One planned script node and the callables of a leaf.
struct Bound {
    node: Gd<RefCounted>,
    /// A condition's `test` or an action's `act`.
    run: Callable,
    on_abort: Callable,
    condition: bool,
    rule: Option<Rule>,
    /// A leaf run here, with no callable unless a subclass defines one for it.
    #[cfg(feature = "npc_ai_think")]
    native: Option<game_leaf::Leaf>,
    /// A composite's own `_children`, to notice one added.
    children: Option<AnyArray>,
}

struct Plan {
    tree: Tree,
    bound: Vec<Bound>,
    names: Names,
    /// The script side may have moved on: read its state before the next step.
    dirty: Cell<bool>,
    calls: Cell<i64>,
}

struct Names {
    tick: StringName,
    abort: StringName,
    is_running: StringName,
    last_status: StringName,
    running_child: StringName,
}

/// A walk in progress: the plan and the think's context.
struct Walk<'a> {
    plan: &'a Plan,
    ctx: Variant,
    /// One node run for its script `_tick`: a game's class may override what the rule asks of the node.
    slow: bool,
}

impl Bound {
    /// `node` as a step of kind `code`, its children still to be added.
    fn new(node: Gd<RefCounted>, code: i32) -> (Step, Self) {
        let rule = Rule::from_code(code);
        let kind = match code {
            GSSimNpcAiTree::SELECTOR => Kind::Selector,
            GSSimNpcAiTree::SEQUENCE => Kind::Sequence,
            GSSimNpcAiTree::CONDITION | GSSimNpcAiTree::ACTION => Kind::Leaf,
            #[cfg(feature = "npc_ai_think")]
            GSSimNpcAiTree::NATIVE => Kind::Leaf,
            _ if rule.is_some() => Kind::Rule,
            _ => Kind::Opaque,
        };
        let ordered = matches!(kind, Kind::Selector | Kind::Sequence);
        let reactive = ordered && node.get("reactive").booleanize();
        let composite = ordered || rule.is_some_and(Rule::composite);
        let bound = Self {
            run: match code {
                GSSimNpcAiTree::CONDITION => callable(&node, "test"),
                GSSimNpcAiTree::ACTION => callable(&node, "act"),
                GSSimNpcAiTree::NATIVE => callable(&node, "hook"),
                _ => Callable::invalid(),
            },
            on_abort: if code == GSSimNpcAiTree::ACTION {
                callable(&node, "on_abort")
            } else {
                Callable::invalid()
            },
            condition: code == GSSimNpcAiTree::CONDITION,
            rule,
            #[cfg(feature = "npc_ai_think")]
            native: (code == GSSimNpcAiTree::NATIVE).then(|| game_leaf::Leaf {
                op: node.get("op").try_to_relaxed().unwrap_or(-1),
                speed_scale: node.get("speed_scale").try_to_relaxed().unwrap_or(1.0),
                radius: node.get("radius").try_to_relaxed().unwrap_or(0.0),
                spacing: node.get("spacing").try_to_relaxed().unwrap_or(0.0),
            }),
            children: composite
                .then(|| node.get("_children").try_to::<AnyArray>().ok())
                .flatten(),
            node,
        };
        (Step::new(kind, reactive), bound)
    }
}

impl Plan {
    fn new(tree: Tree, bound: Vec<Bound>) -> Self {
        Self {
            tree,
            bound,
            names: Names {
                tick: StringName::from("tick"),
                abort: StringName::from("abort"),
                is_running: StringName::from("is_running"),
                last_status: StringName::from("last_status"),
                running_child: StringName::from("_running_child"),
            },
            dirty: Cell::new(true),
            calls: Cell::new(0),
        }
    }

    /// Reads the three state fields of every planned node back from script.
    fn pull(&self) {
        for (step, bound) in self.tree.nodes.iter().zip(&self.bound) {
            if step.kind == Kind::Opaque {
                continue;
            }
            step.running
                .set(bound.node.get(&self.names.is_running).booleanize());
            step.last
                .set(status_of(&bound.node.get(&self.names.last_status)));
            if bound.children.is_some() {
                let child = bound.node.get(&self.names.running_child);
                step.child.set(child.try_to_relaxed::<i64>().unwrap_or(-1));
            }
        }
        self.dirty.set(false);
    }

    /// Writes `_running_child`, the one field script does not get as it changes.
    fn push(&self) {
        for (step, bound) in self.tree.nodes.iter().zip(&self.bound) {
            if bound.children.is_some() {
                let child = step.child.get().to_variant();
                bound.node.clone().set(&self.names.running_child, &child);
            }
        }
    }
}

impl Walk<'_> {
    /// Calls into script, then takes over whatever it did to the tree.
    fn script(&self, call: impl FnOnce(&[Variant]) -> Variant) -> Variant {
        self.plan.calls.set(self.plan.calls.get() + 1);
        let out = call(std::slice::from_ref(&self.ctx));
        if self.plan.dirty.get() {
            self.plan.pull();
        }
        out
    }
}

impl Host for Walk<'_> {
    fn tick(&self, at: usize) -> Status {
        let bound = &self.plan.bound[at];
        if self.plan.tree.nodes[at].kind == Kind::Opaque {
            let mut node = bound.node.clone();
            return status_of(&self.script(|args| node.call(&self.plan.names.tick, args)));
        }
        #[cfg(feature = "npc_ai_think")]
        if let Some(leaf) = bound.native.as_ref().filter(|_| !bound.run.is_valid()) {
            let said = game_leaf::run(leaf, &self.ctx);
            // An override hook the leaf called may have touched the tree.
            if self.plan.dirty.get() {
                self.plan.pull();
            }
            return match said {
                game_leaf::Said::Yes(yes) => passed(yes),
                game_leaf::Said::Status(raw) => Status::from_raw(raw).unwrap_or(Status::Failure),
            };
        }
        if !bound.run.is_valid() {
            return Status::Failure;
        }
        let said = self.script(|args| bound.run.call(args));
        if bound.condition {
            return passed(said.booleanize());
        }
        match said.get_type() {
            VariantType::BOOL => passed(said.booleanize()),
            VariantType::INT => Status::from_raw(said.to::<i64>()).unwrap_or(Status::Success),
            _ => Status::Success,
        }
    }

    fn abort(&self, at: usize) {
        let bound = &self.plan.bound[at];
        if self.plan.tree.nodes[at].kind == Kind::Opaque {
            let mut node = bound.node.clone();
            self.script(|args| node.call(&self.plan.names.abort, args));
        } else if bound.on_abort.is_valid() {
            self.script(|args| bound.on_abort.call(args));
        }
    }

    fn enter(&self, at: usize) {
        // For one node on its own the script's `_enter` has asked already.
        if !self.slow {
            rules::enter(self, &self.plan.tree, at);
        }
    }

    fn rule(&self, tree: &Tree, at: usize) -> Status {
        rules::tick(self, tree, at)
    }

    fn running(&self, at: usize) -> bool {
        let node = &self.plan.bound[at].node;
        node.get(&self.plan.names.is_running).booleanize()
    }

    fn changed(&self, at: usize, step: &Step) {
        let mut node = self.plan.bound[at].node.clone();
        let names = &self.plan.names;
        node.set(&names.is_running, &step.running.get().to_variant());
        node.set(&names.last_status, &(step.last.get() as i64).to_variant());
    }
}

fn passed(yes: bool) -> Status {
    if yes {
        Status::Success
    } else {
        Status::Failure
    }
}

fn status_of(raw: &Variant) -> Status {
    let raw = raw.try_to::<i64>().ok();
    raw.and_then(Status::from_raw).unwrap_or(Status::Failure)
}

fn callable(node: &Gd<RefCounted>, field: &str) -> Callable {
    let found = node.get(field).try_to::<Callable>();
    found.unwrap_or_else(|_| Callable::invalid())
}

/// A plan of one node, its children run whole in script.
fn alone(node: Gd<RefCounted>, kind: i32) -> Plan {
    let (mut step, bound) = Bound::new(node, kind);
    let kids: Vec<Gd<RefCounted>> = match &bound.children {
        Some(kids) => (0..kids.len())
            .filter_map(|i| kids.at(i).try_to().ok())
            .collect(),
        None if step.kind == Kind::Rule => {
            let child = bound.node.get("child").try_to::<Option<Gd<RefCounted>>>();
            child.ok().flatten().into_iter().collect()
        }
        None => Vec::new(),
    };
    step.kids = (1..=kids.len()).collect();
    let mut tree = Tree::default();
    tree.nodes.push(step);
    let mut all = vec![bound];
    for kid in kids {
        let (step, bound) = Bound::new(kid, GSSimNpcAiTree::OPAQUE);
        tree.nodes.push(step);
        all.push(bound);
    }
    Plan::new(tree, all)
}

/// One NPC's behaviour tree, walked natively over its script nodes.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNpcAiTree {
    base: Base<RefCounted>,
    /// The last tree run, planned or not.
    root: RefCell<Option<Gd<RefCounted>>>,
    /// The nodes that carry this walk's id.
    claimed: RefCell<Vec<Gd<RefCounted>>>,
    plan: RefCell<Option<Rc<Plan>>>,
    /// A callable, a child or `reactive` was changed on a script node: plan again before the next tick.
    stale: Cell<bool>,
    ticks: Cell<i64>,
    calls: Cell<i64>,
}

impl GSSimNpcAiTree {
    fn current(&self) -> Option<Rc<Plan>> {
        self.plan.borrow().clone()
    }

    /// Whether the plan no longer matches its script nodes.
    fn outdated(&self, plan: &Plan) -> bool {
        self.stale.get()
            || plan.tree.nodes.iter().zip(&plan.bound).any(|(step, b)| {
                b.children
                    .as_ref()
                    .is_some_and(|c| c.len() != step.kids.len())
            })
    }
}

#[godot_api]
impl GSSimNpcAiTree {
    /// A node kind, as `GSNpcAiNode.Kind` has it.
    #[constant]
    const SELECTOR: i32 = 0;
    #[constant]
    const SEQUENCE: i32 = 1;
    #[constant]
    const CONDITION: i32 = 2;
    #[constant]
    const ACTION: i32 = 3;
    /// Run whole in script. The codes above it are the rules of `GSNpcAiNode.Kind`.
    #[constant]
    const OPAQUE: i32 = 4;
    /// A `GSNpcAiNativeLeaf`, run here.
    #[constant]
    const NATIVE: i32 = 19;

    /// The stock `_tick` of one script node, a [param kind] of `GSNpcAiNode.Kind`, with its children ticked in script. For a
    /// class that calls it from a `_tick` of its own; the caller's `tick` keeps `is_running` and `last_status`.
    #[func]
    fn step(&self, node: Gd<RefCounted>, kind: i32, ctx: Variant) -> i64 {
        crate::calls::hit("GSSimNpcAiTree.step");
        let plan = alone(node, kind);
        plan.pull();
        // A composite forgets its running child before it runs the children, as the walk here does: a child that
        // aborts it from inside its own tick must not be aborted back through it.
        let own = &plan.bound[0];
        let resumes = matches!(plan.tree.nodes[0].kind, Kind::Selector | Kind::Sequence)
            || own.rule == Some(Rule::RandomSelector);
        if resumes {
            let mut node = own.node.clone();
            node.set(&plan.names.running_child, &(-1_i64).to_variant());
        }
        let walk = Walk {
            plan: &plan,
            ctx,
            slow: true,
        };
        let status = plan.tree.step(&walk, 0);
        plan.push();
        status as i64
    }

    /// The stock `_enter` of one script node.
    #[func]
    fn enter(&self, node: Gd<RefCounted>, kind: i32, ctx: Variant) {
        crate::calls::hit("GSSimNpcAiTree.enter");
        let plan = alone(node, kind);
        let walk = Walk {
            plan: &plan,
            ctx,
            slow: true,
        };
        rules::enter(&walk, &plan.tree, 0);
    }

    /// The script of every stock node class, at the index of its kind in `GSNpcAiNode.Kind`; null for `OPAQUE`.
    #[func]
    fn stock(&self, classes: AnyArray) {
        crate::calls::hit("GSSimNpcAiTree.stock");
        plan::set_stock(&classes);
    }

    /// `GSNpcAiNode.tick` of [param root] with [param ctx]. A tree not seen last time is planned first, and one that was
    /// changed is planned again. One that cannot be planned (a root of a game's own, a node in two places or one another
    /// walk has) runs whole in script.
    #[func]
    pub(crate) fn run(&self, root: Gd<RefCounted>, ctx: Variant) -> i64 {
        crate::calls::hit("GSSimNpcAiTree.run");
        let known = self.root.borrow().as_ref() == Some(&root);
        if !known {
            self.release();
            self.root.replace(Some(root.clone()));
            self.adopt(&root);
        }
        let mut plan = self.current();
        if plan.as_ref().is_some_and(|p| self.outdated(p)) {
            self.adopt(&root);
            plan = self.current();
        }
        let Some(plan) = plan else {
            let mut root = root;
            return status_of(&root.call("tick", &[ctx])) as i64;
        };
        if plan.dirty.get() {
            plan.pull();
        }
        let status = plan.tree.tick(
            &Walk {
                plan: &plan,
                ctx,
                slow: false,
            },
            0,
        );
        self.ticks.set(self.ticks.get() + 1);
        self.calls.set(self.calls.get() + plan.calls.take());
        // A callable let go of the tree during the walk: script needs where it ended.
        if !self.current().is_some_and(|now| Rc::ptr_eq(&now, &plan)) {
            plan.push();
        }
        status as i64
    }

    /// Whether the last tree run is walked here.
    #[func]
    fn is_walking(&self) -> bool {
        crate::calls::hit("GSSimNpcAiTree.is_walking");
        self.plan.borrow().is_some()
    }

    /// Gives the tree back to script with its state, and forgets it.
    #[func]
    pub(crate) fn release(&self) {
        crate::calls::hit("GSSimNpcAiTree.release");
        self.let_go();
        self.root.replace(None);
    }

    /// Script is about to tick or abort a planned node itself: gives it the whole state, and the walk reads it back.
    #[func]
    fn hand_over(&self) {
        crate::calls::hit("GSSimNpcAiTree.hand_over");
        if let Some(plan) = self.current().filter(|p| !p.dirty.get()) {
            plan.push();
            plan.dirty.set(true);
        }
    }

    /// Something planned from a script node has changed.
    #[func]
    fn touch(&self) {
        crate::calls::hit("GSSimNpcAiTree.touch");
        self.stale.set(true);
    }

    /// Ticks walked here and calls made into script since the last call of this, then counted from zero.
    #[func]
    fn take_stats(&self) -> PackedInt64Array {
        crate::calls::hit("GSSimNpcAiTree.take_stats");
        PackedInt64Array::from([self.ticks.take(), self.calls.take()])
    }
}
