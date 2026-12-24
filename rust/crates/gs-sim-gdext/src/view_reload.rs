//! `GSSimViewReload`: the support hand through a reload without a sequence: gs-player-char's `GSViewReload.sample`,
//! and fc-weapons' authored feed keys. It keeps nothing.

use godot::prelude::*;
use gs_sim_hold::magazine_hand::{Change, sample};
use gs_sim_hold::{keys_from_rows, sample_field};

use crate::world_hold::{gv, v3};

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimViewReload {}

#[godot_api]
impl GSSimViewReload {
    /// `[hand, magazine offset, (fresh, holding, 0)]` at [param t] of a magazine change. [param points]: well, out
    /// direction, away, home; [param numbers]: length, line_up, line_up_at. Empty when a row is short.
    #[func]
    fn sample(
        t: f64,
        points: PackedVector3Array,
        numbers: PackedFloat64Array,
        marks: PackedFloat32Array,
    ) -> PackedVector3Array {
        crate::calls::hit("GSSimViewReload.sample");
        let (&[well, out_dir, away, home], &[length, line_up, line_up_at], Some(marks)) = (
            points.as_slice(),
            numbers.as_slice(),
            marks.as_slice().first_chunk::<6>(),
        ) else {
            return PackedVector3Array::new();
        };
        let change = Change {
            well: v3(well),
            out_dir: v3(out_dir),
            away: v3(away),
            length,
            line_up,
            line_up_at,
            marks: marks.map(f64::from),
        };
        let s = sample(&change, t, v3(home));
        let flag = |on: bool| if on { 1.0 } else { 0.0 };
        let flags = Vector3::new(flag(s.fresh), flag(s.holding), 0.0);
        PackedVector3Array::from([gv(s.hand), gv(s.offset), flags])
    }

    /// The hand's place at [param t] over [param rows], seven floats a key: time, place, turn in degrees.
    #[func]
    fn feed_hand(rows: PackedFloat64Array, t: f64) -> Vector3 {
        crate::calls::hit("GSSimViewReload.feed_hand");
        gv(sample_field(&keys_from_rows(rows.as_slice()), t, false))
    }
}
