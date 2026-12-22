//! The anim gate of game-fatal-contact's `FcPlayer._present_anim_gate` for a whole frame of remote bodies: whether
//! each figure's clip steps this present and by how much game time, with the still test (`_still`) that slows a body
//! standing still. Every body's counters are kept here by instance id, as the script keeps them on the body. In the
//! script's precision: the still key in f32 (a `Vector4`), everything else in f64.

use std::collections::{HashMap, HashSet};

/// One body's gate counters (`_anim_owed`, `_anim_phase`, `_anim_frames`, `_still_key`, `_still_seq`, `_still_for`),
/// with the script's starting values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GateSlot {
    pub owed: f64,
    pub phase: f64,
    pub frames: i64,
    pub still_key: [f32; 4],
    pub still_seq: i64,
    pub still_for: f64,
}

impl Default for GateSlot {
    fn default() -> Self {
        Self {
            owed: 0.0,
            phase: -1.0,
            frames: -1,
            still_key: [f32::NAN; 4],
            still_seq: -1,
            still_for: 0.0,
        }
    }
}

/// One body's inputs of a frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct GateIn {
    /// `_anim_min_dt`: the least game time between clip steps, 0 for every present.
    pub min_dt: f64,
    /// The still key: yaw, pitch, crouch fraction, mode.
    pub key: [f32; 4],
    /// The shot count the still test compares.
    pub seq: i64,
    /// The knife wind-up (negative when none).
    pub windup: f64,
    pub velocity: [f32; 3],
    pub alive: bool,
    /// This present's delta.
    pub delta: f64,
}

/// The settings every body of a frame shares.
#[derive(Clone, Copy, Debug)]
pub struct GateRules {
    /// `anim_gate_enabled`.
    pub enabled: bool,
    /// `anim_gate_every`: presents at least between gated steps.
    pub every: i64,
    /// `still_anim_hz`: the clip rate of a body standing still, 0 for none.
    pub still_hz: f64,
    /// `STILL_AFTER_SEC`.
    pub still_after: f64,
    /// `STILL_SPEED2`.
    pub still_speed2: f64,
}

/// `_still`: whether the body has stood still for `still_after` seconds. Restarts the count on any change.
pub fn still(slot: &mut GateSlot, i: &GateIn, r: &GateRules) -> bool {
    let v = i.velocity;
    let speed2 = v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
    // `Vector4 !=` is a component-wise `!=`, so a NaN key (the start) always differs.
    let changed = i.key[0] != slot.still_key[0]
        || i.key[1] != slot.still_key[1]
        || i.key[2] != slot.still_key[2]
        || i.key[3] != slot.still_key[3];
    if changed
        || i.seq != slot.still_seq
        || i.windup >= 0.0
        || f64::from(speed2) > r.still_speed2
        || !i.alive
    {
        slot.still_key = i.key;
        slot.still_seq = i.seq;
        slot.still_for = 0.0;
        return false;
    }
    slot.still_for += i.delta;
    slot.still_for >= r.still_after
}

/// One present of `_present_anim_gate` for body [param id]: the game time its clip steps by, or `None` when it waits.
/// Updates [param slot] the way the script updates the body's members.
pub fn gate_step(slot: &mut GateSlot, id: i64, i: &GateIn, r: &GateRules) -> Option<f64> {
    let mut gate = i.min_dt;
    // Short-circuit as the script does: the still test (and its counters) only runs for a gated body.
    if gate > 0.0 && r.still_hz > 0.0 && still(slot, i, r) {
        gate = gate.max(1.0 / r.still_hz);
    }
    if r.enabled && gate > 0.0 {
        if slot.phase < 0.0 {
            slot.phase = ((id % 1000) as f64 * 0.618034) % 1.0 * gate;
        }
        if slot.frames < 0 {
            slot.frames = if r.every != 0 { id % r.every } else { 0 };
        }
        slot.owed += i.delta;
        slot.frames += 1;
        if slot.owed + slot.phase >= gate && slot.frames >= r.every {
            let step = slot.owed;
            slot.owed = 0.0;
            slot.phase = 0.0;
            slot.frames = 0;
            return Some(step);
        }
        None
    } else {
        let step = i.delta + slot.owed;
        slot.owed = 0.0;
        slot.phase = -1.0;
        slot.frames = -1;
        Some(step)
    }
}

