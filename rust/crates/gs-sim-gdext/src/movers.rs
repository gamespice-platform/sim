//! `GSSimMovers` (`gs_sim_movers`): a map's moving brushes, each written when its motion changes and asked together
//! once a tick for the ones with anybody to push and for where each has travelled to.

use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_movers::{Bodies, Mover, Movers, ROW};

fn v3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimMovers {
    movers: Movers,
    feet: Vec<Vec3>,
}

#[godot_api]
impl GSSimMovers {
    /// Makes room for [param count] movers, each a shut door without a box until [method set_mover] writes it.
    #[func]
    fn resize(&mut self, count: i64) {
        crate::calls::hit("GSSimMovers.resize");
        let blank = Mover {
            reach: -1.0,
            ..Mover::default()
        };
        self.movers.rows.clear();
        self.movers
            .rows
            .resize(usize::try_from(count).unwrap_or(0), blank);
    }

    /// How many movers there is room for.
    #[func]
    fn count(&self) -> i64 {
        crate::calls::hit("GSSimMovers.count");
        self.movers.rows.len() as i64
    }

    /// Writes mover [param index] from 17 numbers: kind (0 fraction, 1 spin, 2 path), from, to, start tick, seconds a
    /// full travel takes, angle or distance at the start tick, speed, speed at the start tick, acceleration, path
    /// length, 1 for a ring, how far the box centre strays (negative for no bound), the box frame's stretch, the box's
    /// half diagonal (negative for no box), and the centre's x, y and z. False when the index or the row is not one.
    #[func]
    fn set_mover(&mut self, index: i64, row: PackedFloat64Array) -> bool {
        crate::calls::hit("GSSimMovers.set_mover");
        let slot = usize::try_from(index)
            .ok()
            .and_then(|i| self.movers.rows.get_mut(i));
        match (slot, Mover::from_row(row.as_slice())) {
            (Some(slot), Some(mover)) => {
                *slot = mover;
                true
            }
            _ => {
                godot_error!(
                    "GSSimMovers.set_mover: mover {index} with {} numbers (a row is {ROW})",
                    row.len()
                );
                false
            }
        }
    }

    /// The movers, in order, that moved since the tick before [param tick] and have a body within reach of anywhere
    /// their box can be. The bodies are columns of one length; for others every mover is answered.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn due(
        &mut self,
        tick: i64,
        rate: i64,
        feet: PackedVector3Array,
        heights: PackedFloat32Array,
        radii: PackedFloat32Array,
        ride: f64,
        pushes: bool,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimMovers.due");
        if heights.len() != feet.len() || radii.len() != feet.len() {
            godot_error!("GSSimMovers.due: the columns of the bodies differ in length");
            return (0..self.movers.rows.len() as i32).collect();
        }
        self.feet.clear();
        self.feet.extend(feet.as_slice().iter().map(|&v| v3(v)));
        let bodies = Bodies {
            feet: &self.feet,
            heights: heights.as_slice(),
            radii: radii.as_slice(),
        };
        self.movers
            .due(tick, rate, bodies, ride, pushes)
            .map(|i| i as i32)
            .collect()
    }

    /// Every mover's travel at [param tick]: the fraction open, an angle in radians or metres along a path.
    #[func]
    fn travels(&self, tick: i64, rate: i64) -> PackedFloat64Array {
        crate::calls::hit("GSSimMovers.travels");
        self.movers
            .rows
            .iter()
            .map(|m| m.travel(tick, rate))
            .collect()
    }
}
