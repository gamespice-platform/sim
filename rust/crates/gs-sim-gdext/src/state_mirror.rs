//! A remote player's `_net_state_applied` done natively by [`crate::snapshot_batch`], for a carrier
//! laid out as gs-player-controller's `GSFpsNetSync` (`net_position`, `net_velocity`, `net_yaw`,
//! `net_pitch`, `net_flags`, `net_crouch`, optional `net_timers2` and `net_exact`).
//!
//! Most snapshots of a remote player change nothing but its movement, and the hook then does
//! `GSFpsNetSync.push_core`, the pitch and crouch, and the body node's position. The mirror does
//! exactly that when every changed declaration is one of the six movement ones and every guard
//! holds; any other snapshot is the hook's, which stays the specification. Declarations the hook
//! only copies into another object ([`Copy`]) may change too, once [`StateMirror::set_copies`] names them.

use std::cell::OnceCell;

use godot::classes::{Node3D, Object};
use godot::prelude::*;
use gs_sim_motor::net_pack::unpack;
use gs_sim_snapshot::Value;

/// `GSFpsStateColumns` offsets the packer leaves to its caller.
const CROUCH_FRACTION: usize = 30;
const CROUCH_HELD: usize = 31;

/// The movement declarations, in [`StateMirror::plain`] order.
const PLAIN: [&str; 6] = [
    "net_position",
    "net_velocity",
    "net_yaw",
    "net_pitch",
    "net_flags",
    "net_crouch",
];

/// A decoded value by declaration index.
pub(crate) type Row = (usize, usize, Value);

/// One declaration the hook copies as it is: `[property, object, target, offset, as float]`.
struct Copy {
    property: StringName,
    object: Gd<Object>,
    target: StringName,
    /// Added to a whole number.
    offset: i64,
    /// A whole number set as a float.
    float: bool,
}

#[derive(Default)]
struct Copies {
    rows: Vec<Copy>,
    /// Bit per declaration index of `rows`.
    bits: u128,
}

pub(crate) struct StateMirror {
    state: Gd<Object>,
    node: Gd<Node3D>,
    /// Declaration index and property of each of [`PLAIN`].
    plain: [(usize, StringName); 6],
    /// Bit per declaration index of [`PLAIN`].
    plain_bits: u128,
    /// The bit of `net_exact`, 0 when not declared.
    exact_bit: u128,
    timers2: Option<StringName>,
    /// The behaviour's property that takes the snapshot's tick; empty for none.
    tick_prop: StringName,
    /// `[object, property, wanted]`: any that differs sends the snapshot to the hook.
    guards: Vec<(Gd<Object>, StringName, bool)>,
    timer_scale: f64,
    copies: OnceCell<Copies>,
}

impl StateMirror {
    /// Null when the carrier or the state is not laid out as described.
    pub(crate) fn new(
        behaviour: &Gd<Object>,
        props: &[StringName],
        state: Gd<Object>,
        node: Gd<Node3D>,
        tick_prop: StringName,
        guard_rows: &VarArray,
        timer_scale: f64,
    ) -> Option<Self> {
        if props.len() > 128 || !timer_scale.is_finite() || timer_scale <= 0.0 {
            return None;
        }
        let index = |name: &str| {
            let name = StringName::from(name);
            props.iter().position(|p| *p == name)
        };
        let mut plain: [(usize, StringName); 6] = Default::default();
        let mut plain_bits = 0u128;
        for (slot, name) in plain.iter_mut().zip(PLAIN) {
            let i = index(name)?;
            *slot = (i, StringName::from(name));
            plain_bits |= 1 << i;
        }
        let exact_bit = match index("net_exact") {
            Some(i) => {
                let exact = behaviour.get("net_exact").try_to::<PackedFloat32Array>();
                if !exact.is_ok_and(|e| e.is_empty()) {
                    return None;
                }
                1u128 << i
            }
            None => 0,
        };
        let cols = state.get("_f").try_to::<PackedFloat64Array>().ok()?;
        if cols.len() <= CROUCH_HELD {
            return None;
        }
        let mut guards = Vec::with_capacity(guard_rows.len());
        for row in guard_rows.iter_shared() {
            let row = row.try_to::<VarArray>().ok()?;
            if row.len() != 3 {
                return None;
            }
            guards.push((
                row.at(0).try_to::<Gd<Object>>().ok()?,
                row.at(1).try_to_relaxed::<StringName>().ok()?,
                row.at(2).try_to::<bool>().ok()?,
            ));
        }
        Some(Self {
            state,
            node,
            plain,
            plain_bits,
            exact_bit,
            timers2: index("net_timers2").map(|i| props[i].clone()),
            tick_prop,
            guards,
            timer_scale,
            copies: OnceCell::new(),
        })
    }

    /// Takes the declarations copied besides the movement, of a carrier declaring `props`. False,
    /// changing nothing, for a row not as [`Copy`] or a second call.
    pub(crate) fn set_copies(&self, props: &[StringName], rows: &VarArray) -> bool {
        let mut copies = Copies::default();
        for row in rows.iter_shared() {
            let Some((index, copy)) = copy_of(props, &row) else {
                return false;
            };
            copies.bits |= 1 << index;
            copies.rows.push(copy);
        }
        self.copies.set(copies).is_ok()
    }

    /// Whether the carrier got an exact record, which a remote copy never does: the mirror no
    /// longer fits it.
    pub(crate) fn outgrown(&self, changed: u128) -> bool {
        changed & self.exact_bit != 0
    }

