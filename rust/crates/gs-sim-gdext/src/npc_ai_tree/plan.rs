//! Planning a script tree: which stock class each node is, whether its script overrides a hook, and the walk's claim on it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Mutex, PoisonError};

use godot::classes::Script;
use godot::obj::InstanceId;
use godot::prelude::*;
use gs_sim_npcai::tree::{Kind, Tree};

use super::{Bound, GSSimNpcAiTree, Plan};

/// What a subclass of a stock node may define and still be walked natively is anything but these.
const HOOKS: [&str; 13] = [
    "tick",
    "_tick",
    "_enter",
    "_exit",
    "abort",
    "_abort",
    "children",
    "add",
    "_resume_from",
    "_abort_running",
    "_abort_children",
    "is_ready",
    "weight_of",
];

/// Script instance ids of the stock classes, by kind; 0 for a kind without one.
static STOCK: Mutex<Vec<i64>> = Mutex::new(Vec::new());

thread_local! {
    /// Script instance id to its kind: a script's methods do not change while it is loaded.
    static KINDS: RefCell<HashMap<i64, i32>> = RefCell::default();
}

pub(super) fn set_stock(classes: &AnyArray) {
    let ids = classes
        .iter_shared()
        .map(|class| {
            let script = class.try_to::<Option<Gd<Script>>>().ok().flatten();
            script.map_or(0, |s| s.instance_id().to_i64())
        })
        .collect();
    *STOCK.lock().unwrap_or_else(PoisonError::into_inner) = ids;
}

fn stock_kind(script: &Gd<Script>) -> Option<i32> {
    let id = script.instance_id().to_i64();
    let stock = STOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let at = stock.iter().position(|&s| s == id)?;
    i32::try_from(at).ok()
}

/// The kind of `node`: its nearest stock class, or `OPAQUE` when there is none or its script overrides a hook of it.
fn kind_of(node: &Gd<RefCounted>) -> i32 {
    let Some(script) = node.get_script() else {
        return GSSimNpcAiTree::OPAQUE;
    };
    let id = script.instance_id().to_i64();
    if let Some(kind) = KINDS.with_borrow(|k| k.get(&id).copied()) {
        return kind;
    }
    let kind = classify(&script);
    KINDS.with_borrow_mut(|k| k.insert(id, kind));
    kind
}

fn classify(script: &Gd<Script>) -> i32 {
    let mut at = Some(script.clone());
    while let Some(s) = at {
        if let Some(kind) = stock_kind(&s) {
            let changed = s != *script && {
                let (mine, theirs) = (declared(script), declared(&s));
                mine.iter().zip(&theirs).any(|(m, t)| m > t)
            };
            return if changed {
                GSSimNpcAiTree::OPAQUE
            } else {
                kind
            };
        }
        at = s.get_base_script();
    }
    GSSimNpcAiTree::OPAQUE
}

/// How often `script` and its bases define each hook.
fn declared(script: &Gd<Script>) -> [usize; HOOKS.len()] {
    let mut counts = [0; HOOKS.len()];
    for method in script.clone().get_script_method_list().iter_shared() {
        let name = method.get("name").map(|n| n.stringify().to_string());
        if let Some(i) = HOOKS.iter().position(|h| name.as_deref() == Some(*h)) {
            counts[i] += 1;
        }
    }
    counts
}

fn lives(id: i64) -> bool {
    InstanceId::try_from_i64(id).is_some_and(|id| Gd::<Object>::try_from_instance_id(id).is_ok())
}

impl GSSimNpcAiTree {
    /// Plans `root` with the state its nodes are in. No plan is left for a tree that has to stay in script.
    pub(super) fn adopt(&self, root: &Gd<RefCounted>) {
        self.let_go();
        if kind_of(root) == Self::OPAQUE {
            return;
        }
        let me = self.base().instance_id().to_i64();
        let mut tree = Tree::default();
        let mut bound = Vec::new();
        if self.gather(root.clone(), None, me, &mut tree, &mut bound) {
            self.plan.replace(Some(Rc::new(Plan::new(tree, bound))));
        } else {
            self.let_go();
        }
    }

    /// Adds `node` and everything below it, every parent before its children. False for a node a walk has already.
    fn gather(
        &self,
        mut node: Gd<RefCounted>,
        parent: Option<usize>,
        me: i64,
        tree: &mut Tree,
        bound: &mut Vec<Bound>,
    ) -> bool {
        let kind = kind_of(&node);
        if kind != Self::OPAQUE {
            let owner: i64 = node.get("_walk_id").try_to_relaxed().unwrap_or(0);
            if owner != 0 && lives(owner) {
                return false;
            }
            node.set("_walk_id", &me.to_variant());
            self.claimed.borrow_mut().push(node.clone());
        }

        let at = tree.nodes.len();
        let (step, held) = Bound::new(node.clone(), kind);
        // The children of a class of a game's own are its own to tick, and a leaf has none.
        let mut kids: Vec<Option<Gd<RefCounted>>> = Vec::new();
        if let Some(list) = &held.children {
            kids.extend(list.iter_shared().map(|kid| kid.try_to().ok()));
        } else if step.kind == Kind::Rule {
            let child = node.get("child").try_to::<Option<Gd<RefCounted>>>();
            kids.extend(child.ok().flatten().map(Some));
        }
        if let Some(parent) = parent {
            tree.nodes[parent].kids.push(at);
        }
        tree.nodes.push(step);
        bound.push(held);
        kids.into_iter()
            .all(|kid| kid.is_some_and(|kid| self.gather(kid, Some(at), me, tree, bound)))
    }

    /// Hands the state over and lets go of every node.
    pub(super) fn let_go(&self) {
        self.hand_over();
        self.plan.replace(None);
        self.stale.set(false);
        let claimed = self.claimed.take();
        if claimed.is_empty() {
            return;
        }
        let me = self.base().instance_id().to_i64();
        for mut node in claimed {
            if node
                .get("_walk_id")
                .try_to::<i64>()
                .is_ok_and(|id| id == me)
            {
                node.set("_walk_id", &0i64.to_variant());
            }
        }
    }
}
