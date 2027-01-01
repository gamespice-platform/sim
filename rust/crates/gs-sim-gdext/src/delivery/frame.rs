//! One client frame: pose the mirror, place all drivers, find the sky and
//! road beneath the camera, then render the local driver and the HUD.
mod camera;
use super::{
    game::{dict, int},
    input,
    tick::GSSimDeliveryTick,
    trip,
    view::GSSimDeliveryView,
};
use crate::game_frame::{float, num, obj};
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::classes::{Camera3D, GDScript, Input, Node3D, Os, RigidBody3D, input::MouseMode};
use godot::prelude::*;
use godot::tools::try_load;
type Obj = Gd<Object>;

static CLIENT: Stock = Stock::new(
    "dd_client.gd",
    &[
        "_trip_facts",
        "_drive_audio",
        "_sideways_speed",
        "_apply_pointer",
        "pointer_mode",
        "_flash_own_eye",
        "_present_flashlights",
        "_follow",
        "_follow_walker",
        "_spray",
        "_present_effects",
    ],
);
static TOUCH: Stock = Stock::new("dd_touch.gd", &["fit_left", "left_layout", "release_all"]);
static AUDIO: Stock = Stock::new("dd_audio.gd", &["listen_from", "on_route"]);
static TRUCK: Stock = Stock::new("dd_truck.gd", &["gauge", "forward_speed"]);
static ROAD: Stock = Stock::new("dd_route_base.gd", &["zone_at", "segment_at"]);
static WEATHER: Stock = Stock::new("gs_weather.gd", &["advance"]);

fn touch(client: &Obj) {
    let Some(mut touch) = obj(client, "touch") else {
        return;
    };
    let Some(mut left) = obj(&touch, "left") else {
        return;
    };
    if !TOUCH.extends(&touch) || TOUCH.own(&touch) & 3 != 0 {
        touch.call("fit_left", &[]);
    } else {
        let want = (258. * num(&left, "button_scale") + num(&left, "margin") * 2.).max(300.);
        if (num(&left, "offset_right") - want).abs() > 1e-5 {
            left.set("offset_right", &want.to_variant());
        }
    }
    let Some(mut right) = obj(&touch, "right") else {
        return;
    };
    let garage = obj(client, "garage").is_some_and(|g| g.get("visible").booleanize());
    if right.get("visible").booleanize() == garage {
        right.set("visible", &(!garage).to_variant());
        left.set("visible", &(!garage).to_variant());
        touch.call("release_all", &[]);
    }
}

pub(super) fn pointer(client: &mut Obj, me: &Option<Obj>, walking: bool) {
    if CLIENT.own(client) & 8 != 0 {
        client.call("_apply_pointer", &[]);
        return;
    }
    let web = Os::singleton().has_feature("web");
    let mut input = Input::singleton();
    let want = pointer_mode(client, me, walking);
    if input.get_mouse_mode() != want && !(web && want == MouseMode::CAPTURED) {
        input.set_mouse_mode(want);
    }
}

pub(super) fn pointer_mode(client: &mut Obj, me: &Option<Obj>, walking: bool) -> MouseMode {
    let web = Os::singleton().has_feature("web");
    if CLIENT.own(client) & 16 != 0 {
        match client.call("pointer_mode", &[]).to::<i64>() {
            1 => MouseMode::HIDDEN,
            2 => MouseMode::CAPTURED,
            3 => MouseMode::CONFINED,
            4 => MouseMode::CONFINED_HIDDEN,
            _ => MouseMode::VISIBLE,
        }
    } else {
        let menu = obj(client, "settings")
            .and_then(|settings| obj(&settings, "menu"))
            .is_some_and(crate::input_gates::screens);
        let typing = super::nodes::typing(client);
        let held = obj(client, "platform").is_some_and(|mut platform| {
            static PLATFORM: Stock = Stock::new("gs_game_client.gd", &["is_input_blocked"]);
            if PLATFORM.extends(&platform) && PLATFORM.own(&platform) == 0 {
                crate::game_frame::GSSimGameFrame::blocks(&mut platform)
            } else {
                platform.call("is_input_blocked", &[]).booleanize()
            }
        });
        if me.is_none()
            || obj(client, "garage").is_none_or(|garage| garage.get("visible").booleanize())
            || menu
            || typing
            || held
        {
            MouseMode::VISIBLE
        } else if walking {
            MouseMode::CAPTURED
        } else if me.as_ref().and_then(|me| obj(me, "truck")).is_none() {
            MouseMode::VISIBLE
        } else if web {
            MouseMode::HIDDEN
        } else {
            MouseMode::CAPTURED
        }
    }
}

