//! Who and what is in the bowl, on the wire: READY and HELLO, the players, the crates and buses, the bowl and its toys.
//! An identity is registered after its behaviour, and leaves the registry before its node goes.
use super::wire::{
    self, ASK, BOWL, CHAT, CLOCK, HELLO, JOIN, LEAVE, NOTICE, PROP, PROP_GONE, TEAM, TOYS,
};
use super::{BRIDGE, CHANNEL, GSSimBusesNet, clock};
use crate::{
    body_mirror::pull_one,
    game_frame::{num, obj},
    gs_net::{arena_roster as hall, chat, game_io as io, moderation, peers, registry},
    net_glue::{flag, whole},
    stock::Stock,
};
use godot::{
    classes::{Json, Node3D, PackedScene, RigidBody3D},
    prelude::*,
};
use gs_sim_snapshot::Reader;
type Obj = Gd<Object>;

static NET: Stock = Stock::new("gs_net_manager.gd", &["remove_peer", "peers"]);
static REG: Stock = Stock::new("gs_net_registry.gd", &["unregister"]);
static AVATAR: Stock = Stock::new("gs_avatar.gd", &[]);
/// GSNetIdentity.Authority.
const SERVER: i64 = 0;
const SHARED: i64 = 2;
/// The one map id TOYS carries here: HELLO and BOWL say which bowl it is.
const TOY_MAP: &str = "bowl";

fn warn(text: &str, detail: &VarDictionary) {
    if let Some(mut log) = crate::zz_tick::global("GSLog") {
        log.call("warn", vslice!["bfh.net", text, *detail]);
    }
}
fn serving(bridge: &Obj) -> bool {
    obj(bridge, "net").is_some_and(|net| flag(&net, "is_server"))
}
fn broadcast(bridge: &Obj, kind: i64, body: &PackedByteArray) {
    if BRIDGE.own(bridge) & 8 != 0 {
        bridge.clone().call("_broadcast", vslice![kind, *body]);
    } else {
        CHANNEL.broadcast(bridge, kind, body);
    }
}
fn tell(bridge: &Obj, peer: i64, kind: i64, body: &PackedByteArray) {
    if BRIDGE.own(bridge) & 16 != 0 {
        bridge.clone().call("_tell", vslice![peer, kind, *body]);
    } else {
        CHANNEL.tell(bridge, peer, kind, body);
    }
}
fn changed(bridge: &Obj, session: i64) {
    bridge
        .clone()
        .emit_signal("roster_changed", vslice![session]);
}
/// A held object out of one of the bridge's tables, when it is still alive.
fn row(bridge: &Obj, table: &str, id: i64) -> Option<Obj> {
    hall::table(bridge, table)
        .get(id)
        .and_then(|v| v.try_to::<Obj>().ok())
        .filter(Gd::is_instance_valid)
}
fn add(parent: &mut Gd<Node>, child: &Obj) -> Option<()> {
    parent.add_child(&child.clone().try_cast::<Node>().ok()?);
    Some(())
}

// --- entities

