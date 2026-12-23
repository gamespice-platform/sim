//! `GSSimNetHistory`: gs-net's lag-compensation history (`GSNetHistory`) held natively. A tick is
//! recorded, and the world rewound and restored, in one call each. Rules in [`gs_sim_net_history`].

use godot::builtin::{AnyDictionary, VarDictionary, varray};
use godot::classes::Node3D;
use godot::prelude::*;
use gs_sim_math::{Quat, Vec3, basis_from_quat, rotation_quaternion};
use gs_sim_net_history::{History, Sample};

/// An entity standing in the past, and where it goes back to.
struct Held {
    id: i64,
    node: Gd<Node3D>,
    position: Vector3,
    rotation: Quat,
}

/// Every entity's recorded transforms, and the ones a rewind moved.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNetHistory {
    history: History<VarDictionary>,
    held: Vec<Held>,
}

fn vec3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

/// `node.global_basis.get_rotation_quaternion()`.
fn rotation_of(node: &Gd<Node3D>) -> Quat {
    rotation_quaternion(&node.get_global_basis().rows.map(vec3))
}

fn in_world(node: &Gd<Node3D>) -> bool {
    node.is_instance_valid() && node.is_inside_tree()
}

/// Two setters, as the script does: each goes through the parent's transform on its own.
fn place(node: &mut Gd<Node3D>, position: Vector3, rotation: Quat) {
    node.set_global_position(position);
    let rows = basis_from_quat(rotation).map(|r| Vector3::new(r.x, r.y, r.z));
    node.set_global_basis(Basis::from_rows(rows[0], rows[1], rows[2]));
}

#[godot_api]
impl GSSimNetHistory {
    /// Records tick [param tick] for entities [param ids] off their [param nodes]' global transforms, row for row.
    /// A node outside the tree is skipped. A new entity keeps [param capacity] samples. False when the rows differ in length.
    #[func]
    fn record(
        &mut self,
        tick: i64,
        ids: PackedInt64Array,
        nodes: Array<Gd<Node3D>>,
        capacity: i64,
    ) -> bool {
        crate::calls::hit("GSSimNetHistory.record");
        if ids.len() != nodes.len() {
            return false;
        }
        for (id, node) in ids.as_slice().iter().zip(nodes.iter_shared()) {
            if !in_world(&node) {
                continue;
            }
            let sample = Sample {
                tick,
                position: vec3(node.get_global_position()),
                rotation: rotation_of(&node),
                extra: None,
            };
            self.history.record(*id, sample, capacity.max(0) as usize);
        }
        true
    }

    /// Records one entity by value: one whose position the script decides, or that adds [param extra] state.
    #[func]
    fn record_row(
        &mut self,
        tick: i64,
        id: i64,
        position: Vector3,
        rotation: Quaternion,
        extra: AnyDictionary,
        capacity: i64,
    ) {
        crate::calls::hit("GSSimNetHistory.record_row");
        let sample = Sample {
            tick,
            position: vec3(position),
            rotation: [rotation.x, rotation.y, rotation.z, rotation.w],
            extra: (!extra.is_empty()).then(|| crate::any_dict::read(extra)),
        };
        self.history.record(id, sample, capacity.max(0) as usize);
    }

    /// Entity [param id] at fractional [param tick] as [code][tick, position, rotation, extra][/code]; empty when it was
    /// never recorded.
    #[func]
    fn sample_at(&self, id: i64, tick: f64) -> VarArray {
        crate::calls::hit("GSSimNetHistory.sample_at");
        let Some(s) = self.history.sample_at(id, tick) else {
            return VarArray::new();
        };
        let [x, y, z, w] = s.rotation;
        varray![
            s.tick,
            Vector3::new(s.position.x, s.position.y, s.position.z),
            Quaternion::new(x, y, z, w),
            &s.extra.unwrap_or_default(),
        ]
    }

    /// Where entity [param id] was at fractional [param tick]; null when it was never recorded.
    #[func]
    fn position_at(&self, id: i64, tick: f64) -> Variant {
        crate::calls::hit("GSSimNetHistory.position_at");
        match self.history.sample_at(id, tick) {
            Some(s) => Vector3::new(s.position.x, s.position.y, s.position.z).to_variant(),
            None => Variant::nil(),
        }
    }

    /// Moves [param nodes] to where entities [param ids] were at [param tick], keeping where they stood for
    /// [method restore]. Returns how many moved; -1 when the rows differ in length or a rewind is still held.
    #[func(gd_self)]
    fn rewind(
        mut this: Gd<Self>,
        ids: PackedInt64Array,
        nodes: Array<Gd<Node3D>>,
        tick: f64,
    ) -> i64 {
        crate::calls::hit("GSSimNetHistory.rewind");
        if ids.len() != nodes.len() || !this.bind().held.is_empty() {
            return -1;
        }
        let mut moved = 0;
        for (id, mut node) in ids.as_slice().iter().zip(nodes.iter_shared()) {
            if !in_world(&node) {
                continue;
            }
            // Bound per step only: moving a node runs its transform notifications, which may ask this history.
            let Some(s) = this.bind().history.sample_at(*id, tick) else {
                continue;
            };
            let held = Held {
                id: *id,
                position: node.get_global_position(),
                rotation: rotation_of(&node),
                node: node.clone(),
            };
            this.bind_mut().held.push(held);
            let p = s.position;
            place(&mut node, Vector3::new(p.x, p.y, p.z), s.rotation);
            moved += 1;
        }
        moved
    }

    /// Puts every entity [method rewind] moved back, except one taken out of the tree since. Returns how many were held.
    #[func(gd_self)]
    fn restore(mut this: Gd<Self>) -> i64 {
        crate::calls::hit("GSSimNetHistory.restore");
        let held = std::mem::take(&mut this.bind_mut().held);
        let count = held.len() as i64;
        for mut h in held {
            if in_world(&h.node) {
                place(&mut h.node, h.position, h.rotation);
            }
        }
        count
    }

    /// How many entities stand in the past.
    #[func]
    fn rewound(&self) -> i64 {
        crate::calls::hit("GSSimNetHistory.rewound");
        self.held.len() as i64
    }

    /// Drops entity [param id]: its samples, and its place in a rewind (it stays where it stands).
    #[func]
    fn forget(&mut self, id: i64) {
        crate::calls::hit("GSSimNetHistory.forget");
        self.history.forget(id);
        self.held.retain(|h| h.id != id);
    }

    /// Drops every sample.
    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimNetHistory.clear");
        self.history.clear();
    }

    /// How many entities are recorded.
    #[func]
    fn track_count(&self) -> i64 {
        crate::calls::hit("GSSimNetHistory.track_count");
        self.history.tracks() as i64
    }

    /// How many samples are held over every entity.
    #[func]
    fn sample_count(&self) -> i64 {
        crate::calls::hit("GSSimNetHistory.sample_count");
        self.history.samples() as i64
    }
}
