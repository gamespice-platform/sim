//! `GSSimShells`: the spent cases in the air. The class owns each case's flight and writes its node's transform; the
//! script pushes and drops rows as its own list does, and pools the nodes of the rows that end.

use godot::classes::Node3D;
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_present::shells::{Shell, Step, Timing};

fn v(a: Vector3) -> Vec3 {
    Vec3::new(a.x, a.y, a.z)
}

fn g(a: Vec3) -> Vector3 {
    Vector3::new(a.x, a.y, a.z)
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimShells {
    rows: Vec<(Gd<Node3D>, Shell)>,
}

#[godot_api]
impl GSSimShells {
    /// A case drawn by [param node], newest last.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn push(
        &mut self,
        node: Gd<Node3D>,
        pos: Vector3,
        vel: Vector3,
        gravity: f64,
        spin: Vector3,
        basis: Basis,
        delay: f64,
        drawn: f64,
        life_size: Vector3,
    ) {
        crate::calls::hit("GSSimShells.push");
        let shell = Shell {
            pos: v(pos),
            vel: v(vel),
            spin: v(spin),
            basis: basis.rows.map(v),
            gravity,
            age: 0.0,
            delay,
            drawn,
            life_size: v(life_size),
        };
        self.rows.push((node, shell));
    }

    /// Drops the oldest case.
    #[func]
    pub(crate) fn pop_front(&mut self) {
        crate::calls::hit("GSSimShells.pop_front");
        if !self.rows.is_empty() {
            self.rows.remove(0);
        }
    }

    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimShells.clear");
        self.rows.clear();
    }

    /// Flies every case by [param delta] and draws it. Returns the indices (ascending, as before this call) of the
    /// rows that ended, by age or because their node is gone; they are dropped here.
    #[func]
    pub(crate) fn advance(
        &mut self,
        delta: f64,
        life: f64,
        shrink_from: f64,
        shrink_to: f64,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimShells.advance");
        let timing = Timing {
            life,
            shrink_from,
            shrink_to,
        };
        let mut ended = PackedInt32Array::new();
        let mut index = 0;
        self.rows.retain_mut(|(node, shell)| {
            let at = index;
            index += 1;
            let step = if node.is_instance_valid() {
                shell.step(&timing, delta)
            } else {
                Step::Expired
            };
            match step {
                Step::Waiting => true,
                Step::Expired => {
                    ended.push(at);
                    false
                }
                Step::Drawn(rows) => {
                    let basis = Basis { rows: rows.map(g) };
                    node.set_global_transform(Transform3D::new(basis, g(shell.pos)));
                    node.set_visible(true);
                    true
                }
            }
        });
        ended
    }
}
