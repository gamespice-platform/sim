//! `GSSimToySwings`: the driven toys of a gs-props `GSPropBodyBox`, integrated and posed in one call a tick
//! (`gs_sim_present::swings`). The angles live here; the toys' scripts read and write them by row.

use crate::ribbons::v;
use crate::thrown::{g, placed};
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_present::swings::{Kind, Swing};

struct Row {
    node: Gd<Node3D>,
    body: Gd<Node3D>,
    swing: Swing,
    /// Its script poses the moving part itself (`_turn` or `_pose` is its own).
    posed_by_script: bool,
}

impl Row {
    /// Whether the toy ticks now: alive, in the tree and not paused.
    fn runs(&self) -> bool {
        self.node.is_instance_valid()
            && self.body.is_instance_valid()
            && self.node.is_inside_tree()
            && self.node.can_process()
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimToySwings {
    rows: Vec<Option<Row>>,
}

impl GSSimToySwings {
    fn swing(&mut self, row: i64) -> Option<&mut Swing> {
        let slot = self.rows.get_mut(usize::try_from(row).ok()?)?;
        slot.as_mut().map(|r| &mut r.swing)
    }

    fn part(swing: &mut Swing, which: i64) -> Option<&mut Vec3> {
        match which {
            0 => Some(&mut swing.angle),
            1 => Some(&mut swing.spin),
            2 => Some(&mut swing.torque),
            _ => None,
        }
    }

    pub(crate) fn spin_of(&self, row: i64) -> Vector3 {
        let slot = usize::try_from(row).ok().and_then(|i| self.rows.get(i));
        slot.and_then(Option::as_ref)
            .map_or(Vector3::ZERO, |row| g(row.swing.spin))
    }

    pub(crate) fn set_spin(&mut self, row: i64, spin: Vector3) {
        if let Some(swing) = self.swing(row) {
            swing.spin = v(spin);
        }
    }

    pub(crate) fn add_torque(&mut self, row: i64, torque: Vector3) {
        if let Some(swing) = self.swing(row) {
            swing.torque = v(g(swing.torque) + torque);
        }
    }
}

#[godot_api]
impl GSSimToySwings {
    /// Takes on a toy with its moving part and its numbers. `shape` is
    /// size, pivot, hang and axes. Its row, or -1 for a kind that is not driven.
    #[func]
    fn add(
        &mut self,
        node: Gd<Node3D>,
        body: Gd<Node3D>,
        kind: StringName,
        shape: PackedVector3Array,
        numbers: PackedFloat64Array,
        posed_by_script: bool,
    ) -> i64 {
        crate::calls::hit("GSSimToySwings.add");
        let (Some(kind), &[size, pivot, hang, axes], &[damp, mass, limit, gravity]) = (
            Kind::named(&kind.to_string()),
            shape.as_slice(),
            numbers.as_slice(),
        ) else {
            return -1;
        };
        let row = Row {
            node,
            body,
            swing: Swing {
                kind,
                size: v(size),
                pivot: v(pivot),
                hang: v(hang),
                axes: v(axes),
                damp,
                mass,
                limit,
                gravity,
                angle: Vec3::default(),
                spin: Vec3::default(),
                torque: Vec3::default(),
            },
            posed_by_script,
        };
        if let Some(free) = self.rows.iter().position(Option::is_none) {
            self.rows[free] = Some(row);
            return free as i64;
        }
        self.rows.push(Some(row));
        self.rows.len() as i64 - 1
    }

    /// Lets the toy at [param row] go.
    #[func]
    fn remove(&mut self, row: i64) {
        crate::calls::hit("GSSimToySwings.remove");
        if let Some(slot) = usize::try_from(row).ok().and_then(|i| self.rows.get_mut(i)) {
            *slot = None;
        }
    }

    /// One tick of every toy that is in the tree and not paused.
    /// `_pose` of a toy with its own runs last, with nothing here held: it reads its angle back.
    #[func(gd_self)]
    fn step(mut this: Gd<Self>, delta: f64) {
        crate::calls::hit("GSSimToySwings.step");
        if delta <= 0.0 {
            return;
        }
        let mut own: Vec<Gd<Node3D>> = Vec::new();
        for row in this.bind_mut().rows.iter_mut().flatten() {
            if !row.runs() || !row.swing.step(delta) {
                continue;
            }
            if row.posed_by_script {
                own.push(row.node.clone());
            } else {
                row.body.set_transform(placed(&row.swing.pose()));
            }
        }
        for mut node in own {
            if node.is_instance_valid() {
                node.call("_pose", &[]);
            }
        }
    }

    /// A toy's angle (0), spin (1) or waiting torque (2).
    #[func]
    fn read(&mut self, row: i64, which: i64) -> Vector3 {
        crate::calls::hit("GSSimToySwings.read");
        self.swing(row)
            .and_then(|s| Self::part(s, which))
            .map_or(Vector3::ZERO, |at| g(*at))
    }

    /// Sets what [method read] reads.
    #[func]
    fn write(&mut self, row: i64, which: i64, value: Vector3) {
        crate::calls::hit("GSSimToySwings.write");
        if let Some(at) = self.swing(row).and_then(|s| Self::part(s, which)) {
            *at = v(value);
        }
    }
}

/// `GSSimToyTicker`: a node that turns the toys of a [`GSSimToySwings`] every physics tick, at its place in the tree.
#[derive(GodotClass)]
#[class(base = Node, init)]
pub struct GSSimToyTicker {
    swings: Option<Gd<GSSimToySwings>>,
}

#[godot_api]
impl INode for GSSimToyTicker {
    fn physics_process(&mut self, delta: f64) {
        if let Some(swings) = &self.swings {
            GSSimToySwings::step(swings.clone(), delta);
        }
    }
}

#[godot_api]
impl GSSimToyTicker {
    /// The toys to turn from now on.
    #[func]
    fn drive(&mut self, swings: Gd<GSSimToySwings>) {
        crate::calls::hit("GSSimToyTicker.drive");
        self.swings = Some(swings);
    }
}
