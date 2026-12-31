//! `GSSimRoad`: a route's centreline samples and the oncoming cars on it, for mg-dangerous-delivery.
//!
//! The route writes its samples once after it is built (`set_samples`), the yield rule's numbers
//! (`set_yield`) and its cars (`set_cars`); then one `step_cars` a tick drives every car, looks for
//! the trucks in its lane and writes its body. The arithmetic is `gs_sim_road`'s.

use godot::classes::AnimatableBody3D;
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_road::{Road, Yield};

/// One route's centreline and the asks over it.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimRoad {
    road: Road,
    trucks: Vec<Vec3>,
    cars: Vec<Car>,
    gap: f64,
    lift: f32,
    parked: Vector3,
}

#[godot_api]
impl GSSimRoad {
    /// Holds the route's samples: [param points], [param distances] and [param yaws], one each per
    /// sample. Counts that differ are an error and hold nothing (every ask then answers as an empty
    /// road).
    #[func]
    pub(crate) fn set_samples(
        &mut self,
        points: PackedVector3Array,
        distances: PackedFloat32Array,
        yaws: PackedFloat32Array,
    ) -> bool {
        crate::calls::hit("GSSimRoad.set_samples");
        self.road.points.clear();
        self.road.distances.clear();
        self.road.yaws.clear();
        if distances.len() != points.len() || yaws.len() != points.len() {
            godot_error!(
                "GSSimRoad.set_samples: {} points, {} distances, {} yaws",
                points.len(),
                distances.len(),
                yaws.len()
            );
            return false;
        }
        self.road.points = points.as_slice().iter().map(|p| v3(*p)).collect();
        self.road.distances = distances.as_slice().to_vec();
        self.road.yaws = yaws.as_slice().to_vec();
        true
    }

    /// How many samples are held.
    #[func]
    fn count(&self) -> i64 {
        crate::calls::hit("GSSimRoad.count");
        self.road.points.len() as i64
    }

    /// The yield rule: a car stops for a truck between [param behind] and [param ahead] metres
    /// ahead of it, nearer its lane's centre than [param lane].
    #[func]
    pub(crate) fn set_yield(&mut self, behind: f64, ahead: f64, lane: f64) {
        crate::calls::hit("GSSimRoad.set_yield");
        self.road.rule = Yield {
            behind,
            ahead,
            lane,
        };
    }

    /// `index_at_distance(d)`.
    #[func]
    pub(crate) fn index_at_distance(&self, d: f64) -> i64 {
        crate::calls::hit("GSSimRoad.index_at_distance");
        self.road.index_at_distance(d)
    }

    /// `nearest_index(position, hint)`.
    #[func]
    fn nearest_index(&self, position: Vector3, hint: i64) -> i64 {
        crate::calls::hit("GSSimRoad.nearest_index");
        self.road.nearest_index(v3(position), hint)
    }

    /// Holds the oncoming cars: their [param bodies], the numbers of each in [param rows] (from, to,
    /// speed, phase, lateral; metres along the road, one car after the other), the [param gap] in
    /// seconds between two runs, how high ([param lift]) a car's middle rides and where it waits
    /// ([param parked]) between runs.
    #[func]
    pub(crate) fn set_cars(
        &mut self,
        bodies: Array<Gd<AnimatableBody3D>>,
        rows: PackedFloat64Array,
        gap: f64,
        lift: f64,
        parked: Vector3,
    ) {
        crate::calls::hit("GSSimRoad.set_cars");
        self.cars = bodies
            .iter_shared()
            .zip(rows.as_slice().as_chunks::<5>().0.iter())
            .map(|(body, row)| Car {
                body,
                from: row[0],
                to: row[1],
                speed: row[2],
                phase: row[3],
                lateral: row[4],
                run: -1,
                d: 0.0,
                active: false,
                at: None,
            })
            .collect();
        self.gap = gap;
        self.lift = lift as f32;
        self.parked = parked;
    }