fn gauge(truck: &mut Obj) -> VarDictionary {
    if !TRUCK.extends(truck) || TRUCK.own(truck) & 1 != 0 {
        return truck.call("gauge", &[]).to();
    }
    obj(truck, "chassis")
        .and_then(|chassis| {
            chassis
                .get("line")
                .try_to::<Gd<super::drive::GSSimDeliveryDrive>>()
                .ok()
        })
        .map_or_else(VarDictionary::new, |line| line.bind().gauge())
}

fn zone(road: &mut Obj, d: f64) -> GString {
    if !ROAD.extends(road) || ROAD.own(road) != 0 {
        return road.call("zone_at", vslice![d]).to();
    }
    let i = trip::index(road, d);
    let segments = road.get("segment_of").to::<PackedInt32Array>();
    let Some(index) = segments.as_slice().get(i) else {
        return GString::new();
    };
    dict(road, "doc")
        .get("segments")
        .and_then(|v| v.try_to::<AnyArray>().ok())
        .and_then(|rows| rows.get(*index as usize))
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .and_then(|row| row.get("zone"))
        .map_or_else(GString::new, |v| v.stringify())
}

fn real(d: &VarDictionary, key: &str, or: f64) -> f64 {
    d.get(key).map_or(or, |v| float(&v))
}

fn facts(client: &mut Obj, me: &Option<Obj>) -> VarDictionary {
    if CLIENT.own(client) & 1 != 0 {
        return client.call("_trip_facts", vslice![*me]).to();
    }
    let Some(me) = me.as_ref() else {
        return VarDictionary::new();
    };
    let Some(mut truck) = obj(me, "truck") else {
        return VarDictionary::new();
    };
    if !client.get("_offline").booleanize() {
        let Some(view) = obj(client, "bridge")
            .and_then(|bridge| bridge.get("trip_view").try_to::<VarDictionary>().ok())
        else {
            return VarDictionary::new();
        };
        if !view.get("on_road").is_some_and(|v| v.booleanize()) {
            return VarDictionary::new();
        }
        let mut out = view.duplicate_shallow();
        out.set("speed", input::speed(client, me));
        return out;
    }
    let Some(game) = obj(client, "game") else {
        return VarDictionary::new();
    };
    let mut out = trip_facts_of(&game, me);
    if out.is_empty() {
        return out;
    }
    let gauge = gauge(&mut truck);
    let idle = real(&gauge, "idle", 650.);
    let rev = ((real(&gauge, "rpm", idle) - idle)
        / (real(&gauge, "redline", 2500.) - idle).max(1.))
    .clamp(0., 1.);
    out.set("speed", input::speed(client, me));
    out.set("rev", rev);
    out
}

pub(super) fn trip_facts_of(game: &Obj, me: &Obj) -> VarDictionary {
    let Some(mut truck) = obj(me, "truck") else {
        return VarDictionary::new();
    };
    let Some(mut trip) = obj(me, "trip") else {
        return VarDictionary::new();
    };
    let Some(config) = obj(game, "config") else {
        return VarDictionary::new();
    };
    let route = trip.get("route_id");
    let Some(mut road) = dict(game, "routes")
        .get(&route)
        .and_then(|v| v.try_to::<Obj>().ok())
    else {
        return VarDictionary::new();
    };
    let distance = num(&trip, "distance");
    let name = zone(&mut road, distance);
    let zone = dict(&road, "doc")
        .get("zones")
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .and_then(|d| d.get(&name))
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .and_then(|d| d.get("name"))
        .map_or_else(GString::new, |v| v.stringify());
    let gauge = gauge(&mut truck);

    static CARGO: Stock = Stock::new("dd_cargo.gd", &["get_load"]);
    let cargo = obj(game, "cargo")
        .and_then(|mut cargo| {
            if !CARGO.extends(&cargo) || CARGO.own(&cargo) != 0 {
                return cargo
                    .call("get_load", vslice![trip.get("cargo_id")])
                    .try_to::<VarDictionary>()
                    .ok();
            }
            let loads = dict(&cargo, "loads");
            loads
                .get(&trip.get("cargo_id"))
                .or_else(|| loads.get("crates"))?
                .try_to::<VarDictionary>()
                .ok()
        })
        .and_then(|row| row.get("name"))
        .map_or_else(GString::new, |v| v.stringify());
    let state = ["hold", "driving", "fallen", "delivered"]
        .get(int(&trip, "state") as usize)
        .copied()
        .unwrap_or_default();
    vdict! {"stage"=>&trip.get("stage"),"stages"=>&trip.get("stages"),"fraction"=>distance/trip::length(&mut road).max(1.),
    "cargo"=>&trip.get("cargo"),"cargo_name"=>&cargo,"gear"=>real(&gauge,"gear",0.) as i64,
    "offer"=>trip::pay(&mut trip,&config),"state"=>state,
    "route"=>&route.stringify(),"distance"=>distance,"zone"=>&zone}
}

