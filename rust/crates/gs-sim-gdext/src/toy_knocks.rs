//! `GSSimToyKnocks`: the knocks of every toy in a gs-props `GSPropBodyBox` in one call a tick
//! (`gs_sim_present::knocks`). It keeps each toy's last position, velocity and quiet time.

use crate::ribbons::v;
use godot::prelude::*;
use gs_sim_present::knocks::Knock;

/// Numbers in one row of [`GSSimToyKnocks::tick`].
const ROW: usize = 5;

struct Toy {
    body: Gd<Node3D>,
    local: Vector3,
    hears: bool,
    knock: Knock,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimToyKnocks {
    toys: Vec<Option<Toy>>,
    rows: Vec<f64>,
}

#[godot_api]
impl GSSimToyKnocks {
    /// The box's toys, by index: the moving part (null for none), the point on it a knock is heard from and whether
    /// the toy has a knock sound. A part that was here before keeps its memory.
    #[func]
    fn load(&mut self, bodies: VarArray, locals: PackedVector3Array, hears: PackedByteArray) {
        crate::calls::hit("GSSimToyKnocks.load");
        let mut old = std::mem::take(&mut self.toys);
        for (i, body) in bodies.iter_shared().enumerate() {
            let body = body.try_to::<Gd<Node3D>>().ok();
            self.toys.push(body.map(|body| {
                let id = body.instance_id_unchecked();
                let known = old
                    .iter_mut()
                    .find(|t| {
                        t.as_ref()
                            .is_some_and(|t| t.body.instance_id_unchecked() == id)
                    })
                    .and_then(Option::take);
                Toy {
                    body,
                    local: locals.get(i).unwrap_or_default(),
                    hears: hears.get(i).unwrap_or_default() != 0,
                    knock: known.map(|t| t.knock).unwrap_or_default(),
                }
            }));
        }
    }

    /// Forgets how toy [param index] moved: it was put somewhere else.
    #[func]
    fn forget(&mut self, index: i64) {
        crate::calls::hit("GSSimToyKnocks.forget");
        let toy = usize::try_from(index)
            .ok()
            .and_then(|i| self.toys.get_mut(i));
        if let Some(Some(toy)) = toy {
            toy.knock = Knock::default();
        }
    }

    /// Moves every toy's memory on by [param delta] seconds and returns the knocks, five numbers each: the toy's
    /// index, where (x, y, z) and how loud.
    #[func]
    fn tick(&mut self, delta: f64) -> PackedFloat64Array {
        crate::calls::hit("GSSimToyKnocks.tick");
        self.rows.clear();
        if delta <= 0.0 {
            return PackedFloat64Array::new();
        }
        for (i, slot) in self.toys.iter_mut().enumerate() {
            let Some(toy) = slot else { continue };
            if !toy.body.is_instance_valid() {
                *slot = None;
                continue;
            }
            let at = toy.body.to_global(toy.local);
            if let Some(loud) = toy.knock.step(v(at), delta, toy.hears) {
                self.rows.reserve(ROW);
                self.rows.push(i as f64);
                self.rows.extend([at.x, at.y, at.z].map(f64::from));
                self.rows.push(loud);
            }
        }
        PackedFloat64Array::from(self.rows.as_slice())
    }
}