/// Every body's gate counters, by instance id, kept until the caller forgets the body.
#[derive(Default)]
pub struct AnimGate {
    slots: HashMap<i64, GateSlot>,
    /// One answer per body of the last [method step]: the step, or NaN when the clip waits.
    pub steps: Vec<f64>,
}

impl AnimGate {
    /// One frame over [param ids] and [param inputs] (the same length).
    pub fn step(&mut self, ids: &[i64], inputs: &[GateIn], rules: &GateRules) {
        self.steps.clear();
        for (id, i) in ids.iter().zip(inputs) {
            let slot = self.slots.entry(*id).or_default();
            self.steps
                .push(gate_step(slot, *id, i, rules).unwrap_or(f64::NAN));
        }
    }

    /// The slot of body [param id], if it has one.
    pub fn slot(&self, id: i64) -> Option<&GateSlot> {
        self.slots.get(&id)
    }

    /// Starts body [param id] from [param slot] (the script's counters), replacing any slot it had.
    pub fn seed(&mut self, id: i64, slot: GateSlot) {
        self.slots.insert(id, slot);
    }

    /// Forgets body [param id].
    pub fn forget(&mut self, id: i64) {
        self.slots.remove(&id);
    }

    /// Forgets every body.
    pub fn clear(&mut self) {
        self.slots.clear();
        self.steps.clear();
    }
}

/// A body's clip steps this present ([method RestGate.step]).
pub const REST_STEPS: i64 = 1;
/// A body's present has more to do after its figure ([method RestGate.step]).
pub const REST_TAIL: i64 = 2;

/// The rest of a remote body's present: which bodies have any of it to do. A body wants its tail while the caller said
/// so ([method set]: a beacon, a bubble, a level crest, a respawn waited for, something broken) and while it is dead.
#[derive(Default)]
pub struct RestGate {
    wants: HashSet<i64>,
    /// `(index, REST_* flags, step)` of every body with work in the last [method step]; the step is 0 without
    /// [constant REST_STEPS].
    pub due: Vec<(usize, i64, f64)>,
}

impl RestGate {
    /// Whether body [param id] wants its tail while alive, kept until told otherwise.
    pub fn set(&mut self, id: i64, wants: bool) {
        if wants {
            self.wants.insert(id);
        } else {
            self.wants.remove(&id);
        }
    }

    /// One frame: steps [param gate] for every body and lists those with something to do.
    pub fn step(&mut self, gate: &mut AnimGate, ids: &[i64], inputs: &[GateIn], rules: &GateRules) {
        gate.step(ids, inputs, rules);
        self.due.clear();
        for (n, ((id, i), step)) in ids.iter().zip(inputs).zip(&gate.steps).enumerate() {
            let steps = !step.is_nan();
            let tail = !i.alive || self.wants.contains(id);
            if steps || tail {
                let flags = i64::from(steps) * REST_STEPS + i64::from(tail) * REST_TAIL;
                self.due.push((n, flags, if steps { *step } else { 0.0 }));
            }
        }
    }

    /// Forgets body [param id].
    pub fn forget(&mut self, id: i64) {
        self.wants.remove(&id);
    }

