//! The static zones and brush volumes of a map, asked for every player and bot of a tick
//! (`gs_sim_zones`): `GSSimCourseZones`, `GSSimHullVolumes` with a `GSSimHullRider` per player,
//! `GSSimRideBook`, `GSSimGuideLine` and `GSSimZoneIndex`. The script twins are game-airdrift's
//! `airdrift_surf_course.gd`, `airdrift_map_mechanics.gd` and `airdrift_bots.gd`, and gs-timer's
//! `gs_timer_zone_index.gd`. A move a volume asks for stays the caller's: its motor sweeps the hull.

use godot::prelude::*;
use gs_sim_zones::{
    Body, CourseZones, Effect, GuideLine, Hull, HullVolumes, Ride, RideRules, Rider, Rules, Volume,
    Zone,
};

pub(crate) fn v3(v: Vector3) -> [f32; 3] {
    [v.x, v.y, v.z]
}

pub(crate) fn gd(v: [f32; 3]) -> Vector3 {
    Vector3::new(v[0], v[1], v[2])
}

pub(crate) fn hull_of(b: Aabb) -> Hull {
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
    pub(crate) fn event_of(&self, position: Vector3, velocity: Vector3, floor_y: f64) -> i64 {
        crate::calls::hit("GSSimCourseZones.event_of");
        i64::from(self.course.event_of(v3(position), velocity.y, floor_y))
    }

    /// [method event_of] for every body of a tick, a byte each; empty when the lists differ in length.
    #[func]
    pub(crate) fn events(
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
    pub(crate) volumes: HullVolumes,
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
            effect: Effect::default(),
        };
        usize::try_from(kind).is_ok_and(|k| self.volumes.add(k, volume))
    }

    /// [method add_box] with what the volume does to a [GSSimHullRider]: [param push] in metres per second,
    /// [param amount] (gravity scale, damage or delay), and whether a push acts once, on entering or on leaving.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn add_effect(
        &mut self,
        kind: i64,
        aabb: Aabb,
        stand: bool,
        push: Vector3,
        amount: f64,
        once: bool,
        leave: bool,
    ) -> bool {
        crate::calls::hit("GSSimHullVolumes.add_effect");
        let volume = Volume {
            bounds: hull_of(aabb),
            stand,
            effect: Effect {
                push: v3(push),
                amount,
                once,
                leave,
            },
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

/// One player's memory of a [GSSimHullVolumes] whose rows were added with `add_effect`, in the kinds
/// push, gravity, conveyor, hurt and block (0 to 4).
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimHullRider {
    pub(crate) rider: Rider,
}

#[godot_api]
impl GSSimHullRider {
    #[func]
    fn reset(&mut self) {
        crate::calls::hit("GSSimHullRider.reset");
        self.rider.reset();
    }

    /// One tick, in bits: block sunk 1, hurt 2, pushed 4, carried 8, falls 16. With bit 4 only the pushes are answered: the caller moves the body, then asks [method rest].
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn step(
        &mut self,
        volumes: Gd<GSSimHullVolumes>,
        hull: Aabb,
        feet: Vector3,
        radius: f64,
        block_reach: f64,
        grounded: bool,
        tick: i64,
        lethal: f64,
        gravity: f64,
        delta: f64,
    ) -> i64 {
        crate::calls::hit("GSSimHullRider.step");
        let body = Body {
            hull: hull_of(hull),
            feet: v3(feet),
            radius,
            block_reach,
            grounded,
        };
        let rules = Rules {
            lethal,
            gravity,
            delta,
        };
        i64::from(
            self.rider
                .step(&volumes.bind().volumes, &body, tick, &rules),
        )
    }

    /// The tick after the pushes, with the hull it began with and the feet as the pushes left them.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn rest(
        &mut self,
        volumes: Gd<GSSimHullVolumes>,
        hull: Aabb,
        feet: Vector3,
        radius: f64,
        block_reach: f64,
        grounded: bool,
        lethal: f64,
        gravity: f64,
        delta: f64,
    ) -> i64 {
        crate::calls::hit("GSSimHullRider.rest");
        let body = Body {
            hull: hull_of(hull),
            feet: v3(feet),
            radius,
            block_reach,
            grounded,
        };
        let rules = Rules {
            lethal,
            gravity,
            delta,
        };
        i64::from(self.rider.rest(&volumes.bind().volumes, &body, &rules))
    }

    /// The block under the feet after a conveyor moved them: 1 when it has sunk, else 0.
    #[func]
    fn block(
        &mut self,
        volumes: Gd<GSSimHullVolumes>,
        hull: Aabb,
        feet: Vector3,
        block_reach: f64,
        grounded: bool,
        delta: f64,
    ) -> i64 {
        crate::calls::hit("GSSimHullRider.block");
        let body = Body {
            hull: hull_of(hull),
            feet: v3(feet),
            radius: block_reach,
            block_reach,
            grounded,
        };
        i64::from(self.rider.block(&volumes.bind().volumes, &body, delta))
    }

    /// The once pushes of the last [method step], in the order they are added.
    #[func]
    fn impulses(&self) -> PackedVector3Array {
        crate::calls::hit("GSSimHullRider.impulses");
        self.rider.impulses.iter().map(|v| gd(*v)).collect()
    }

    /// The velocity to move by this tick, not the player's own; zero when no push holds them.
    #[func]
    fn base(&self) -> Vector3 {
        crate::calls::hit("GSSimHullRider.base");
        gd(self.rider.base)
    }

    /// The push just left, now the player's own velocity; zero when there was none.
    #[func]
    fn carry(&self) -> Vector3 {
        crate::calls::hit("GSSimHullRider.carry");
        gd(self.rider.carry)
    }

    /// The conveyor's velocity, after bit 8.
    #[func]
    fn belt(&self) -> Vector3 {
        crate::calls::hit("GSSimHullRider.belt");
        gd(self.rider.belt)
    }

    /// What to add to the upward speed, after bit 16.
    #[func]
    fn fall(&self) -> f64 {
        crate::calls::hit("GSSimHullRider.fall");
        self.rider.fall
    }

    /// The hurt volume or block last reported, or -1.
    #[func]
    fn last(&self) -> i64 {
        crate::calls::hit("GSSimHullRider.last");
        self.rider.last
    }
}

/// How each bot's ride on a course goes, a slot per bot, judged and booked for a whole list at a time.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimRideBook {
    rules: RideRules,
    rides: Vec<Option<Ride>>,
}