/// Puts an identity in the registry (0 allocates). The refusal's text when it would not go in.
fn register(bridge: &Obj, identity: &Obj, id: i64) -> Result<i64, GString> {
    let refused = || GString::from("no registry");
    let net = obj(bridge, "net").ok_or_else(refused)?;
    let mut reg = obj(&net, "registry").ok_or_else(refused)?;
    let tick = obj(&net, "clock").map_or(0, |clock| whole(&clock, "tick"));
    let config = net.get("config");
    let result = registry::register(&mut reg, Some(identity.clone()), id, tick, &config)
        .try_to::<Obj>()
        .map_err(|_| refused())?;
    if flag(&result, "ok") {
        Ok(whole(identity, "net_id"))
    } else {
        Err(result.get("error").stringify())
    }
}
fn unregister(bridge: &Obj, id: i64) {
    if let Some(mut reg) = obj(bridge, "net").and_then(|net| obj(&net, "registry")) {
        if REG.own(&reg) != 0 {
            reg.call("unregister", vslice![id]);
        } else {
            registry::unregister(&mut reg, id);
        }
    }
}
fn identity(bridge: &Obj, owner: i64, authority: i64, always: bool) -> Option<Obj> {
    let mut identity = hall::make(bridge, "_identity_type")?;
    identity.set("name", &"Identity".to_variant());
    identity.set("owner_peer_id", &owner.to_variant());
    identity.set("authority", &authority.to_variant());
    if always {
        identity.set("always_relevant", &true.to_variant());
    }
    Some(identity)
}
/// A player's behaviour, then the identity that collects it.
fn build(bridge: &Obj, player: &Obj, session: i64, peer: i64) -> Option<Obj> {
    let mut body = player.clone().try_cast::<Node>().ok()?;
    let mut behaviour = hall::make(bridge, "BfhPlayerNet")?;
    behaviour.set("name", &"Net".to_variant());
    behaviour.set("player", &player.to_variant());
    behaviour.set("bridge", &bridge.to_variant());
    add(&mut body, &behaviour)?;
    let identity = identity(bridge, peer, SHARED, true)?;
    add(&mut body, &identity)?;
    hall::table(bridge, "_behaviours").set(session, &behaviour);
    Some(identity)
}
fn release(bridge: &Obj, session: i64) {
    if let Some(behaviour) = hall::table(bridge, "_behaviours")
        .remove(session)
        .and_then(|v| v.try_to::<Obj>().ok())
        .filter(Gd::is_instance_valid)
        && let Some(identity) = obj(&behaviour, "identity")
    {
        unregister(bridge, whole(&identity, "net_id"));
    }
}
/// A crate's or a bus's behaviour and identity on its body, registered under `id`.
fn embody(
    bridge: &Obj,
    body: &Gd<Node3D>,
    vehicle: Option<&Obj>,
    bus: bool,
    id: i64,
) -> Result<(i64, Obj), GString> {
    let lost = || GString::from("not built");
    let mut node = body.clone().upcast::<Node>();
    let kind = if bus { "BfhBusNet" } else { "BfhPropNet" };
    let mut behaviour = hall::make(bridge, kind).ok_or_else(lost)?;
    behaviour.set("name", &"Net".to_variant());
    behaviour.set("prop", &body.to_variant());
    if let Some(vehicle) = vehicle {
        behaviour.set("vehicle", &vehicle.to_variant());
    }
    add(&mut node, &behaviour).ok_or_else(lost)?;
    // The server simulates it and nobody predicts it, so there is no owner to share with.
    let identity = identity(bridge, 0, SERVER, true).ok_or_else(lost)?;
    add(&mut node, &identity).ok_or_else(lost)?;
    let id = register(bridge, &identity, id)?;
    hall::table(bridge, "_bodies").set(id, &behaviour);
    Ok((id, behaviour))
}

// --- what the server says

