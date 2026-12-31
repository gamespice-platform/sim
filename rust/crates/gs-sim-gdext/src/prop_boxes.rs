//! `GSSimPropBoxes`: a box map's props, for the point questions a shot and a blast ask.

use godot::prelude::*;
use gs_sim_math::{Vec3, Xform};
use gs_sim_seek::prop_boxes::{Piece, PropBoxes};

fn v3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

fn gv(v: Vec3) -> Vector3 {
    Vector3::new(v.x, v.y, v.z)
}

/// A map's props with the hulls of each kind, kept between asks.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPropBoxes {
    table: PropBoxes,
}

#[godot_api]
impl GSSimPropBoxes {
    #[func]
    pub(crate) fn clear(&mut self) {
        crate::calls::hit("GSSimPropBoxes.clear");
        self.table.clear();
    }

    /// How many props it holds.
    #[func]
    fn count(&self) -> i64 {
        crate::calls::hit("GSSimPropBoxes.count");
        self.table.len() as i64
    }

    /// Adds a kind of prop from its convex pieces (none: its box); the number `add` takes.
    #[func]
    pub(crate) fn add_kind(&mut self, pieces: Array<PackedVector3Array>) -> i64 {
        crate::calls::hit("GSSimPropBoxes.add_kind");
        let pieces = pieces
            .iter_shared()
            .map(|piece| Piece::new(piece.as_slice().iter().map(|p| v3(*p)).collect()))
            .collect();
        self.table.add_kind(pieces) as i64
    }

    /// Adds the next prop.
    #[func]
    pub(crate) fn add(&mut self, frame: Transform3D, size: Vector3, kind: i64) {
        crate::calls::hit("GSSimPropBoxes.add");
        let frame = Xform {
            rows: frame.basis.rows.map(v3),
            origin: v3(frame.origin),
        };
        let kind = usize::try_from(kind).unwrap_or(usize::MAX);
        self.table.add(frame, v3(size), kind);
    }

    /// The first prop from index `from` on that `point` is in, within `margin`; -1 for none.
    #[func]
    pub(crate) fn containing(&self, point: Vector3, margin: f64, from: i64) -> i64 {
        crate::calls::hit("GSSimPropBoxes.containing");
        self.table
            .containing(v3(point), margin, from.max(0) as usize)
            .map_or(-1, |i| i as i64)
    }

    /// The nearest point to `point` on prop `index`'s box.
    #[func]
    fn nearest(&self, index: i64, point: Vector3) -> Vector3 {
        crate::calls::hit("GSSimPropBoxes.nearest");
        gv(self
            .table
            .nearest(usize::try_from(index).unwrap_or(usize::MAX), v3(point)))
    }

    /// Every prop whose box comes within `radius` of `point`, nearest first.
    #[func]
    fn near(&self, point: Vector3, radius: f64) -> PackedInt32Array {
        crate::calls::hit("GSSimPropBoxes.near");
        PackedInt32Array::from(self.table.near(v3(point), radius))
    }
}
