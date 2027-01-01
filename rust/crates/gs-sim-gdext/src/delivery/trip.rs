//! A delivery's payment and the physical changes when a truck is placed
//! back at a checkpoint. The physics server sees the new transform now.
use crate::any_dict::AnyPush as _;
use super::game::{dict, int};
use super::tick::GSSimDeliveryTick;
use crate::game_frame::{float, num, obj};
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::classes::{
    Node3D, PhysicsBody3D, PhysicsServer3D, RigidBody3D, VehicleWheel3D,
    physics_server_3d::BodyState,
};
use godot::prelude::*;
type Obj = Gd<Object>;

static GAME: Stock = Stock::new(
    "dd_game.gd",
    &["_deliver", "_put_at", "_refresh_exceptions", "may_collide"],
);
static TRIP: Stock = Stock::new("dd_trip.gd", &["pay_now"]);
static BANK: Stock = Stock::new("dd_bank.gd", &["note_delivery", "account", "credit"]);
static ROUTE: Stock = Stock::new(
    "dd_route_base.gd",
    &[
        "checkpoint_distance",
        "index_at_distance",
        "transform_at",
        "length",
    ],
);
static TRUCK: Stock = Stock::new("dd_truck.gd", &["ride_height", "place", "_make_slosh"]);
static RULES: Stock = Stock::new("gs_player_body_rules.gd", &["blocks"]);

pub(super) fn pay(trip: &mut Obj, config: &Obj) -> i64 {
    if !TRIP.extends(trip) || TRIP.own(trip) != 0 {
        return trip.call("pay_now", vslice![*config]).to();
    }
    let mut amount = num(trip, "base_pay");
    amount *= 1. + num(config, "level_pay_step") * (int(trip, "level") - 1) as f64;
    amount *= num(trip, "truck_pay");
    amount *= num(trip, "cargo_pay");
    amount *= 1. + num(config, "chaos_pay") * num(trip, "chaos_units");
    if config.get("cargo_condition_pays").booleanize() {
        amount *= num(trip, "cargo").max(num(config, "minimum_pay_fraction"));
    }
    let skips = int(trip, "skips");
    if int(trip, "falls") == 0 && skips == 0 {
        amount *= 1. + num(config, "clean_run_bonus");
    }
    amount *= (1. - num(config, "skip_cost_fraction") * skips as f64).max(0.);
    amount.round() as i64
}

fn note(bank: &mut Obj, key: &Variant, route: &Variant, amount: i64, distance: f64, falls: i64) {
    if !BANK.extends(bank) || BANK.own(bank) != 0 {
        bank.call(
            "note_delivery",
            vslice![*key, *route, amount, distance, falls],
        );
        return;
    }
    let Some(mut account) = dict(bank, "accounts")
        .get(key)
        .and_then(|v| v.try_to::<VarDictionary>().ok())
    else {
        bank.call(
            "note_delivery",
            vslice![*key, *route, amount, distance, falls],
        );
        return;
    };
    let mut done = account.at("delivered").to::<AnyArray>();
    let name = route.stringify().to_variant();
    if !done.contains(&name) {
        done.push(&name);
    }
    let previous = |key: &str| account.get(key).map_or(0., |v| float(&v));
    let deliveries = previous("deliveries") as i64 + 1;
    let distance = previous("distance") + distance;
    let falls = previous("falls") as i64 + falls;
    let before = previous("money") as i64;
    let money = (before + amount).max(0);
    let earned = previous("earned") as i64 + amount.max(0);
    account.set("deliveries", deliveries);
    account.set("distance", distance);
    account.set("falls", falls);
    account.set("money", money);
    if amount > 0 {
        account.set("earned", earned);
    }
    let why = GString::from(&format!("delivery:{}", route.stringify()));
    bank.emit_signal("money_moved", vslice![*key, money - before, why]);
    bank.call("_changed", vslice![*key]);
}

pub(super) fn length(road: &mut Obj) -> f64 {
    if !ROUTE.extends(road) || ROUTE.own(road) & 8 != 0 {
        return float(&road.call("length", &[]));
    }
    road.get("distances")
        .to::<PackedFloat32Array>()
        .as_slice()
        .last()
        .map_or(0., |v| f64::from(*v))
}

pub(super) fn index(road: &mut Obj, d: f64) -> usize {
    if !ROUTE.extends(road) || ROUTE.own(road) & 2 != 0 {
        return road.call("index_at_distance", vslice![d]).to::<i64>() as usize;
    }
    super::traffic::samples(road)
        .try_to::<Gd<crate::road::GSSimRoad>>()
        .map_or(0, |native| native.bind().index_at_distance(d) as usize)
}

