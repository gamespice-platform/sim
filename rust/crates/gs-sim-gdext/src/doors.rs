//! `GSSimDoorReach`: game-murder-mystery's `MmDoors.door_for` over a table of posed panels.
//!
//! The game writes a door's panel each time it poses it (`set_door`: the transform, its
//! `affine_inverse()` from the engine, the box size), then asks `door_for` as often as it likes:
//! one call instead of the script's per-door dictionary reads, inverse and clamps. The same
//! index a script loop over the panels would (`gs_sim_doors`).

use godot::prelude::*;
use gs_sim_doors::{Panel, Spot, door_for, near_swing};
use gs_sim_math::{Vec3, Xform};

/// A map's door panels where they were last posed, and the reach ask over them.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimDoorReach {
    panels: Vec<Panel>,
    spots: Vec<Spot>,
    found: Vec<i32>,
}

impl GSSimDoorReach {
    /// The panels as posed, for a module that asks about many in one call.
    pub(crate) fn panels(&self) -> &[Panel] {
        &self.panels
    }

    /// Writes door `index`'s panel, making room for it.
    pub(crate) fn set_panel(&mut self, index: usize, panel: Panel) {
        if index >= self.panels.len() {
            self.panels.resize(index + 1, Panel::default());
        }
        self.panels[index] = panel;
    }
}

#[godot_api]
impl GSSimDoorReach {
    /// Holds [param count] doors, the new ones unposed (identity, zero size); fails loudly below zero.
    #[func]
    fn resize(&mut self, count: i32) {
        crate::calls::hit("GSSimDoorReach.resize");
        match usize::try_from(count) {
            Ok(n) => self.panels.resize(n, Panel::default()),
            Err(_) => {
                godot_error!("GSSimDoorReach.resize: count {count} is negative");
            }
        }
    }

    /// How many doors are held.
    #[func]
    fn count(&self) -> i32 {
        crate::calls::hit("GSSimDoorReach.count");
        self.panels.len() as i32
    }

    /// Door [param index]'s panel as posed: its transform, that transform's `affine_inverse()`
    /// and its box size. An index outside the table is an error and changes nothing.
    #[func]
    fn set_door(&mut self, index: i32, frame: Transform3D, inverse: Transform3D, size: Vector3) {
        crate::calls::hit("GSSimDoorReach.set_door");
        let Some(panel) = usize::try_from(index)
            .ok()
            .and_then(|i| self.panels.get_mut(i))
        else {
            godot_error!(
                "GSSimDoorReach.set_door: index {index} outside {} doors",
                self.panels.len()
            );
            return;
        };
        *panel = Panel {
            frame: xf(&frame),
            inverse: xf(&inverse),
            size: v3(size),
        };
    }

    /// `MmDoors.door_for`: the nearest door within [param reach] of [param eyes] and in front of
    /// [param aim] (or close enough to touch), `-1` for none.
    #[func]
    pub(crate) fn door_for(&self, eyes: Vector3, aim: Vector3, reach: f64) -> i64 {
        crate::calls::hit("GSSimDoorReach.door_for");
        door_for(&self.panels, v3(eyes), v3(aim), reach)
    }

    /// Every door as the map document places it, once per map: [param places] is four `f64`
    /// per door (centre x, y, z and half its height), [param swing] one byte per door (nonzero
    /// for a swinging door). Lengths that do not agree are an error and change nothing.
    #[func]
    fn set_spots(&mut self, places: PackedFloat64Array, swing: PackedByteArray) {
        crate::calls::hit("GSSimDoorReach.set_spots");
        let p = places.as_slice();
        let w = swing.as_slice();
        if p.len() != w.len() * 4 {
            godot_error!(
                "GSSimDoorReach.set_spots: {} places for {} doors (four each)",
                p.len(),
                w.len()
            );
            return;
        }
        self.spots = p
            .as_chunks::<4>()
            .0
            .iter()
            .zip(w)
            .map(|(c, &s)| Spot {
                x: c[0],
                y: c[1],
                z: c[2],
                half: c[3],
                swing: s != 0,
            })
            .collect();
    }

    /// How many doors [method set_spots] holds.
    #[func]
    fn spot_count(&self) -> i32 {
        crate::calls::hit("GSSimDoorReach.spot_count");
        self.spots.len() as i32
    }

    /// `MmDoors.near_swing`: the swinging doors on the storey of [param at] within
    /// [param radius] flat of their centre, in document order.
    #[func]
    fn near_swing(&mut self, at: Vector3, radius: f64, below: f64, above: f64) -> PackedInt32Array {
        crate::calls::hit("GSSimDoorReach.near_swing");
        let mut found = std::mem::take(&mut self.found);
        near_swing(&self.spots, v3(at), radius, below, above, &mut found);
        let out = PackedInt32Array::from(found.as_slice());
        self.found = found;
        out
    }
}

fn v3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

fn xf(t: &Transform3D) -> Xform {
    Xform {
        rows: [
            v3(t.basis.rows[0]),
            v3(t.basis.rows[1]),
            v3(t.basis.rows[2]),
        ],
        origin: v3(t.origin),
    }
}
