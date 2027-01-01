//! The reliable world record and its private owner-only followups.
use super::{GSSimDeliveryTick, Obj, Stock, broadcast, dict, drivers, garage, obj, tell};
use godot::classes::RigidBody3D;
use godot::prelude::*;
static WIRE: Stock = Stock::new(
    "dd_net_bridge.gd",
    &["_admit", "_apply_hello", "broadcast_weather"],
);
static GAME: Stock = Stock::new("dd_game.gd", &["weather_config", "apply_weather_config"]);
const WEATHER: &[&str] = &[
    "snow_grip",
    "rain_grip",
    "storm_grip",
    "storm_gust",
    "storm_chance",
    "fog_chance",
    "fog_density",
    "weather_frequency",
    "weather_disasters",
    "weather_period_sec",
];
fn weather(game: &mut Obj) -> VarDictionary {
    if GAME.own(game) & 1 != 0 {
        return game.call("weather_config", &[]).to();
    }
    let mut data = VarDictionary::new();
    if let Some(config) = obj(game, "config") {
        for &field in WEATHER {
            data.set(field, &config.get(field));
        }
    }
    data
}
pub(super) fn apply_weather(game: &mut Obj, data: &VarDictionary) {
    let forced = data
        .get("weather")
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .unwrap_or_default();
    game.set("forced_weather", &forced.to_variant());
    let settings = data
        .get("config")
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .unwrap_or_default();
    if GAME.own(game) & 2 != 0 {
        game.call("apply_weather_config", vslice![settings]);
        return;
    }
    if let Some(mut config) = obj(game, "config") {
        for &field in WEATHER {
            if let Some(value) = settings.get(field) {
                config.set(field, &value);
            }
        }
    }
}
pub(super) fn hello(bridge: &mut Obj, data: &VarDictionary) {
    if WIRE.own(bridge) & 2 != 0 {
        bridge.call("_apply_hello", vslice![*data]);
        return;
    }
    let Some(mut game) = obj(bridge, "game") else {
        return;
    };
    let name = |field: &str| StringName::from(&data.get(field).unwrap_or_default().stringify());
    let id = name("you");
    bridge.set("local_key", &id.to_variant());
    let seed = data.get("seed").map_or(1, |v| super::float(&v) as i64);
    game.set("seed_value", &seed.to_variant());
    if let Some(mut config) = obj(&game, "config")
        && let Some(settings) = data
            .get("config")
            .and_then(|v| v.try_to::<VarDictionary>().ok())
    {
        for (key, value) in settings.iter_shared() {
            let name = key.stringify();
            if config.get_property_list().iter_shared().any(|row| {
                row.get("name")
                    .is_some_and(|field| field.stringify() == name)
            }) {
                config.set(&StringName::from(&name), &value);
            }
        }
    }
    let forced = data
        .get("weather")
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .unwrap_or_default();
    game.set("forced_weather", &forced.to_variant());
    let routes = data
        .get("routes")
        .and_then(|v| v.try_to::<VarArray>().ok())
        .unwrap_or_default();
    game.call(
        "adopt_documents",
        vslice![
            routes,
            name("mountain"),
            data.get("map").unwrap_or_default()
        ],
    );
    bridge.emit_signal("hello_received", vslice![id]);
}
pub(super) fn admit(bridge: &mut Obj, peer: i64) {
    if WIRE.own(bridge) & 1 != 0 {
        bridge.call("_admit", vslice![peer]);
        return;
    }
    let name = dict(bridge, "_player_of_peer")
        .get(peer)
        .and_then(|v| v.try_to_relaxed::<StringName>().ok())
        .unwrap_or_default();
    if name.is_empty() {
        if peer > 0 {
            bridge
                .get("_ready_unseated")
                .call("set", vslice![peer, true]);
        }
        return;
    }
    let (Some(mut net), Some(mut game)) = (obj(bridge, "net"), obj(bridge, "game")) else {
        return;
    };
    bridge.get("_ready_peers").call("set", vslice![peer, true]);
    if let Some(mut profile) = obj(bridge, "profile_link") {
        profile.call("peer_joined", vslice![peer]);
    }
    if !net
        .call("peers", &[])
        .call("has", vslice![peer])
        .booleanize()
    {
        net.call("add_peer", vslice![peer]);
    }
    let Some(config) = obj(&game, "config") else {
        return;
    };
    let mut settings = weather(&mut game);
    for field in ["allow_solo", "solo_hidden_from_others", "get_out_speed"] {
        settings.set(field, &config.get(field));
    }
    let tick = obj(&net, "clock").map_or(0, |c| c.get("tick").to::<i64>());
    let data = vdict! {"you"=>&GString::from(&name),"seed"=>&game.get("seed_value"),"tick_rate"=>&game.get("tick_rate"),"tick"=>tick,
    "routes"=>&game.call("documents_in_order",&[]),"weather"=>&game.get("forced_weather"),"mountain"=>&game.get("mountain_id").stringify(),
    "mountain_name"=>&game.call("mountain_name",&[]),"map"=>&game.call("map_doc",&[]),"config"=>&settings};
    tell(bridge, peer, 0, &data.to_variant());
    if let Some(mut disasters) = obj(&game, "disasters")
        && let Some(native) = obj(&game, "_native_tick")
    {
        let callback =
            Callable::from_object_method(&native, "wire_disaster").bind(vslice![peer, *bridge]);
        disasters.call("send_snapshot", vslice![callback]);
    }
    for (route, raw) in dict(&game, "routes").iter_shared() {
        let Ok(mut road) = raw.try_to::<Obj>() else {
            continue;
        };
        let decks = road.call("describe_bridges", &[]);
        if decks.call("size", &[]).to::<i64>() > 0 {
            tell(
                bridge,
                peer,
                15,
                &vdict! {"route"=>&route.stringify(),"decks"=>&decks}.to_variant(),
            );
        }
    }
    let toys = dict(bridge, "_toys_body");
    if !toys.is_empty() {
        tell(bridge, peer, 12, &toys.to_variant());
    }
    for raw in dict(&game, "drivers").keys_array().iter_shared() {
        let record = drivers::body(bridge, &StringName::from(&raw.stringify()));
        tell(bridge, peer, 1, &record.to_variant());
    }
    static TRUCK: Stock = Stock::new("dd_truck.gd", &[]);
    static TRAILER: Stock = Stock::new("dd_trailer.gd", &[]);
    for (raw, id) in dict(bridge, "_net_of").iter_shared() {
        let Ok(body) = raw.try_to::<Obj>() else {
            continue;
        };
        if body.is_class("RigidBody3D") && !TRUCK.extends(&body) && !TRAILER.extends(&body) {
            tell(
                bridge,
                peer,
                7,
                &vdict! {"net_id"=>&id,"kind"=>"boulder","radius"=>&config.get("boulder_radius")}
                    .to_variant(),
            );
        }
    }
    garage(bridge, &name);
    drivers::publish(bridge, &name);
    drivers::place(bridge, &name);
}
#[godot_api(secondary)]
impl GSSimDeliveryTick {
    #[func]
    fn admit(mut bridge: Obj, peer: i64) {
        let _entered = crate::stock::entered(&bridge, "_admit");
        admit(&mut bridge, peer);
    }
    #[func]
    fn broadcast_weather(mut bridge: Obj) {
        if let Some(mut game) = obj(&bridge, "game") {
            broadcast(
                &mut bridge,
                6,
                &vdict! {"weather"=>&game.get("forced_weather"),"config"=>&weather(&mut game)},
            );
        }
    }
    #[func]
    fn wire_disaster(&self, data: VarDictionary, peer: i64, mut bridge: Obj) {
        tell(&mut bridge, peer, 13, &data.to_variant());
    }
    #[func]
    fn send_disaster(&self, data: VarDictionary, mut bridge: Obj) {
        broadcast(&mut bridge, 13, &data);
    }
}
