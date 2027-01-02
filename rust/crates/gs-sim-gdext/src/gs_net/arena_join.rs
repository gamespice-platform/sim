//! A mirrored player owns the behaviour first, then the identity that collects it.
use crate::{
    game_frame::obj,
    net_glue::{flag, whole},
    stock::Stock,
};
use godot::classes::{Engine, Node};
use godot::prelude::*;
type Obj = Gd<Object>;
static CLOCK: Stock = Stock::new("gs_net_clock.gd", &["sync_from_server"]);
static REGISTRY: Stock = Stock::new(
    "gs_net_registry.gd",
    &["unregister", "register", "change_owner"],
);
static AD: Stock = Stock::new(
    "airdrift_net_bridge_wire.gd",
    &[
        "_build_entity",
        "_release_entity",
        "_style_id",
        "_style_index",
    ],
);
static PG: Stock = Stock::new(
    "playlot_net_bridge_base.gd",
    &[
        "_build_entity",
        "_release_entity",
        "_style_id",
        "_style_index",
    ],
);
fn stock(bridge: &Obj) -> &'static Stock {
    if AD.extends(bridge) { &AD } else { &PG }
}
fn make(bridge: &Obj, key: &str) -> Option<Obj> {
    obj(bridge, key)?.call("new", &[]).try_to().ok()
}
pub(super) fn build(bridge: &mut Obj, player: &Obj, peer: i64) -> Option<Obj> {
    let stock = stock(bridge);
    if stock.own(bridge) & 1 != 0 {
        return bridge
            .call("_build_entity", vslice![*player, peer])
            .try_to()
            .ok();
    }
    let mut body = player.clone().try_cast::<Node>().ok()?;
    let mut behaviour = make(
        bridge,
        if stock.file() == AD.file() {
            "AirdriftPlayerNet"
        } else {
            "PlaylotPlayerNet"
        },
    )?;
    let mut identity = make(bridge, "Identity")?;
    behaviour.set("name", &"Net".to_variant());
    behaviour.set("player", &player.to_variant());
    behaviour.set("bridge", &bridge.to_variant());
    body.add_child(&behaviour.clone().try_cast::<Node>().ok()?);
    identity.set("name", &"Identity".to_variant());
    identity.set("owner_peer_id", &peer.to_variant());
    identity.set("authority", &2i64.to_variant());
    identity.set("always_relevant", &true.to_variant());
    body.add_child(&identity.clone().try_cast::<Node>().ok()?);
    let session = super::game_io::id(&player.get("player_id").stringify());
    bridge
        .get("_behaviours")
        .to::<VarDictionary>()
        .set(session, &behaviour);
    Some(identity)
}
pub(super) fn release(bridge: &mut Obj, session: i64) {
    if stock(bridge).own(bridge) & 2 != 0 {
        bridge.call("_release_entity", vslice![session]);
        return;
    }
    let Some(behaviour) = bridge
        .get("_behaviours")
        .to::<VarDictionary>()
        .remove(session)
        .and_then(|v| v.try_to::<Obj>().ok())
        .filter(Gd::is_instance_valid)
    else {
        return;
    };
    let Some(identity) = obj(&behaviour, "identity") else {
        return;
    };
    let Some(mut registry) = obj(bridge, "net").and_then(|net| obj(&net, "registry")) else {
        return;
    };
    let id = whole(&identity, "net_id");
    if REGISTRY.own(&registry) & 1 != 0 {
        registry.call("unregister", vslice![id]);
    } else {
        super::registry::unregister(&mut registry, id);
    }
}
pub(super) fn register(bridge: &mut Obj, player: &Obj, owner: i64, id: i64) -> bool {
    let Some(identity) = build(bridge, player, owner) else {
        return false;
    };
    register_body(bridge, identity, id)
        .is_some_and(|r| r.try_to::<Obj>().is_ok_and(|v| flag(&v, "ok")))
}
pub(super) fn register_body(bridge: &Obj, identity: Obj, id: i64) -> Option<Variant> {
    let Some(net) = obj(bridge, "net") else {
        return None;
    };
    let Some(mut registry) = obj(&net, "registry") else {
        return None;
    };
    let Some(clock) = obj(&net, "clock") else {
        return None;
    };
    let tick = whole(&clock, "tick");
    let config = net.get("config");
    let result = if REGISTRY.own(&registry) & 2 != 0 {
        registry.call("register", vslice![identity, id, tick, config])
    } else {
        super::registry::register(&mut registry, Some(identity), id, tick, &config)
    };
    Some(result)
}
pub(super) fn style(bridge: &mut Obj, index: i64) -> StringName {
    if stock(bridge).own(bridge) & 4 != 0 {
        return bridge.call("_style_id", vslice![index]).to();
    }
    bridge
        .get("_style_ids")
        .to::<Array<StringName>>()
        .get(index as usize)
        .unwrap_or_else(|| StringName::from("normal"))
}
pub(super) fn style_index(bridge: &mut Obj, id: &StringName) -> i64 {
    if stock(bridge).own(bridge) & 8 != 0 {
        return bridge.call("_style_index", vslice![*id]).to();
    }
    bridge
        .get("_style_ids")
        .to::<Array<StringName>>()
        .iter_shared()
        .position(|s| s == *id)
        .unwrap_or_default() as i64
}
pub(super) fn player(game: &Obj, key: &Variant) -> Option<Obj> {
    game.get("players")
        .to::<godot::builtin::AnyDictionary>()
        .get(key)?
        .try_to()
        .ok()
}
pub(super) fn record(game: &Obj, key: &Variant) -> Variant {
    game.get("_record_keys")
        .to::<VarDictionary>()
        .get(key)
        .unwrap_or_else(|| key.clone())
}
pub(super) fn slow_frames(rate: i64) {
    if rate <= 0 {
        return;
    }
    let mut engine = Engine::singleton();
    let steps = rate.saturating_add(3) / 4;
    if i64::from(engine.get_max_physics_steps_per_frame()) < steps {
        engine.set_max_physics_steps_per_frame(steps as i32);
    }
}
pub(super) fn rate(bridge: &Obj, rate: i64) {
    let Some(net) = obj(bridge, "net").filter(|n| !flag(n, "is_server")) else {
        return;
    };
    let Some(mut game) = obj(bridge, "game") else {
        return;
    };
    if rate <= 0 || whole(&game, "tick_rate") == rate {
        return;
    }
    if !game.call("set_tick_rate", vslice![rate]).booleanize() {
        return;
    }
    let rate = whole(&game, "tick_rate");
    for key in ["config", "clock"] {
        if let Some(mut host) = obj(&net, key) {
            host.set("tick_rate", &rate.to_variant());
        }
    }
    slow_frames(rate);
    Engine::singleton().set_physics_ticks_per_second(rate as i32);
}
pub(super) fn sync(bridge: &Obj, tick: i64) {
    let Some(mut clock) = obj(bridge, "net").and_then(|net| obj(&net, "clock")) else {
        return;
    };
    let source = bridge.get("rtt_source").to::<Callable>();
    let rtt = if source.is_valid() {
        source
            .call(&[])
            .try_to_relaxed::<f64>()
            .unwrap_or_default()
            .max(0.)
    } else {
        0.
    };
    if CLOCK.own(&clock) != 0 {
        clock.call("sync_from_server", vslice![tick, rtt]);
    } else {
        super::batch_calls::sync_clock(&mut clock, tick, rtt);
    }
}
pub(super) fn claim(bridge: &Obj, owner: i64) {
    if owner <= 0 {
        return;
    }
    let local = whole(bridge, "local_player_id");
    let Some(identity) = bridge
        .get("_behaviours")
        .to::<VarDictionary>()
        .get(local)
        .and_then(|v| v.try_to::<Obj>().ok())
        .and_then(|b| obj(&b, "identity"))
    else {
        return;
    };
    let id = whole(&identity, "net_id");
    if id <= 0 || whole(&identity, "owner_peer_id") == owner {
        return;
    }
    let Some(mut registry) = obj(bridge, "net").and_then(|net| obj(&net, "registry")) else {
        return;
    };
    if REGISTRY.own(&registry) & 4 != 0 {
        registry.call("change_owner", vslice![id, owner]);
    } else {
        super::registry::change_owner(&mut registry, id, owner);
    }
}
pub(super) fn ready(bridge: &mut Obj, peer: i64) -> Option<(i64, bool)> {
    if peer <= 0 {
        return None;
    }
    let players = bridge.get("_player_of_peer").to::<VarDictionary>();
    let Some(session) = players.get(peer) else {
        bridge
            .get("_ready_unseated")
            .to::<VarDictionary>()
            .set(peer, true);
        return None;
    };
    let mut peers = bridge.get("_ready_peers").to::<VarDictionary>();
    let first = !peers.contains_key(peer);
    peers.set(peer, true);
    let mut net = obj(bridge, "net")?;
    static NET: Stock = Stock::new("gs_net_manager.gd", &["peers", "add_peer"]);
    let hooks = NET.own(&net);
    let known = if hooks & 1 != 0 {
        net.call("peers", &[])
    } else {
        net.get("_peers")
    };
    if !known.call("has", vslice![peer]).booleanize() {
        if hooks & 2 != 0 {
            net.call("add_peer", vslice![peer]);
        } else {
            super::peers::add_peer(&mut net, peer);
        }
    }
    Some((session.to(), first))
}
