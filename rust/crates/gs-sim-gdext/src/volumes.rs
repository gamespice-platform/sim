//! `GSSimVolumes`: a map's static volume boxes and, for a tick's players in one call, which stand
//! clear of all of them (`gs_sim_volumes`). A conservative prefilter: the caller skips its own
//! per-player volume scripts only where this says clear, so the script stays the rule.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;
use gs_sim_volumes::{Bounds, VolumeSet};

use crate::roster_tick::{field, put};

fn v3(v: Vector3) -> [f32; 3] {
    [v.x, v.y, v.z]
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimVolumes {
    set: VolumeSet,
    #[init(val = ["_volumes_asked_tick", "_volumes_clear_tick", "_tick_start", "controller", "state", "position"]
        .map(StringName::from))]
    k: [StringName; 6],
}

impl GSSimVolumes {
    /// [`Self::clear_of`] for one point, from another class's native loop.
    pub(crate) fn is_clear(&self, point: [f32; 3], below: Vector3, above: Vector3) -> bool {
        self.set.is_clear(point, v3(below), v3(above))
    }

    /// [`Self::near_bits`] from another class's native loop.
    pub(crate) fn bits(&self, point: Vector3, below: Vector3, above: Vector3) -> i64 {
        self.set.near_bits(v3(point), v3(below), v3(above))
    }

    /// Where `player`'s motor left it.
    fn stands(&self, player: &Gd<Object>) -> Option<Vector3> {
        let controller: Gd<Object> = field(player, &self.k[3])?;
        field(&field::<Gd<Object>>(&controller, &self.k[4])?, &self.k[5])
    }
}

#[godot_api]
impl GSSimVolumes {
    /// Forgets every box (a new map).
    #[func]
    pub(crate) fn clear(&mut self) {
        crate::calls::hit("GSSimVolumes.clear");
        self.set.clear();
    }

    /// Adds one volume (a negative size is flipped, as `AABB.abs()`).
    #[func]
    fn add_box(&mut self, aabb: Aabb) {
        crate::calls::hit("GSSimVolumes.add_box");
        self.set
            .add(Bounds::from_position_size(v3(aabb.position), v3(aabb.size)));
    }

    /// Adds every box of [param boxes].
    #[func]
    fn add_boxes(&mut self, boxes: Array<Aabb>) {
        crate::calls::hit("GSSimVolumes.add_boxes");
        for b in boxes.iter_shared() {
            self.set
                .add(Bounds::from_position_size(v3(b.position), v3(b.size)));
        }
    }

    /// Adds one volume with [param bits] for [method near_bits].
    #[func]
    pub(crate) fn add_masked(&mut self, aabb: Aabb, bits: i64) {
        crate::calls::hit("GSSimVolumes.add_masked");
        self.set.add_masked(
            Bounds::from_position_size(v3(aabb.position), v3(aabb.size)),
            bits,
        );
    }

    /// The bits of every volume [param point] is near, or-ed together: near as in [method clear_of], and
    /// every bit for a point that is not finite.
    #[func]
    fn near_bits(&self, point: Vector3, below: Vector3, above: Vector3) -> i64 {
        crate::calls::hit("GSSimVolumes.near_bits");
        self.set.near_bits(v3(point), v3(below), v3(above))
    }

    #[func]
    fn count(&self) -> i64 {
        crate::calls::hit("GSSimVolumes.count");
        self.set.len() as i64
    }

    /// One byte per point of [param points]: 1 where it lies outside every volume grown by [param below]
    /// under its low corner and [param above] over its high one (a face counts as near), 0 where it does
    /// not or the point is not finite.
    #[func]
    fn clear_of(
        &self,
        points: PackedVector3Array,
        below: Vector3,
        above: Vector3,
    ) -> PackedByteArray {
        crate::calls::hit("GSSimVolumes.clear_of");
        let pts: Vec<[f32; 3]> = points.as_slice().iter().map(|v| v3(*v)).collect();
        let out = self.set.clear_of(&pts, v3(below), v3(above));
        PackedByteArray::from(out.as_slice())
    }

    /// The indices, in order, of the boxes some upright column touches: feet at [param feet], as tall as
    /// [param heights]. For a caller that then runs its exact test on those boxes only.
    #[func]
    fn touched(&self, feet: PackedVector3Array, heights: PackedFloat32Array) -> PackedInt32Array {
        crate::calls::hit("GSSimVolumes.touched");
        let at: Vec<[f32; 3]> = feet.as_slice().iter().map(|v| v3(*v)).collect();
        PackedInt32Array::from(self.set.touched(&at, heights.as_slice()).as_slice())
    }
    /// [method touched] with the columns that touch each box, flat: box, column count, column indices.
    /// For a caller that then runs its exact test on those bodies only.
    #[func]
    fn touched_columns(
        &self,
        feet: PackedVector3Array,
        heights: PackedFloat32Array,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimVolumes.touched_columns");
        let at: Vec<[f32; 3]> = feet.as_slice().iter().map(|v| v3(*v)).collect();
        PackedInt32Array::from(self.set.touched_columns(&at, heights.as_slice()).as_slice())
    }

    /// FC's `FcVolumePrefilter.mark`: every player of [param ids] whose [param rows] entry is not -1 is asked about on
    /// [param tick] and, with [param ready] (the set is its map's), marked clear when its tick start is, as [method clear_of].
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn mark(
        &self,
        tick: i64,
        ids: Variant,
        players: AnyDictionary,
        rows: PackedInt32Array,
        ready: bool,
        below: Vector3,
        above: Vector3,
    ) {
        crate::calls::hit("GSSimVolumes.mark");
        let one = |i: usize, id: &Variant| {
            if rows.as_slice().get(i).is_none_or(|&row| row == -1) {
                return;
            }
            let Some(mut player) = players.get(id).and_then(|p| p.try_to::<Gd<Object>>().ok())
            else {
                return;
            };
            put(&mut player, &self.k[0], tick);
            let clear = ready
                && (self.set.is_empty()
                    || field(&player, &self.k[2])
                        .is_some_and(|at: Vector3| self.is_clear(v3(at), below, above)));
            if clear {
                put(&mut player, &self.k[1], tick);
            }
        };
        if let Ok(list) = ids.try_to::<PackedInt32Array>() {
            for (i, id) in list.as_slice().iter().enumerate() {
                one(i, &id.to_variant());
            }
        } else if let Ok(list) = ids.try_to::<PackedInt64Array>() {
            for (i, id) in list.as_slice().iter().enumerate() {
                one(i, &id.to_variant());
            }
        } else if let Ok(list) = ids.try_to::<AnyArray>() {
            for (i, id) in list.iter_shared().enumerate() {
                one(i, &id);
            }
        }
    }

    /// FC's `FcVolumePrefilter.mark_one` once the set is known to be [param player]'s map's: marked clear on [param tick]
    /// when both its tick start and where its motor left it are.
    #[func]
    fn mark_one(&self, tick: i64, player: Gd<Object>, below: Vector3, above: Vector3) {
        crate::calls::hit("GSSimVolumes.mark_one");
        let clear = |at: Option<Vector3>| at.is_some_and(|at| self.is_clear(v3(at), below, above));
        if self.set.is_empty() || (clear(field(&player, &self.k[2])) && clear(self.stands(&player)))
        {
            let mut player = player;
            put(&mut player, &self.k[1], tick);
        }
    }
}