fn sideways(client: &mut Obj, me: &Option<Obj>, delta: f64) -> f64 {
    if CLIENT.own(client) & 4 != 0 {
        return client.call("_sideways_speed", vslice![*me]).to();
    }
    let Some(truck) = me
        .as_ref()
        .and_then(|me| obj(me, "truck"))
        .and_then(|truck| truck.try_cast::<Node3D>().ok())
    else {
        return 0.;
    };
    let position = truck.get_global_position();
    let step = position - client.get("_slide_from").to::<Vector3>();
    client.set("_slide_from", &position.to_variant());
    if delta <= 0. || f64::from(step.length()) > 200. * delta {
        return 0.;
    }
    f64::from(step.dot(truck.get_global_basis().col_a()).abs()) / delta
}

fn audio(
    client: &mut Obj,
    me: &Option<Obj>,
    facts: &VarDictionary,
    sky: &VarDictionary,
    at_wheel: bool,
    position: Vector3,
    delta: f64,
) {
    if CLIENT.own(client) & 2 != 0 {
        client.call("_drive_audio", vslice![*me, *facts, *sky, at_wheel]);
        return;
    }
    let Some(mut audio) = obj(client, "audio") else {
        return;
    };
    audio.set("driving", &at_wheel.to_variant());
    if AUDIO.own(&audio) & 1 != 0 {
        audio.call("listen_from", vslice![position]);
    } else if let Some(mut manager) = obj(&audio, "manager") {
        manager.set("listener_position", &position.to_variant());
    }
    if at_wheel {
        let speed = facts.get("speed").map_or_else(
            || me.as_ref().map_or(0., |me| input::speed(client, me)),
            |v| float(&v),
        );
        let driven = me
            .as_ref()
            .filter(|me| me.get("assisted").booleanize())
            .and_then(|me| obj(me, "command"))
            .or_else(|| obj(client, "command"));
        let throttle = driven.as_ref().map_or(0., |d| num(d, "throttle").abs());
        let braking = driven.as_ref().is_some_and(|d| num(d, "brake") > 0.1);
        audio.set("speed", &speed.to_variant());
        audio.set("throttle", &throttle.to_variant());
        audio.set("braking", &braking.to_variant());
        audio.set("slide", &sideways(client, me, delta).to_variant());
        audio.set("gear", &(real(facts, "gear", 0.) as i64).to_variant());
        audio.set("rev", &real(facts, "rev", 0.).to_variant());
        audio.set("weather", &sky.to_variant());
    }
    let route = facts
        .get("route")
        .map_or_else(StringName::default, |v| StringName::from(&v.stringify()));
    // The bed only changes with the road; an override is still asked every frame.
    let route = route.to_variant();
    if AUDIO.own(&audio) & 2 != 0 {
        audio.call("on_route", &[route]);
    } else if audio.get("bed_route") != route {
        audio.set("bed_route", &route);
        audio.call("on_route", &[route]);
    }
}

fn lights(
    client: &mut Obj,
    me: &Option<Obj>,
    camera: &Gd<Camera3D>,
    walker: Option<Gd<Node3D>>,
    walking: bool,
    scripted: bool,
) {
    let Some(me) = me.as_ref() else { return };
    if CLIENT.own(client) & 64 != 0 {
        client.call("_present_flashlights", vslice![*me]);
        return;
    }
    if obj(client, "flash").is_none() || obj(client, "flash_crowd").is_none() {
        client.call("_make_flashlights", &[]);
    }
    let (Some(game), Some(flash), Some(crowd)) = (
        obj(client, "game"),
        obj(client, "flash"),
        obj(client, "flash_crowd"),
    ) else {
        return;
    };
    let own = if CLIENT.own(client) & 32 != 0 {
        client.call("_flash_own_eye", &[]).booleanize()
    } else if walking {
        camera::first(client)
    } else {
        obj(me, "truck").is_some()
            && !me.get("on_foot").booleanize()
            && int(client, "camera_mode") == 1
    };
    let mut allowed = false;
    #[cfg(feature = "present")]
    if let Ok(mut eye) = client
        .get("_eye_light")
        .try_to::<Gd<crate::eye_light::GSSimEyeLight>>()
    {
        allowed = eye.bind_mut().step(
            flash,
            crowd.clone(),
            me.clone(),
            dict(&game, "drivers"),
            camera.clone().upcast(),
            own,
            game.get("mountain_id").stringify(),
            int(client, "_flash_msec"),
        );
    }
    if let Ok(mut view) = client.get("_view").try_to::<Gd<GSSimDeliveryView>>() {
        view.bind_mut().lights(
            game,
            Some(me.clone()),
            walker,
            own,
            allowed,
            scripted,
            crowd,
        );
    }
}

