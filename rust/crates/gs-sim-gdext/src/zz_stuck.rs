//! `GSSimStuckRescue`: Zombie Zone's stuck watch (the bookkeeping of gs-npc-ai-director's `GSNpcStuckRescue`), asked
//! from inside the body loop (`horde_bodies.rs`) so a zombie only reaches a script when something has to be done.

use std::collections::HashMap;

use godot::builtin::VarDictionary;
use godot::prelude::*;

use crate::roster_tick::field;

const NONE: i64 = 0;
const REPATH: i64 = 1;
const RELOCATE: i64 = 2;
const REMOVE: i64 = 3;

struct Entry {
    /// The best distance to a survivor, when it was reached, and when this one was last measured.
    best: f64,
    progress: f64,
    checked: f64,
    repathed: bool,
}

#[derive(GodotClass)]
#[class(base = RefCounted)]
pub struct GSSimStuckRescue {
    #[var]
    repath_after: f64,
    #[var]
    relocate_after: f64,
    #[var]
    min_progress: f64,
    #[var]
    engaged_range: f64,
    #[var]
    interval: f64,
    #[var]
    low_count: i64,
    #[var]
    remove_after_relocations: i64,
    #[var]
    repaths: i64,
    #[var]
    relocations: i64,
    #[var]
    removals: i64,
    seen: HashMap<i64, Entry>,
    moved: HashMap<i64, i64>,
}

#[godot_api]
impl IRefCounted for GSSimStuckRescue {
    fn init(_base: Base<RefCounted>) -> Self {
        Self {
            repath_after: 6.0,
            relocate_after: 14.0,
            min_progress: 1.0,
            engaged_range: 3.0,
            interval: 1.0,
            low_count: 8,
            remove_after_relocations: 2,
            repaths: 0,
            relocations: 0,
            removals: 0,
            seen: HashMap::new(),
            moved: HashMap::new(),
        }
    }
}

#[godot_api]
impl GSSimStuckRescue {
    /// Whether `id` is worth measuring at `now`.
    #[func]
    pub(crate) fn due(&self, id: i64, now: f64) -> bool {
        crate::calls::hit("GSSimStuckRescue.due");
        self.seen
            .get(&id)
            .is_none_or(|e| now - e.checked >= self.interval)
    }

    /// Records `distance` (metres to the nearest survivor): 0 nothing, 1 repath, 2 relocate, 3 remove.
    #[func]
    pub(crate) fn observe(&mut self, id: i64, distance: f64, now: f64, live_count: i64) -> i64 {
        crate::calls::hit("GSSimStuckRescue.observe");
        let fresh = Entry {
            best: distance,
            progress: now,
            checked: now,
            repathed: false,
        };
        let progressed = self.seen.get(&id).is_none_or(|e| {
            distance < e.best - self.min_progress || distance <= self.engaged_range
        });
        if progressed {
            self.seen.insert(id, fresh);
            self.moved.remove(&id);
            return NONE;
        }
        let few = self.low_count > 0 && live_count <= self.low_count;
        let scale = if few { 0.33 } else { 1.0 };
        let Some(entry) = self.seen.get_mut(&id) else {
            return NONE;
        };
        entry.checked = now;
        let stalled = now - entry.progress;
        if stalled >= self.relocate_after * scale {
            self.seen.insert(id, fresh);
            let moved = self.moved.entry(id).or_insert(0);
            *moved += 1;
            if self.remove_after_relocations > 0 && *moved > self.remove_after_relocations {
                self.moved.remove(&id);
                self.removals += 1;
                return REMOVE;
            }
            self.relocations += 1;
            return RELOCATE;
        }
        if stalled >= self.repath_after * scale && !entry.repathed {
            entry.repathed = true;
            self.repaths += 1;
            return REPATH;
        }
        NONE
    }

    #[func]
    pub(crate) fn forget(&mut self, id: i64) {
        crate::calls::hit("GSSimStuckRescue.forget");
        self.seen.remove(&id);
        self.moved.remove(&id);
    }

    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimStuckRescue.clear");
        self.seen.clear();
        self.moved.clear();
    }

    #[func]
    fn describe(&self) -> VarDictionary {
        crate::calls::hit("GSSimStuckRescue.describe");
        let mut out = VarDictionary::new();
        out.set("tracked", self.seen.len() as i64);
        out.set("repaths", self.repaths);
        out.set("relocations", self.relocations);
        out.set("removals", self.removals);
        out
    }
}

/// What a tick's measuring needs: the watch, `ZzHorde._survivors`, how many infected are left, and the sleeper's kind.
pub(crate) struct Rescue {
    pub watch: Gd<GSSimStuckRescue>,
    pub survivors: VarDictionary,
    pub live: i64,
    pub sleeper: StringName,
}

/// What has to be done about one zombie.
pub(crate) struct Act {
    pub action: i64,
    pub distance: f64,
    pub target: StringName,
}

/// The distance to, and the id of, the living survivor nearest `at`.
fn nearest(survivors: &VarDictionary, at: Vector3) -> Option<(f64, StringName)> {
    survivors
        .iter_shared()
        .filter_map(|(id, facts)| {
            let facts = facts.try_to::<VarDictionary>().ok()?;
            if !facts.get("alive")?.booleanize() {
                return None;
            }
            let place = facts.get("position")?.try_to::<Vector3>().ok()?;
            let id = id.try_to::<StringName>().ok()?;
            Some((f64::from(place.distance_to(at)), id))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
}

/// `zz_horde.gd`'s measuring of one zombie the watch is due a look at.
pub(crate) fn measure(
    rescue: &mut Rescue,
    npc: &Gd<Object>,
    anchored: bool,
    at: Vector3,
    now: f64,
) -> Option<Act> {
    if !field::<bool>(npc, &"alive".into()).unwrap_or(false) {
        return None;
    }
    let id: i64 = field(npc, &"instance_id".into())?;
    if !rescue.watch.bind().due(id, now) {
        return None;
    }
    let owner: StringName = field(npc, &"owner_id".into()).unwrap_or_default();
    if anchored || owner == StringName::from("map") {
        return None;
    }
    let brain: Option<Gd<Object>> = field(npc, &"brain".into());
    let state = brain.as_ref().map(|brain| brain.get("state"));
    if let Some(state) = &state {
        let sleeper = field::<Gd<Object>>(npc, &"def".into())
            .and_then(|def| field::<StringName>(&def, &"id".into()))
            .is_some_and(|kind| kind == rescue.sleeper);
        if sleeper && state.to_string() == "sitting" {
            return None;
        }
        // A lure draws it away from the survivors on purpose.
        if state.try_to::<StringName>().ok() == Some(StringName::from("lure")) {
            rescue.watch.bind_mut().forget(id);
            return None;
        }
    }
    let Some((distance, target)) = nearest(&rescue.survivors, at) else {
        rescue.watch.bind_mut().forget(id);
        return None;
    };
    let action = rescue
        .watch
        .bind_mut()
        .observe(id, distance, now, rescue.live);
    (action != NONE).then_some(Act {
        action,
        distance,
        target,
    })
}
