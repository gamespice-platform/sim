//! The garage, use key and reliable requests all enter these same world rules.
use super::nodes::GSSimDeliveryNode;
use super::{
    choice,
    game::{dict, int},
    trip,
};
use crate::{
    game_frame::{num, obj},
    stock::Stock,
};
use godot::{classes::Script, prelude::*};
type Obj = Gd<Object>;
thread_local! {
    static RESULT: Option<Gd<Script>>=try_load::<Script>("res://addons/gs_core/core/gs_result.gd").ok();
    static ERROR: Option<Gd<Script>>=try_load::<Script>("res://addons/gs_core/core/gs_error.gd").ok();
}
fn instance(script: &Option<Gd<Script>>) -> Option<Obj> {
    script.as_ref()?.clone().call("new", &[]).try_to().ok()
}
fn result(value: Variant, error: Option<(&str, &str)>) -> Variant {
    let Some(mut result) = RESULT.with(instance) else {
        return Variant::nil();
    };
    if let Some((code, message)) = error {
        let Some(mut error) = ERROR.with(instance) else {
            return Variant::nil();
        };
        error.set("code", &code.to_variant());
        error.set("message", &message.to_variant());
        result.set("error", &error.to_variant());
    } else {
        result.set("ok", &true.to_variant());
        result.set("_value", &value);
    }
    result.to_variant()
}
fn success(value: impl ToGodot) -> Variant {
    result(value.to_variant(), None)
}
fn failure(code: &str, message: &str) -> Variant {
    result(Variant::nil(), Some((code, message)))
}
fn driver(game: &Obj, key: &StringName) -> Option<Obj> {
    dict(game, "drivers").get(key)?.try_to().ok()
}
fn field(args: &VarDictionary, key: &str) -> GString {
    args.get(key).map_or_else(GString::new, |v| v.stringify())
}
fn enabled(game: &Obj, name: &str) -> bool {
    obj(game, "config").is_some_and(|cfg| cfg.get(name).booleanize())
}
static WORLD: Stock = Stock::new(
    "dd_game.gd",
    &[
        "use",
        "in_lot",
        "restart",
        "respawn",
        "skip",
        "set_solo",
        "accept",
        "get_in",
        "get_out",
        "_to_course_start",
        "_put_on_foot",
        "_held",
        "_beside",
        "door_of",
        "walkable",
        "spawn_transform",
        "start_trip",
    ],
);
static FLASH: Stock = Stock::new(
    "dd_game_flashlight.gd",
    &["toggle_flashlight", "flashlight_conf"],
);
static TRIP: Stock = Stock::new("dd_trip.gd", &["reset_to_start"]);
pub(super) fn reset(trip: &mut Obj, hold: f64) {
    if !TRIP.extends(trip) || TRIP.own(trip) != 0 {
        trip.call("reset_to_start", vslice![hold]);
        return;
    }
    for name in [
        "state", "stage", "hint", "falls", "skips", "boulders", "paid",
    ] {
        trip.set(name, &0i64.to_variant());
    }
    for name in [
        "distance",
        "furthest",
        "flipped_for",
        "wreck_for",
        "hung_for",
        "seconds",
        "chaos_units",
    ] {
        trip.set(name, &0.0.to_variant());
    }
    trip.set("wait", &hold.to_variant());
    trip.set("cargo", &1.0.to_variant());
    trip.set("met", &VarDictionary::new().to_variant());
    trip.set("last_velocity", &Vector3::ZERO.to_variant());
    trip.set("accel", &Vector3::ZERO.to_variant());
}
fn on_road(game: &mut Obj, key: &StringName, action: &str, route: StringName) -> Variant {
    let Some(driver) = driver(game, key) else {
        return failure(
            "state",
            if action == "restart" {
                "Nobody by that key."
            } else {
                "You are not on a road."
            },
        );
    };
    let road = obj(&driver, "trip").filter(|_| obj(&driver, "truck").is_some());
    if action == "restart" {
        if !enabled(game, "allow_restart") {
            return failure("forbidden", "This server does not allow restarting a trip.");
        }
        if let Some(mut trip) = road {
            reset(
                &mut trip,
                obj(game, "config").map_or(0., |cfg| num(&cfg, "start_hold_seconds")),
            );
            trip::put_at(game, &driver, 0);
            return success(Variant::nil());
        }
        let course = if route.is_empty() {
            driver.get("picked_route").to::<StringName>()
        } else {
            route
        };
        if course.is_empty() || !dict(game, "gates").contains_key(&course) {
            return failure("state", "Pick a course in the lot first.");
        }
        return game.call("_to_course_start", vslice![driver, course]);
    }
    let Some(mut trip) = road else {
        return failure("state", "You are not on a road.");
    };
    if action == "respawn" {
        super::game::fall(game, &driver, &"respawn".to_variant());
        return success(Variant::nil());
    }
    if !enabled(game, "allow_skip") {
        return failure("forbidden", "This server does not allow skipping.");
    }
    let stage = int(&trip, "stage") + 1;
    if stage >= int(&trip, "stages") {
        return failure("state", "This is the last stage.");
    }
    let skips = int(&trip, "skips") + 1;
    trip.set("stage", &stage.to_variant());
    trip.set("skips", &skips.to_variant());
    trip.set("state", &1i64.to_variant());
    trip::put_at(game, &driver, stage);
    game.emit_signal("stage_reached", vslice![*key, stage]);
    success(stage)
}
fn solo(game: &mut Obj, key: &StringName, on: bool) -> Variant {
    let Some(mut driver) = driver(game, key) else {
        return failure("state", "Nobody by that key.");
    };
    if on && !enabled(game, "allow_solo") {
        return failure("forbidden", "This server does not allow solo.");
    }
    if driver.get("solo").booleanize() != on {
        driver.set("solo", &on.to_variant());
        trip::exceptions(game);
        game.emit_signal("solo_changed", vslice![*key, on]);
    }
    success(on)
}
fn flashlight(game: &mut Obj, key: &StringName) -> Variant {
    if !FLASH.extends(game) || FLASH.own(game) & 1 != 0 {
        return game.call("toggle_flashlight", vslice![*key]);
    }
    let Some(mut driver) = driver(game, key).filter(|p| !p.get("is_bot").booleanize()) else {
        return failure("state", "Nobody by that key.");
    };
    let cfg = obj(game, "flashlight_config")
        .filter(|_| FLASH.own(game) & 2 == 0)
        .or_else(|| game.call("flashlight_conf", &[]).try_to().ok());
    let allowed = cfg.is_some_and(|cfg| {
        let maps = cfg.get("allowed_maps").to::<PackedStringArray>();
        cfg.get("enabled").booleanize()
            && (maps.is_empty()
                || maps
                    .as_slice()
                    .contains(&game.get("mountain_id").stringify()))
    });
    if !allowed {
        return failure("forbidden", "No flashlight on this mountain.");
    }
    let on = !driver.get("flashlight").booleanize();
    driver.set("flashlight", &on.to_variant());
    game.emit_signal("flashlight_changed", vslice![*key, on]);
    success(on)
}
fn accept(game: &mut Obj, key: &StringName) -> Variant {
    let truck = driver(game, key)
        .filter(|d| !d.get("on_foot").booleanize() && obj(d, "trip").is_none())
        .and_then(|d| obj(&d, "truck"));
    let gate = truck.and_then(|truck| choice::gate(game, choice::position(&truck)));
    let Some(gate) = gate else {
        return failure("state", "Drive up to a route's gate first.");
    };
    game.call("start_trip", vslice![*key, gate.get("route_id")])
}
pub(crate) fn act(game: &mut Obj, key: &StringName, mut args: VarDictionary) -> Variant {
    let mut action = field(&args, "action").to_string();
    let hooks = WORLD.own(game);
    if action == "use" {
        if hooks & 1 != 0 {
            return game.call("use", vslice![*key]);
        }
        args = choice::account(game, &key.to_variant(), Vector3::INF);
        action = field(&args, "action").to_string();
        if action.is_empty() {
            let text = field(&args, "text").to_string();
            return failure(
                "state",
                if text.is_empty() {
                    "Nothing to use here."
                } else {
                    &text
                },
            );
        }
    } else if matches!(action.as_str(), "buy_truck" | "select_truck" | "upgrade")
        && !choice::in_lot(game, key)
    {
        return failure("forbidden", "Trucks are bought and upgraded in the lot.");
    }
    let truck = StringName::from(&field(&args, "truck"));
    let route = StringName::from(&field(&args, "route"));
    match action.as_str() {
        "start" => game.call("go_to_gate", vslice![*key, route]),
        "accept" if hooks & 64 == 0 => accept(game, key),
        "buy_truck" | "select_truck" => game.call(action.as_str(), vslice![*key, truck]),
        "drive" => game.call("drive_off", vslice![*key, truck]),
        "upgrade" => {
            let Some(mut bank) = obj(game, "bank") else {
                return failure("state", "Nobody by that key.");
            };
            let account = dict(&bank, "accounts")
                .get(key)
                .unwrap_or_else(|| bank.call("account", vslice![*key]))
                .to::<VarDictionary>();
            let own = StringName::from(&account.at("truck").stringify());
            game.call("buy_upgrade", vslice![*key, own, field(&args, "kind")])
        }
        "solo" => {
            let on = driver(game, key).is_none_or(|d| !d.get("solo").booleanize());
            if hooks & 32 != 0 {
                game.call("set_solo", vslice![*key, on])
            } else {
                solo(game, key, on)
            }
        }
        "restart" if hooks & 4 != 0 => game.call("restart", vslice![*key, route]),
        "respawn" if hooks & 8 != 0 => game.call("respawn", vslice![*key]),
        "skip" if hooks & 16 != 0 => game.call("skip", vslice![*key]),
        "restart" | "skip" | "respawn" => on_road(game, key, &action, route),
        "accept" | "get_in" | "get_out" => game.call(action.as_str(), vslice![*key]),
        "lot" => game.call("back_to_lot", vslice![*key]),
        "flashlight" => flashlight(game, key),
        "garage" => {
            game.call("end_trip", vslice![*key]);
            success(Variant::nil())
        }
        _ => failure("invalid", &format!("Nothing called '{action}'.")),
    }
}
#[godot_api(secondary)]
impl GSSimDeliveryNode {
    #[func(gd_self)]
    fn reset_trip(_this: Gd<Self>, mut trip: Obj, hold: f64) {
        reset(&mut trip, hold);
    }
    #[func(gd_self)]
    fn use_action(this: Gd<Self>, key: StringName) -> Variant {
        act(&mut this.upcast(), &key, vdict! {"action"=>"use"})
    }
    #[func(gd_self)]
    fn in_lot(this: Gd<Self>, key: StringName) -> bool {
        let _entered = crate::stock::entered(&this, "in_lot");
        choice::in_lot(&mut this.upcast(), &key)
    }
    /// What a garage button or a key asks for, answered by this world without a bridge.
    #[func(gd_self)]
    fn take_action(this: Gd<Self>, key: StringName, args: VarDictionary) -> Variant {
        act(&mut this.upcast(), &key, args)
    }
    #[func(gd_self)]
    fn respawn(this: Gd<Self>, key: StringName) -> Variant {
        on_road(&mut this.upcast(), &key, "respawn", StringName::default())
    }
    #[func(gd_self)]
    fn skip(this: Gd<Self>, key: StringName) -> Variant {
        on_road(&mut this.upcast(), &key, "skip", StringName::default())
    }
    #[func(gd_self)]
    fn restart_course(this: Gd<Self>, key: StringName, route: StringName) -> Variant {
        on_road(&mut this.upcast(), &key, "restart", route)
    }
    #[func(gd_self)]
    fn set_solo(this: Gd<Self>, key: StringName, on: bool) -> Variant {
        solo(&mut this.upcast(), &key, on)
    }
    #[func(gd_self)]
    fn accept(this: Gd<Self>, key: StringName) -> Variant {
        accept(&mut this.upcast(), &key)
    }
    #[func(gd_self)]
    fn toggle_flashlight(this: Gd<Self>, key: StringName) -> Variant {
        let _entered = crate::stock::entered(&this, "toggle_flashlight");
        flashlight(&mut this.upcast(), &key)
    }
}
