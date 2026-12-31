//! Packet consumers shared by the games supporting weapon drops.
#[cfg(feature = "weapon")]
pub(crate) use crate::weapon_ticks::mirror::{dropped, removed, settled};
use godot::prelude::*;
#[cfg(not(feature = "weapon"))]
pub(crate) fn dropped(
    drops: &mut Gd<Object>,
    id: i64,
    state: VarDictionary,
    at: Transform3D,
    velocity: Vector3,
    seconds: f64,
    rest: bool,
) {
    drops.call(
        "mirror_drop",
        vslice![id, state, at, velocity, seconds, rest],
    );
}
#[cfg(not(feature = "weapon"))]
pub(crate) fn settled(drops: &mut Gd<Object>, id: i64, at: Transform3D) {
    drops.call("mirror_settled", vslice![id, at]);
}
#[cfg(not(feature = "weapon"))]
pub(crate) fn removed(drops: &mut Gd<Object>, id: i64) {
    drops.call("mirror_removed", vslice![id]);
}

pub(crate) fn snapshot(drops: &mut Gd<Object>) -> Array<VarDictionary> {
    #[cfg(feature = "weapon")]
    {
        static DROPS: crate::stock::Stock =
            crate::stock::Stock::new("gs_weapon_drops.gd", &["snapshot"]);
        if DROPS.extends(drops) && DROPS.own(drops) == 0 {
            return crate::weapon_ticks::mirror::snapshot(drops);
        }
    }
    drops.call("snapshot", &[]).to()
}