/// Numbers in a [method GSSimRideBook.row].
const ROW: usize = 15;

impl GSSimRideBook {
    fn ride(&mut self, slot: i64) -> Option<&mut Ride> {
        self.rides.get_mut(usize::try_from(slot).ok()?)?.as_mut()
    }

    /// Whether the ride in `slot` ends at `at` with the course's `event`, counted when it does. `wedged` is a game's own
    /// answer to [method GSSimRideBook.wedged].
    pub(crate) fn over(&mut self, slot: i64, at: Vector3, event: u8, wedged: Option<bool>) -> bool {
        let rules = self.rules;
        self.ride(slot).is_some_and(|r| match wedged {
            Some(wedged) => r.end(event, wedged, &rules),
            None => r.judge(v3(at), event, &rules),
        })
    }
}

#[godot_api]
impl GSSimRideBook {
    /// The rules in force; the rides stay. A ride ends after [param limit] ticks, or after
    /// [param settle_ticks] within [param settle_radius] metres of one spot.
    #[func]
    pub(crate) fn begin(
        &mut self,
        start: Vector3,
        limit: i64,
        settle_ticks: i64,
        settle_radius: f64,
        tick_rate: i64,
    ) {
        crate::calls::hit("GSSimRideBook.begin");
        self.rules = RideRules {
            start: v3(start),
            limit,
            settle_ticks,
            settle_radius,
            tick_rate,
        };
    }

    /// A slot with nothing booked.
    #[func]
    pub(crate) fn add(&mut self) -> i64 {
        crate::calls::hit("GSSimRideBook.add");
        let slot = self.rides.iter().position(Option::is_none);
        let slot = slot.unwrap_or_else(|| {
            self.rides.push(None);
            self.rides.len() - 1
        });
        self.rides[slot] = Some(Ride::default());
        slot as i64
    }

    #[func]
    fn remove(&mut self, slot: i64) {
        crate::calls::hit("GSSimRideBook.remove");
        if let Some(row) = usize::try_from(slot)
            .ok()
            .and_then(|i| self.rides.get_mut(i))
        {
            *row = None;
        }
    }

    /// Counts what [param events] (a course's) ended and answers a byte per slot, 1 when its ride is over;
    /// a slot of -1 is skipped. Empty when the lists differ in length.
    #[func]
    fn judge(
        &mut self,
        slots: PackedInt32Array,
        positions: PackedVector3Array,
        events: PackedByteArray,
    ) -> PackedByteArray {
        crate::calls::hit("GSSimRideBook.judge");
        let (at, events) = (positions.as_slice(), events.as_slice());
        if slots.len() != at.len() || events.len() != at.len() {
            return PackedByteArray::new();
        }
        let rules = self.rules;
        let mut out = Vec::with_capacity(at.len());
        for ((slot, p), event) in slots.as_slice().iter().zip(at).zip(events) {
            let ride = self.ride(i64::from(*slot));
            out.push(u8::from(
                ride.is_some_and(|r| r.judge(v3(*p), *event, &rules)),
            ));
        }
        PackedByteArray::from(out.as_slice())
    }

    /// Books a command for each slot, with what it cost in microseconds. False when the lists differ in length.
    #[func]
    fn drove(
        &mut self,
        slots: PackedInt32Array,
        positions: PackedVector3Array,
        spent: PackedInt64Array,
    ) -> bool {
        crate::calls::hit("GSSimRideBook.drove");
        let (at, spent) = (positions.as_slice(), spent.as_slice());
        if slots.len() != at.len() || spent.len() != at.len() {
            return false;
        }
        let rules = self.rules;
        for ((slot, p), usec) in slots.as_slice().iter().zip(at).zip(spent) {
            if let Some(ride) = self.ride(i64::from(*slot)) {
                ride.drove(v3(*p), *usec, &rules);
            }
        }
        true
    }

