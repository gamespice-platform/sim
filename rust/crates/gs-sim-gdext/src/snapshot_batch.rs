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

use godot::classes::{Node3D, Object};
use godot::prelude::*;
use gs_sim_snapshot::{Decl, Decoded, Reader, Stop, Value, decode_state};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use crate::interp::GSSimInterpolator;
use crate::snapshot::{GSSimSnapshotCodec, to_variant};
use crate::state_mirror::StateMirror;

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
}

struct Entry {
    parts: Vec<Part>,
    /// The interpolator's script track for this entity (`push(tick, values)`); none when the
    /// interpolator keeps its samples natively only.
    track: Option<Gd<Object>>,
    /// The `GSNetIdentity` the behaviours were registered from (their `identity`), if they had one.
    identity: Option<Gd<Object>>,
}

impl Entry {
    /// Whether the entry still is the entity the registry holds under its net id: every
    /// behaviour alive and the identity alive and registered. The script reads the registry's
    /// identity each snapshot; a stale entry would decode into behaviours nobody draws.
    fn live(&self) -> bool {
        self.parts.iter().all(|p| p.object.is_instance_valid())
            && self.identity.as_ref().is_none_or(|identity| {
                identity.is_instance_valid() && identity.get("_registered").booleanize()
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
    fn register(&self, net_id: i64, parts: VarArray, track: Option<Gd<Object>>) -> bool {
        crate::calls::hit("GSSimSnapshotBatch.register");
        let mut held = Vec::with_capacity(parts.len());
        for row in parts.iter_shared() {
            let Ok(row) = row.try_to::<VarArray>() else {
                return false;
            };
            if !(5..=7).contains(&row.len()) {
                return false;
            }
            let Ok(object) = row.at(0).try_to::<Gd<Object>>() else {
                return false;
            };
            let decls = match row.at(1).try_to::<Gd<GSSimSnapshotCodec>>() {
                Ok(codec) => codec.bind().decls().to_vec(),
                Err(_) => Vec::new(),
            };
            let (Ok(names), Ok(flags)) = (
                row.at(2).try_to::<VarArray>(),
                row.at(3).try_to::<PackedByteArray>(),
            ) else {
                return false;
            };
            if names.len() != decls.len() || flags.len() != decls.len() {
                return false;
            }
            let groups: Vec<u8> = if row.len() == 7 {
                let Ok(groups) = row.at(6).try_to::<PackedByteArray>() else {
                    return false;
                };
                if !groups.is_empty()
                    && (groups.len() != decls.len() || groups.as_slice().iter().any(|&g| g > 62))
                {
                    return false;
                }
                groups.to_vec()
            } else {
                Vec::new()
            };
            let (Ok(baseline), Ok(read_now)) = (
                object.get("_baseline").try_to::<VarDictionary>(),
                object.get("_read_now").try_to::<VarDictionary>(),
            ) else {
                return false;
            };
            held.push(Part {
                object,
                decls,
                props: names
                    .iter_shared()
                    .map(|v| v.try_to::<StringName>().unwrap_or_default())
                    .collect(),
                interpolated: flags.as_slice().iter().map(|&b| b != 0).collect(),
                baseline,
                read_now,
                hooked: row.at(4).try_to::<bool>().unwrap_or(false),
                always: row.len() >= 6 && row.at(5).try_to::<bool>().unwrap_or(false),
                groups,
                mirror: RefCell::new(None),
            });
        }
        let identity = held
            .first()
            .and_then(|p| p.object.get("identity").try_to::<Gd<Object>>().ok());
        self.entries.borrow_mut().insert(
            net_id,
            Rc::new(Entry {
                parts: held,
                track,
                identity,
            }),
        );
        true
    }

    /// True: `register` takes a row's seventh element, the behaviour's state groups, and `apply`
    /// writes `_changed_groups` before its hook. Scripts test for this method.
    #[func]
    fn takes_state_groups(&self) -> bool {
        crate::calls::hit("GSSimSnapshotBatch.takes_state_groups");
        true
    }

    #[func]
    fn has(&self, net_id: i64) -> bool {
        crate::calls::hit("GSSimSnapshotBatch.has");
        self.entries.borrow().contains_key(&net_id)
    }

    #[func]
    fn forget(&self, net_id: i64) {
        crate::calls::hit("GSSimSnapshotBatch.forget");
        self.entries.borrow_mut().remove(&net_id);
    }

    #[func]
    fn clear(&self) {
        crate::calls::hit("GSSimSnapshotBatch.clear");
        self.entries.borrow_mut().clear();
    }

    #[func]
    fn size(&self) -> i64 {
        crate::calls::hit("GSSimSnapshotBatch.size");
        self.entries.borrow().len() as i64
    }

    /// Off (the default): every hooked behaviour's `_net_state_applied` runs on each snapshot.
    /// On: only one that decoded a value differing from its baseline, or registered `always`.
    #[func]
    fn set_skip_unchanged_hooks(&self, on: bool) {
        crate::calls::hit("GSSimSnapshotBatch.set_skip_unchanged_hooks");
        self.skip_unchanged.set(on);
    }

    /// The net ids of the last `apply` whose decoded values changed anything, in wire order.
    #[func]
    fn last_changed(&self) -> PackedInt64Array {
        crate::calls::hit("GSSimSnapshotBatch.last_changed");
        PackedInt64Array::from(self.changed.borrow().as_slice())
    }

    /// How many hook calls `set_skip_unchanged_hooks` has saved since the batch was made.
    #[func]
    fn hooks_skipped(&self) -> i64 {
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
    fn bind_state_mirror(
        &self,
        net_id: i64,
        behaviour: Gd<Object>,
        state: Gd<Object>,
        node: Gd<Node3D>,
        tick_prop: StringName,
        guards: VarArray,
        timer_scale: f64,
    ) -> bool {
        crate::calls::hit("GSSimSnapshotBatch.bind_state_mirror");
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
    fn bind_state_copies(&self, net_id: i64, behaviour: Gd<Object>, rows: VarArray) -> bool {
        crate::calls::hit("GSSimSnapshotBatch.bind_state_copies");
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
    fn set_state_mirrors(&self, on: bool) {
        crate::calls::hit("GSSimSnapshotBatch.set_state_mirrors");
        self.mirrors_off.set(!on);
    }

    /// How many hooks the state mirrors did the work of since the batch was made.
    #[func]
    fn hooks_mirrored(&self) -> i64 {
        crate::calls::hit("GSSimSnapshotBatch.hooks_mirrored");
        self.hooks_mirrored.get()
    }

    /// Applies up to `args[2]` entities from bit `args[0]` of `bytes` (ending at bit `args[1]`,
    /// negative: the buffer's end), at tick `args[4]`; each is a net id (`args[3]` bits), a behaviour count (6) and the
    /// behaviours' states. Stops before the first entity it cannot do. Returns
    /// `[bit position, entities left]`; the script applies the entity at that position, if any
    /// are left, and calls again.
    #[func]
    fn apply(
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
            let entry = match self.entries.borrow().get(&net_id) {
                Some(e) if !r.exhausted && n <= e.parts.len() => Rc::clone(e),
                _ => {
                    r.bit_pos = start;
                    break;
                }
            };
            if !entry.live() {
                // Unregistered or freed since it was held: the script applies the registry's
                // identity, and holds that one.
                self.entries.borrow_mut().remove(&net_id);
                r.bit_pos = start;
                break;
            }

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
                    let mirror = part.mirror.borrow().clone();
                    if mirror.as_ref().is_some_and(|m| m.outgrown(changed_bits)) {
                        *part.mirror.borrow_mut() = None;
                    }
                    if !self.mirrors_off.get()
                        && mirror.is_some_and(|m| m.run(&mut object, rows, changed_bits, &tick_v))
                    {
                        self.hooks_mirrored.set(self.hooks_mirrored.get() + 1);
                    } else if !skip_unchanged || part.always || part_changed {
                        object.call("_net_state_applied", std::slice::from_ref(&tick_v));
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
        out
    }
}