    /// Does the hook's work for a snapshot that changed `changed` (a bit per declaration index),
    /// `rows` being what it decoded for this behaviour. False, with nothing written, when the hook has to run.
    pub(crate) fn run(
        &self,
        behaviour: &mut Gd<Object>,
        rows: &[Row],
        changed: u128,
        tick: &Variant,
    ) -> bool {
        let copies = self.copies.get();
        let copied = copies.map_or(0, |c| c.bits);
        if changed == 0 || changed & !(self.plain_bits | copied) != 0 {
            return false;
        }
        if !self.node.is_instance_valid() || !self.state.is_instance_valid() {
            return false;
        }
        let guarded = self.guards.iter().all(|(object, prop, wanted)| {
            object.is_instance_valid()
                && object
                    .get(prop)
                    .try_to::<bool>()
                    .is_ok_and(|v| v == *wanted)
        });
        if !guarded {
            return false;
        }
        let copies = copies.filter(|c| changed & c.bits != 0);
        if copies.is_some_and(|c| c.rows.iter().any(|r| !r.object.is_instance_valid())) {
            return false;
        }
        let moved = if changed & self.plain_bits != 0 {
            self.write(behaviour, rows, tick)
        } else {
            self.stay(behaviour, tick)
        };
        if moved.is_none() {
            return false;
        }
        // Every row, not the changed ones: what the hook does.
        for row in copies.iter().flat_map(|c| &c.rows) {
            row.run(behaviour);
        }
        true
    }

    /// Nothing moved: the tick, and the body where the state already is.
    fn stay(&self, behaviour: &mut Gd<Object>, tick: &Variant) -> Option<()> {
        let position: Vector3 = crate::fps_state::get(&self.state, "position")
            .try_to()
            .ok()?;
        if !self.tick_prop.is_empty() {
            behaviour.set(&self.tick_prop, tick);
        }
        self.node.clone().set_global_position(position);
        Some(())
    }

    fn write(&self, behaviour: &mut Gd<Object>, rows: &[Row], tick: &Variant) -> Option<()> {
        let position = self.vec3(behaviour, rows, 0)?;
        let velocity = self.vec3(behaviour, rows, 1)?;
        let yaw = self.float(behaviour, rows, 2)?;
        let pitch = self.float(behaviour, rows, 3)?;
        let flags = match self.decoded(rows, 4) {
            Some(Value::Int(v)) => *v,
            _ => behaviour.get(&self.plain[4].1).try_to().ok()?,
        };
        let crouch = self.float(behaviour, rows, 5)?;
        let timers2: Option<i64> = match &self.timers2 {
            Some(prop) => Some(behaviour.get(prop).try_to().ok()?),
            None => None,
        };
        let mut state = self.state.clone();
        let mut cols = state.get("_f").try_to::<PackedFloat64Array>().ok()?;
        if cols.len() <= CROUCH_HELD {
            return None;
        }
        let slice = cols.as_mut_slice();
        let held = unpack(
            slice,
            position,
            velocity,
            yaw,
            flags,
            timers2.filter(|&code| code >= 0),
            self.timer_scale,
        );
        slice[CROUCH_FRACTION] = crouch;
        slice[CROUCH_HELD] = if held { 1.0 } else { 0.0 };

        if !self.tick_prop.is_empty() {
            behaviour.set(&self.tick_prop, tick);
        }
        state.set("_f", &cols.to_variant());
        state.set("batch_dirty", &true.to_variant());
        state.set("pitch", &pitch.to_variant());
        let [x, y, z] = position;
        self.node.clone().set_global_position(Vector3::new(x, y, z));
        Some(())
    }

    /// This snapshot's value of plain declaration `slot`; none when it did not carry it.
    fn decoded<'a>(&self, rows: &'a [Row], slot: usize) -> Option<&'a Value> {
        let index = self.plain[slot].0;
        rows.iter().find(|r| r.1 == index).map(|r| &r.2)
    }

    fn vec3(&self, behaviour: &Gd<Object>, rows: &[Row], slot: usize) -> Option<[f32; 3]> {
        if let Some(Value::Vec3(v)) = self.decoded(rows, slot) {
            return Some(*v);
        }
        let v: Vector3 = behaviour.get(&self.plain[slot].1).try_to().ok()?;
        Some([v.x, v.y, v.z])
    }

    fn float(&self, behaviour: &Gd<Object>, rows: &[Row], slot: usize) -> Option<f64> {
        match self.decoded(rows, slot) {
            Some(Value::Float(v)) => Some(*v),
            _ => behaviour.get(&self.plain[slot].1).try_to().ok(),
        }
    }
}

/// A row of [`StateMirror::set_copies`] and its property's declaration index.
fn copy_of(props: &[StringName], row: &Variant) -> Option<(usize, Copy)> {
    let row = row.try_to::<VarArray>().ok()?;
    if row.len() != 5 {
        return None;
    }
    let property = row.at(0).try_to_relaxed::<StringName>().ok()?;
    let index = props.iter().position(|p| *p == property)?;
    Some((
        index,
        Copy {
            property,
            object: row.at(1).try_to().ok()?,
            target: row.at(2).try_to_relaxed().ok()?,
            offset: row.at(3).try_to().ok()?,
            float: row.at(4).try_to().ok()?,
        },
    ))
}

impl Copy {
    fn run(&self, behaviour: &Gd<Object>) {
        let value = behaviour.get(&self.property);
        let value = match value.try_to::<i64>() {
            Ok(v) if self.float => ((v + self.offset) as f64).to_variant(),
            Ok(v) if self.offset != 0 => (v + self.offset).to_variant(),
            _ => value,
        };
        self.object.clone().set(&self.target, &value);
    }
}