    /// [method drove] for one slot.
    #[func]
    pub(crate) fn drove_one(&mut self, slot: i64, position: Vector3, spent: i64) {
        crate::calls::hit("GSSimRideBook.drove_one");
        let rules = self.rules;
        if let Some(ride) = self.ride(slot) {
            ride.drove(v3(position), spent, &rules);
        }
    }

    /// Whether the bot in [param slot] has settled on one spot for too long, seen now at [param position].
    #[func]
    fn wedged(&mut self, slot: i64, position: Vector3) -> bool {
        crate::calls::hit("GSSimRideBook.wedged");
        let rules = self.rules;
        self.ride(slot)
            .is_some_and(|r| r.wedged(v3(position), &rules))
    }

    /// Ticks, rides, arrived, fell, stuck, usec, worst usec, driven, best, far, far this ride, the anchor
    /// (x, y, z; INF for none) and its tick. Empty for no such slot.
    #[func]
    fn row(&mut self, slot: i64) -> PackedFloat64Array {
        crate::calls::hit("GSSimRideBook.row");
        let Some(r) = self.ride(slot) else {
            return PackedFloat64Array::new();
        };
        let anchor = r.anchor.unwrap_or([f32::INFINITY; 3]).map(f64::from);
        let out: [f64; ROW] = [
            r.ticks as f64,
            r.rides as f64,
            r.arrived as f64,
            r.fell as f64,
            r.stuck as f64,
            r.usec as f64,
            r.worst_usec as f64,
            r.driven as f64,
            r.best,
            r.far,
            r.far_ride,
            anchor[0],
            anchor[1],
            anchor[2],
            r.anchor_tick as f64,
        ];
        PackedFloat64Array::from(out.as_slice())
    }

    /// Writes a [method row]. False when it is not one, or there is no such slot.
    #[func]
    fn set_row(&mut self, slot: i64, row: PackedFloat64Array) -> bool {
        crate::calls::hit("GSSimRideBook.set_row");
        let v = row.as_slice();
        if v.len() != ROW {
            return false;
        }
        let Some(ride) = self.ride(slot) else {
            return false;
        };
        let anchor = [v[11] as f32, v[12] as f32, v[13] as f32];
        *ride = Ride {
            ticks: v[0] as i64,
            rides: v[1] as i64,
            arrived: v[2] as i64,
            fell: v[3] as i64,
            stuck: v[4] as i64,
            usec: v[5] as i64,
            worst_usec: v[6] as i64,
            driven: v[7] as i64,
            best: v[8],
            far: v[9],
            far_ride: v[10],
            anchor: (anchor != [f32::INFINITY; 3]).then_some(anchor),
            anchor_tick: v[14] as i64,
        };
        true
    }
}

/// A course's guide polyline, asked where a point is along it on the floor plan.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimGuideLine {
    line: GuideLine,
}

#[godot_api]
impl GSSimGuideLine {
    #[func]
    fn set_points(&mut self, points: PackedVector3Array) {
        crate::calls::hit("GSSimGuideLine.set_points");
        self.line.points = points.as_slice().iter().map(|p| v3(*p)).collect();
    }

    /// Metres along the line at its nearest place to [param position].
    #[func]
    pub(crate) fn progress(&self, position: Vector3) -> f64 {
        crate::calls::hit("GSSimGuideLine.progress");
        self.line.progress(v3(position))
    }

    /// The line's height at that place; [param position]'s own without a line.
    #[func]
    pub(crate) fn height(&self, position: Vector3) -> f64 {
        crate::calls::hit("GSSimGuideLine.height");
        self.line.height(v3(position))
    }
}

/// Which of a set's zones a point is in: gs-timer's `GSTimerZoneIndex` without its grid.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZoneIndex {
    zones: Vec<Zone>,
}

#[godot_api]
impl GSSimZoneIndex {
    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimZoneIndex.clear");
        self.zones.clear();
    }

    /// Adds a box, [param from] in it and [param to] not, and returns its index.
    #[func]
    fn add_box(&mut self, from: Vector3, to: Vector3) -> i64 {
        crate::calls::hit("GSSimZoneIndex.add_box");
        self.zones.push(Zone::Box {
            from: v3(from),
            to: v3(to),
        });
        self.zones.len() as i64 - 1
    }

    /// Adds a sphere, its surface included, and returns its index.
    #[func]
    fn add_sphere(&mut self, centre: Vector3, radius: f64) -> i64 {
        crate::calls::hit("GSSimZoneIndex.add_sphere");
        self.zones.push(Zone::Sphere {
            centre: v3(centre),
            radius,
        });
        self.zones.len() as i64 - 1
    }

    /// The indices of the zones holding [param point], in the order they were added.
    #[func]
    pub(crate) fn zones_at(&self, point: Vector3) -> PackedInt32Array {
        crate::calls::hit("GSSimZoneIndex.zones_at");
        let p = v3(point);
        let held = self.zones.iter().enumerate();
        held.filter(|(_, z)| z.contains(p))
            .map(|(i, _)| i as i32)
            .collect()
    }
}
