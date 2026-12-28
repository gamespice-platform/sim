//! The walk of a behaviour tree: `GSNpcAiNode.tick` and `abort`, `GSNpcAiSelector` and `GSNpcAiSequence`.
//!
//! The leaves, the rules of decorators and other composites, and every node a game wrote stay with the [`Host`]. State lives in cells and is read again after
//! each call to the host, because a leaf may abort or tick any part of the tree from inside its own call.

use std::cell::Cell;

/// `GSNpcAiNode.Status`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    Success = 0,
    #[default]
    Failure = 1,
    Running = 2,
}

impl Status {
    /// The status numbered `raw`, or `None` outside the enum.
    pub fn from_raw(raw: i64) -> Option<Self> {
        match raw {
            0 => Some(Self::Success),
            1 => Some(Self::Failure),
            2 => Some(Self::Running),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Selector,
    Sequence,
    /// A stock condition or action: the walk keeps its state, the host runs its callable.
    Leaf,
    /// A decorator or a composite with its own way of running its children: the walk keeps its state and aborts what
    /// runs below it, the host decides in [`Host::rule`].
    Rule,
    /// A node the host ticks and aborts whole and keeps the state of, with everything below it.
    Opaque,
}

/// One node: what it is, its children, and the state `GSNpcAiNode` and `GSNpcAiComposite` keep.
#[derive(Debug)]
pub struct Node {
    pub kind: Kind,
    pub kids: Vec<usize>,
    pub reactive: bool,
    pub running: Cell<bool>,
    pub last: Cell<Status>,
    /// `_running_child`: the child mid-way through something, or -1.
    pub child: Cell<i64>,
}

impl Node {
    pub fn new(kind: Kind, reactive: bool) -> Self {
        Self {
            kind,
            kids: Vec::new(),
            reactive,
            running: Cell::new(false),
            last: Cell::new(Status::Failure),
            child: Cell::new(-1),
        }
    }
}

/// What the walk asks of its owner. Every call may run game code.
pub trait Host {
    /// Runs leaf `at`'s callable, or `tick` of opaque node `at`.
    fn tick(&self, at: usize) -> Status;
    /// Runs leaf `at`'s abandon callable, or `abort` of opaque node `at`.
    fn abort(&self, at: usize);
    /// Rule node `at` starts afresh.
    fn enter(&self, at: usize);
    /// One tick of rule node `at`, which runs its children through [`Tree::tick`].
    fn rule(&self, tree: &Tree, at: usize) -> Status;
    /// Whether opaque node `at` is running.
    fn running(&self, at: usize) -> bool;
    /// Node `at`'s `is_running` or `last_status` changed.
    fn changed(&self, at: usize, node: &Node);
}

/// A tree in one list, the root first.
#[derive(Debug, Default)]
pub struct Tree {
    pub nodes: Vec<Node>,
}

impl Tree {
    /// `GSNpcAiNode.tick` of node `at`.
    pub fn tick(&self, host: &impl Host, at: usize) -> Status {
        if self.nodes[at].kind == Kind::Opaque {
            return host.tick(at);
        }
        let status = self.step(host, at);
        self.set(host, at, status);
        status
    }

    /// `GSNpcAiNode._tick` of node `at`: what it answers, its own state left to the caller.
    pub fn step(&self, host: &impl Host, at: usize) -> Status {
        let node = &self.nodes[at];
        match node.kind {
            Kind::Opaque | Kind::Leaf => host.tick(at),
            Kind::Selector => self.run(host, node, Status::Success),
            Kind::Sequence => self.run(host, node, Status::Failure),
            Kind::Rule => {
                if !node.running.get() {
                    host.enter(at);
                }
                host.rule(self, at)
            }
        }
    }

    /// `GSNpcAiNode.abort` of node `at`.
    pub fn abort(&self, host: &impl Host, at: usize) {
        let node = &self.nodes[at];
        if node.kind == Kind::Opaque {
            host.abort(at);
            return;
        }
        if !node.running.get() {
            return;
        }
        self.set(host, at, Status::Failure);
        if node.kind == Kind::Leaf {
            host.abort(at);
            return;
        }
        if node.kind == Kind::Rule {
            for &kid in &node.kids {
                self.drop_running(host, kid);
            }
            node.child.set(-1);
            return;
        }
        if let Some(&kid) = usize::try_from(node.child.get())
            .ok()
            .and_then(|c| node.kids.get(c))
        {
            self.abort(host, kid);
        }
        node.child.set(-1);
    }

    /// Both composites: children in order until one answers `stop`. A selector stops at a success, a sequence at a
    /// failure, and only a selector abandons the old running child when another one starts to run.
    fn run(&self, host: &impl Host, node: &Node, stop: Status) -> Status {
        let resume = usize::try_from(node.child.replace(-1)).unwrap_or(0);
        let from = if node.reactive { 0 } else { resume };
        for (i, &kid) in node.kids.iter().enumerate().skip(from) {
            let status = self.tick(host, kid);
            let running = status == Status::Running;
            if !running && status != stop {
                continue;
            }
            if node.reactive
                && resume != i
                && (!running || node.kind == Kind::Selector)
                && let Some(&kid) = node.kids.get(resume)
            {
                self.drop_running(host, kid);
            }
            if running {
                node.child.set(i as i64);
            }
            return status;
        }
        if stop == Status::Success {
            Status::Failure
        } else {
            Status::Success
        }
    }

    /// Aborts node `kid` if it is running.
    pub fn drop_running(&self, host: &impl Host, kid: usize) {
        let node = &self.nodes[kid];
        let running = match node.kind {
            Kind::Opaque => host.running(kid),
            _ => node.running.get(),
        };
        if running {
            self.abort(host, kid);
        }
    }

    fn set(&self, host: &impl Host, at: usize, status: Status) {
        let node = &self.nodes[at];
        let running = status == Status::Running;
        let was = (node.running.replace(running), node.last.replace(status));
        if was != (running, status) {
            host.changed(at, node);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// Leaves answer from a table; every call is logged.
    struct Fake {
        says: RefCell<Vec<Status>>,
        log: RefCell<Vec<String>>,
        changes: Cell<usize>,
    }

    impl Host for Fake {
        fn tick(&self, at: usize) -> Status {
            self.log.borrow_mut().push(format!("t{at}"));
            self.says.borrow()[at]
        }
        fn abort(&self, at: usize) {
            self.log.borrow_mut().push(format!("a{at}"));
        }
        fn enter(&self, at: usize) {
            self.log.borrow_mut().push(format!("e{at}"));
        }
        /// Every child ticked; running while any is.
        fn rule(&self, tree: &Tree, at: usize) -> Status {
            let mut out = Status::Success;
            for &kid in &tree.nodes[at].kids {
                if tree.tick(self, kid) == Status::Running {
                    out = Status::Running;
                }
            }
            out
        }
        fn running(&self, at: usize) -> bool {
            self.says.borrow()[at] == Status::Running
        }
        fn changed(&self, _at: usize, _node: &Node) {
            self.changes.set(self.changes.get() + 1);
        }
    }

    /// A composite at 0 over `n` leaves at 1..=n.
    fn flat(kind: Kind, reactive: bool, n: usize) -> (Tree, Fake) {
        let mut root = Node::new(kind, reactive);
        root.kids = (1..=n).collect();
        let mut nodes = vec![root];
        nodes.extend((0..n).map(|_| Node::new(Kind::Leaf, false)));
        let fake = Fake {
            says: RefCell::new(vec![Status::Failure; n + 1]),
            log: RefCell::default(),
            changes: Cell::new(0),
        };
        (Tree { nodes }, fake)
    }

    fn step(tree: &Tree, fake: &Fake, says: &[Status]) -> (Status, String) {
        fake.says.borrow_mut()[1..].copy_from_slice(says);
        let status = tree.tick(fake, 0);
        (status, fake.log.take().join(" "))
    }

    use Status::{Failure as F, Running as R, Success as S};

    #[test]
    fn plain_sequence_resumes_and_does_not_run_a_finished_child_again() {
        let (tree, fake) = flat(Kind::Sequence, false, 3);
        assert_eq!(step(&tree, &fake, &[S, R, S]), (R, "t1 t2".into()));
        assert_eq!(step(&tree, &fake, &[S, S, S]), (S, "t2 t3".into()));
        assert_eq!(step(&tree, &fake, &[F, S, S]), (F, "t1".into()));
    }

    #[test]
    fn reactive_sequence_abandons_the_action_when_its_guard_fails() {
        let (tree, fake) = flat(Kind::Sequence, true, 2);
        assert_eq!(step(&tree, &fake, &[S, R]), (R, "t1 t2".into()));
        assert_eq!(step(&tree, &fake, &[F, R]), (F, "t1 a2".into()));
        assert!(!tree.nodes[2].running.get());
    }

    #[test]
    fn a_sequence_never_abandons_for_another_running_child() {
        let (tree, fake) = flat(Kind::Sequence, true, 2);
        assert_eq!(step(&tree, &fake, &[S, R]).0, R);
        assert_eq!(step(&tree, &fake, &[R, R]), (R, "t1".into()));
        assert!(tree.nodes[2].running.get());
    }

    #[test]
    fn reactive_selector_abandons_for_a_higher_branch() {
        for higher in [R, S] {
            let (tree, fake) = flat(Kind::Selector, true, 2);
            assert_eq!(step(&tree, &fake, &[F, R]), (R, "t1 t2".into()));
            assert_eq!(step(&tree, &fake, &[higher, R]), (higher, "t1 a2".into()));
        }
    }

    #[test]
    fn plain_selector_stays_on_its_running_child() {
        let (tree, fake) = flat(Kind::Selector, false, 2);
        assert_eq!(step(&tree, &fake, &[F, R]).0, R);
        assert_eq!(step(&tree, &fake, &[S, R]), (R, "t2".into()));
    }

    #[test]
    fn abort_reaches_the_running_leaf_once() {
        let (tree, fake) = flat(Kind::Selector, true, 2);
        step(&tree, &fake, &[F, R]);
        tree.abort(&fake, 0);
        tree.abort(&fake, 0);
        assert_eq!(fake.log.take().join(" "), "a2");
        assert_eq!(tree.nodes[0].child.get(), -1);
        assert_eq!(tree.nodes[2].last.get(), F);
    }

    #[test]
    fn a_rule_enters_once_and_aborts_what_runs() {
        let (tree, fake) = flat(Kind::Rule, false, 2);
        assert_eq!(step(&tree, &fake, &[S, R]), (R, "e0 t1 t2".into()));
        assert_eq!(step(&tree, &fake, &[S, R]), (R, "t1 t2".into()));
        tree.abort(&fake, 0);
        assert_eq!(fake.log.take().join(" "), "a2");
        assert_eq!(step(&tree, &fake, &[S, S]), (S, "e0 t1 t2".into()));
    }

    #[test]
    fn an_opaque_child_keeps_its_own_state() {
        let (mut tree, fake) = flat(Kind::Selector, true, 2);
        tree.nodes[2].kind = Kind::Opaque;
        step(&tree, &fake, &[F, R]);
        assert!(!tree.nodes[2].running.get());
        assert_eq!(step(&tree, &fake, &[S, R]), (S, "t1 a2".into()));
    }

    #[test]
    fn only_a_change_is_reported() {
        let (tree, fake) = flat(Kind::Selector, true, 2);
        step(&tree, &fake, &[F, R]);
        let after_first = fake.changes.get();
        assert_eq!(after_first, 2);
        step(&tree, &fake, &[F, R]);
        assert_eq!(fake.changes.get(), after_first);
        step(&tree, &fake, &[F, S]);
        assert_eq!(tree.nodes[0].last.get(), S);
        assert!(!tree.nodes[0].running.get());
    }

    #[test]
    fn empty_composites() {
        let (tree, fake) = flat(Kind::Selector, true, 0);
        assert_eq!(tree.tick(&fake, 0), F);
        let (tree, fake) = flat(Kind::Sequence, true, 0);
        assert_eq!(tree.tick(&fake, 0), S);
    }
}
