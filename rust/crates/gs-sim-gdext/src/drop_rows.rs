//! `GSSimDropRows`: the drawn kill drops' motion rows. The class owns each row's age and taker and writes the
//! node's transform itself; the script only adds, takes and removes, and names where a taker is.

use godot::classes::Node3D;
use godot::prelude::*;
use gs_sim_present::drops;

struct Row {
    id: i64,
    node: Gd<Node3D>,
    from: [f32; 3],
    at: [f32; 3],
    age: f64,
    taker: i64,
}

fn arr(v: Vector3) -> [f32; 3] {
    [v.x, v.y, v.z]
}

fn vec(a: [f32; 3]) -> Vector3 {
    Vector3::new(a[0], a[1], a[2])
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimDropRows {
    rows: Vec<Row>,
}

#[godot_api]
impl GSSimDropRows {
    /// A drop drawn by [param node], out of the body at [param from], landing at [param at].
    #[func]
    pub(crate) fn add(&mut self, id: i64, node: Gd<Node3D>, from: Vector3, at: Vector3) {
        crate::calls::hit("GSSimDropRows.add");
        self.rows.retain(|r| r.id != id);
        self.rows.push(Row {
            id,
            node,
            from: arr(from),
            at: arr(at),
            age: 0.0,
            taker: 0,
        });
    }

    /// [param taker] has it: it flies to them from now.
    #[func]
    pub(crate) fn take(&mut self, id: i64, taker: i64) {
        crate::calls::hit("GSSimDropRows.take");
        if let Some(r) = self.rows.iter_mut().find(|r| r.id == id) {
            r.taker = taker;
            r.age = 0.0;
        }
    }

    #[func]
    pub(crate) fn remove(&mut self, id: i64) {
        crate::calls::hit("GSSimDropRows.remove");
        self.rows.retain(|r| r.id != id);
    }

    /// Ages every row by [param delta] and moves the untaken ones. Returns (id, taker) pairs for the taken
    /// ones: the caller answers each with [method fly] or gives the drop up.
    #[func]
    pub(crate) fn step(&mut self, delta: f64) -> PackedInt64Array {
        crate::calls::hit("GSSimDropRows.step");
        let mut taken = PackedInt64Array::new();
        for r in &mut self.rows {
            r.age += delta;
            if r.taker != 0 {
                taken.push(r.id);
                taken.push(r.taker);
                continue;
            }
            if !r.node.is_instance_valid() {
                continue;
            }
            r.node
                .set_global_position(vec(drops::resting(r.from, r.at, r.age)));
            let mut turn = r.node.get_rotation();
            turn.y = (r.age * 4.0) as f32;
            r.node.set_rotation(turn);
        }
        taken
    }

    /// Moves a taken drop towards [param target]; false once its flight is over (nothing moved).
    #[func]
    pub(crate) fn fly(&mut self, id: i64, target: Vector3) -> bool {
        crate::calls::hit("GSSimDropRows.fly");
        let Some(r) = self.rows.iter_mut().find(|r| r.id == id) else {
            return false;
        };
        if r.age > drops::FLY_SEC || !r.node.is_instance_valid() {
            return false;
        }
        let here = arr(r.node.get_global_position());
        r.node
            .set_global_position(vec(drops::flying(here, arr(target), r.age)));
        true
    }
}
