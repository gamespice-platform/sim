//! DdGame's authoritative and mirror clocks, hands-off driving and the
//! ordered consequences of a trip. No Rust object is borrowed when a game
//! event can start, end or replace a trip.
use super::stand_in::GSSimDeliveryStandIns;
use super::tick::GSSimDeliveryTick;
use crate::game_frame::{float, num, obj};
use crate::stock::Stock;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;
type Obj = Gd<Object>;

static GAME: Stock = Stock::new(
    "dd_game.gd",
    &[
        "step",
        "_refresh_weather",
        "_on_tick_event",
        "_on_stand_in_asks",
        "_fall",
        "can_be_harmed",
        "_deliver",
        "roaming",
    ],
);
static TOY: Stock = Stock::new("gs_prop_toy_box.gd", &["count"]);
static HAZARDS: Stock = Stock::new("dd_disasters.gd", &["step_hazards"]);

#[cfg(feature = "vehicle")]
pub(super) fn grip(truck: &mut Obj, grip: f64) {
    static TRUCK: Stock = Stock::new("dd_truck.gd", &["set_grip"]);
    if !TRUCK.extends(truck) || TRUCK.own(truck) != 0 {
        truck.call("set_grip", vslice![grip]);
        return;
    }
    let Some(mut chassis) = obj(truck, "chassis") else {
        return;
    };
    if (num(truck, "grip") - grip).abs() < 1e-5 {
        return;
    }
    truck.set("grip", &grip.to_variant());
    if let Some(mut tunables) = obj(&chassis, "tunables") {
        tunables.set(
            "friction_slip",
            &(num(truck, "base_friction") * grip).to_variant(),
        );
        crate::vehicle::wheeled::apply(&mut chassis);
    }
}

pub(super) fn int(of: &Obj, key: &str) -> i64 {
    of.get(key).try_to().unwrap_or_default()
}
pub(super) fn dict(of: &Obj, key: &str) -> AnyDictionary {
    of.get(key)
        .try_to()
        .unwrap_or_else(|_| crate::any_dict::no_dict())
}
pub(crate) use super::action::act;
pub(super) fn driver(game: &Obj, key: &Variant) -> Option<Obj> {
    dict(game, "drivers").get(key)?.try_to().ok()
}

pub(crate) fn step(game: &mut Obj, delta: f64) {
    if !GAME.extends(game) || GAME.own(game) & 1 != 0 {
        game.call("step", vslice![delta]);
        return;
    }
    let tick = int(game, "tick") + 1;
    let now = num(game, "_now") + delta;
    game.set("tick", &tick.to_variant());
    game.set("_now", &now.to_variant());
    if GAME.own(game) & 2 != 0 {
        game.call("_refresh_weather", vslice![false]);
    } else {
        super::weather::refresh(game, false);
    }
    let Ok(mut native) = game.get("_native_tick").try_to::<Gd<GSSimDeliveryTick>>() else {
        return;
    };
    let routes = dict(game, "routes");
    let rate = int(game, "tick_rate");
    super::traffic::step(game, &routes, tick, rate);
    if !game.get("authoritative").booleanize() {
        return;
    }
    if let Ok(mut stand_ins) = game
        .get("_native_stand_ins")
        .try_to::<Gd<GSSimDeliveryStandIns>>()
    {
        let rows = stand_ins.bind_mut().step(game.clone(), delta);
        for row in rows.iter_shared() {
            if GAME.own(game) & 8 != 0 {
                game.call("_on_stand_in_asks", &[row]);
            } else if let Ok(row) = row.try_to::<VarArray>() {
                stand_in(game, &row);
            }
        }
    }
    let rows = {
        let mut native = native.bind_mut();
        native.follow_routes(int(game, "seed_value"), dict(game, "routes"));
        native.step(game.clone(), delta)
    };
    for row in rows.iter_shared() {
        if GAME.own(game) & 4 != 0 {
            game.call("_on_tick_event", &[row]);
        } else if let Ok(row) = row.try_to::<VarArray>() {
            event(game, &row);
        }
    }
    if let Some(mut disasters) = obj(game, "disasters") {
        if !HAZARDS.extends(&disasters) || HAZARDS.own(&disasters) != 0 {
            disasters.call("step_hazards", vslice![delta]);
        } else if let Ok(native) = disasters
            .get("_native")
            .try_to::<Gd<super::hazards::GSSimDeliveryHazards>>()
        {
            super::hazards::GSSimDeliveryHazards::step(native, disasters, delta);
        }
    }
    if let Some(mut toys) = obj(game, "toys") {
        let has = if TOY.extends(&toys) && TOY.own(&toys) == 0 {
            toys.get("toys")
                .try_to::<AnyArray>()
                .is_ok_and(|v| !v.is_empty())
        } else {
            float(&toys.call("count", &[])) > 0.
        };
        if has && delta > 0. {
            native
                .bind_mut()
                .push_walkers(game.clone(), delta, toys.clone());
            crate::toy_box::advance(&mut toys, delta);
        }
    }
}

fn park(game: &mut Obj, driver: &Obj, seated: bool) {
    game.call("_remove_truck", vslice![*driver]);
    if !game.call("_park", vslice![*driver, seated]).booleanize() {
        let spawn = game.call("spawn_transform", vslice![*driver]);
        game.call("_put_on_foot", vslice![*driver, spawn]);
    }
    game.emit_signal("put_back", vslice![driver.get("key")]);
}