fn hello(bridge: &Obj, game: &Obj, session: i64) -> PackedByteArray {
    let config = obj(game, "config");
    let arena = obj(game, "arena");
    let tick = obj(bridge, "net")
        .and_then(|net| obj(&net, "clock"))
        .map_or(0, |clock| whole(&clock, "tick"));
    let from = |on_arena: &str, on_config: &str| match (&arena, &config) {
        (Some(arena), _) => arena.get(on_arena),
        (None, Some(config)) => config.get(on_config),
        _ => Variant::nil(),
    };
    let district = arena.as_ref().map_or(Variant::nil(), |a| a.get("district"));
    let seconds = config
        .as_ref()
        .map_or(Variant::nil(), |c| c.get("round_seconds"));
    wire::write(
        HELLO,
        vslice![
            session,
            game.get("tick_rate"),
            tick,
            from("radius", "arena_radius"),
            seconds,
            from("hook_layout", "hook_layout"),
            from("courtyard_west_lane", "courtyard_west_lane"),
            district,
            from("south_run", "south_run"),
            game.get("bowl_id")
        ],
    )
}
fn join(bridge: &Obj, game: &Obj, session: i64) -> PackedByteArray {
    let Some(behaviour) = row(bridge, "_behaviours", session) else {
        return PackedByteArray::new();
    };
    let (Some(identity), Some(player)) = (obj(&behaviour, "identity"), obj(&behaviour, "player"))
    else {
        return PackedByteArray::new();
    };
    let side = game.clone().call("team_of", &[player.get("player_id")]);
    let avatar = obj(&player, "avatar").map_or_else(GString::new, |mut avatar| {
        Json::stringify(&avatar.call("to_dict", &[]))
    });
    wire::write(
        JOIN,
        vslice![
            session,
            whole(&identity, "net_id"),
            player.get("display_name"),
            side,
            avatar
        ],
    )
}
/// The catalogue id behind a body: "bus" or "crate" when its row is gone.
fn kind_of(game: &Obj, behaviour: &Obj, bus: bool) -> StringName {
    let def = if bus {
        obj(behaviour, "vehicle").and_then(|vehicle| obj(&vehicle, "def"))
    } else {
        obj(game, "props")
            .and_then(|mut props| {
                props
                    .call("prop_for_node", &[behaviour.get("prop")])
                    .try_to::<Obj>()
                    .ok()
            })
            .and_then(|prop| obj(&prop, "def"))
    };
    def.map_or_else(
        || StringName::from(if bus { "bus" } else { "crate" }),
        |def| StringName::from(&def.get("id").stringify()),
    )
}
/// A READY: HELLO, the toys, everybody, every body and the clock, to one peer.
pub(super) fn admit(bridge: &mut Obj, peer: i64) {
    let Some(session) = hall::ready(bridge, peer) else {
        return;
    };
    hall::notify_profile(bridge, peer);
    let Some(mut game) = obj(bridge, "game") else {
        return;
    };
    tell(bridge, peer, HELLO, &hello(bridge, &game, session));
    let toys: PackedByteArray = bridge.get("_toys_body").to();
    tell(bridge, peer, TOYS, &toys);
    for id in hall::ids(bridge, "_behaviours") {
        tell(bridge, peer, JOIN, &join(bridge, &game, id));
    }
    for id in hall::ids(bridge, "_bodies") {
        let Some(mut behaviour) = row(bridge, "_bodies", id) else {
            continue;
        };
        if obj(&behaviour, "prop").is_none() {
            continue;
        }
        static BUS: Stock = Stock::new("bfh_bus_net.gd", &[]);
        let bus = BUS.extends(&behaviour);
        let at = behaviour.call("replicated_position", &[]);
        let kind = kind_of(&game, &behaviour, bus);
        tell(
            bridge,
            peer,
            PROP,
            &wire::write(PROP, vslice![id, kind, at, bus]),
        );
    }
    let body = if BRIDGE.own(bridge) & 4 == 0 {
        clock(&mut game)
    } else {
        bridge.call("_clock_bytes", &[]).to()
    };
    tell(bridge, peer, CLOCK, &body);
}
fn forget(bridge: &Obj, key: &str, reason: &Variant) {
    if !serving(bridge) {
        return;
    }
    let Some(id) = hall::table(bridge, "_net_of")
        .remove(key)
        .map(|v| crate::net_glue::int(&v))
    else {
        return;
    };
    hall::table(bridge, "_bodies").remove(id);
    unregister(bridge, id);
    broadcast(
        bridge,
        PROP_GONE,
        &wire::write(PROP_GONE, vslice![id, *reason]),
    );
}
/// A crate or a bus the world put out becomes a replicated entity.
fn put_out(bridge: &Obj, thing: &Obj, body: Gd<Node3D>, bus: bool) {
    match embody(bridge, &body, bus.then_some(thing), bus, 0) {
        Ok((id, mut behaviour)) => {
            let key = format!(
                "{}{}",
                if bus { 'v' } else { 'p' },
                whole(thing, "instance_id")
            );
            hall::table(bridge, "_net_of").set(key.as_str(), id);
            pull_one(&mut behaviour);
            let kind = obj(thing, "def").map_or(Variant::nil(), |def| def.get("id"));
            let at = body.get_global_position();
            broadcast(bridge, PROP, &wire::write(PROP, vslice![id, kind, at, bus]));
        }
        Err(error) => warn("could not replicate a body", &vdict! {"error" => &error}),
    }
}
fn drop_player(bridge: &Obj, session: i64) {
    if !hall::table(bridge, "_behaviours").contains_key(session) {
        return;
    }
    let peer = hall::peer(bridge, session);
    let was_ready = hall::table(bridge, "_ready_peers").contains_key(peer);
    hall::table(bridge, "_player_of_peer").remove(peer);
    hall::table(bridge, "_peer_of_player").remove(session);
    hall::table(bridge, "_ready_peers").remove(peer);
    // The entity closes before the node goes, so the game's own signal finds nothing left to announce.
    release(bridge, session);
    if let Some(mut game) = obj(bridge, "game") {
        game.call("remove_player", vslice![hall::key(session)]);
    }
    if peer > 0
        && let Some(mut net) = obj(bridge, "net")
    {
        let hooks = NET.own(&net);
        let known = if hooks & 2 != 0 {
            net.call("peers", &[])
        } else {
            net.get("_peers")
        };
        if was_ready && known.call("has", vslice![peer]).booleanize() {
            if hooks & 1 != 0 {
                net.call("remove_peer", vslice![peer]);
            } else {
                peers::remove(&net, peer);
            }
        }
        if let Some(mut interest) = obj(&net, "interest") {
            interest.call("forget_peer", vslice![peer]);
        }
    }
    broadcast(bridge, LEAVE, &wire::write(LEAVE, vslice![session]));
    changed(bridge, session);
}

// --- what a client hears

