//! `GSSimPaneSweep`: gs-props' pane impact sweep (`GSPropPaneImpacts`). The script hands over every
//! pane's world box and normal as packed columns when its pane set changes ([`GSSimPaneSweep::set_panes`]),
//! then per tick only the movers already above the impact speed ([`GSSimPaneSweep::sweep`]); no engine
//! object is read from here.

use godot::prelude::*;
use gs_sim_panes::{Mover, Pane, sweep};

fn arr(v: Vector3) -> [f32; 3] {
    [v.x, v.y, v.z]
}

/// One pane set, kept between changes.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPaneSweep {
    panes: Vec<Pane>,
    movers: Vec<Mover>,
    out: Vec<i32>,
}

#[godot_api]
impl GSSimPaneSweep {
    /// Replaces the kept panes: `positions[i]`, `sizes[i]` (a world AABB) and `normals[i]`. Extra
    /// entries of a longer column are ignored.
    #[func]
    fn set_panes(
        &mut self,
        positions: PackedVector3Array,
        sizes: PackedVector3Array,
        normals: PackedVector3Array,
    ) {
        crate::calls::hit("GSSimPaneSweep.set_panes");
        let (p, s, n) = (positions.as_slice(), sizes.as_slice(), normals.as_slice());
        let count = p.len().min(s.len()).min(n.len());
        self.panes.clear();
        self.panes.extend((0..count).map(|i| Pane {
            position: arr(p[i]),
            size: arr(s[i]),
            normal: arr(n[i]),
        }));
    }

    /// How many panes are kept.
    #[func]
    fn pane_count(&self) -> i64 {
        crate::calls::hit("GSSimPaneSweep.pane_count");
        self.panes.len() as i64
    }

    /// The strikes of this tick as flattened `(pane index, mover index)` pairs, pane-major. Mover
    /// `i` is at `positions[i]` with last tick's `speeds[i]`; `kinds[i]` is 0 for a body (the pane
    /// grows by `grows[i]`) and 1 for a walker.
    #[func]
    fn sweep(
        &mut self,
        positions: PackedVector3Array,
        speeds: PackedVector3Array,
        grows: PackedFloat32Array,
        kinds: PackedByteArray,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimPaneSweep.sweep");
        let (p, v, g, k) = (
            positions.as_slice(),
            speeds.as_slice(),
            grows.as_slice(),
            kinds.as_slice(),
        );
        let count = p.len().min(v.len()).min(g.len()).min(k.len());
        self.movers.clear();
        self.movers.extend((0..count).map(|i| Mover {
            position: arr(p[i]),
            speed: arr(v[i]),
            grow: g[i],
            kind: k[i],
        }));
        sweep(&self.panes, &self.movers, &mut self.out);
        PackedInt32Array::from(self.out.as_slice())
    }
}
