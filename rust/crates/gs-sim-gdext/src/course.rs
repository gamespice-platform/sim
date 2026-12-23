//! `GSSimZones` and `GSSimCourseLegs` (`gs_sim_course`): a course's turned boxes asked for every runner of a tick in one
//! call, and which hop or ladder a bot's path takes from where it stands. Both are written once a course.

use godot::prelude::*;
use gs_sim_course::{LegSet, Reach, Zone, ZoneSet};
use gs_sim_math::Vec3;

fn v3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

fn list(points: &PackedVector3Array) -> Vec<Vec3> {
    points.as_slice().iter().map(|p| v3(*p)).collect()
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZones {
    set: ZoneSet,
}

#[godot_api]
impl GSSimZones {
    /// Forgets every zone and lift (a new course).
    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimZones.clear");
        self.set.clear();
    }

    /// Adds to [param group] the box that holds a point when `inverse * (point - at)` is within
    /// [param bounds]: low x, y, z, then high x, y, z. False, adding nothing, when it is not six numbers or
    /// the group is out of range.
    #[func]
    fn add_zone(
        &mut self,
        group: i64,
        inverse: Basis,
        at: Vector3,
        bounds: PackedFloat64Array,
    ) -> bool {
        crate::calls::hit("GSSimZones.add_zone");
        let &[lx, ly, lz, hx, hy, hz] = bounds.as_slice() else {
            return false;
        };
        self.set.add(
            group,
            Zone {
                inverse: inverse.rows.map(v3),
                at: v3(at),
                low: [lx, ly, lz],
                high: [hx, hy, hz],
            },
        )
    }

    /// What is added to a point before [param group] is asked: a runner's middle over its feet.
    #[func]
    fn set_lift(&mut self, group: i64, lift: Vector3) -> bool {
        crate::calls::hit("GSSimZones.set_lift");
        self.set.set_lift(group, v3(lift))
    }

    #[func]
    fn count(&self, group: i64) -> i64 {
        crate::calls::hit("GSSimZones.count");
        self.set.count(group) as i64
    }

    /// The first zone of each group holding each point, or -1: `groups.size()` answers a point, in order.
    #[func]
    fn first_in(&self, points: PackedVector3Array, groups: PackedInt32Array) -> PackedInt32Array {
        crate::calls::hit("GSSimZones.first_in");
        let out = self.set.first_in(&list(&points), groups.as_slice());
        PackedInt32Array::from(out.as_slice())
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimCourseLegs {
    set: LegSet,
}

#[godot_api]
impl GSSimCourseLegs {
    /// Forgets every leg.
    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimCourseLegs.clear");
        self.set.clear();
    }

    /// Replaces the legs of [param group]: where each starts and ends. False, changing nothing, for lists of
    /// two lengths or a group out of range.
    #[func]
    fn set_legs(&mut self, group: i64, from: PackedVector3Array, to: PackedVector3Array) -> bool {
        crate::calls::hit("GSSimCourseLegs.set_legs");
        self.set.set(group, &list(&from), &list(&to))
    }

    #[func]
    fn count(&self, group: i64) -> i64 {
        crate::calls::hit("GSSimCourseLegs.count");
        self.set.count(group) as i64
    }

    /// The first leg of [param group], from index [param since] on, that starts nearer than
    /// the first of [param reach] flat to [param feet] and ends nearer than the second flat to a point of [param path], both
    /// within the third in height; or -1.
    #[func]
    fn leg_at(
        &self,
        group: i64,
        feet: Vector3,
        path: PackedVector3Array,
        reach: PackedFloat64Array,
        since: i64,
    ) -> i64 {
        crate::calls::hit("GSSimCourseLegs.leg_at");
        let &[start, end, height] = reach.as_slice() else {
            return -1;
        };
        let reach = Reach { start, end, height };
        i64::from(self.set.leg_at(group, v3(feet), &list(&path), reach, since))
    }
}
