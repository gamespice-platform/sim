//! `GSSimWeaponReach`: gs-weapon's drop reach prefilter (`GSWeaponDrops.any_in_reach`). The script hands over every
//! drop's position as one packed column when its drop revision moves ([`GSSimWeaponReach::set_points`]), then asks
//! per player per tick ([`GSSimWeaponReach::any_within`]); no engine object is read from here.

use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_weapon::reach;

/// One drop set's positions, kept between revisions.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimWeaponReach {
    points: Vec<Vec3>,
}

#[godot_api]
impl GSSimWeaponReach {
    /// Replaces the kept positions with `points` (every drop, any order).
    #[func]
    fn set_points(&mut self, points: PackedVector3Array) {
        crate::calls::hit("GSSimWeaponReach.set_points");
        self.points.clear();
        self.points.extend(points.as_slice().iter().map(|p| Vec3 {
            x: p.x,
            y: p.y,
            z: p.z,
        }));
    }

    /// Whether any kept position is within `radius` of `at`, as the script's fallback loop answers.
    #[func]
    fn any_within(&self, at: Vector3, radius: f64) -> bool {
        crate::calls::hit("GSSimWeaponReach.any_within");
        reach::any_within(
            &self.points,
            Vec3 {
                x: at.x,
                y: at.y,
                z: at.z,
            },
            radius,
        )
    }
}
