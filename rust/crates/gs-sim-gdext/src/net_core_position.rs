//! Where `GSSimNetCore` takes an identity's position from. gs-net used to freeze every identity
//! before a snapshot (`GSNetIdentity.freeze_position`) and thaw it after, two script walks whose
//! only reader was this core; with `begin_snapshot`'s eighth parameter set it does neither, and
//! the position is worked out here once per snapshot by `GSNetIdentity.world_position`'s rules.

use super::{GSSimNetCore, object, v3};
use godot::classes::{Node, Node2D, Node3D, Object};
use godot::prelude::*;

/// `GSNetIdentity.world_position` for one that is not frozen: its entity's, or zero for an
/// entity that is gone, outside the tree or without a transform.
fn entity_position(identity: &Gd<Object>) -> [f32; 3] {
    let Some(node) = object(&identity.get("entity")).and_then(|e| e.try_cast::<Node>().ok()) else {
        return [0.0; 3];
    };
    if !node.is_inside_tree() {
        return [0.0; 3];
    }
    match node.try_cast::<Node3D>() {
        Ok(n) => {
            let p = n.get_global_position();
            [p.x, p.y, p.z]
        }
        Err(node) => node.try_cast::<Node2D>().map_or([0.0; 3], |n| {
            let p = n.get_global_position();
            [p.x, p.y, 0.0]
        }),
    }
}

impl GSSimNetCore {
    /// The C++ core's `_position_of`, and with `own_positions` the entity's without a script call.
    pub(super) fn position_of(&mut self, obj: &mut Gd<Object>) -> [f32; 3] {
        if self.read_mode == 0 {
            return v3(&obj.call("world_position", &[]));
        }
        let pos = if obj.get("_position_frozen").booleanize() {
            v3(&obj.get("_frozen_position"))
        } else if self.own_positions {
            entity_position(obj)
        } else {
            return v3(&obj.call("world_position", &[]));
        };
        if self.read_mode == 2 {
            let scripted = v3(&obj.call("world_position", &[]));
            if pos.map(f32::to_bits) != scripted.map(f32::to_bits) {
                self.mismatch("position", obj);
                return scripted;
            }
        }
        pos
    }

    /// A peer's observer: its position and owner as this snapshot already read them, else asked.
    pub(super) fn observer_at(
        &mut self,
        observer: &Variant,
        obs: &mut Gd<Object>,
    ) -> ([f32; 3], i64) {
        if self.own_positions
            && self.read_mode != 0
            && let Some(slot) = self.known_identity(observer)
            && let Some(rec) = self.ids[slot].as_ref()
        {
            return (rec.pos, rec.owner);
        }
        (
            self.position_of(obs),
            super::num_i(&obs.get("owner_peer_id")),
        )
    }
}

#[godot_api(secondary)]
impl GSSimNetCore {
    /// Whether `begin_snapshot` takes an eighth parameter, 1 when the identities were not
    /// frozen and their positions are to be worked out here.
    #[func]
    fn reads_positions() -> bool {
        crate::calls::hit("GSSimNetCore.reads_positions");
        true
    }
}
