//! `GSSimNetHistory`: gs-net's lag-compensation history (`GSNetHistory`) held natively. A tick is
//! recorded, and the world rewound and restored, in one call each. Rules in [`gs_sim_net_history`].

use godot::builtin::{AnyDictionary, VarDictionary, varray};
use godot::classes::{Node, Node2D, Node3D};
use godot::prelude::*;
use gs_sim_math::{Quat, Vec3, basis_from_quat, rotation_quaternion};
use gs_sim_net_history::{History, Sample};

/// An entity standing in the past, and where it goes back to.
struct Held {
    id: i64,
    body: Body,
    position: Vector3,
    rotation: Quat,
}

/// What an entity is placed by.
#[derive(Clone)]
pub(crate) enum Body {
    Solid(Gd<Node3D>),
    Flat(Gd<Node2D>),
    /// No transform of its own: recorded, never moved.
    Plain(Gd<Node>),
}

impl Body {
    /// [param entity] as something in the scene tree, or `None`.
    pub(crate) fn of(entity: Gd<Object>) -> Option<Self> {
        let node = entity.try_cast::<Node>().ok()?;
        if !node.is_inside_tree() {
            return None;
        }
        Some(match node.try_cast::<Node3D>() {
            Ok(solid) => Self::Solid(solid),
            Err(node) => match node.try_cast::<Node2D>() {
                Ok(flat) => Self::Flat(flat),
                Err(node) => Self::Plain(node),
            },
        })
    }

    fn in_world(&self) -> bool {
        match self {
            Self::Solid(n) => n.is_instance_valid() && n.is_inside_tree(),
            Self::Flat(n) => n.is_instance_valid() && n.is_inside_tree(),
            Self::Plain(n) => n.is_instance_valid() && n.is_inside_tree(),
        }
    }

    pub(crate) fn position(&self) -> Vector3 {
        match self {
            Self::Solid(n) => n.get_global_position(),
            Self::Flat(n) => {
                let at = n.get_global_position();
                Vector3::new(at.x, at.y, 0.0)
            }
            Self::Plain(_) => Vector3::ZERO,
        }
    }

    pub(crate) fn rotation(&self) -> Quat {
        match self {
            Self::Solid(n) => rotation_of(n),
            _ => [0.0, 0.0, 0.0, 1.0],
        }
    }

    /// Two setters for a 3D node, as a script would: each goes through the parent's transform on its own.
    fn place(&mut self, position: Vector3, rotation: Quat) {
        match self {
            Self::Solid(n) => {
                n.set_global_position(position);
                let rows = basis_from_quat(rotation).map(|r| Vector3::new(r.x, r.y, r.z));
                n.set_global_basis(Basis::from_rows(rows[0], rows[1], rows[2]));
            }
            Self::Flat(n) => n.set_global_position(Vector2::new(position.x, position.y)),
            Self::Plain(_) => {}
        }
    }
}

/// Every entity's recorded transforms, and the ones a rewind moved.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNetHistory {
    pub(crate) history: History<VarDictionary>,
    held: Vec<Held>,
}

pub(crate) fn vec3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

/// `node.global_basis.get_rotation_quaternion()`.
fn rotation_of(node: &Gd<Node3D>) -> Quat {
    rotation_quaternion(&node.get_global_basis().rows.map(vec3))
}

fn in_world(node: &Gd<Node3D>) -> bool {
    node.is_instance_valid() && node.is_inside_tree()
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

    /// `sample_at` as a `kind.new(tick, position, rotation, extra)`; null when there is none.
    #[func]
    pub(crate) fn sample(&self, mut kind: Gd<Object>, id: i64, tick: f64) -> Variant {
        crate::calls::hit("GSSimNetHistory.sample");
        let row = self.sample_at(id, tick);
        if row.is_empty() {
            return Variant::nil();
        }
        kind.call("new", &[row.at(0), row.at(1), row.at(2), row.at(3)])
    }

    /// Where entity [param id] was at fractional [param tick]; null when it was never recorded.
    #[func]
    pub(crate) fn position_at(&self, id: i64, tick: f64) -> Variant {
        crate::calls::hit("GSSimNetHistory.position_at");
        match self.history.sample_at(id, tick) {
            Some(s) => Vector3::new(s.position.x, s.position.y, s.position.z).to_variant(),
            None => Variant::nil(),
        }
    }

    /// Moves [param nodes] to where entities [param ids] were at [param tick], keeping where they stood for
    /// [method restore]. Returns how many moved; -1 when the rows differ in length or a rewind is still held.
    #[func(gd_self)]
    fn rewind(this: Gd<Self>, ids: PackedInt64Array, nodes: Array<Gd<Node3D>>, tick: f64) -> i64 {
        crate::calls::hit("GSSimNetHistory.rewind");
        if ids.len() != nodes.len() || !this.bind().held.is_empty() {
            return -1;
        }
        let rows = ids.as_slice().iter().copied().zip(nodes.iter_shared());
        rewind_rows(this, rows.map(|(id, node)| (id, Body::Solid(node))), tick)
    }

    /// Puts every entity [method rewind] moved back, except one taken out of the tree since. Returns how many were held.
    #[func(gd_self)]
    pub(crate) fn restore(mut this: Gd<Self>) -> i64 {
        crate::calls::hit("GSSimNetHistory.restore");
        let held = std::mem::take(&mut this.bind_mut().held);
        let count = held.len() as i64;
        for mut h in held {
            if h.body.in_world() {
                h.body.place(h.position, h.rotation);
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
    pub(crate) fn forget(&mut self, id: i64) {
        crate::calls::hit("GSSimNetHistory.forget");
        self.history.forget(id);
        self.held.retain(|h| h.id != id);
    }

    /// Drops every sample.
    #[func]
    pub(crate) fn clear(&mut self) {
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

impl GSSimNetHistory {
    /// Whether a rewind is still held.
    pub(crate) fn is_holding(&self) -> bool {
        !self.held.is_empty()
    }
}

/// Moves each entity of [param rows] to where it was at [param tick], holding where it stood. How many moved.
pub(crate) fn rewind_rows(
    mut this: Gd<GSSimNetHistory>,
    rows: impl Iterator<Item = (i64, Body)>,
    tick: f64,
) -> i64 {
    let mut moved = 0;
    for (id, mut body) in rows {
        if !body.in_world() {
            continue;
        }
        // Bound per step only: moving a node runs its transform notifications, which may ask this history.
        let Some(s) = this.bind().history.sample_at(id, tick) else {
            continue;
        };
        let held = Held {
            id,
            position: body.position(),
            rotation: body.rotation(),
            body: body.clone(),
        };
        this.bind_mut().held.push(held);
        body.place(
            Vector3::new(s.position.x, s.position.y, s.position.z),
            s.rotation,
        );
        moved += 1;
    }
    moved
}
