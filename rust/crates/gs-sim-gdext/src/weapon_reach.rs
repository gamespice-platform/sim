//! `GSSimWeaponReach`: gs-weapon's drop reach prefilter (`GSWeaponDrops.any_in_reach`). The script hands over every
//! drop's position as one packed column when its drop revision moves ([`GSSimWeaponReach::set_points`]), then asks
//! per player per tick ([`GSSimWeaponReach::any_within`]); no engine object is read from here.

use godot::builtin::AnyArray;
use godot::classes::Node3D;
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

/// `GSSimPickupReach`: gs-loadout's pickup reach test (`GSPickupField.sweep`). It reads the tick's reach
/// table off the pickups once ([`GSSimPickupReach::gather`]: position, radius and height per pickup), then asks per taker
/// ([`GSSimPickupReach::within`]) for the table indices in reach, ascending; availability, tags and taking stay script.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPickupReach {
    pub(crate) pos: Vec<Vec3>,
    pub(crate) radius: Vec<f64>,
    pub(crate) height: Vec<f64>,
    out: Vec<i32>,
}

#[godot_api]
impl GSSimPickupReach {
    /// Replaces the table. The three columns share one length (the shortest wins, so a bad call cannot read past one).
    #[func]
    fn set_table(
        &mut self,
        pos: PackedVector3Array,
        radius: PackedFloat64Array,
        height: PackedFloat64Array,
    ) {
        crate::calls::hit("GSSimPickupReach.set_table");
        let n = pos.len().min(radius.len()).min(height.len());
        self.pos.clear();
        self.pos.extend(pos.as_slice().iter().take(n).map(|p| Vec3 {
            x: p.x,
            y: p.y,
            z: p.z,
        }));
        self.radius.clear();
        self.radius.extend_from_slice(&radius.as_slice()[..n]);
        self.height.clear();
        self.height.extend_from_slice(&height.as_slice()[..n]);
    }

    /// Reads the table off the pickups themselves (`GSPickup` nodes, in the field's order): one call a tick. A freed
    /// one keeps its index and is out of everybody's reach.
    #[func]
    pub(crate) fn gather(&mut self, pickups: AnyArray) {
        crate::calls::hit("GSSimPickupReach.gather");
        self.pos.clear();
        self.radius.clear();
        self.height.clear();
        for held in pickups.iter_shared() {
            let node = held
                .try_to::<Gd<Node3D>>()
                .ok()
                .filter(|n| n.is_inside_tree());
            let (at, radius, height) = match node {
                Some(n) => (
                    n.get_global_position(),
                    n.get("radius").try_to_relaxed::<f64>().unwrap_or(-1.0),
                    n.get("height").try_to_relaxed::<f64>().unwrap_or(-1.0),
                ),
                None => (Vector3::ZERO, -1.0, -1.0),
            };
            self.pos.push(Vec3 {
                x: at.x,
                y: at.y,
                z: at.z,
            });
            self.radius.push(radius);
            self.height.push(height);
        }
    }

    /// The table indices whose pickup `at` is within reach of, ascending (declaration order).
    #[func]
    pub(crate) fn within(&mut self, at: Vector3) -> PackedInt32Array {
        crate::calls::hit("GSSimPickupReach.within");
        reach::pickups_within(
            &self.pos,
            &self.radius,
            &self.height,
            Vec3 {
                x: at.x,
                y: at.y,
                z: at.z,
            },
            &mut self.out,
        );
        PackedInt32Array::from(self.out.as_slice())
    }

    /// The indices into `at` (the takers, in the caller's order) that have any pickup of the table in reach: one call
    /// for a tick's takers, so the script sweeps only those (`GSPickupField.reachers`).
    #[func]
    pub(crate) fn reachers(&mut self, at: PackedVector3Array) -> PackedInt32Array {
        crate::calls::hit("GSSimPickupReach.reachers");
        let mut hit = Vec::new();
        for (k, p) in at.as_slice().iter().enumerate() {
            reach::pickups_within(
                &self.pos,
                &self.radius,
                &self.height,
                Vec3 {
                    x: p.x,
                    y: p.y,
                    z: p.z,
                },
                &mut self.out,
            );
            if !self.out.is_empty() {
                hit.push(k as i32);
            }
        }
        PackedInt32Array::from(hit.as_slice())
    }
}
