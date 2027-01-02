//! The oncoming cars of every road, once a tick, on the authority and on a mirror alike (`GSSimDeliveryTick.step_traffic`).

use crate::game_frame::{float, num};
use crate::stock::Stock;
use godot::builtin::AnyDictionary;
use godot::classes::{AnimatableBody3D, Node3D};
type Obj = Gd<Object>;

static ROAD: Stock = Stock::new(
    "dd_route_base.gd",
    &[
        "road_native",
        "_build_road_native",
        "step_traffic",
        "_setup_cars",
    ],
);

pub(super) fn samples(road: &mut Obj) -> Variant {
    if !ROAD.extends(road) || ROAD.own(road) & 1 != 0 {
        return road.call("road_native", &[]);
    }
    let points = road.get("points").to::<PackedVector3Array>();
    if road.get("_native_size").to::<i64>() != points.len() as i64 {
        if ROAD.own(road) & 2 != 0 {
            road.call("_build_road_native", &[]);
        } else {
            let native = if points.is_empty() {
                Variant::nil()
            } else {
                let mut native = GSSimRoad::new_gd();
                native.bind_mut().set_samples(
                    points.clone(),
                    road.get("distances").to(),
                    road.get("yaws").to(),
                );
                native.to_variant()
            };
            road.set("_native", &native);
            road.set("_native_size", &(points.len() as i64).to_variant());
            road.set("_cars_told", &false.to_variant());
        }
    }
    road.get("_native")
}

fn setup(road: &mut Obj, mut native: Gd<GSSimRoad>) {
    if ROAD.own(road) & 8 != 0 {
        road.call("_setup_cars", vslice![native]);
        return;
    }
    let bodies = road.get("_cars").to::<Array<Gd<AnimatableBody3D>>>();
    let traffic = road.get("traffic").to::<godot::builtin::AnyArray>();
    let mut rows = PackedFloat64Array::new();
    for i in 0..bodies.len() {
        let row = traffic.at(i).to::<VarDictionary>();
        for name in ["from", "to", "speed", "phase", "lateral"] {
            rows.push(row.get(name).map_or(0., |value| float(&value)));
        }
    }
    let mut native = native.bind_mut();
    native.set_yield(-2., 14., 2.3);
    native.set_cars(
        bodies,
        rows,
        6.,
        1.,
        Vector3::new(0., num(road, "_lowest_y") as f32 - 110., 0.),
    );
}

pub(super) fn traffic(road: &mut Obj, tick: i64, rate: i64, trucks: PackedVector3Array) {
    if !ROAD.extends(road) || ROAD.own(road) & 4 != 0 {
        road.call("step_traffic", vslice![tick, rate, trucks]);
        return;
    }
    let native = samples(road).try_to::<Gd<GSSimRoad>>();
    let mut at = PackedVector3Array::new();
    if let Ok(mut native) = native
        && !road
            .get("_cars")
            .to::<godot::builtin::AnyArray>()
            .is_empty()
    {
        if !road.get("_cars_told").booleanize() {
            road.set("_cars_told", &true.to_variant());
            setup(road, native.clone());
        }
        at = native
            .bind_mut()
            .step_cars(tick as f64 / rate.max(1) as f64, trucks);
    }
    road.set("_car_at", &at.to_variant());
}

#[godot_api(secondary)]
impl GSSimDeliveryTick {
    #[func]
    fn road_samples(mut road: Obj) -> Variant {
        let _entered = crate::stock::entered(&road, "road_native");
        samples(&mut road)
    }
    #[func]
    fn traffic_tick(mut road: Obj, tick: i64, rate: i64, trucks: PackedVector3Array) {
        let _entered = crate::stock::entered(&road, "step_traffic");
        traffic(&mut road, tick, rate, trucks);
    }
}
use godot::prelude::*;

use super::tick::GSSimDeliveryTick;
use crate::names::{held, names, read_dict};
use crate::road::GSSimRoad;

names!(Keys {
    drivers,
    truck,
    trailer,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// Where every truck and trailer is, in the world.
fn bodies(k: &Keys, game: &Gd<Object>) -> Vec<Vector3> {
    let mut out = Vec::new();
    for (_, driver) in read_dict(game, &k.drivers).iter_shared() {
        let Ok(driver) = driver.try_to::<Gd<Object>>() else {
            continue;
        };
        for name in [&k.truck, &k.trailer] {
            if let Some(body) = held::<Node3D>(&driver, name)
                && body.is_inside_tree()
            {
                out.push(body.get_global_position());
            }
        }
    }
    out
}

/// Moves every road's cars on to `tick`, each stopping for a truck in its lane.
#[allow(clippy::cast_precision_loss)] // a tick number and a tick rate
pub(super) fn step(game: &Gd<Object>, routes: &AnyDictionary, tick: i64, tick_rate: i64) {
    KEYS.with(|k| {
        let trucks = bodies(k, game);
        for (_, road) in routes.iter_shared() {
            let Ok(road) = road.try_to::<Gd<Node3D>>() else {
                continue;
            };
            let origin = road.get_position();
            let near = trucks.iter().map(|at| *at - origin).collect();
            traffic(&mut road.upcast(), tick, tick_rate, near);
        }
    });
}
