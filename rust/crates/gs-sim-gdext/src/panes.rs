//! `GSSimPaneSweep`: gs-props' panes struck at speed (`GSPropPaneImpacts`). It keeps last tick's fast movers and
//! every pane's world box and normal, and sweeps one against the other. Panes are map boxes and do not move, so they
//! are read again only when the pane set changes or [`GSSimPaneSweep::invalidate`] is called.

use godot::builtin::{Aabb, AnyDictionary};
use godot::classes::{BoxShape3D, CollisionShape3D, RigidBody3D};
use godot::prelude::*;
use gs_sim_panes::{Mover, Pane, sweep};

/// At or under this squared speed a mover cannot be into any pane above the impact speed (6 m/s). 2% under it keeps
/// the f32 rounding of a normal's length on the safe side. `GSPropPaneImpacts.FAST_SQ`.
pub(crate) const FAST_SQ: f64 = 6.0 * 6.0 * 0.98;
const BODY: u8 = 0;
const WALKER: u8 = 1;

fn arr(v: Vector3) -> [f32; 3] {
    [v.x, v.y, v.z]
}

/// A walker noted at the end of the last tick, and where the host has placed it since.
struct Walker {
    id: StringName,
    speed: Vector3,
    at: Option<Vector3>,
}

/// One pane set and the movers of the last tick.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPaneSweep {
    set: Variant,
    #[init(val = -1)]
    set_size: i64,
    keys: Vec<Variant>,
    nodes: Vec<Option<Gd<Node3D>>>,
    normals: Vec<Vector3>,
    panes: Vec<Pane>,
    bodies: Vec<(Gd<RigidBody3D>, Vector3)>,
    walkers: Vec<Walker>,
    movers: Vec<Mover>,
    /// The body or walker each mover came from.
    refs: Vec<usize>,
    out: Vec<i32>,
    hit_nodes: Array<Gd<Node3D>>,
    hit_damage: PackedFloat64Array,
}

/// The size of a map box's own collision shape.
fn box_size(node: &Gd<Node3D>) -> Option<Vector3> {
    node.get_children().iter_shared().find_map(|child| {
        let shape = child.try_cast::<CollisionShape3D>().ok()?.get_shape()?;
        Some(shape.try_cast::<BoxShape3D>().ok()?.get_size())
    })
}

/// A map box's world bounds and its normal, which is its thinnest axis.
fn pane_of(node: &Gd<Node3D>) -> (Aabb, Vector3) {
    let Some(size) = box_size(node) else {
        return (
            Aabb::new(node.get_global_position(), Vector3::ZERO),
            Vector3::UP,
        );
    };
    let basis = node.get_global_basis();
    let axis = if size.x <= size.y && size.x <= size.z {
        basis.col_a()
    } else if size.y <= size.z {
        basis.col_b()
    } else {
        basis.col_c()
    };
    (
        node.get_global_transform() * Aabb::new(size * -0.5, size),
        axis.normalized_or_zero(),
    )
}

/// Half the diagonal of a body's first collision shape.
fn reach_of(body: &Gd<RigidBody3D>) -> f32 {
    body.get_children()
        .iter_shared()
        .find_map(|child| child.try_cast::<CollisionShape3D>().ok()?.get_shape())
        .and_then(|mut shape| shape.get_debug_mesh())
        .map_or(0.5, |mesh| mesh.get_aabb().size.length() * 0.5)
}

#[godot_api]
impl GSSimPaneSweep {
    /// Drops the noted movers, to note those of the tick that is ending.
    #[func]
    pub(crate) fn begin(&mut self) {
        crate::calls::hit("GSSimPaneSweep.begin");
        self.bodies.clear();
        self.walkers.clear();
    }

    /// Notes a body's speed; only a fast one is kept.
    #[func]
    pub(crate) fn note_body(&mut self, body: Gd<RigidBody3D>) {
        crate::calls::hit("GSSimPaneSweep.note_body");
        let speed = body.get_linear_velocity();
        if f64::from(speed.length_squared()) > FAST_SQ {
            self.bodies.push((body, speed));
        }
    }

    /// Notes a walker's speed; only a fast one is kept.
    #[func]
    pub(crate) fn note_walker(&mut self, id: StringName, velocity: Vector3) {
        crate::calls::hit("GSSimPaneSweep.note_walker");
        if f64::from(velocity.length_squared()) > FAST_SQ {
            self.walkers.push(Walker {
                id,
                speed: velocity,
                at: None,
            });
        }
    }

    /// Whether any mover was fast at the end of the last tick.
    #[func]
    pub(crate) fn any_fast(&self) -> bool {
        crate::calls::hit("GSSimPaneSweep.any_fast");
        !self.bodies.is_empty() || !self.walkers.is_empty()
    }

