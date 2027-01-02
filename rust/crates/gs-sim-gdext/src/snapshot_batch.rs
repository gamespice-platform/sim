//! `GSSimSnapshotBatch`: a whole snapshot's entities decoded and applied in one call, for the
//! remote entities whose per-entity work is data only (no change handlers, no predicted state).
//!
//! What `GSNetManager._apply_entity` does for such an entity, step for step: each behaviour's
//! state decoded by its codec, written to its properties and baseline, its `_net_state_applied`
//! hook called, the interpolated values handed to the track and to `GSSimInterpolator`. An
//! entity the batch does not hold, or anything it cannot do the script's way (a script-read
//! declaration, a truncated or mismatched body), is left to the script, with the reader back at
//! that entity's start and nothing of it applied: the script's errors and logs stay the script's.
//!
//! An entry is the identity it was registered from: once that identity is unregistered or any of
//! its behaviours freed (a game that drops an entity and registers a new one under the same net
//! id without `GSNetInterpolator.forget`), the entry is dropped at its next snapshot and the
//! entity left to the script, which reads the registry's identity and offers it to the batch again.
//!
//! With `set_skip_unchanged_hooks(true)` a behaviour's hook runs only when a value it decoded
//! differs from its baseline (type and value), as `GSNetBehaviour._finish_read` does with
//! `GSNetConfig.skip_unchanged_state_applied`; `last_changed` lists the entities that moved.
//!
//! With `set_apply_predicted(true)` it also holds the predicted entities offered to
//! `register_predicted`: the server's state read under the prediction and the prediction put back,
//! the server's values queued for the script's reconcile (`take_predicted`). `apply_tail` applies a
//! part's list of unchanged entities to every one held, of either kind.

use crate::any_dict;
use godot::classes::{Node3D, Object};
use godot::prelude::*;
use gs_sim_snapshot::net_core::read_tail;
use gs_sim_snapshot::{Decl, Decoded, Reader, Stop, Value, decode_state};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use crate::interp::GSSimInterpolator;
use crate::snapshot::{GSSimSnapshotCodec, to_variant};
use crate::state_mirror::StateMirror;

/// `Part::rules`: the client computes this value itself (`GSNetVar.client_predicts`).
const PREDICTS: u8 = 1;
/// `Part::rules`: sent at a rate of its own (`GSNetVar.max_rate > 0`), so absent is not "as before".
const RATED: u8 = 2;

/// One behaviour of a held entity.
struct Part {
    object: Gd<Object>,
    decls: Vec<Decl>,
    /// Property per declaration index.
    props: Vec<StringName>,
    /// Whether the declaration's value goes to the interpolator.
    interpolated: Vec<bool>,
    baseline: VarDictionary,
    read_now: VarDictionary,
    /// Whether `_net_state_applied` is overridden (the base one does nothing).
    hooked: bool,
    /// Whether the hook runs on every snapshot even when nothing it decoded changed.
    always: bool,
    /// Group bit (0..63) per declaration index; empty: the behaviour does not group its state.
    /// When set, the batch writes the mask of groups whose values changed to `_changed_groups`
    /// before the hook, as `GSNetBehaviour._apply_read` does.
    groups: Vec<u8>,
    /// Does the hook's work for a snapshot that moved the player and changed nothing else.
    mirror: RefCell<Option<Rc<StateMirror>>>,
    /// [`PREDICTS`] and [`RATED`] per declaration index; empty for a remote entity.
    rules: Vec<u8>,
}

impl Part {
    /// Calls `_net_state_applied` as `GSNetBehaviour._finish_read` does, or has the mirror do it.
    /// Returns whether it was the mirror.
    fn applied(
        &self,
        object: &mut Gd<Object>,
        rows: &[(usize, usize, Value)],
        changed_bits: u128,
        tick_v: &Variant,
        mirrors: bool,
    ) -> bool {
        let mirror = self.mirror.borrow().clone();
        if mirror.as_ref().is_some_and(|m| m.outgrown(changed_bits)) {
            *self.mirror.borrow_mut() = None;
        }
        mirrors && mirror.is_some_and(|m| m.run(object, rows, changed_bits, tick_v))
    }
}