    /// Forgets every body.
    pub fn clear(&mut self) {
        self.wants.clear();
        self.due.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULES: GateRules = GateRules {
        enabled: true,
        every: 2,
        still_hz: 4.0,
        still_after: 0.5,
        still_speed2: 0.01,
    };

    fn moving(min_dt: f64, delta: f64) -> GateIn {
        GateIn {
            min_dt,
            key: [10.0, 0.0, 0.0, 0.0],
            seq: 0,
            windup: -1.0,
            velocity: [3.0, 0.0, 0.0],
            alive: true,
            delta,
        }
    }

    #[test]
    fn ungated_steps_every_present_with_what_was_owed() {
        let mut s = GateSlot {
            owed: 0.25,
            ..GateSlot::default()
        };
        assert_eq!(gate_step(&mut s, 7, &moving(0.0, 0.1), &RULES), Some(0.35));
        assert_eq!((s.owed, s.phase, s.frames), (0.0, -1.0, -1));
    }

    #[test]
    fn gated_waits_for_time_and_presents() {
        // id 1000: no head start (phase 0), frames start at 1000 % 2 = 0.
        let mut s = GateSlot::default();
        let i = moving(0.05, 0.02);
        assert_eq!(gate_step(&mut s, 1000, &i, &RULES), None);
        assert_eq!(gate_step(&mut s, 1000, &i, &RULES), None);
        let got = gate_step(&mut s, 1000, &i, &RULES).unwrap();
        assert!((got - 0.06).abs() < 1e-12);
        assert_eq!((s.owed, s.phase, s.frames), (0.0, 0.0, 0));
    }

    #[test]
    fn head_start_is_the_scripts() {
        let mut s = GateSlot::default();
        let _ = gate_step(&mut s, 1234, &moving(0.1, 0.01), &RULES);
        assert_eq!(s.phase, (234.0 * 0.618034f64) % 1.0 * 0.1);
        let parity = 1234 % 2;
        assert_eq!(s.frames, parity + 1);
    }

    #[test]
    fn standing_still_slows_the_clip() {
        let mut s = GateSlot::default();
        let mut i = moving(0.01, 0.1);
        i.velocity = [0.0; 3];
        // The first present sees a new key; the count then runs for still_after.
        for _ in 0..6 {
            let _ = gate_step(&mut s, 1000, &i, &RULES);
        }
        assert!(s.still_for >= RULES.still_after);
        // A shot restarts it.
        i.seq = 1;
        let _ = gate_step(&mut s, 1000, &i, &RULES);
        assert_eq!(s.still_for, 0.0);
    }

    #[test]
    fn ungated_body_skips_the_still_test() {
        let mut s = GateSlot::default();
        let _ = gate_step(&mut s, 1, &moving(0.0, 0.1), &RULES);
        assert!(s.still_key[0].is_nan());
        assert_eq!(s.still_seq, -1);
    }

    #[test]
    fn gate_keeps_slots_by_id_until_forgotten() {
        let mut g = AnimGate::default();
        let i = moving(0.05, 0.02);
        g.step(&[1000, 2000], &[i, i], &RULES);
        assert!(g.steps.iter().all(|s| s.is_nan()));
        assert_eq!(g.slot(1000).unwrap().frames, 1);
        g.forget(1000);
        assert!(g.slot(1000).is_none());
        assert!(g.slot(2000).is_some());
        g.clear();
        assert!(g.slot(2000).is_none());
    }

    #[test]
    fn rest_lists_only_bodies_with_work() {
        let (mut gate, mut rest) = (AnimGate::default(), RestGate::default());
        // Ungated: the clip steps every present.
        let near = moving(0.0, 0.01);
        // Gated far past this test: the clip waits.
        let far = moving(1000.0, 0.01);
        let dead = GateIn {
            alive: false,
            ..far
        };
        rest.set(1003, true);
        let ids = [1001, 1002, 1003, 1004];
        rest.step(&mut gate, &ids, &[near, far, far, dead], &RULES);
        assert_eq!(
            rest.due,
            vec![
                (0, REST_STEPS, 0.01),
                (2, REST_TAIL, 0.0),
                (3, REST_TAIL, 0.0)
            ]
        );
        rest.set(1003, false);
        rest.set(1001, true);
        rest.step(&mut gate, &ids, &[near, far, far, far], &RULES);
        assert_eq!(rest.due, vec![(0, REST_STEPS | REST_TAIL, 0.01)]);
        rest.forget(1001);
        rest.step(&mut gate, &ids, &[far; 4], &RULES);
        assert!(rest.due.is_empty());
    }
}
