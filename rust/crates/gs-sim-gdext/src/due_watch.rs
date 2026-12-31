//! `GSSimDueWatch`: whether what a game hands gs-sim now and then (the course, the rules, the draws) is due again. The
//! answer is "no" on nearly every tick, so the script's own hand-over runs only when something changed.

use godot::classes::Object;
use godot::prelude::*;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimDueWatch {
    /// The owner's properties that hold the watched objects.
    names: Vec<StringName>,
    /// The objects of the last answer, `None` for a null; empty before the first.
    seen: Vec<Option<InstanceId>>,
    /// The tick of the last answer that was due.
    at: Option<i64>,
}

#[godot_api]
impl GSSimDueWatch {
    /// The properties of the owner whose objects are compared.
    #[func]
    fn watch(&mut self, names: PackedStringArray) {
        crate::calls::hit("GSSimDueWatch.watch");
        self.names = names.as_slice().iter().map(StringName::from).collect();
        self.at = None;
    }

    /// The next [method due] answers yes.
    #[func]
    fn again(&mut self) {
        crate::calls::hit("GSSimDueWatch.again");
        self.at = None;
    }

    /// True on the first ask, when a watched property of `owner` holds another object than last time, when `every` ticks
    /// passed since the last yes (0 = never by itself), or when the clock went back.
    #[func]
    pub(crate) fn due(&mut self, owner: Gd<Object>, now: i64, every: i64) -> bool {
        crate::calls::hit("GSSimDueWatch.due");
        let seen: Vec<Option<InstanceId>> = self
            .names
            .iter()
            .map(|name| owner.get(name).try_to::<Gd<Object>>().ok())
            .map(|object| object.map(|object| object.instance_id()))
            .collect();
        let late = self
            .at
            .is_none_or(|at| now < at || (every > 0 && now - at >= every));
        if !late && seen == self.seen {
            return false;
        }
        self.seen = seen;
        self.at = Some(now);
        true
    }
}
