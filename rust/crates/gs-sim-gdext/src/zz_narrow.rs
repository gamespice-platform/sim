//! `GSSimZzNarrow`: Zombie Zone's marking of the nav points a brute's body does not fit at (`ZzNavGraph`), one capsule
//! query a point, resumed where the last slice stopped. The graph keeps the state; a slice writes it back once.

use godot::classes::{
    CapsuleShape3D, PhysicsDirectSpaceState3D, PhysicsShapeQueryParameters3D, Time,
};
use godot::prelude::*;

/// How far above its point the capsule stands.
const LIFT: f32 = 0.12;
/// The budget is looked at every this many points.
const BATCH: usize = 64;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzNarrow {
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimZzNarrow {
    /// Sets `bit` in `graph.data.flags` for up to `budget_usec` (0 for all), true when the pass is whole.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn slice(
        &self,
        mut graph: Gd<Object>,
        mut space: Gd<PhysicsDirectSpaceState3D>,
        mask: i64,
        bit: i32,
        radius: f32,
        height: f32,
        budget_usec: i64,
    ) -> bool {
        crate::calls::hit("GSSimZzNarrow.slice");

        let Ok(mut data) = graph.get("data").try_to::<Gd<Object>>() else {
            return true;
        };
        let Ok(points) = data.get("points").try_to::<PackedVector3Array>() else {
            return true;
        };
        let mut flags: PackedInt32Array = data.get("flags").try_to().unwrap_or_default();

        if flags.len() != points.len() {
            flags.resize(points.len());
        }

        let mut at = graph
            .get("_narrow_at")
            .try_to_relaxed::<i64>()
            .unwrap_or(0)
            .max(0) as usize;
        let (mut count, mut changed) = if at == 0 {
            (0_i64, false)
        } else {
            (
                graph.get("narrow_count").try_to_relaxed().unwrap_or(0),
                graph
                    .get("_narrow_changed")
                    .try_to_relaxed()
                    .unwrap_or(false),
            )
        };

        let tall = height.max(radius * 2.0 + 0.05);
        let mut shape = CapsuleShape3D::new_gd();
        shape.set_radius(radius);
        shape.set_height(tall);
        let mut query = PhysicsShapeQueryParameters3D::new_gd();
        query.set_shape(&shape);
        query.set_collision_mask(mask as u32);

        let clock = Time::singleton();
        let until = clock.get_ticks_usec() as i64 + budget_usec;
        let lift = Vector3::new(0.0, LIFT + tall * 0.5, 0.0);
        let mut whole = true;

        {
            let marks = flags.as_mut_slice();

            while at < points.len() {
                query.set_transform(Transform3D::new(Basis::IDENTITY, points[at] + lift));
                let narrow = !space
                    .intersect_shape_ex(&query)
                    .max_results(1)
                    .done()
                    .is_empty();
                let now = if narrow {
                    marks[at] | bit
                } else {
                    marks[at] & !bit
                };
                changed |= now != marks[at];
                marks[at] = now;
                count += i64::from(narrow);
                at += 1;

                if budget_usec > 0
                    && at.is_multiple_of(BATCH)
                    && clock.get_ticks_usec() as i64 >= until
                {
                    whole = false;
                    break;
                }
            }
        }

        data.set("flags", &flags.to_variant());
        graph.set("narrow_count", &count.to_variant());
        graph.set("_narrow_changed", &changed.to_variant());
        graph.set(
            "_narrow_at",
            &(if whole { 0 } else { at as i64 }).to_variant(),
        );

        if whole {
            graph.set("narrow_marked", &true.to_variant());

            // The flags only change filtered searches: the zombies' plain one stays (its rebuild is seconds on a
            // large map).
            if changed {
                graph.call("_clear_native", &[true.to_variant(), true.to_variant()]);
            }
        }

        whole
    }
}
