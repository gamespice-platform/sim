//! Connect world changes directly to their reliable wire handlers.
use super::{
    GSSimDeliveryTick, Obj, Stock, bodies, broadcast, dict, drivers, garage, obj, peer_of,
    send_trip, tell,
};
use godot::prelude::*;
fn say(bridge: &mut Obj, key: &StringName, text: &str, tone: &str) {
    static WIRE: Stock = Stock::new("dd_net_bridge.gd", &["_say_to"]);
    if WIRE.own(bridge) != 0 {
        bridge.call("_say_to", vslice![*key, text, tone]);
        return;
    }
    let peer = peer_of(bridge, key);
    if peer > 0 {
        tell(
            bridge,
            peer,
            5,
            &vdict! {"text"=>text,"tone"=>tone}.to_variant(),
        );
    }
}
fn bind(sender: &mut Obj, native: &Obj, bridge: &Obj, signal: &str, method: &str) {
    let callback = Callable::from_object_method(native, method).bind(vslice![*bridge]);
    if !sender.is_connected(signal, &callback) {
        sender.connect(signal, &callback);
    }
}
pub(super) fn connect(bridge: &Obj) {
    let Some(mut game) = obj(bridge, "game") else {
        return;
    };
    let Some(native) = obj(&game, "_native_tick") else {
        return;
    };
    for (signal, method) in [
        ("trip_started", "wire_trip_started"),
        ("trip_ended", "wire_trip_ended"),
        ("driver_left", "wire_left"),
        ("solo_changed", "wire_changed"),
        ("flashlight_changed", "wire_changed"),
        ("stage_reached", "wire_stage"),
        ("fell", "wire_fell"),
        ("delivered", "wire_delivered"),
        ("boulder_made", "wire_boulder_made"),
        ("boulder_gone", "wire_boulder_gone"),
        ("boulder_dropped", "wire_rock"),
        ("mountain_changed", "wire_mountain"),
        ("walker_placed", "wire_placed"),
        ("truck_made", "wire_truck"),
        ("truck_damaged", "wire_damage"),
        ("bridge_moved", "wire_bridge"),
        ("seated", "wire_seated"),
    ] {
        bind(&mut game, &native, bridge, signal, method);
    }
    if let Some(mut bank) = obj(&game, "bank") {
        bind(&mut bank, &native, bridge, "account_changed", "wire_garage");
    }
}
#[godot_api(secondary)]
impl GSSimDeliveryTick {
    #[func]
    fn connect_server(bridge: Obj) {
        connect(&bridge);
    }
    #[func]
    fn wire_trip_started(&self, key: StringName, _route: StringName, mut bridge: Obj) {
        drivers::publish(&mut bridge, &key);
        send_trip(&mut bridge, &key.to_variant());
    }
    #[func]
    fn wire_trip_ended(&self, key: StringName, mut bridge: Obj) {
        bodies::remove(&mut bridge, &key, true);
    }
    #[func]
    fn wire_left(&self, key: StringName, mut bridge: Obj) {
        bodies::remove(&mut bridge, &key, true);
        let walker = dict(&bridge, "_walker_of_key")
            .get(&key)
            .and_then(|v| v.try_to::<Obj>().ok());
        bridge.get("_walker_of_key").call("erase", vslice![key]);
        if let Some(walker) = walker {
            bodies::forget(&mut bridge, &walker);
        }
        broadcast(&mut bridge, 2, &vdict! {"key"=>&GString::from(&key)});
    }
    #[func]
    fn wire_changed(&self, key: StringName, _on: bool, mut bridge: Obj) {
        drivers::publish(&mut bridge, &key);
    }
    #[func]
    fn wire_stage(&self, key: StringName, stage: i64, mut bridge: Obj) {
        say(&mut bridge, &key, &format!("CHECKPOINT {stage}"), "good");
    }
    #[func]
    fn wire_fell(&self, key: StringName, why: GString, mut bridge: Obj) {
        let raw = why.to_string();
        let line = match raw.as_str() {
            "fell" => "OVER THE EDGE",
            "flipped" => "ON ITS SIDE",
            "respawn" => "BACK TO THE CHECKPOINT",
            _ => &raw,
        };
        say(&mut bridge, &key, line, "bad");
    }
    #[func]
    fn wire_delivered(&self, key: StringName, _route: StringName, pay: i64, mut bridge: Obj) {
        say(&mut bridge, &key, &format!("DELIVERED  +${pay}"), "money");
        send_trip(&mut bridge, &key.to_variant());
    }
    #[func]
    fn wire_garage(&self, key: StringName, mut bridge: Obj) {
        garage(&mut bridge, &key);
    }
    #[func]
    fn wire_boulder_made(&self, body: Obj, mut bridge: Obj) {
        bodies::boulder(&mut bridge, &body, true);
    }
    #[func]
    fn wire_boulder_gone(&self, body: Obj, mut bridge: Obj) {
        bodies::boulder(&mut bridge, &body, false);
    }
    #[func]
    fn wire_rock(&self, route: StringName, at: Vector3, mut bridge: Obj) {
        broadcast(
            &mut bridge,
            9,
            &vdict! {"route"=>&GString::from(&route),"at"=>&drivers::point(at)},
        );
    }
    #[func]
    fn wire_mountain(&self, id: StringName, mut bridge: Obj) {
        static WIRE: Stock = Stock::new("dd_net_bridge.gd", &["_on_mountain_changed"]);
        if WIRE.own(&bridge) != 0 {
            bridge.call("_on_mountain_changed", vslice![id]);
            return;
        }
        let Some(mut game) = obj(&bridge, "game") else {
            return;
        };
        let data = vdict! {"mountain"=>&GString::from(&id),"name"=>&game.call("mountain_name",&[]),"routes"=>&game.call("documents_in_order",&[]),"map"=>&game.call("map_doc",&[])};
        broadcast(&mut bridge, 10, &data);
        for peer in dict(&bridge, "_ready_peers").keys_array().iter_shared() {
            let key = dict(&bridge, "_player_of_peer")
                .get(&peer)
                .and_then(|v| v.try_to_relaxed::<StringName>().ok())
                .unwrap_or_default();
            garage(&mut bridge, &key);
        }
    }
    #[func]
    fn wire_placed(&self, key: StringName, mut bridge: Obj) {
        drivers::place(&mut bridge, &key);
        drivers::publish(&mut bridge, &key);
    }
    #[func]
    fn wire_truck(&self, key: StringName, mut bridge: Obj) {
        bodies::made(&mut bridge, &key);
    }
    #[func]
    fn wire_damage(&self, key: StringName, event: VarDictionary, mut bridge: Obj) {
        drivers::damaged(&mut bridge, &key, &event);
    }
    #[func]
    fn wire_bridge(&self, route: StringName, decks: godot::builtin::AnyArray, mut bridge: Obj) {
        broadcast(
            &mut bridge,
            15,
            &vdict! {"route"=>&GString::from(&route),"decks"=>decks},
        );
    }
    #[func]
    fn wire_seated(&self, key: StringName, mut bridge: Obj) {
        drivers::publish(&mut bridge, &key);
    }
}