fn stand_in(game: &mut Obj, row: &VarArray) {
    let key = row.at(1);
    let Some(mut driver) = driver(game, &key) else {
        return;
    };
    match row.at(0).stringify().to_string().as_str() {
        "start" => {
            game.call("start_trip", vslice![key, row.at(2)]);
        }
        "end" => {
            game.call("end_trip", vslice![key]);
            driver.set("idle", &1.0.to_variant());
        }
        "walk" => {
            game.call("walk", vslice![key, row.at(2), row.at(3)]);
        }
        "board" => {
            let roaming = if GAME.own(game) & 128 != 0 {
                game.call("roaming", vslice![driver]).booleanize()
            } else {
                obj(&driver, "truck").is_some() && obj(&driver, "trip").is_none()
            };
            let done = if roaming {
                game.call("get_in", vslice![key])
            } else {
                let Some(mut bank) = obj(game, "bank") else {
                    return;
                };
                let account = bank.call("account", vslice![key]).to::<VarDictionary>();
                game.call(
                    "drive_off",
                    vslice![
                        key,
                        account.get("truck").unwrap_or_default().to::<StringName>()
                    ],
                )
            };
            let ok = done
                .try_to::<Obj>()
                .is_ok_and(|result| result.get("ok").booleanize());
            driver.set("idle", &(if ok { 1.0 } else { 3.0 }).to_variant());
        }
        "accept" => {
            game.call("accept", vslice![key]);
            driver.set("bot_planned", &Variant::nil());
        }
        "lost" => park(game, &driver, true),
        _ => {}
    }
}

pub(super) fn fall(game: &mut Obj, driver: &Obj, why: &Variant) {
    if GAME.own(game) & 16 != 0 {
        game.call("_fall", vslice![*driver, *why]);
        return;
    }
    let (Some(mut trip), Some(config)) = (obj(driver, "trip"), obj(game, "config")) else {
        return;
    };
    let key = driver.get("key");
    let harm = if GAME.own(game) & 32 != 0 {
        game.call("can_be_harmed", vslice![key]).booleanize()
    } else {
        let gate = game.get("harm_gate").to::<Callable>();
        !gate.is_valid() || gate.call(std::slice::from_ref(&key)).booleanize()
    };
    if harm {
        let falls = int(&trip, "falls") + 1;
        let cargo = (num(&trip, "cargo") - num(&config, "fall_cargo_loss")).max(0.);
        trip.set("falls", &falls.to_variant());
        trip.set("cargo", &cargo.to_variant());
    }
    trip.set("state", &2_i64.to_variant());
    trip.set("wait", &config.get("respawn_seconds"));
    trip.set("flipped_for", &0.0.to_variant());
    trip.set("hung_for", &0.0.to_variant());
    game.emit_signal("fell", vslice![key, *why]);
}

fn event(game: &mut Obj, row: &VarArray) {
    let key = row.at(1);
    let kind = row.at(0).stringify().to_string();
    match kind.as_str() {
        "bridges" => {
            game.emit_signal("bridge_moved", vslice![key, row.at(2)]);
            return;
        }
        "boulder" => {
            let Some(mut road) = dict(game, "routes")
                .get(&key)
                .and_then(|v| v.try_to::<Obj>().ok())
            else {
                return;
            };
            let sites = road.get("boulder_sites").to::<AnyArray>();
            let Some(site) = sites.get(row.at(2).to::<i64>() as usize) else {
                return;
            };
            super::boulder::drop(game, &key, &mut road, &site, float(&row.at(3)));
            return;
        }
        "boulder_gone" => {
            dict(game, "boulders").remove(&key);
            if let Ok(mut body) = key.try_to::<Gd<Node>>()
                && body.is_instance_valid()
            {
                game.emit_signal("boulder_gone", vslice![body]);
                body.queue_free();
            }
            return;
        }
        _ => {}
    }
    let Some(driver) = driver(game, &key) else {
        return;
    };
    match kind.as_str() {
        "stage" => {
            game.emit_signal("stage_reached", vslice![key, row.at(2)]);
        }
        "put_at" => {
            if let Some(trip) = obj(&driver, "trip") {
                super::trip::put_at(game, &driver, int(&trip, "stage"));
                game.emit_signal("put_back", vslice![key]);
            }
        }
        "unghost" => {
            super::trip::exceptions(game);
        }
        "fall" => fall(game, &driver, &row.at(2)),
        "deliver" => {
            super::trip::deliver(game, &driver);
        }
        "respawn" => park(game, &driver, !driver.get("on_foot").booleanize()),
        "crash" => {
            game.call("_on_crashed", vslice![driver]);
        }
        _ => {}
    }
}

#[godot_api(secondary)]
impl GSSimDeliveryTick {
    #[cfg(feature = "vehicle")]
    #[func]
    fn truck_grip(mut truck: Obj, value: f64) {
        let _entered = crate::stock::entered(&truck, "set_grip");
        grip(&mut truck, value);
    }

    #[func]
    fn run_world(mut game: Obj, delta: f64) {
        let _entered = crate::stock::entered(&game, "step");
        step(&mut game, delta);
    }

    #[func]
    pub(super) fn physics(mut game: Obj, delta: f64) {
        let hold = game.get("hold_clock").to::<Callable>();
        if hold.is_valid() && hold.call(&[]).booleanize() {
            return;
        }
        step(&mut game, delta);
    }

    #[func]
    fn tick_event(mut game: Obj, row: VarArray) {
        event(&mut game, &row);
    }

    #[func]
    fn stand_in_event(mut game: Obj, row: VarArray) {
        stand_in(&mut game, &row);
    }

    #[func]
    fn fall(mut game: Obj, driver: Obj, why: GString) {
        let _entered = crate::stock::entered(&game, "_fall");
        fall(&mut game, &driver, &why.to_variant());
    }
}