fn spray(client: &mut Obj, me: &Option<Obj>, sky: &VarDictionary) {
    if CLIENT.own(client) & 512 != 0 {
        client.call("_spray", vslice![*me, *sky]);
    } else {
        spray_stock(me, sky);
    }
}

/// The mist node behind a truck's tyres, made the first time the truck is seen.
fn mist_of(truck: &mut Gd<RigidBody3D>) -> Option<Obj> {
    if let Some(mist) = truck.get_node_or_null("Spray") {
        return Some(mist.upcast());
    }
    let mut script =
        try_load::<GDScript>("res://addons/gs_vehicle/runtime/gs_vehicle_spray.gd").ok()?;
    let mut mist = script.call("new", &[]).try_to::<Gd<Node3D>>().ok()?;
    mist.set_name("Spray");
    truck.add_child(&mist);
    mist.set_position(Vector3::new(0., 0.25, 2.4));
    Some(mist.upcast())
}

fn spray_stock(me: &Option<Obj>, sky: &VarDictionary) {
    let Some(mut truck) = me
        .as_ref()
        .and_then(|me| obj(me, "truck"))
        .and_then(|truck| truck.try_cast::<RigidBody3D>().ok())
    else {
        return;
    };
    let Some(mut mist) = mist_of(&mut truck) else {
        return;
    };
    let wet = real(sky, "sky", 0.) == 1.;
    mist.set("wet", &wet.to_variant());
    let speed = f64::from(
        -truck
            .get_global_basis()
            .col_c()
            .dot(truck.get_linear_velocity()),
    );
    static MIST: Stock = Stock::new("gs_vehicle_spray.gd", &["drive"]);
    if !MIST.extends(&mist) || MIST.own(&mist) != 0 {
        mist.call("drive", vslice![speed]);
        return;
    }
    let on = wet && speed.abs() > 4.;
    mist.set("emitting", &on.to_variant());
    if on {
        mist.set(
            "initial_velocity_max",
            &(3.5 + speed.abs() * 0.1).to_variant(),
        );
    }
}

fn effects(client: &mut Obj, camera: &mut Gd<Camera3D>, delta: f64) {
    if CLIENT.own(client) & 1024 != 0 {
        client.call("_present_effects", vslice![delta]);
        return;
    }
    let Some(mut manager) = obj(client, "effects") else {
        return;
    };
    let basis = camera.get_global_basis();
    manager.set(
        "viewer_position",
        &camera.get_global_position().to_variant(),
    );
    manager.set("viewer_forward", &(-basis.col_c()).to_variant());
    static FX: Stock = Stock::new("gs_fx_manager.gd", &["advance"]);
    let offset = if FX.extends(&manager) && FX.own(&manager) == 0 {
        crate::gs_fx::manager_frame(&manager, delta);
        crate::gs_fx::shake_offset(&manager)
    } else {
        manager.call("advance", vslice![delta]);
        obj(&manager, "shake").map_or(Vector3::ZERO, |mut shake| shake.call("offset", &[]).to())
    };
    let shaken = basis * offset;
    client.set("_shaken", &shaken.to_variant());
    let global_position_now = camera.get_global_position() + shaken;
    camera.set_global_position(global_position_now);
}