/// Whose input drives a mirror: this client's peer for its own player, 0 (nothing predicted) for anybody else.
fn mirror_owner(bridge: &Obj, session: i64) -> i64 {
    let local = whole(bridge, "local_player_id");
    let peer = obj(bridge, "net").map_or(0, |net| whole(&net, "local_peer_id"));
    if peer > 0 && local != 0 && session == local {
        peer
    } else {
        0
    }
}
/// The local player's mirror, claimed if it came before HELLO said whose it was.
fn claim(bridge: &Obj) {
    let local = whole(bridge, "local_player_id");
    let Some(identity) = row(bridge, "_behaviours", local).and_then(|b| obj(&b, "identity")) else {
        return;
    };
    let id = whole(&identity, "net_id");
    let owner = mirror_owner(bridge, local);
    if id > 0
        && owner != 0
        && whole(&identity, "owner_peer_id") != owner
        && let Some(mut reg) = obj(bridge, "net").and_then(|net| obj(&net, "registry"))
    {
        registry::change_owner(&mut reg, id, owner);
    }
}
fn adopt_map(bridge: &mut Obj, told: &VarDictionary) {
    let field = |name: &str| told.get(name).unwrap_or_default();
    bridge.call(
        "_adopt_map",
        &[
            field("arena_radius"),
            field("hook_layout"),
            field("courtyard_west_lane"),
            field("district"),
            field("south_run"),
            field("bowl_id"),
        ],
    );
}
fn hear_hello(bridge: &mut Obj, game: &Obj, told: &VarDictionary) {
    let field = |name: &str| told.get(name).unwrap_or_default();
    let session = field("player_id");
    bridge.set("local_player_id", &session);
    // The server's rate and tick before anything is derived from them.
    hall::rate(bridge, crate::net_glue::int(&field("tick_rate")));
    hall::sync(bridge, crate::net_glue::int(&field("server_tick")));
    adopt_map(bridge, told);
    if let Some(mut config) = obj(game, "config") {
        config.set("round_seconds", &field("round_seconds"));
    }
    claim(bridge);
    bridge.emit_signal("hello_received", &[session]);
}
fn hear_join(bridge: &Obj, game: &mut Obj, told: &VarDictionary) {
    let field = |name: &str| told.get(name).unwrap_or_default();
    let session = crate::net_glue::int(&field("player_id"));
    let key = hall::key(session);
    let team = field("team");
    let mut player = if let Some(mut player) = hall::player(game, session) {
        player.set("display_name", &field("name"));
        player
    } else {
        let Ok(mut player) = game
            .call(
                "add_player",
                &[key.to_variant(), field("name"), team.clone()],
            )
            .try_to::<Obj>()
        else {
            return;
        };
        // A client never samples: the client loop hands its own player commands.
        player.set("sampler", &Variant::nil());
        player.set("samples_input", &false.to_variant());
        let Some(identity) = build(bridge, &player, session, mirror_owner(bridge, session)) else {
            return;
        };
        let id = crate::net_glue::int(&field("net_id"));
        if let Err(error) = register(bridge, &identity, id) {
            warn("could not mirror a player", &vdict! {"error" => &error});
            return;
        }
        player
    };
    let avatar = hall::avatar(bridge, &field("avatar").stringify());
    player.set("avatar", &avatar.to_variant());
    hall::table(game, "sides").set(&key, &team);
    changed(bridge, session);
}
fn hear_prop(bridge: &Obj, game: &Obj, told: &VarDictionary) {
    let field = |name: &str| told.get(name).unwrap_or_default();
    let id = crate::net_glue::int(&field("net_id"));
    if hall::table(bridge, "_bodies").contains_key(id) {
        return;
    }
    let bus = field("vehicle").booleanize();
    let (spawner, getter) = if bus {
        ("vehicles", "get_vehicle")
    } else {
        ("props", "get_prop")
    };
    // A server may run a catalogue this build does not have: draw nothing rather than guess.
    let kind = StringName::from(&field("kind_id").stringify());
    let Some(path) = obj(game, spawner)
        .and_then(|spawner| obj(&spawner, "catalogue"))
        .and_then(|mut all| all.call(getter, vslice![kind]).try_to::<Obj>().ok())
        .map(|def| def.get("scene_path").stringify())
        .filter(|path| !path.is_empty())
    else {
        return;
    };
    let Ok(scene) = godot::tools::try_load::<PackedScene>(&path) else {
        warn("a scene would not load", &vdict! {"path" => &path});
        return;
    };
    let Some(node) = scene.instantiate() else {
        return;
    };
    let mut body = match node.try_cast::<Node3D>() {
        Ok(body) => body,
        Err(node) => {
            node.free();
            return;
        }
    };
    let Ok(mut world) = game.clone().try_cast::<Node>() else {
        body.free();
        return;
    };
    world.add_child(&body);
    body.set_global_position(field("position").try_to().unwrap_or_default());
    // A mirror is never simulated as well: gravity would fight every position written into it.
    if let Ok(mut rigid) = body.clone().try_cast::<RigidBody3D>() {
        rigid.set_freeze_enabled(true);
    }
    if let Err(error) = embody(bridge, &body, None, bus, id) {
        warn("could not mirror a body", &vdict! {"error" => &error});
        body.queue_free();
    }
}
/// The bowl's rarer messages, on a client. False for a kind this end does not know.
pub(super) fn receive(bridge: &mut Obj, game: &mut Obj, kind: i64, r: &mut Reader) -> bool {
    if !matches!(
        kind,
        HELLO | JOIN | LEAVE | TEAM | PROP | PROP_GONE | BOWL | TOYS
    ) {
        return false;
    }
    let told = wire::read(kind, r, None);
    let field = |name: &str| told.get(name).unwrap_or_default();
    if !field("ok").booleanize() {
        return true;
    }
    match kind {
        HELLO => hear_hello(bridge, game, &told),
        JOIN => hear_join(bridge, game, &told),
        LEAVE => {
            let session = crate::net_glue::int(&field("player_id"));
            release(bridge, session);
            game.call("remove_player", vslice![hall::key(session)]);
            changed(bridge, session);
        }
        TEAM => {
            let session = crate::net_glue::int(&field("player_id"));
            hall::table(game, "sides").set(&hall::key(session), &field("team"));
            changed(bridge, session);
            // The world says its sides swapped, once for a swap however many TEAMs it took.
            let round = whole(game, "round_number");
            if whole(bridge, "_swap_heard_for") != round {
                bridge.set("_swap_heard_for", &round.to_variant());
                game.emit_signal("sides_swapped", vslice![round]);
            }
        }
        PROP => hear_prop(bridge, game, &told),
        PROP_GONE => {
            let id = crate::net_glue::int(&field("net_id"));
            let behaviour = row(bridge, "_bodies", id);
            hall::table(bridge, "_bodies").remove(id);
            if let Some(behaviour) = behaviour {
                unregister(bridge, id);
                if let Some(prop) = obj(&behaviour, "prop")
                    && let Ok(mut node) = prop.try_cast::<Node>()
                {
                    node.queue_free();
                }
            }
        }
        BOWL => adopt_map(bridge, &told),
        _ => mirror_toys(bridge, &told),
    }
    true
}

