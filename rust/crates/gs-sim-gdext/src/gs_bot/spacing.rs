//! `GSSimBotPushes`: `GSBotSpacing.pushes`, one call for all the bodies.

use godot::prelude::*;
use gs_sim_crowd::spacing::Spacing;
use gs_sim_math::Vec3;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimBotPushes {
    spacing: Spacing,
}

#[godot_api]
impl GSSimBotPushes {
    /// A flat unit push, or zero, per entry: away from the others of its group within [param radius] metres. A
    /// negative group is neither pushed nor avoided. All zero when the three lists differ in length.
    #[func]
    fn pushes(
        &mut self,
        ids: PackedInt64Array,
        at: PackedVector3Array,
        groups: PackedInt32Array,
        radius: f64,
    ) -> PackedVector3Array {
        crate::calls::hit("GSSimBotPushes.pushes");
        if at.len() != ids.len() || groups.len() != ids.len() {
            let mut none = PackedVector3Array::new();
            none.resize(ids.len());
            return none;
        }
        let places: Vec<Vec3> = at
            .as_slice()
            .iter()
            .map(|p| Vec3::new(p.x, p.y, p.z))
            .collect();
        self.spacing
            .pushes(ids.as_slice(), &places, groups.as_slice(), radius)
            .iter()
            .map(|p| Vector3::new(p.x, p.y, p.z))
            .collect()
    }
}