    /// Where a noted walker is now; anybody else is ignored.
    #[func]
    pub(crate) fn place_walker(&mut self, id: StringName, at: Vector3) {
        crate::calls::hit("GSSimPaneSweep.place_walker");
        if let Some(walker) = self.walkers.iter_mut().find(|walker| walker.id == id) {
            walker.at = Some(at);
        }
    }

    /// The noted walkers, in the order they were noted.
    #[func]
    pub(crate) fn walker_ids(&self) -> Array<StringName> {
        crate::calls::hit("GSSimPaneSweep.walker_ids");
        self.walkers
            .iter()
            .map(|walker| walker.id.clone())
            .collect()
    }

    /// Reads the pane set again at the next sweep.
    #[func]
    pub(crate) fn invalidate(&mut self) {
        crate::calls::hit("GSSimPaneSweep.invalidate");
        self.set_size = -1;
    }

    /// Sweeps `panes` (index to `{node, health}`) against the noted movers and returns how many strikes there were.
    #[func]
    pub(crate) fn sweep(&mut self, panes: AnyDictionary) -> i64 {
        crate::calls::hit("GSSimPaneSweep.sweep");
        self.hit_nodes = Array::new();
        self.hit_damage = PackedFloat64Array::new();
        if (self.bodies.is_empty() && self.walkers.is_empty()) || panes.is_empty() {
            return 0;
        }
        self.refresh(&panes);
        self.place_movers();
        if self.movers.is_empty() {
            return 0;
        }
        sweep(&self.panes, &self.movers, &mut self.out);
        for pair in self.out.chunks_exact(2) {
            let (pane, mover) = (pair[0] as usize, pair[1] as usize);
            let Some(node) = self.nodes[pane].as_ref().filter(|n| n.is_instance_valid()) else {
                continue;
            };
            let Some(row) = panes.get(&self.keys[pane]) else {
                continue;
            };
            let from = self.refs[mover];
            let damage = if self.movers[mover].kind == BODY {
                let (body, speed) = &self.bodies[from];
                f64::from(body.get_mass()) * f64::from(speed.dot(self.normals[pane]).abs()) * 0.5
            } else {
                row.try_to::<AnyDictionary>()
                    .ok()
                    .and_then(|row| row.get("health"))
                    .map_or(0.0, |health| crate::game_frame::float(&health))
            };
            self.hit_nodes.push(node);
            self.hit_damage.push(damage);
        }
        self.hit_damage.len() as i64
    }

    /// The panes the last sweep struck.
    #[func]
    pub(crate) fn hit_nodes(&self) -> Array<Gd<Node3D>> {
        crate::calls::hit("GSSimPaneSweep.hit_nodes");
        self.hit_nodes.clone()
    }

    /// The damage to each of [`GSSimPaneSweep::hit_nodes`]: half of mass times speed for a body, the pane's whole
    /// health for a walker.
    #[func]
    pub(crate) fn hit_damage(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimPaneSweep.hit_damage");
        self.hit_damage.clone()
    }
}

impl GSSimPaneSweep {
    fn refresh(&mut self, panes: &AnyDictionary) {
        let set = panes.to_variant();
        let size = panes.len() as i64;
        if size == self.set_size && godot::global::is_same(&set, &self.set) {
            return;
        }
        self.set = set;
        self.set_size = size;
        self.keys.clear();
        self.nodes.clear();
        self.normals.clear();
        self.panes.clear();
        for key in panes.keys_array().iter_shared() {
            let node = panes
                .get(&key)
                .and_then(|row| row.try_to::<AnyDictionary>().ok())
                .and_then(|row| row.get("node"))
                .and_then(|node| node.try_to::<Gd<Node3D>>().ok())
                .filter(|node| node.is_instance_valid());
            let (bounds, normal) = node.as_ref().map_or_else(
                || (Aabb::new(Vector3::ZERO, Vector3::ZERO), Vector3::UP),
                pane_of,
            );
            self.panes.push(Pane {
                position: arr(bounds.position),
                size: arr(bounds.size),
                normal: arr(normal),
            });
            self.keys.push(key);
            self.nodes.push(node);
            self.normals.push(normal);
        }
    }

    fn place_movers(&mut self) {
        self.movers.clear();
        self.refs.clear();
        for (i, (body, speed)) in self.bodies.iter().enumerate() {
            if body.is_instance_valid() && body.is_inside_tree() {
                self.movers.push(Mover {
                    position: arr(body.get_global_position()),
                    speed: arr(*speed),
                    grow: 0.5 + reach_of(body),
                    kind: BODY,
                });
                self.refs.push(i);
            }
        }
        for (i, walker) in self.walkers.iter().enumerate() {
            if let Some(at) = walker.at {
                self.movers.push(Mover {
                    position: arr(at),
                    speed: arr(walker.speed),
                    grow: 0.0,
                    kind: WALKER,
                });
                self.refs.push(i);
            }
        }
    }
}