struct Entry {
    /// Whether the client predicts it: its state goes to `take_predicted`, not the interpolator.
    predicted: bool,
    parts: Vec<Part>,
    /// The interpolator's script track for this entity (`push(tick, values)`); none when the
    /// interpolator keeps its samples natively only.
    track: Option<Gd<Object>>,
    /// The `GSNetIdentity` the behaviours were registered from (their `identity`), if they had one.
    identity: Option<Gd<Object>>,
}

impl Entry {
    /// What the server last sent for the interpolated properties.
    fn interpolated_baseline(&self) -> Vec<(StringName, Variant)> {
        let mut values: Vec<(StringName, Variant)> = Vec::new();
        for part in &self.parts {
            for (index, prop) in part.props.iter().enumerate() {
                if part.interpolated[index]
                    && let Some(v) = part.baseline.get(prop)
                {
                    match values.iter_mut().find(|(k, _)| k == prop) {
                        Some(slot) => slot.1 = v,
                        None => values.push((prop.clone(), v)),
                    }
                }
            }
        }
        values
    }

    /// Whether the entry still is the entity the registry holds under its net id: every
    /// behaviour alive and the identity alive and registered. The script reads the registry's
    /// identity each snapshot; a stale entry would decode into behaviours nobody draws.
    fn live(&self) -> bool {
        self.parts.iter().all(|p| p.object.is_instance_valid())
            && self.identity.as_ref().is_none_or(|identity| {
                identity.is_instance_valid()
                    && identity.get("_registered").booleanize()
                    && (!self.predicted || identity.get("predicted").booleanize())
            })
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimSnapshotBatch {
    entries: RefCell<HashMap<i64, Rc<Entry>>>,
    /// Decode scratch, all parts of the entity in turn: `(part, index, value)`.
    scratch: RefCell<Vec<(usize, usize, Value)>>,
    /// Skip a hook whose behaviour decoded no changed value (`set_skip_unchanged_hooks`).
    skip_unchanged: Cell<bool>,
    /// The entities of the last `apply` with at least one changed value, in wire order.
    changed: RefCell<Vec<i64>>,
    /// Hooks not called because nothing changed, since the batch was made.
    hooks_skipped: Cell<i64>,
    /// Whether the state mirrors are off (`set_state_mirrors`).
    mirrors_off: Cell<bool>,
    /// Hooks a state mirror did the work of, since the batch was made.
    hooks_mirrored: Cell<i64>,
    /// Whether held predicted entities are applied here (`set_apply_predicted`).
    apply_predicted: Cell<bool>,
    /// The predicted entities applied since `take_predicted`: net id, the server's values.
    predicted: RefCell<Vec<(i64, VarDictionary)>>,
}

/// The behaviours of a `register` (rows of 5 to 7) or a `register_predicted` (rows of 8).
fn read_parts(parts: &VarArray, predicted: bool) -> Option<Vec<Part>> {
    let mut held = Vec::with_capacity(parts.len());
    for row in parts.iter_shared() {
        let row = row.try_to_relaxed::<VarArray>().ok()?;
        let sized = if predicted {
            row.len() == 8
        } else {
            (5..=7).contains(&row.len())
        };
        if !sized {
            return None;
        }
        let object = row.at(0).try_to::<Gd<Object>>().ok()?;
        let decls = match row.at(1).try_to::<Gd<GSSimSnapshotCodec>>() {
            Ok(codec) => codec.bind().decls().to_vec(),
            Err(_) => Vec::new(),
        };
        let names = row.at(2).try_to_relaxed::<VarArray>().ok()?;
        let flags = row.at(3).try_to::<PackedByteArray>().ok()?;
        if names.len() != decls.len() || flags.len() != decls.len() {
            return None;
        }
        let groups = if row.len() >= 7 {
            row.at(6).try_to::<PackedByteArray>().ok()?.to_vec()
        } else {
            Vec::new()
        };
        if !groups.is_empty() && (groups.len() != decls.len() || groups.iter().any(|&g| g > 62)) {
            return None;
        }
        let rules = if predicted {
            row.at(7).try_to::<PackedByteArray>().ok()?.to_vec()
        } else {
            Vec::new()
        };
        if predicted && rules.len() != decls.len() {
            return None;
        }
        let baseline = object.get("_baseline").try_to::<VarDictionary>().ok()?;
        let read_now = object.get("_read_now").try_to::<VarDictionary>().ok()?;
        let hooked = row.at(4).try_to_relaxed::<bool>().unwrap_or(false)
            || crate::body_mirror::listens(&object);
        held.push(Part {
            object,
            decls,
            props: names
                .iter_shared()
                .map(|v| v.try_to_relaxed::<StringName>().unwrap_or_default())
                .collect(),
            interpolated: flags.as_slice().iter().map(|&b| b != 0).collect(),
            baseline,
            read_now,
            hooked,
            always: row.len() >= 6 && row.at(5).try_to_relaxed::<bool>().unwrap_or(false),
            groups,
            mirror: RefCell::new(None),
            rules,
        });
    }
    Some(held)
}

impl GSSimSnapshotBatch {
    fn hold(
        &self,
        net_id: i64,
        parts: Option<Vec<Part>>,
        track: Option<Gd<Object>>,
        predicted: bool,
    ) -> bool {
        let Some(parts) = parts else {
            return false;
        };
        let identity = parts
            .first()
            .and_then(|p| p.object.get("identity").try_to::<Gd<Object>>().ok());
        let entry = Rc::new(Entry {
            predicted,
            parts,
            track,
            identity,
        });
        self.entries.borrow_mut().insert(net_id, entry);
        true
    }

    /// The live entry of `net_id` this batch may apply now. One unregistered or freed since it was
    /// held is dropped: the script applies the registry's identity, and holds that one.
    fn entry(&self, net_id: i64) -> Option<Rc<Entry>> {
        let entry = self.entries.borrow().get(&net_id).map(Rc::clone)?;
        if !entry.live() {
            self.entries.borrow_mut().remove(&net_id);
            return None;
        }
        (!entry.predicted || self.apply_predicted.get()).then_some(entry)
    }

    /// `GSNetManager._apply_entity` for a predicted entity under `reconcile_once_per_frame`: per
    /// behaviour `read_state(..., rewind = true)`, or `apply_unchanged(tick, true)` with no `flat`
    /// rows, the server's whole state gathered, and the prediction put back into what the client
    /// predicts. The first `n` behaviours, `ends` where each one's rows of `flat` end.
    fn rewind(
        &self,
        net_id: i64,
        entry: &Entry,
        n: usize,
        flat: &[(usize, usize, Value)],
        ends: &[usize; 64],
        tick_v: &Variant,
    ) {
        let mut values = VarDictionary::new();
        let mut at = 0;
        for (p, part) in entry.parts.iter().take(n).enumerate() {
            let rows = &flat[at..ends[p]];
            at = ends[p];
            if !part.object.is_instance_valid() {
                continue;
            }
            let mut object = part.object.clone();
            let mut read_now = part.read_now.clone();
            let mut baseline = part.baseline.clone();
            let mut mine: Vec<(&StringName, Variant)> = Vec::new();
            for (prop, rule) in part.props.iter().zip(&part.rules) {
                if rule & PREDICTS != 0 {
                    mine.push((prop, object.get(prop)));
                }
            }
            read_now.clear();
            for (_, index, value) in rows {
                let variant = to_variant(value);
                let prop = &part.props[*index];
                object.set(prop, &variant);
                baseline.set(prop, &variant);
                read_now.set(prop, true);
            }
            object.set("_changed_groups", &(-1i64).to_variant());
            for (prop, rule) in part.props.iter().zip(&part.rules) {
                if rule & RATED == 0
                    && !read_now.contains_key(prop)
                    && let Some(v) = baseline.get(prop)
                {
                    object.set(prop, &v);
                }
            }
            object.set("_read_tick", tick_v);
            if part.hooked {
                crate::body_mirror::applied(&mut object, tick_v);
            }
            for (prop, rule) in part.props.iter().zip(&part.rules) {
                if (rule & RATED == 0 || read_now.contains_key(prop))
                    && let Some(v) = baseline.get(prop)
                {
                    values.set(prop, &v);
                }
            }
            for (prop, v) in &mine {
                object.set(*prop, v);
            }
        }
        self.predicted.borrow_mut().push((net_id, values));
    }

    /// `GSNetBehaviour.apply_unchanged(tick)` on every behaviour of a remote entity.
    fn still(&self, entry: &Entry, tick_v: &Variant) {
        for part in &entry.parts {
            if !part.object.is_instance_valid() {
                continue;
            }
            let mut object = part.object.clone();
            part.read_now.clone().clear();
            object.set("_read_tick", tick_v);
            if !part.groups.is_empty() {
                object.set("_changed_groups", &0i64.to_variant());
            }
            if !part.hooked {
                continue;
            }
            if self.skip_unchanged.get() && !part.always {
                self.hooks_skipped.set(self.hooks_skipped.get() + 1);
            } else if part.applied(&mut object, &[], 0, tick_v, !self.mirrors_off.get()) {
                self.hooks_mirrored.set(self.hooks_mirrored.get() + 1);
            } else {
                crate::body_mirror::applied(&mut object, tick_v);
            }
        }
    }
}

#[godot_api]
impl GSSimSnapshotBatch {
    /// Holds entity `net_id`: one `[behaviour, codec, props, interpolated, hooked, always]` array
    /// per behaviour in `parts` (`behaviour` a `GSNetBehaviour`; `codec` its `GSSimSnapshotCodec`, or
    /// null for one with no declarations; `props` an `Array` of property names by declaration
    /// index; `interpolated` a `PackedByteArray`, 1 for an interpolated declaration; `hooked`
    /// whether it overrides `_net_state_applied`; `always`, optional (false), whether its hook
    /// runs on unchanged snapshots too; `groups`, optional (empty), a `PackedByteArray` group bit
    /// per declaration index, for `_changed_groups`), and the entity's script track (null when
    /// `GSSimInterpolator` holds the samples alone). Returns
    /// false, holding nothing, if anything is not as described.
    #[func]
    pub(crate) fn register(&self, net_id: i64, parts: AnyArray, track: Option<Gd<Object>>) -> bool {
        crate::calls::hit("GSSimSnapshotBatch.register");
        let parts = any_dict::array(parts);
        self.hold(net_id, read_parts(&parts, false), track, false)
    }

    /// Holds entity `net_id` as one the client predicts: `register`'s row for each behaviour, all
    /// seven elements, then a `PackedByteArray` per declaration index, 1 where the client predicts
    /// the value (`GSNetVar.client_predicts`) plus 2 where it has a rate of its own. Only for
    /// behaviours whose values are read and written directly. Applied while `set_apply_predicted`
    /// is on. Returns false, holding nothing, if anything is not as described.
    #[func]
    pub(crate) fn register_predicted(&self, net_id: i64, parts: AnyArray) -> bool {
        crate::calls::hit("GSSimSnapshotBatch.register_predicted");
        let parts = any_dict::array(parts);
        self.hold(net_id, read_parts(&parts, true), None, true)
    }

    /// Off (the default): a held predicted entity is left to the script. On: it is applied here as
    /// `GSNetConfig.reconcile_once_per_frame` has the script do, its values left for
    /// `take_predicted`.
    #[func]
    pub(crate) fn set_apply_predicted(&self, on: bool) {
        crate::calls::hit("GSSimSnapshotBatch.set_apply_predicted");
        self.apply_predicted.set(on);
    }

    /// The predicted entities applied since the last call, in wire order: `[net id, values, ...]`,
    /// `values` the server's state by property, for the reconcile.
    #[func]
    pub(crate) fn take_predicted(&self) -> VarArray {
        crate::calls::hit("GSSimSnapshotBatch.take_predicted");
        let mut out = VarArray::new();
        for (net_id, values) in self.predicted.borrow_mut().drain(..) {
            out.push(&net_id.to_variant());
            out.push(&values.to_variant());
        }
        out
    }

    /// True: `register` takes a row's seventh element, the behaviour's state groups, and `apply`
    /// writes `_changed_groups` before its hook. Scripts test for this method.
    #[func]
    fn takes_state_groups(&self) -> bool {
        crate::calls::hit("GSSimSnapshotBatch.takes_state_groups");
        true
    }

    #[func]
    pub(crate) fn has(&self, net_id: i64) -> bool {
        crate::calls::hit("GSSimSnapshotBatch.has");
        self.entries.borrow().contains_key(&net_id)
    }

    #[func]
    pub(crate) fn forget(&self, net_id: i64) {
        crate::calls::hit("GSSimSnapshotBatch.forget");
        self.entries.borrow_mut().remove(&net_id);
    }

    #[func]
    pub(crate) fn clear(&self) {
        crate::calls::hit("GSSimSnapshotBatch.clear");
        self.entries.borrow_mut().clear();
    }

    #[func]
    pub(crate) fn size(&self) -> i64 {
        crate::calls::hit("GSSimSnapshotBatch.size");
        self.entries.borrow().len() as i64
    }

    /// Off (the default): every hooked behaviour's `_net_state_applied` runs on each snapshot.
    /// On: only one that decoded a value differing from its baseline, or registered `always`.
    #[func]
    pub(crate) fn set_skip_unchanged_hooks(&self, on: bool) {
        crate::calls::hit("GSSimSnapshotBatch.set_skip_unchanged_hooks");
        self.skip_unchanged.set(on);
    }

    /// The net ids of the last `apply` whose decoded values changed anything, in wire order.
    #[func]
    pub(crate) fn last_changed(&self) -> PackedInt64Array {
        crate::calls::hit("GSSimSnapshotBatch.last_changed");
        PackedInt64Array::from(self.changed.borrow().as_slice())
    }

    /// How many hook calls `set_skip_unchanged_hooks` has saved since the batch was made.
    #[func]
    pub(crate) fn hooks_skipped(&self) -> i64 {
        crate::calls::hit("GSSimSnapshotBatch.hooks_skipped");
        self.hooks_skipped.get()
    }

    /// Lets the batch do `behaviour`'s `_net_state_applied` itself on a snapshot that changed only its
    /// movement (see `state_mirror.rs`). `behaviour` is one of held entity `net_id`'s, with
    /// `GSFpsNetSync`'s properties; `state` its `GSFpsState`, `node` the body it places. `tick_prop`
    /// names the behaviour's property that takes the tick (empty: none), `guards` rows of
    /// `[object, property, wanted bool]` that all have to hold, or the hook runs. `timer_scale` is
    /// `GSFpsNetSync.timer_scale`. Kept until the entity is forgotten or registered again.
    /// Returns false, binding nothing, if the entity is not held or not as described.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn bind_state_mirror(
        &self,
        net_id: i64,
        behaviour: Gd<Object>,
        state: Gd<Object>,
        node: Gd<Node3D>,
        tick_prop: StringName,
        guards: AnyArray,
        timer_scale: f64,
    ) -> bool {
        crate::calls::hit("GSSimSnapshotBatch.bind_state_mirror");
        let guards = any_dict::array(guards);
        let entry = self.entries.borrow().get(&net_id).map(Rc::clone);
        let Some(entry) = entry else {
            return false;
        };
        let Some(part) = entry.parts.iter().find(|p| p.object == behaviour) else {
            return false;
        };
        let mirror = StateMirror::new(
            &behaviour,
            &part.props,
            state,
            node,
            tick_prop,
            &guards,
            timer_scale,
        );
        let bound = mirror.is_some();
        *part.mirror.borrow_mut() = mirror.map(Rc::new);
        bound
    }

    /// After [method bind_state_mirror]: declarations the hook only copies into another object, which
    /// the mirror then does too when they change. `rows` are `[property, object, target property,
    /// offset, as float]`: a whole number takes the offset, and is set as a float if asked. All are
    /// set, in order, when any changed. False, changing nothing, without a mirror, for a property
    /// not declared, or the second time for one mirror.
    #[func]
    pub(crate) fn bind_state_copies(
        &self,
        net_id: i64,
        behaviour: Gd<Object>,
        rows: AnyArray,
    ) -> bool {
        crate::calls::hit("GSSimSnapshotBatch.bind_state_copies");
        let rows = any_dict::array(rows);
        let entry = self.entries.borrow().get(&net_id).map(Rc::clone);
        entry
            .as_ref()
            .and_then(|e| e.parts.iter().find(|p| p.object == behaviour))
            .is_some_and(|part| {
                let mirror = part.mirror.borrow().clone();
                mirror.is_some_and(|m| m.set_copies(&part.props, &rows))
            })
    }

    /// Off: every hook runs, bound mirror or not. On is the default.
    #[func]
    pub(crate) fn set_state_mirrors(&self, on: bool) {
        crate::calls::hit("GSSimSnapshotBatch.set_state_mirrors");
        self.mirrors_off.set(!on);
    }

    /// How many hooks the state mirrors did the work of since the batch was made.
    #[func]
    pub(crate) fn hooks_mirrored(&self) -> i64 {
        crate::calls::hit("GSSimSnapshotBatch.hooks_mirrored");
        self.hooks_mirrored.get()
    }

    /// Applies up to `args[2]` entities from bit `args[0]` of `bytes` (ending at bit `args[1]`,
    /// negative: the buffer's end), at tick `args[4]`; each is a net id (`args[3]` bits), a behaviour count (6) and the
    /// behaviours' states. Stops before the first entity it cannot do. Returns
    /// `[bit position, entities left]`; the script applies the entity at that position, if any
    /// are left, and calls again. A third element, only there when not 0: how many predicted
    /// entities wait in `take_predicted`.
    #[func]
    pub(crate) fn apply(
        &self,
        bytes: PackedByteArray,
        args: PackedInt64Array,
        mut interp: Gd<GSSimInterpolator>,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimSnapshotBatch.apply");
        let &[bit_pos, end_bits, count, id_bits, tick] = args.as_slice() else {
            return PackedInt64Array::new();
        };
        let data = bytes.as_slice();
        let mut r = Reader::at(data, bit_pos, end_bits);
        let mut left = count;
        let mut decoded = Decoded::default();
        let mut flat = std::mem::take(&mut *self.scratch.borrow_mut());
        let tick_v = tick.to_variant();
        let skip_unchanged = self.skip_unchanged.get();
        let mut changed_ids = std::mem::take(&mut *self.changed.borrow_mut());
        changed_ids.clear();
        let mut skipped = 0i64;

        while left > 0 {
            let start = r.bit_pos;
            let net_id = r.read_bits(id_bits);
            let n = r.read_bits(6) as usize;
            let entry = match self.entry(net_id) {
                Some(e) if !r.exhausted && n <= e.parts.len() => e,
                _ => {
                    r.bit_pos = start;
                    break;
                }
            };

            flat.clear();
            let mut ends = [0usize; 64];
            let mut ok = true;
            for (p, part) in entry.parts.iter().take(n).enumerate() {
                let stop = decode_state(&part.decls, &mut r, -1, &mut decoded);
                if stop != Stop::Done || r.exhausted {
                    ok = false;
                    break;
                }
                flat.extend(decoded.entries.drain(..).map(|(i, v)| (p, i, v)));
                ends[p] = flat.len();
            }
            if !ok {
                r.bit_pos = start;
                break;
            }

            if entry.predicted {
                self.rewind(net_id, &entry, n, &flat, &ends, &tick_v);
                left -= 1;
                continue;
            }

            // The interpolated values in the script dictionary's order: parts, then declarations,
            // a name seen again keeping its first place and taking the later value.
            let mut values: Vec<(StringName, Variant)> = Vec::new();
            let mut at = 0;
            let mut entity_changed = false;
            for (p, part) in entry.parts.iter().take(n).enumerate() {
                if !part.object.is_instance_valid() {
                    at = ends[p];
                    continue;
                }
                let mut object = part.object.clone();
                let mut read_now = part.read_now.clone();
                let mut baseline = part.baseline.clone();
                read_now.clear();
                let mut part_changed = false;
                let mut changed_groups = 0i64;
                let mut changed_bits = 0u128;
                let rows = &flat[at..ends[p]];
                for (_, index, value) in rows {
                    let variant = to_variant(value);
                    let prop = &part.props[*index];
                    // What GSNetBehaviour._apply_read counts as a change: absent, another type, or unequal.
                    let differs = baseline
                        .get(prop)
                        .is_none_or(|old| old.get_type() != variant.get_type() || old != variant);
                    part_changed |= differs;
                    if differs && *index < 128 {
                        changed_bits |= 1 << *index;
                    }
                    if differs && let Some(&g) = part.groups.get(*index) {
                        changed_groups |= 1i64 << g;
                    }
                    #[cfg(feature = "vehicle")]
                    if !crate::gs_net::vehicle::write(&mut object, prop, &variant) {
                        object.set(prop, &variant);
                    }
                    #[cfg(not(feature = "vehicle"))]
                    object.set(prop, &variant);
                    baseline.set(prop, &variant);
                    read_now.set(prop, true);
                }
                at = ends[p];
                object.set("_read_tick", &tick_v);
                if !part.groups.is_empty() {
                    object.set("_changed_groups", &changed_groups.to_variant());
                }
                entity_changed |= part_changed;
                if part.hooked {
                    let mirrors = !self.mirrors_off.get();
                    if part.applied(&mut object, rows, changed_bits, &tick_v, mirrors) {
                        self.hooks_mirrored.set(self.hooks_mirrored.get() + 1);
                    } else if !skip_unchanged || part.always || part_changed {
                        crate::body_mirror::applied(&mut object, &tick_v);
                    } else {
                        skipped += 1;
                    }
                }
                for (index, prop) in part.props.iter().enumerate() {
                    if part.interpolated[index]
                        && let Some(v) = baseline.get(prop)
                    {
                        match values.iter_mut().find(|(k, _)| k == prop) {
                            Some(slot) => slot.1 = v,
                            None => values.push((prop.clone(), v)),
                        }
                    }
                }
            }
            if !values.is_empty() {
                if let Some(track) = &entry.track {
                    let held = interp.bind().held(net_id, tick, &values);
                    if let Some(held) = held {
                        let before = (tick - 1).to_variant();
                        track.clone().call("push", &[before, held.to_variant()]);
                    }
                    let mut dict = VarDictionary::new();
                    for (k, v) in &values {
                        dict.set(k, v);
                    }
                    track
                        .clone()
                        .call("push", &[tick_v.clone(), dict.to_variant()]);
                }
                interp.bind_mut().push_list(net_id, tick, values);
            }
            if entity_changed {
                changed_ids.push(net_id);
            }
            left -= 1;
        }

        *self.scratch.borrow_mut() = flat;
        *self.changed.borrow_mut() = changed_ids;
        self.hooks_skipped.set(self.hooks_skipped.get() + skipped);
        let mut out = PackedInt64Array::new();
        out.push(r.bit_pos);
        out.push(left);
        let waiting = self.predicted.borrow().len() as i64;
        if waiting > 0 {
            out.push(waiting);
        }
        out
    }

    /// `GSNetManager._apply_unchanged_tail` with `GSNetConfig.batch_unchanged`, for the entities
    /// held here: the list at bit `args[0]` of `bytes` (ending at bit `args[1]`) read whole, then
    /// each of them applied as an entity with an empty body at tick `args[3]`, a remote one's
    /// newest interpolator sample repeated. `args[2]` is the bits of an id, `args[4]` the list's
    /// mark, `args[5]` the most ids it may hold. Only where `interp` keeps the only samples.
    ///
    /// Returns `[bit position, ids listed, predicted entities waiting, then the ids not held]`.
    /// Empty, nothing applied, for a bad list. A held entity with no sample to repeat has its
    /// baseline pushed here.
    #[func]
    pub(crate) fn apply_tail(
        &self,
        bytes: PackedByteArray,
        args: PackedInt64Array,
        mut interp: Gd<GSSimInterpolator>,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimSnapshotBatch.apply_tail");
        let &[bit_pos, end_bits, id_bits, tick, mark, max_listed] = args.as_slice() else {
            return PackedInt64Array::new();
        };
        let mut r = Reader::at(bytes.as_slice(), bit_pos, end_bits);
        let max_listed = max_listed.max(0) as usize;
        let Some(ids) = read_tail(&mut r, mark, id_bits, max_listed) else {
            return PackedInt64Array::new();
        };
        let tick_v = tick.to_variant();
        let mut others = Vec::new();
        let mut repeat = Vec::new();
        for &net_id in &ids {
            match self.entry(net_id) {
                Some(entry) if entry.predicted => {
                    let n = entry.parts.len();
                    self.rewind(net_id, &entry, n, &[], &[0; 64], &tick_v);
                }
                Some(entry) => {
                    self.still(&entry, &tick_v);
                    repeat.push(net_id);
                }
                None => others.push(net_id),
            }
        }
        let missed = if repeat.is_empty() {
            PackedInt64Array::new()
        } else {
            interp
                .bind_mut()
                .push_repeat(PackedInt64Array::from(repeat.as_slice()), tick)
        };
        for &net_id in missed.as_slice() {
            if let Some(entry) = self.entry(net_id) {
                let values = entry.interpolated_baseline();
                if !values.is_empty() {
                    interp.bind_mut().push_list(net_id, tick, values);
                }
            }
        }
        let waiting = self.predicted.borrow().len() as i64;
        let mut out = vec![r.bit_pos, ids.len() as i64, waiting];
        out.extend(&others);
        PackedInt64Array::from(out.as_slice())
    }
}