pub(super) fn present(client: &mut Obj, delta: f64) {
    touch(client);
    #[cfg(feature = "net_core")]
    if let Some(mut net) = obj(client, "net")
        && crate::net_frame::running(&net)
    {
        crate::net_frame::interpolate_frame(&mut net);
    }
    let me = input::driver(client);
    let walker = obj(client, "walker").and_then(|node| node.try_cast::<Node3D>().ok());
    let walking = walker.as_ref().is_some_and(|node| node.is_visible())
        && me.as_ref().is_some_and(|me| me.get("on_foot").booleanize());
    pointer(client, &me, walking);
    let Some(mut camera) =
        obj(client, "camera").and_then(|camera| camera.try_cast::<Camera3D>().ok())
    else {
        return;
    };
    let position = camera.get_global_position();
    if let Some(mut weather) = obj(client, "_weather") {
        #[cfg(feature = "weather")]
        if WEATHER.extends(&weather)
            && WEATHER.own(&weather) == 0
            && let Ok(native) = weather
                .get("_native")
                .try_to::<Gd<crate::weather_live::GSSimWeather>>()
            && let Ok(node) = weather.clone().try_cast::<Node3D>()
        {
            native.bind().advance(node, delta, position, -1.);
        } else {
            weather.call("advance", vslice![delta, position]);
        }
        #[cfg(not(feature = "weather"))]
        weather.call("advance", vslice![delta, position]);
    }
    let scripted = client.get("_sees_scripted").booleanize();
    if let Ok(mut view) = client.get("_view").try_to::<Gd<GSSimDeliveryView>>() {
        view.bind_mut().frame(
            client.clone(),
            me.clone(),
            walker.clone(),
            position,
            int(client, "camera_mode") == 1,
            scripted,
            delta,
        );
    }
    lights(client, &me, &camera, walker.clone(), walking, scripted);
    let mut facts = facts(client, &me);
    let sky = client
        .get("_zone_weather")
        .try_to::<Gd<crate::zone_weather::GSSimZoneWeather>>()
        .map_or_else(
            |_| VarDictionary::new(),
            |mut zones| {
                let route = facts
                    .get("route")
                    .map_or_else(StringName::default, |v| StringName::from(&v.stringify()));
                zones.bind_mut().follow(route, real(&facts, "distance", 0.))
            },
        );
    let truck = me.as_ref().and_then(|me| obj(me, "truck"));
    let at_wheel = !facts.is_empty()
        || truck.is_some()
            && me
                .as_ref()
                .is_some_and(|me| !me.get("on_foot").booleanize());
    audio(client, &me, &facts, &sky, at_wheel, position, delta);
    let Some(mut hud) = obj(client, "hud") else {
        return;
    };
    if facts.is_empty() {
        if let Some(mut shake) = obj(client, "effects").and_then(|effects| obj(&effects, "shake")) {
            static SHAKE: Stock = Stock::new("gs_fx_shake.gd", &["reset"]);
            if SHAKE.extends(&shake) && SHAKE.own(&shake) == 0 {
                if let Ok(mut native) = shake
                    .get("_n")
                    .try_to::<Gd<crate::gs_fx::shake::GSSimFxShake>>()
                {
                    native.bind_mut().still();
                }
            } else {
                shake.call("reset", &[]);
            }
        }
        client.set("_shaken", &Vector3::ZERO.to_variant());
        if walking && let Some(walker) = walker {
            camera::walk(client, &mut camera, &walker, delta);
            let location = super::choice::location(client);
            super::hud::off_road(&mut hud, &location, -1.);
        } else if let (Some(truck), Some(me)) = (truck, me) {
            camera::follow(client, &mut camera, &truck, &me, delta);
            let location = super::choice::location(client);
            super::hud::off_road(&mut hud, &location, input::speed(client, &me));
            effects(client, &mut camera, delta);
        }
        let prompt = super::choice::prompt(client);
        super::hud::prompt(&mut hud, &prompt.to_string());
        return;
    }
    facts.set("weather", &sky);
    super::hud::show(&mut hud, &facts);
    super::hud::prompt(&mut hud, "");
    spray(client, &me, &sky);
    if let (Some(truck), Some(me)) = (truck, me) {
        let previous = client.get("_shaken").to::<Vector3>();
        let global_position = camera.get_global_position() - previous;
        camera.set_global_position(global_position);
        client.set("_shaken", &Vector3::ZERO.to_variant());
        camera::follow(client, &mut camera, &truck, &me, delta);
    }
    effects(client, &mut camera, delta);
}

#[godot_api(secondary)]
impl GSSimDeliveryTick {
    #[func]
    fn client_frame(mut client: Obj, delta: f64) {
        present(&mut client, delta);
    }
    #[func]
    fn trip_facts(mut client: Obj, me: Option<Obj>) -> VarDictionary {
        let _entered = crate::stock::entered(&client, "_trip_facts");
        facts(&mut client, &me)
    }
    /// The stock `_spray`, for a script that overrides it and calls super.
    #[func]
    fn spray(me: Option<Obj>, sky: VarDictionary) {
        spray_stock(&me, &sky);
    }
}