pub(super) fn deliver(game: &mut Obj, driver: &Obj) {
    if !GAME.extends(game) || GAME.own(game) & 1 != 0 {
        game.call("_deliver", vslice![*driver]);
        return;
    }
    let (Some(mut trip), Some(config), Some(mut bank)) =
        (obj(driver, "trip"), obj(game, "config"), obj(game, "bank"))
    else {
        return;
    };
    trip.set("state", &3_i64.to_variant());
    let paid = pay(&mut trip, &config);
    trip.set("paid", &paid.to_variant());
    let route = trip.get("route_id");
    let Some(mut road) = dict(game, "routes")
        .get(&route)
        .and_then(|v| v.try_to::<Obj>().ok())
    else {
        return;
    };
    let key = driver.get("key");
    note(
        &mut bank,
        &key,
        &route,
        paid,
        length(&mut road),
        int(&trip, "falls"),
    );
    game.emit_signal("delivered", vslice![key, route, paid]);
}

fn may_collide(game: &mut Obj, a: &Obj, b: &Obj) -> bool {
    if GAME.own(game) & 8 != 0 {
        return game.call("may_collide", vslice![*a, *b]).booleanize();
    }
    if !obj(game, "config").is_some_and(|config| config.get("trucks_collide").booleanize())
        || a.get("solo").booleanize()
        || b.get("solo").booleanize()
        || num(a, "ghost_until") > 0.
        || num(b, "ghost_until") > 0.
    {
        return false;
    }
    let Some(mut rules) = obj(game, "body_rules") else {
        return true;
    };
    if !rules.get("solid").booleanize() {
        return true;
    }
    let args = [a.get("key"), b.get("key")];
    if !RULES.extends(&rules) || RULES.own(&rules) != 0 {
        return rules.call("blocks", &args).booleanize();
    }
    let gate = rules.get("pair_fn").to::<Callable>();
    !gate.is_valid() || gate.call(&args).booleanize()
}

pub(super) fn exceptions(game: &mut Obj) {
    if !GAME.extends(game) || GAME.own(game) & 4 != 0 {
        game.call("_refresh_exceptions", &[]);
        return;
    }
    let mut road = Vec::new();
    for driver in dict(game, "drivers")
        .values_array()
        .iter_shared()
        .filter_map(|v| v.try_to::<Obj>().ok())
    {
        let Some(truck) =
            obj(&driver, "truck").and_then(|node| node.try_cast::<PhysicsBody3D>().ok())
        else {
            continue;
        };
        let trailer =
            obj(&driver, "trailer").and_then(|node| node.try_cast::<PhysicsBody3D>().ok());
        road.push((driver, [Some(truck), trailer]));
    }
    for (i, (a, first)) in road.iter().enumerate() {
        for (b, second) in &road[i + 1..] {
            let collide = may_collide(game, a, b);
            for one in first.iter().flatten() {
                for two in second.iter().flatten() {
                    if collide {
                        one.clone()
                            .remove_collision_exception_with(two);
                        two.clone()
                            .remove_collision_exception_with(one);
                    } else {
                        one.clone()
                            .add_collision_exception_with(two);
                        two.clone()
                            .add_collision_exception_with(one);
                    }
                }
            }
        }
    }
}

fn ride(truck: &mut Obj) -> f32 {
    if !TRUCK.extends(truck) || TRUCK.own(truck) & 1 != 0 {
        return float(&truck.call("ride_height", &[])) as f32;
    }
    let wheels = truck.get("_wheels").to::<Array<Gd<VehicleWheel3D>>>();
    wheels
        .iter_shared()
        .map(|w| w.get_suspension_rest_length() + w.get_radius() - w.get_position().y)
        .fold(0., f32::max)
}

