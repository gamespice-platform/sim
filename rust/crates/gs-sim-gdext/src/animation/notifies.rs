//! `GSSimAnimNotifies`: `GSAnimationNotifies`' events pinned to a clip's normalised time.

use std::collections::HashMap;

use godot::prelude::*;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimAnimNotifies {
    /// By clip, in time order.
    events: HashMap<StringName, Vec<(f64, StringName)>>,
}

#[godot_api]
impl GSSimAnimNotifies {
    /// Pins [param name] to [param time] of [param clip]; how many the clip has now.
    #[func]
    fn add(&mut self, clip: StringName, time: f64, name: StringName) -> i64 {
        crate::calls::hit("GSSimAnimNotifies.add");
        let list = self.events.entry(clip).or_default();
        let at = list.partition_point(|(t, _)| *t <= time);
        list.insert(at, (time, name));
        list.len() as i64
    }

    #[func]
    fn count(&self, clip: StringName) -> i64 {
        crate::calls::hit("GSSimAnimNotifies.count");
        self.events.get(&clip).map_or(0, Vec::len) as i64
    }

    /// What playback passed going from [param prev] to [param now], over the loop when [param wrapped].
    #[func]
    fn fire(&self, clip: StringName, prev: f64, now: f64, wrapped: bool) -> Array<StringName> {
        crate::calls::hit("GSSimAnimNotifies.fire");
        let passed = |t: f64| {
            if wrapped {
                t > prev || t <= now
            } else {
                t > prev && t <= now
            }
        };
        let list = self.events.get(&clip).map_or(&[][..], Vec::as_slice);
        list.iter()
            .filter(|(t, _)| passed(*t))
            .map(|(_, name)| name.clone())
            .collect()
    }
}
