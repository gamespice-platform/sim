//! `GSSimCourseZones` and `GSSimHullVolumes`: the exact zone and brush-volume questions a tick asks
//! for every player (`gs_sim_zones`), for a game whose zones and volumes are static rows. The script
//! twins are game-airdrift's `airdrift_surf_course.gd` (`event_at`) and `airdrift_map_mechanics.gd`
//! (the box tests of `simulate`; what a volume does to a player stays there).

use godot::prelude::*;
use gs_sim_zones::{CourseZones, Hull, HullVolumes, Volume, Zone};

fn v3(v: Vector3) -> [f32; 3] {
    [v.x, v.y, v.z]
}

fn hull_of(b: Aabb) -> Hull {
    Hull {
        position: v3(b.position),
        size: v3(b.size),
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimCourseZones {
    course: CourseZones,
}

impl GSSimCourseZones {
    fn add(&mut self, goal: bool, zone: Zone) {
        if goal {
            self.course.goals.push(zone);
        } else {
            self.course.pits.push(zone);
        }
    }
}

#[godot_api]
impl GSSimCourseZones {
    /// Forgets every zone; a fall faster than [param stuck_fall] (positive, downward) is a pit.
    #[func]
    fn begin(&mut self, stuck_fall: f64) {
        crate::calls::hit("GSSimCourseZones.begin");
        self.course = CourseZones {
            stuck_fall,
            ..Default::default()
        };
    }

    /// Adds a box zone, a goal or a pit: [param from] is in it, [param to] is not.
    #[func]
    fn add_box(&mut self, goal: bool, from: Vector3, to: Vector3) {
        crate::calls::hit("GSSimCourseZones.add_box");
        self.add(
            goal,
            Zone::Box {
                from: v3(from),
                to: v3(to),
            },
        );
    }

    /// Adds a sphere zone, a goal or a pit, its surface included.
    #[func]
    fn add_sphere(&mut self, goal: bool, centre: Vector3, radius: f64) {
        crate::calls::hit("GSSimCourseZones.add_sphere");
        self.add(
            goal,
            Zone::Sphere {
                centre: v3(centre),
                radius,
            },
        );
    }

    /// The event of one body: 0 none, 1 in a goal, 2 in a pit or falling too fast, 3 under [param floor_y].
    #[func]
    fn event_of(&self, position: Vector3, velocity: Vector3, floor_y: f64) -> i64 {
        crate::calls::hit("GSSimCourseZones.event_of");
        i64::from(self.course.event_of(v3(position), velocity.y, floor_y))
    }

    /// [method event_of] for every body of a tick, a byte each; empty when the lists differ in length.
    #[func]
    fn events(
        &self,
        positions: PackedVector3Array,
        velocities: PackedVector3Array,
        floor_y: f64,
    ) -> PackedByteArray {
        crate::calls::hit("GSSimCourseZones.events");
        let (at, moving) = (positions.as_slice(), velocities.as_slice());
        if at.len() != moving.len() {
            return PackedByteArray::new();
        }
        let out: Vec<u8> = at
            .iter()
            .zip(moving)
            .map(|(p, v)| self.course.event_of(v3(*p), v.y, floor_y))
            .collect();
        PackedByteArray::from(out.as_slice())
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimHullVolumes {
    volumes: HullVolumes,
}

#[godot_api]
impl GSSimHullVolumes {
    /// Forgets every volume; feet within [param tolerance] metres of a top stand on it.
    #[func]
    fn begin(&mut self, tolerance: f64) {
        crate::calls::hit("GSSimHullVolumes.begin");
        self.volumes.clear();
        self.volumes.tolerance = tolerance;
    }

    /// Adds one volume at the end of [param kind] (0 to 31): stood on when [param stand], else touched by
    /// the hull. False when there is no such kind.
    #[func]
    fn add_box(&mut self, kind: i64, aabb: Aabb, stand: bool) -> bool {
        crate::calls::hit("GSSimHullVolumes.add_box");
        let volume = Volume {
            bounds: hull_of(aabb),
            stand,
        };
        usize::try_from(kind).is_ok_and(|k| self.volumes.add(k, volume))
    }

    #[func]
    fn count(&self) -> i64 {
        crate::calls::hit("GSSimHullVolumes.count");
        self.volumes.len() as i64
    }

    /// One bit per kind with a volume that [param hull] touches, or [param feet] stand on within
    /// [param reach] of its sides.
    #[func]
    fn touches(&self, hull: Aabb, feet: Vector3, reach: f64) -> i64 {
        crate::calls::hit("GSSimHullVolumes.touches");
        i64::from(self.volumes.touches(&hull_of(hull), v3(feet), reach))
    }

    /// The first volume of [param kind] that [method touches] would count, or -1.
    #[func]
    fn first_on(&self, kind: i64, hull: Aabb, feet: Vector3, reach: f64) -> i64 {
        crate::calls::hit("GSSimHullVolumes.first_on");
        usize::try_from(kind)
            .ok()
            .and_then(|k| self.volumes.first_on(k, &hull_of(hull), v3(feet), reach))
            .map_or(-1, |i| i as i64)
    }

    /// Every volume of [param kind] that [param hull] touches, in order; those stood on are left out.
    #[func]
    fn hits(&self, kind: i64, hull: Aabb) -> PackedInt32Array {
        crate::calls::hit("GSSimHullVolumes.hits");
        let out = usize::try_from(kind)
            .map(|k| self.volumes.hits(k, &hull_of(hull)))
            .unwrap_or_default();
        PackedInt32Array::from(out.as_slice())
    }
}
