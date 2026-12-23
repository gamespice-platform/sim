//! `GSSimBodyPlace`: a roster's scene nodes put where their players came to rest, in one call.
//!
//! What gs-player-controller's `GSFpsController._publish` does for one player: the node is written only
//! when it is elsewhere, since any write walks its subtree. Every place is read before the first node is
//! written, so a script that hears a node move may use the motor batch.

use crate::batch::GSSimMotorBatch;
use godot::classes::Node3D;
use godot::prelude::*;

/// Moves the node at `i` of `nodes` to `p`; false when there is none or it is there already.
fn put(nodes: &VarArray, i: usize, p: Vector3) -> bool {
    let Some(mut node) = nodes
        .get(i)
        .and_then(|v| v.try_to::<Option<Gd<Node3D>>>().ok().flatten())
    else {
        return false;
    };
    if node.get_global_position() == p {
        return false;
    }
    node.set_global_position(p);
    true
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimBodyPlace {
    /// The call's places, kept between calls.
    places: Vec<Option<Vector3>>,
}

#[godot_api]
impl GSSimBodyPlace {
    /// Puts [param nodes]' entry for each of the first [param count] [param slots] at the feet
    /// [param batch]'s resident row holds. A null node is passed over; a slot without a row is an
    /// error and its node stays. Answers the nodes moved.
    #[func]
    fn place_slots(
        &mut self,
        batch: Gd<GSSimMotorBatch>,
        nodes: VarArray,
        slots: PackedInt64Array,
        count: i64,
    ) -> i64 {
        crate::calls::hit("GSSimBodyPlace.place_slots");
        let n = usize::try_from(count).unwrap_or(0).min(slots.len());
        self.places.clear();
        {
            let batch = batch.bind();
            self.places.extend(slots.as_slice()[..n].iter().map(|&s| {
                let c = batch.resident_cols(s)?;
                Some(Vector3::new(c[0] as f32, c[1] as f32, c[2] as f32))
            }));
        }
        let mut moved = 0;
        for (i, place) in self.places.iter().enumerate() {
            match place {
                Some(p) => moved += i64::from(put(&nodes, i, *p)),
                None => {
                    godot_error!("GSSimBodyPlace: entry {i} has no resident motor row");
                }
            }
        }
        moved
    }

    /// Puts each of the first [param count] [param nodes] at its entry in [param places]. A null node is
    /// passed over. Answers the nodes moved.
    #[func]
    fn place_at(&self, nodes: VarArray, places: PackedVector3Array, count: i64) -> i64 {
        crate::calls::hit("GSSimBodyPlace.place_at");
        let n = usize::try_from(count).unwrap_or(0).min(places.len());
        let mut moved = 0;
        for (i, p) in places.as_slice()[..n].iter().enumerate() {
            moved += i64::from(put(&nodes, i, *p));
        }
        moved
    }
}
