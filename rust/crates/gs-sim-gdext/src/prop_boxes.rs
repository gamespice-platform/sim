//! `GSSimPropBoxes`: a box map's props, for the point questions a shot and a blast ask.

use godot::builtin::AnyArray;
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

    /// Holds every one of `props` (`{id, transform, size}`) in order, with the pieces `catalogue` gives each kind.
    #[func(gd_self)]
    fn fill(mut this: Gd<Self>, props: AnyArray, catalogue: Option<Gd<Object>>) {
        this.bind_mut().clear();
        let mut catalogue = catalogue.filter(|c| c.has_method("pieces_of"));
        let mut kinds = VarDictionary::new();
        for prop in props.iter_shared() {
            let Ok(prop) = prop.try_to::<VarDictionary>() else {
                continue;
            };
            let id = prop.get("id").unwrap_or_default();
            let kind = if let Some(kind) = kinds.get(&id) {
                kind.to::<i64>()
            } else {
                // The catalogue is a script: nothing is borrowed across it.
                let raw = catalogue
                    .as_mut()
                    .map(|c| c.call("pieces_of", std::slice::from_ref(&id)));
                let pieces: Array<PackedVector3Array> = raw
                    .and_then(|raw| raw.try_to::<AnyArray>().ok())
                    .map(|raw| {
                        raw.iter_shared()
                            .filter_map(|piece| piece.try_to().ok())
                            .collect()
                    })
                    .unwrap_or_default();
                let kind = this.bind_mut().add_kind(pieces);
                kinds.set(&id, kind);
                kind
            };
            let frame = prop.get("transform").and_then(|v| v.try_to().ok());
            let size = prop.get("size").and_then(|v| v.try_to().ok());
            this.bind_mut()
                .add(frame.unwrap_or_default(), size.unwrap_or_default(), kind);
        }
    }

    /// The first prop `point` is in, within `margin`, that `live` (a check of its index; invalid: all are) lets stand.
    #[func(gd_self)]
    fn containing_live(this: Gd<Self>, point: Vector3, margin: f64, live: Callable) -> i64 {
        let asks = live.is_valid();
        let mut index = this.bind().containing(point, margin, 0);
        while index >= 0 && asks && !live.call(&[index.to_variant()]).booleanize() {
            index = this.bind().containing(point, margin, index + 1);
        }
        index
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