// --- the bowl's toys

/// A toy's behaviour and identity, on the toy itself or (a client's mirror) in a holder of its own.
fn toy(bridge: &Obj, toy: Option<Obj>, parent: &mut Gd<Node>, id: i64) -> Option<i64> {
    let mut behaviour = hall::make(bridge, "_toy_type")?;
    let number = hall::toys(bridge).len();
    let mut holder = toy.is_none().then(|| {
        let mut node = Node3D::new_alloc();
        node.set_name(&format!("Toy{number}"));
        parent.add_child(&node);
        node.upcast::<Node>()
    });
    let at = holder.as_mut().unwrap_or(parent);
    behaviour.set("name", &"Net".to_variant());
    behaviour.set("toy", &toy.to_variant());
    add(at, &behaviour)?;
    if serving(bridge) {
        pull_one(&mut behaviour);
    }
    let identity = identity(bridge, 0, SERVER, false)?;
    add(at, &identity)?;
    match register(bridge, &identity, id) {
        Ok(id) => {
            bridge
                .get("_toy_nets")
                .call("append", &[behaviour.to_variant()]);
            Some(id)
        }
        Err(error) => {
            warn(
                "could not replicate a toy",
                &vdict! {"toy" => number as i64, "error" => &error},
            );
            hall::unlink(behaviour);
            hall::unlink(identity);
            if let Some(holder) = holder {
                hall::unlink(holder.upcast());
            }
            None
        }
    }
}
/// Every toy entity out of the registry and the tree at once: a new identity on the same toy collects every behaviour
/// under it, and must not find an old one.
fn release_toys(bridge: &Obj) {
    let net = obj(bridge, "net");
    let mirrors = obj(bridge, "_toy_holder").and_then(|h| h.try_cast::<Node>().ok());
    for value in hall::toys(bridge).iter_shared() {
        let Some(behaviour) = value.try_to::<Obj>().ok().filter(Gd::is_instance_valid) else {
            continue;
        };
        let holder = behaviour
            .clone()
            .try_cast::<Node>()
            .ok()
            .and_then(|node| node.get_parent());
        if let Some(identity) = obj(&behaviour, "identity") {
            let id = whole(&identity, "net_id");
            let known = net.as_ref().and_then(|net| obj(net, "registry"));
            if known.is_some_and(|reg| hall::table(&reg, "_by_id").contains_key(id)) {
                unregister(bridge, id);
                if let Some(net) = &net
                    && flag(net, "is_server")
                    && let Some(mut history) = obj(net, "history")
                {
                    history.call("forget", vslice![id]);
                }
            }
            hall::unlink(identity);
        }
        hall::unlink(behaviour);
        if let (Some(holder), Some(mirrors)) = (holder, &mirrors)
            && holder.get_parent().as_ref() == Some(mirrors)
        {
            hall::unlink(holder.upcast());
        }
    }
    bridge.get("_toy_nets").call("clear", &[]);
}
/// An entity for each of the bowl's toys, and TOYS naming them (kept for a joiner).
fn register_toys(bridge: &mut Obj) {
    if !serving(bridge) {
        return;
    }
    let Some(game) = obj(bridge, "game") else {
        return;
    };
    release_toys(bridge);
    let mut ids = PackedInt64Array::new();
    if let Some(toys) = obj(&game, "toys") {
        let all: godot::builtin::AnyArray = toys.get("toys").to();
        for value in all.iter_shared() {
            let Ok(body) = value.try_to::<Obj>() else {
                break;
            };
            let Ok(mut node) = body.clone().try_cast::<Node>() else {
                break;
            };
            let Some(id) = toy(bridge, Some(body), &mut node, 0) else {
                break;
            };
            ids.push(id);
        }
    }
    let body = wire::write(TOYS, vslice![TOY_MAP, ids]);
    bridge.set("_toys_body", &body.to_variant());
    broadcast(bridge, TOYS, &body);
}
/// A mirror for every id at once, whether this end's toys for the bowl exist yet or not.
fn mirror_toys(bridge: &mut Obj, told: &VarDictionary) {
    release_toys(bridge);
    if obj(bridge, "_toy_holder").is_none() {
        let mut holder = Node3D::new_alloc();
        holder.set_name("ToyMirrors");
        if let Ok(mut node) = bridge.clone().try_cast::<Node>() {
            node.add_child(&holder);
        }
        bridge.set("_toy_holder", &holder.to_variant());
    }
    let map = told.get("map_id").unwrap_or_default().stringify();
    bridge.set("_toys_map", &StringName::from(&map).to_variant());
    let ids: PackedInt64Array = told
        .get("ids")
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default();
    if let Some(mut holder) = obj(bridge, "_toy_holder").and_then(|h| h.try_cast::<Node>().ok()) {
        for id in ids.as_slice() {
            toy(bridge, None, &mut holder, *id);
        }
    }
    pair(bridge);
}
/// Each mirror handed this end's toy at its index, once this end's toys are for the map TOYS named.
fn pair(bridge: &Obj) {
    if serving(bridge) {
        return;
    }
    let mirrors = hall::toys(bridge);
    let named = bridge.get("_toys_map").stringify() == TOY_MAP;
    let own: Option<godot::builtin::AnyArray> = obj(bridge, "game")
        .filter(|_| named)
        .and_then(|game| obj(&game, "toys"))
        .and_then(|toys| toys.get("toys").try_to().ok());
    if let Some(own) = &own
        && own.len() != mirrors.len()
    {
        warn(
            "the server's map has a different number of toys",
            &vdict! {"server" => mirrors.len() as i64, "here" => own.len() as i64},
        );
    }
    for (index, value) in mirrors.iter_shared().enumerate() {
        if let Ok(mut behaviour) = value.try_to::<Obj>()
            && behaviour.is_instance_valid()
        {
            let toy = own
                .as_ref()
                .and_then(|own| own.get(index))
                .unwrap_or_default();
            behaviour.set("toy", &toy);
        }
    }
}