fn place(truck: &mut Obj, at: Transform3D) {
    if !TRUCK.extends(truck) || TRUCK.own(truck) & 2 != 0 {
        truck.call("place", vslice![at]);
        return;
    }
    let Ok(mut body) = truck.clone().try_cast::<RigidBody3D>() else {
        return;
    };
    body.set_global_transform(at);
    body.set_linear_velocity(Vector3::ZERO);
    body.set_angular_velocity(Vector3::ZERO);
    let mut server = PhysicsServer3D::singleton();
    let rid = body.get_rid();
    server.body_set_state(rid, BodyState::TRANSFORM, &at.to_variant());
    server.body_set_state(rid, BodyState::LINEAR_VELOCITY, &Vector3::ZERO.to_variant());
    server.body_set_state(
        rid,
        BodyState::ANGULAR_VELOCITY,
        &Vector3::ZERO.to_variant(),
    );
    if TRUCK.own(truck) & 4 != 0 {
        truck.call("_make_slosh", &[]);
    } else {
        let mut slosh = super::slosh::GSSimTankSlosh::new_gd();
        slosh.set("mass", &truck.get("slosh_mass"));
        truck.set("slosh", &slosh.to_variant());
    }
    if let Some(chassis) = obj(truck, "chassis")
        && let Ok(mut line) = chassis
            .get("line")
            .try_to::<Gd<super::drive::GSSimDeliveryDrive>>()
    {
        line.bind_mut().reset();
    }
    truck.call("repair", &[]);
}

pub(super) fn put_at(game: &mut Obj, driver: &Obj, stage: i64) {
    if !GAME.extends(game) || GAME.own(game) & 2 != 0 {
        game.call("_put_at", vslice![*driver, stage]);
        return;
    }
    let (Some(mut trip), Some(mut truck), Some(config)) = (
        obj(driver, "trip"),
        obj(driver, "truck"),
        obj(game, "config"),
    ) else {
        return;
    };
    let route = trip.get("route_id");
    let Some(mut road) = dict(game, "routes")
        .get(&route)
        .and_then(|value| value.try_to::<Obj>().ok())
    else {
        return;
    };
    let d = if !ROUTE.extends(&road) || ROUTE.own(&road) & 1 != 0 {
        float(&road.call("checkpoint_distance", vslice![stage]))
    } else {
        let points = road.get("checkpoints").to::<PackedFloat32Array>();
        if stage <= 0 || points.is_empty() {
            4.
        } else {
            f64::from(points.as_slice()[(stage as usize).min(points.len()) - 1]) + 2.
        }
    };
    let lift = ride(&mut truck) + 0.02;
    let i = index(&mut road, d);
    let mut at = if !ROUTE.extends(&road) || ROUTE.own(&road) & 4 != 0 {
        road.call("transform_at", vslice![d, lift])
            .to::<Transform3D>()
    } else {
        let yaw = road.get("yaws").to::<PackedFloat32Array>().as_slice()[i];
        let point = road.get("points").to::<PackedVector3Array>().as_slice()[i];
        Transform3D::new(
            Basis::from_axis_angle(Vector3::UP, yaw),
            point + Vector3::UP * lift,
        )
    };
    at.origin += road.get("position").to::<Vector3>();
    place(&mut truck, at);
    if let Some(mut trailer) = obj(driver, "trailer") {
        trailer.call("rehitch", vslice![truck]);
    }
    trip.set("distance", &d.to_variant());
    let furthest = num(&trip, "furthest").max(d).to_variant();
    trip.set("furthest", &furthest);
    trip.set("hint", &(i as i64).to_variant());
    trip.set("last_velocity", &Vector3::ZERO.to_variant());
    if int(&trip, "state") != 0 {
        trip.set("state", &0_i64.to_variant());
        trip.set("wait", &0.4.to_variant());
    }
    driver.clone().set(
        "ghost_until",
        &(num(game, "_now") + num(&config, "ghost_seconds")).to_variant(),
    );
    exceptions(game);
    if let Some(mut pilot) = obj(driver, "autopilot") {
        let points = game.call("_global_points", vslice![route, d]);
        pilot.call("set_route", &[points]);
    }
}

#[godot_api(secondary)]
impl GSSimDeliveryTick {
    #[func]
    fn pay_now(mut trip: Obj, config: Obj) -> i64 {
        let _entered = crate::stock::entered(&trip, "pay_now");
        pay(&mut trip, &config)
    }
    #[func]
    fn deliver_trip(mut game: Obj, driver: Obj) {
        let _entered = crate::stock::entered(&game, "_deliver");
        deliver(&mut game, &driver);
    }
    #[func]
    fn place_trip(mut game: Obj, driver: Obj, stage: i64) {
        let _entered = crate::stock::entered(&game, "_put_at");
        put_at(&mut game, &driver, stage);
    }
    #[func]
    fn collision_exceptions(mut game: Obj) {
        let _entered = crate::stock::entered(&game, "_refresh_exceptions");
        exceptions(&mut game);
    }
    #[func]
    fn place_truck(mut truck: Obj, where_: Transform3D) {
        let _entered = crate::stock::entered(&truck, "place");
        place(&mut truck, where_);
    }
}
