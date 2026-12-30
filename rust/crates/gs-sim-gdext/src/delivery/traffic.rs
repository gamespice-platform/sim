//! The oncoming cars of every road, once a tick, on the authority and on a mirror alike (`GSSimDeliveryTick.step_traffic`).

use godot::builtin::AnyDictionary;
use godot::classes::Node3D;
use godot::prelude::*;

use crate::names::{held, names, read, read_array, read_dict, write};
use crate::road::GSSimRoad;

names!(Keys {
    drivers,
    truck,
    trailer,
    points,
    step_traffic,
    car_at = "_car_at",
    cars = "_cars",
    cars_told = "_cars_told",
    native = "_native",
    native_size = "_native_size",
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
        let now = tick as f64 / tick_rate.max(1) as f64;
        for (_, road) in routes.iter_shared() {
            let Ok(mut road) = road.try_to::<Gd<Node3D>>() else {
                continue;
            };
            let origin = road.get_position();
            let near: PackedVector3Array = trucks.iter().map(|at| *at - origin).collect();
            let mut script = road.clone().upcast::<Object>();
            let points = read::<PackedVector3Array>(&script, &k.points);
            let built = read::<i64>(&script, &k.native_size) == points.len() as i64;
            let told = read::<bool>(&script, &k.cars_told);
            if read_array(&script, &k.cars).is_empty() {
                write(&mut script, &k.car_at, PackedVector3Array::new());
                continue;
            }
            let native = held::<GSSimRoad>(&script, &k.native);
            // The first tick after a build: the road hands over its samples and its cars itself.
            let (true, true, Some(mut native)) = (built, told, native) else {
                let rate = tick_rate.to_variant();
                let with = [tick.to_variant(), rate, near.to_variant()];
                road.call(&k.step_traffic, &with);
                continue;
            };
            let on_road = native.bind_mut().step_cars(now, near);
            write(&mut script, &k.car_at, on_road);
        }
    });
}