#[godot_api(secondary)]
impl GSSimBusesNet {
    /// The world's players, bodies, bowl and toys on the wire, on either half. Once, when the bridge is attached.
    #[func(gd_self)]
    fn connect_roster(this: Gd<Self>, bridge: Obj) {
        let Some(mut game) = obj(&bridge, "game") else {
            return;
        };
        let bound = varray![&bridge];
        let hook = |method: &str| this.callable(method).bindv(&bound);
        if !serving(&bridge) {
            game.connect("toys_clearing", &hook("toys_unpaired"));
            game.connect("toys_built", &hook("toys_paired"));
            return;
        }
        for (signal, method) in [
            ("player_added", "player_added"),
            ("player_removed", "player_removed"),
            ("toys_clearing", "toys_released"),
            ("toys_built", "toys_registered"),
            ("bowl_changed", "bowl_changed"),
            ("earned", "earned"),
        ] {
            game.connect(signal, &hook(method));
        }
        if let Some(mut props) = obj(&game, "props") {
            props.connect("spawned", &hook("prop_spawned"));
            props.connect("removed", &hook("prop_removed"));
        }
        if let Some(mut vehicles) = obj(&game, "vehicles") {
            vehicles.connect("spawned", &hook("vehicle_spawned"));
            vehicles.connect("removed", &hook("vehicle_removed"));
        }
        if obj(&game, "toys").is_some() {
            register_toys(&mut bridge.clone());
        }
    }
    #[func(gd_self)]
    fn toys_registered(_this: Gd<Self>, mut bridge: Obj) {
        register_toys(&mut bridge);
    }
    #[func(gd_self)]
    fn toys_released(_this: Gd<Self>, bridge: Obj) {
        release_toys(&bridge);
    }
    #[func(gd_self)]
    fn toys_paired(_this: Gd<Self>, bridge: Obj) {
        pair(&bridge);
    }
    #[func(gd_self)]
    fn toys_unpaired(_this: Gd<Self>, bridge: Obj) {
        hall::unpair(&bridge);
    }
    #[func(gd_self)]
    fn player_added(_this: Gd<Self>, id: Variant, bridge: Obj) {
        if !serving(&bridge) {
            return;
        }
        let key = StringName::from(&id.stringify());
        let session = io::id(&id.stringify());
        if hall::table(&bridge, "_behaviours").contains_key(session) {
            return;
        }
        if hall::key(session) != key {
            warn(
                "a player whose id is not a session key is not replicated",
                &vdict! {"id" => &key, "hint" => "use add_bot() or BfhNetBridge.player_key()"},
            );
            return;
        }
        let Some(game) = obj(&bridge, "game") else {
            return;
        };
        let Some(mut player) = hall::player(&game, session) else {
            return;
        };
        let peer = hall::peer(&bridge, session);
        let Some(identity) = build(&bridge, &player, session, peer) else {
            return;
        };
        if let Err(error) = register(&bridge, &identity, 0) {
            warn("could not replicate a player", &vdict! {"error" => &error});
            return;
        }
        if obj(&player, "avatar").is_none()
            && let Ok(pick) = bridge.get("avatar_fn").try_to::<Callable>()
            && pick.is_valid()
        {
            let avatar = pick
                .call(vslice![session])
                .try_to::<Obj>()
                .ok()
                .filter(|avatar| AVATAR.extends(avatar));
            player.set("avatar", &avatar.to_variant());
        }
        broadcast(&bridge, JOIN, &join(&bridge, &game, session));
        changed(&bridge, session);
    }
    /// The game removed them itself; the entity and the LEAVE are still ours.
    #[func(gd_self)]
    fn player_removed(_this: Gd<Self>, id: Variant, bridge: Obj) {
        let session = io::id(&id.stringify());
        if hall::table(&bridge, "_behaviours").contains_key(session) {
            release(&bridge, session);
            broadcast(&bridge, LEAVE, &wire::write(LEAVE, vslice![session]));
            changed(&bridge, session);
        }
    }
    #[func(gd_self)]
    fn prop_spawned(_this: Gd<Self>, prop: Option<Obj>, bridge: Obj) {
        if serving(&bridge)
            && let Some(prop) = prop
            && let Some(body) = obj(&prop, "node").and_then(|n| n.try_cast::<Node3D>().ok())
        {
            put_out(&bridge, &prop, body, false);
        }
    }
    #[func(gd_self)]
    fn vehicle_spawned(_this: Gd<Self>, vehicle: Option<Obj>, bridge: Obj) {
        if serving(&bridge)
            && let Some(mut vehicle) = vehicle
            && let Ok(body) = vehicle.call("body", &[]).try_to::<Gd<Node3D>>()
        {
            put_out(&bridge, &vehicle, body, true);
        }
    }
    #[func(gd_self)]
    fn prop_removed(_this: Gd<Self>, prop: Obj, reason: Variant, bridge: Obj) {
        let key = format!("p{}", whole(&prop, "instance_id"));
        forget(&bridge, &key, &reason);
    }
    #[func(gd_self)]
    fn vehicle_removed(_this: Gd<Self>, vehicle: Obj, reason: Variant, bridge: Obj) {
        let key = format!("v{}", whole(&vehicle, "instance_id"));
        forget(&bridge, &key, &reason);
    }
    /// The bowl was rebuilt for the round about to begin: told between the last round's PROP_GONEs and this one's PROPs.
    #[func(gd_self)]
    fn bowl_changed(_this: Gd<Self>, _bowl: Variant, bridge: Obj) {
        let Some(game) = obj(&bridge, "game") else {
            return;
        };
        let Some(arena) = obj(&game, "arena") else {
            return;
        };
        let body = wire::write(
            BOWL,
            &[
                num(&arena, "radius").to_variant(),
                arena.get("hook_layout"),
                arena.get("courtyard_west_lane"),
                arena.get("district"),
                arena.get("south_run"),
                game.get("bowl_id"),
            ],
        );
        broadcast(&bridge, BOWL, &body);
    }
    /// An achievement, as a notice to the one person who earned it.
    #[func(gd_self)]
    fn earned(_this: Gd<Self>, player: Variant, title: GString, points: i64, bridge: Obj) {
        let peer = hall::peer(&bridge, io::id(&player.stringify()));
        let text = format!("Achievement unlocked: {title} (+{points})");
        tell(&bridge, peer, NOTICE, &wire::write(NOTICE, vslice![text]));
    }