    /// Drives every car to [param now] seconds, each stopping for one of [param trucks]
    /// (route-local) in its lane. Returns where the cars on the road are.
    #[func]
    pub(crate) fn step_cars(&mut self, now: f64, trucks: PackedVector3Array) -> PackedVector3Array {
        crate::calls::hit("GSSimRoad.step_cars");
        self.trucks.clear();
        self.trucks.extend(trucks.as_slice().iter().map(|p| v3(*p)));
        let mut on_road = PackedVector3Array::new();
        for car in &mut self.cars {
            if !car.body.is_instance_valid() {
                continue;
            }
            car.advance(now, self.gap, &self.road, &self.trucks);
            if !car.active {
                if car.body.get_collision_layer() != 0 {
                    car.body.set_collision_layer(0);
                    car.body.set_visible(false);
                    car.body.set_position(self.parked);
                }
                continue;
            }
            let (at, yaw) = pose_at(&self.road, car.d);
            let right = gs_sim_road::right_of(yaw);
            let side = Vector3::new(right.x, right.y, right.z) * car.lateral as f32;
            let place = at + side + Vector3::new(0.0, self.lift, 0.0);
            let facing = Basis::from_axis_angle(Vector3::UP, yaw as f32 + std::f32::consts::PI);
            car.body.set_transform(Transform3D::new(facing, place));
            on_road.push(place);
            if car.body.get_collision_layer() == 0 {
                car.body.set_collision_layer(1);
                car.body.set_visible(true);
            }
        }
        on_road
    }
}

impl GSSimRoad {
    /// The samples, for the other native systems of the same game.
    pub(crate) fn road(&self) -> &Road {
        &self.road
    }
}

/// One oncoming car and where it is in its run.
struct Car {
    body: Gd<AnimatableBody3D>,
    from: f64,
    to: f64,
    speed: f64,
    phase: f64,
    lateral: f64,
    run: i64,
    d: f64,
    active: bool,
    at: Option<f64>,
}

impl Car {
    fn advance(&mut self, now: f64, gap: f64, road: &Road, trucks: &[Vec3]) {
        let travel = (self.to - self.from) / self.speed;
        let cycle = travel + gap;
        let x = now + self.phase * cycle;
        let run = (x / cycle).floor();
        let t = x - run * cycle;
        let dt = now - self.at.unwrap_or(now);
        self.at = Some(now);
        if self.run != run as i64 || !(0.0..=0.5).contains(&dt) {
            self.run = run as i64;
            self.active = t < travel;
            self.d = self.to - self.speed * t;
        } else if self.active {
            if !road.car_blocked(self.d, self.lateral, trucks) {
                self.d -= self.speed * dt;
            }
            self.active = self.d > self.from;
        }
    }
}

/// The road's place and yaw [param d] metres along, between two samples.
fn pose_at(road: &Road, d: f64) -> (Vector3, f64) {
    let count = road.points.len();
    if count < 2 {
        return (Vector3::ZERO, 0.0);
    }
    let after = road.distances.partition_point(|&x| f64::from(x) < d);
    let i = after.saturating_sub(1).min(count - 2);
    let (from, to) = (
        f64::from(road.distances[i]),
        f64::from(road.distances[i + 1]),
    );
    let part = ((d - from) / (to - from).max(0.001)).clamp(0.0, 1.0);
    let (a, b) = (road.points[i], road.points[i + 1]);
    let at = Vector3::new(a.x, a.y, a.z).lerp(Vector3::new(b.x, b.y, b.z), part as f32);
    let (yaw, next) = (f64::from(road.yaws[i]), f64::from(road.yaws[i + 1]));
    let turn = gs_sim_math::wrapf(next - yaw, -std::f64::consts::PI, std::f64::consts::PI);
    (at, yaw + turn * part)
}

fn v3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}