    // --- the bridge's own calls

    #[func(gd_self)]
    fn admit_peer(_this: Gd<Self>, mut bridge: Obj, peer: i64) {
        admit(&mut bridge, peer);
    }
    /// Seats a person or a bot under `session`; `peer` 0 for a bot. A GSResult.
    #[func(gd_self)]
    fn add_player(
        _this: Gd<Self>,
        mut bridge: Obj,
        peer: i64,
        session: i64,
        name: GString,
    ) -> Option<Obj> {
        if !serving(&bridge) {
            return moderation::fail("forbidden", "Only the server adds players.", "");
        }
        if peer > 0 {
            hall::table(&bridge, "_player_of_peer").set(peer, session);
            hall::table(&bridge, "_peer_of_player").set(session, peer);
        }
        let player = obj(&bridge, "game").and_then(|mut game| {
            game.call("add_player", vslice![hall::key(session), name])
                .try_to::<Obj>()
                .ok()
        });
        let Some(player) = player else {
            hall::table(&bridge, "_player_of_peer").remove(peer);
            hall::table(&bridge, "_peer_of_player").remove(session);
            return moderation::fail("state", "The game refused the player.", "");
        };
        // A READY that overtook the seat is answered now.
        if hall::table(&bridge, "_ready_unseated")
            .remove(peer)
            .is_some()
        {
            admit(&mut bridge, peer);
        }
        moderation::success(player.to_variant())
    }
    #[func(gd_self)]
    fn add_bot(_this: Gd<Self>, mut bridge: Obj, name: GString, team: i64) -> Option<Obj> {
        if !serving(&bridge) {
            return None;
        }
        let session = whole(&bridge, "_next_bot_session");
        bridge.set("_next_bot_session", &(session + 1).to_variant());
        obj(&bridge, "game")?
            .call(
                "add_player",
                vslice![hall::key(session), name, team, false, true],
            )
            .try_to()
            .ok()
    }
    #[func(gd_self)]
    fn remove_peer(_this: Gd<Self>, bridge: Obj, peer: i64) {
        hall::table(&bridge, "_ready_unseated").remove(peer);
        if hall::table(&bridge, "_player_of_peer").contains_key(peer) {
            drop_player(&bridge, hall::session(&bridge, peer));
        }
    }
    #[func(gd_self)]
    fn remove_player(_this: Gd<Self>, bridge: Obj, session: i64) {
        drop_player(&bridge, session);
    }
    /// Who somebody is now, told to everybody as another JOIN.
    #[func(gd_self)]
    fn refresh_player(
        _this: Gd<Self>,
        mut bridge: Obj,
        session: i64,
        name: GString,
        avatar: Option<Obj>,
    ) -> bool {
        let told = hall::refresh(&mut bridge, session, name, avatar);
        if told && let Some(game) = obj(&bridge, "game") {
            broadcast(&bridge, JOIN, &join(&bridge, &game, session));
        }
        told
    }
    #[func(gd_self)]
    fn notice(_this: Gd<Self>, bridge: Obj, peer: i64, text: GString) {
        tell(&bridge, peer, NOTICE, &wire::write(NOTICE, vslice![text]));
    }
    #[func(gd_self)]
    fn send_chat(_this: Gd<Self>, bridge: Obj, peer: i64, line: VarDictionary) {
        tell(&bridge, peer, CHAT, &chat::write(&bridge, &line));
    }
    #[func(gd_self)]
    fn toy_count(_this: Gd<Self>, bridge: Obj) -> i64 {
        hall::toy_count(&bridge)
    }
    /// The body a net id names, or null.
    #[func(gd_self)]
    fn body_of(_this: Gd<Self>, bridge: Obj, id: i64) -> Variant {
        row(&bridge, "_bodies", id)
            .and_then(|behaviour| obj(&behaviour, "prop"))
            .to_variant()
    }
    /// The net id a crate or a bus replicates under, 0 for none.
    #[func(gd_self)]
    fn net_id_of(_this: Gd<Self>, bridge: Obj, node: Option<Obj>) -> i64 {
        let Some(node) = node else { return 0 };
        hall::ids(&bridge, "_bodies")
            .into_iter()
            .find(|id| {
                row(&bridge, "_bodies", *id)
                    .and_then(|behaviour| obj(&behaviour, "prop"))
                    .is_some_and(|prop| prop == node)
            })
            .unwrap_or(0)
    }
    /// A request with nothing in it: READY, or the flashlight.
    #[func(gd_self)]
    fn ask(_this: Gd<Self>, bridge: Obj, kind: i64) {
        CHANNEL.ask(&bridge, kind, &PackedByteArray::from(&[0u8][..]));
    }
    #[func(gd_self)]
    fn ask_say(_this: Gd<Self>, bridge: Obj, channel: Variant, text: GString) {
        if !text.to_string().trim().is_empty() {
            let body = wire::write(ASK + 1, vslice![channel, text]);
            CHANNEL.ask(&bridge, 1, &body);
        }
    }
    #[func(gd_self)]
    fn ask_watch(_this: Gd<Self>, bridge: Obj, ask: i64) {
        CHANNEL.ask(&bridge, 2, &wire::write(ASK + 2, vslice![ask]));
    }
}
