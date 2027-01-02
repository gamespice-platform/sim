//! What a client builds from the wire: the hello, the map in parts, toys, survivors, zombie mirrors.
use super::items::{point, write_point};
use super::people::{add, create, key, player};
use super::signals::broadcast;
use super::wire;
use super::{GSSimZzNetworkNode, Obj, at, flag, int, obj, real};
use crate::net_glue::prop;
use godot::classes::{Engine, Node, Node3D, PackedScene, ResourceLoader};
use godot::prelude::*;
use gs_sim_snapshot::{Reader, Writer};

const PART: usize = wire::MAP_PART_BYTES;
const SKY_SIZE_STEP: f64 = 0.02;

fn alive(value: &Variant) -> Option<Obj> {
    value
        .try_to::<Obj>()
        .ok()
        .filter(|held| held.is_instance_valid())
}

fn free(held: &mut Obj) {
    held.call("queue_free", &[]);
}

fn node(of: &Obj) -> Option<Gd<Node>> {
    of.clone().try_cast::<Node>().ok()
}

fn detach(held: &Obj) {
    if let Some(mut held) = node(held) {
        if let Some(mut parent) = held.get_parent() {
            parent.remove_child(&held);
        }
        held.queue_free();
    }
}

fn is_client(bridge: &Obj) -> bool {
    obj(bridge, "net").is_some_and(|net| !flag(&net, "is_server"))
}

/// A server-owned identity beside its behaviour, not yet in the tree.
fn server_identity(bridge: &Obj) -> Option<Obj> {
    let mut identity = create(bridge, "Identity")?;
    identity.set("owner_peer_id", &0i64.to_variant());
    identity.set("authority", &0i64.to_variant());
    Some(identity)
}

/// Puts an identity in the registry; what refused it, or None.
fn register(bridge: &Obj, identity: &Obj, net_id: i64) -> Option<String> {
    let Some(net) = obj(bridge, "net") else {
        return Some("no link".into());
    };
    let (Some(mut registry), Some(clock)) = (obj(&net, "registry"), obj(&net, "clock")) else {
        return Some("no registry".into());
    };
    let done = registry.call(
        "register",
        &[
            identity.to_variant(),
            net_id.to_variant(),
            clock.get("tick"),
            net.get("config"),
        ],
    );
    (!prop(&done, "ok").booleanize()).then(|| prop(&done, "error").stringify().to_string())
}

fn map_id(game: &Obj) -> Option<StringName> {
    let id = obj(game, "map")?.call("id", &[]);
    Some(StringName::from(id.stringify().to_string().as_str()))
}

// ---- Zombie mirrors --------------------------------------------------------------------------

pub(super) fn mirror_zombie(bridge: &mut Obj, info: &VarDictionary) {
    let field = |name: &str| info.get(name).unwrap_or_default();
    let net_id = real(&field("net_id")) as i64;
    let mirrors = bridge.get("_zombie_mirrors");
    if at(&mirrors, &net_id.to_variant()).is_some() || obj(bridge, "net").is_none() {
        return;
    }
    let path = bridge.get("ZOMBIE_SCENE").stringify();
    let mut loader = ResourceLoader::singleton();
    let scene = loader
        .exists(&path)
        .then(|| loader.load(&path))
        .flatten()
        .and_then(|scene| scene.try_cast::<PackedScene>().ok());
    let Some(body) = scene.and_then(|scene| scene.instantiate()) else {
        godot_warn!("zz.net: the zombie scene did not load: {path}");
        return;
    };
    let mut body: Obj = body.upcast();
    let kind = field("kind");
    let variant = field("variant");
    body.set("mirror", &true.to_variant());
    body.set("kind", &kind);
    body.set("variant", &variant);

    let world = alive(&bridge.get("_zombie_world")).or_else(|| {
        let mut game = obj(bridge, "game")?;
        let mut world: Obj = Node3D::new_alloc().upcast();
        add(&mut game, &mut world, "ZombieMirrors");
        bridge.set("_zombie_world", &world.to_variant());
        Some(world)
    });
    let Some(mut world) = world else {
        free(&mut body);
        return;
    };
    world.call("add_child", &[body.to_variant()]);
    body.set("global_position", &field("at"));

    let (Some(mut behaviour), Some(mut identity)) =
        (create(bridge, "ZzNpcNet"), server_identity(bridge))
    else {
        free(&mut body);
        return;
    };
    behaviour.set("body", &body.to_variant());
    add(&mut body, &mut behaviour, "Net");
    add(&mut body, &mut identity, "Identity");
    if let Some(error) = register(bridge, &identity, net_id) {
        godot_warn!("zz.net: could not mirror a zombie: {net_id} {error}");
        free(&mut body);
        return;
    }
    mirrors.call("set", &[net_id.to_variant(), behaviour.to_variant()]);
    if let Some(mut limbs) = obj(bridge, "ZzZombieLimbs") {
        limbs.call(
            "attach",
            &[body.to_variant(), body.get("kind"), body.get("variant")],
        );
    }
    bridge.emit_signal(
        "npc_added",
        &[net_id.to_variant(), kind, variant, body.to_variant()],
    );
}

pub(super) fn drop_zombie_mirror(bridge: &mut Obj, net_id: i64, killed: bool, death: &Variant) {
    let mirrors = bridge.get("_zombie_mirrors");
    let id = net_id.to_variant();
    let held = at(&mirrors, &id);
    mirrors.call("erase", std::slice::from_ref(&id));
    let Some(mut behaviour) = held.as_ref().and_then(alive) else {
        return;
    };
    if let Some(mut registry) = obj(bridge, "net").and_then(|net| obj(&net, "registry")) {
        registry.call("unregister", std::slice::from_ref(&id));
    }
    let Some(mut body) = alive(&behaviour.get("body")) else {
        return;
    };
    // The body stays for its fall when it was killed; nothing replicates it from here on.
    free(&mut behaviour);
    body.set("death", death);
    bridge.emit_signal("npc_removed", &[id, killed.to_variant(), body.to_variant()]);
    if !killed && body.is_instance_valid() {
        free(&mut body);
    }
}

// ---- The hello -------------------------------------------------------------------------------

fn adopt_rate(bridge: &Obj, rate: i64) {
    let (Some(net), Some(mut game)) = (obj(bridge, "net"), obj(bridge, "game")) else {
        return;
    };
    let before = int(&game, "tick_rate");
    if flag(&net, "is_server")
        || rate == before
        || !game
            .call("set_tick_rate", &[rate.to_variant()])
            .booleanize()
    {
        return;
    }
    let now = int(&game, "tick_rate");
    for part in ["config", "clock"] {
        if let Some(mut part) = obj(&net, part) {
            part.set("tick_rate", &now.to_variant());
        }
    }
    let modern = crate::zz_tick::global("GSAddonApi")
        .is_some_and(|mut api| real(&api.call("build_level", &["gs_net".to_variant()])) >= 7.0);
    match crate::zz_tick::global("GSNetClock").filter(|_| modern) {
        Some(mut clock) => {
            clock.call("adopt_tick_rate", &[now.to_variant()]);
        }
        None => {
            let mut engine = Engine::singleton();
            let steps = engine
                .get_max_physics_steps_per_frame()
                .max((0.25 * now as f64).ceil() as i32);
            engine.set_max_physics_steps_per_frame(steps);
            engine.set_physics_ticks_per_second(now as i32);
        }
    }
    godot_print!("zz.net: adopted the server's tick rate, was {before}, now {now}");
}

fn owner_of(bridge: &Obj, session_id: i64) -> i64 {
    let Some(net) = obj(bridge, "net") else {
        return 0;
    };
    let (peer, mine) = (int(&net, "local_peer_id"), int(bridge, "local_player_id"));
    if peer > 0 && mine != 0 && session_id == mine {
        peer
    } else {
        0
    }
}

/// The local survivor may be on the map before the hello says which one it is.
fn claim(bridge: &Obj) {
    let mine = int(bridge, "local_player_id");
    let Some(identity) =
        super::admit::behaviour(bridge, mine).and_then(|held| obj(&held, "identity"))
    else {
        return;
    };
    let claimed = owner_of(bridge, mine);
    if claimed == 0
        || int(&identity, "owner_peer_id") == claimed
        || !identity.clone().call("is_registered", &[]).booleanize()
    {
        return;
    }
    if let Some(mut registry) = obj(bridge, "net").and_then(|net| obj(&net, "registry")) {
        registry.call(
            "change_owner",
            &[identity.get("net_id"), claimed.to_variant()],
        );
    }
}

fn hello(bridge: &mut Obj, game: &Obj, r: &mut Reader) {
    let told = wire::hello(r);
    if !told.ok {
        return;
    }
    bridge.set("local_player_id", &told.id.to_variant());
    if !told.caps.is_empty()
        && is_client(bridge)
        && let Some(mut caps) = obj(bridge, "ZzCaps")
    {
        let refused = caps.call("adopt_advertised", &[told.caps.as_str().to_variant()]);
        let refused: PackedStringArray = refused.try_to().unwrap_or_else(|_| {
            super::super::list(refused.clone())
                .iter()
                .map(|why| why.stringify())
                .collect()
        });
        for why in refused.as_slice() {
            godot_error!("zz.net: the server's limits are not usable: {why}");
        }
    }
    // Before the clock: it converts its error and lead through the tick rate.
    adopt_rate(bridge, told.rate);
    let rtt = bridge
        .get("rtt_source")
        .try_to::<Callable>()
        .ok()
        .filter(Callable::is_valid)
        .map_or(0.0, |source| real(&source.call(&[])));
    if let Some(mut clock) = obj(bridge, "net").and_then(|net| obj(&net, "clock")) {
        clock.call(
            "sync_from_server",
            &[told.tick.to_variant(), rtt.max(0.0).to_variant()],
        );
    }
    if let Some(mut config) = obj(game, "config") {
        config.set("difficulty", &told.difficulty.to_variant());
        config.set("max_incaps", &told.incaps.to_variant());
    }
    claim(bridge);
    bridge.emit_signal("hello_received", &[told.id.to_variant()]);
}

// ---- The map ---------------------------------------------------------------------------------

fn built_bytes(bridge: &Obj) -> PackedByteArray {
    bridge.get("_built_bytes").try_to().unwrap_or_default()
}

/// Whether a part is a piece of the map this end already stands on.
fn built_prefix(bridge: &Obj, index: i64, count: i64, piece: &[u8]) -> bool {
    let built = built_bytes(bridge);
    let built = built.as_slice();
    let standing = obj(bridge, "game").is_some_and(|game| obj(&game, "map").is_some());
    if built.is_empty() || !standing || index < 0 || count != built.len().div_ceil(PART) as i64 {
        return false;
    }
    let from = index as usize * PART;
    from <= built.len() && built[from..].starts_with(piece)
}

fn build_map(bridge: &mut Obj, encoded: &PackedByteArray) {
    let Some(mut game) = obj(bridge, "game") else {
        return;
    };
    let built = built_bytes(bridge);
    if obj(&game, "map").is_some() && !built.is_empty() && built.as_slice() == encoded.as_slice() {
        game.call("restart_same_map", &[]);
        let id = map_id(&game).unwrap_or_default();
        bridge.emit_signal("map_repeated", &[id.to_variant()]);
        return;
    }
    let Some(mut documents) = obj(bridge, "ZzMapDoc") else {
        return;
    };
    let decoded = documents.call("decode", &[encoded.to_variant()]);
    if !prop(&decoded, "ok").booleanize() {
        let error = prop(&decoded, "error");
        godot_warn!("zz.net: the server's map does not decode: {error}");
        return;
    }
    let done = game.call("build_map", &[prop(&decoded, "value")]);
    if prop(&done, "ok").booleanize() {
        bridge.set("_built_bytes", &encoded.to_variant());
        let id = map_id(&game).unwrap_or_default();
        bridge.emit_signal("map_received", &[id.to_variant()]);
    }
}

fn map_part(bridge: &mut Obj, r: &mut Reader) {
    let part = wire::map_part(r);
    if !part.ok {
        return;
    }
    let mut incoming = bridge
        .get("_incoming_map")
        .try_to::<VarDictionary>()
        .unwrap_or_default();
    if incoming.is_empty()
        || incoming
            .get("seq")
            .is_none_or(|seq| real(&seq) as i64 != part.seq)
    {
        incoming = VarDictionary::new();
        incoming.set("seq", part.seq);
        incoming.set("count", part.count);
        incoming.set("pieces", &VarDictionary::new().to_variant());
        bridge.set("_incoming_map", &incoming.to_variant());
        if !built_prefix(bridge, part.index, part.count, &part.piece) {
            bridge.emit_signal("map_incoming", &[]);
        }
    }
    let Some(mut pieces) = incoming
        .get("pieces")
        .and_then(|pieces| pieces.try_to::<VarDictionary>().ok())
    else {
        return;
    };
    pieces.set(part.index, &PackedByteArray::from(part.piece).to_variant());
    let count = incoming.get("count").map_or(0, |count| real(&count) as i64);
    if (pieces.len() as i64) < count {
        return;
    }
    let mut whole = Vec::with_capacity(count.max(0) as usize * PART);
    for index in 0..count {
        let piece = pieces
            .get(index)
            .and_then(|p| p.try_to::<PackedByteArray>().ok());
        let Some(piece) = piece else {
            return;
        };
        whole.extend_from_slice(piece.as_slice());
    }
    bridge.set("_incoming_map", &VarDictionary::new().to_variant());
    build_map(bridge, &PackedByteArray::from(whole));
}

// ---- Toys ------------------------------------------------------------------------------------

fn toy_nets(bridge: &Obj) -> VarArray {
    bridge.get("_toy_nets").try_to().unwrap_or_default()
}

/// A toy's behaviour and identity: under the toy itself, or (`toy` None) under a holder in `parent`.
fn toy_entity(
    bridge: &Obj,
    toy: Option<&Obj>,
    parent: Option<&mut Obj>,
    net_id: i64,
) -> Option<Obj> {
    let mut nets = toy_nets(bridge);
    let mut behaviour = create(bridge, "ZzToyNet")?;
    let mut identity = server_identity(bridge)?;
    let mut holder = None;
    let mut place = match (toy, parent) {
        (_, Some(parent)) => {
            let mut held: Obj = Node3D::new_alloc().upcast();
            add(parent, &mut held, &format!("Toy{}", nets.len()));
            holder = Some(held.clone());
            held
        }
        (Some(toy), None) => toy.clone(),
        (None, None) => return None,
    };
    behaviour.set("toy", &toy.map_or(Variant::nil(), |toy| toy.to_variant()));
    // The behaviour first: the identity collects its behaviours when it is ready.
    add(&mut place, &mut behaviour, "Net");
    if !is_client(bridge) {
        behaviour.call("pull", &[]);
    }
    add(&mut place, &mut identity, "Identity");
    if let Some(error) = register(bridge, &identity, net_id) {
        godot_warn!("zz.net: could not replicate a toy: {} {error}", nets.len());
        detach(&behaviour);
        detach(&identity);
        if let Some(holder) = holder {
            detach(&holder);
        }
        return None;
    }
    nets.push(&behaviour.to_variant());
    Some(behaviour)
}

fn release_toys(this: &Gd<GSSimZzNetworkNode>) {
    let bridge: Obj = this.clone().upcast();
    let mut nets = toy_nets(&bridge);
    let net = obj(&bridge, "net");
    let holder = alive(&bridge.get("_toy_holder"));
    for held in nets.iter_shared() {
        let Some(behaviour) = alive(&held) else {
            continue;
        };
        let identity = alive(&behaviour.get("identity"));
        if let (Some(identity), Some(net)) = (&identity, &net)
            && let Some(mut registry) = obj(net, "registry")
        {
            let id = identity.get("net_id");
            if registry.call("has", std::slice::from_ref(&id)).booleanize() {
                if flag(net, "is_server") {
                    GSSimZzNetworkNode::_unregister(this.clone(), real(&id) as i64);
                } else {
                    registry.call("unregister", &[id]);
                }
            }
        }
        let place = node(&behaviour).and_then(|held| held.get_parent());
        if let Some(identity) = identity {
            detach(&identity);
        }
        detach(&behaviour);
        if let (Some(place), Some(holder)) = (place, &holder)
            && place
                .get_parent()
                .is_some_and(|parent| parent.instance_id() == holder.instance_id())
        {
            detach(&place.upcast());
        }
    }
    nets.clear();
}

fn pair_toys(bridge: &Obj) {
    let Some(game) = obj(bridge, "game").filter(|_| is_client(bridge)) else {
        return;
    };
    let nets = toy_nets(bridge);
    let told = bridge.get("_toys_map").stringify();
    let mut toys = obj(&game, "map")
        .and_then(|map| obj(&map, "toys"))
        .filter(|_| map_id(&game).is_some_and(|id| id.to_string() == told.to_string()));
    if let Some(toys) = &mut toys {
        let here = real(&toys.call("count", &[])) as usize;
        if here != nets.len() {
            godot_warn!(
                "zz.net: the server's map has a different number of toys: {} there, {here} here",
                nets.len()
            );
        }
    }
    for (index, held) in nets.iter_shared().enumerate() {
        if let Some(mut behaviour) = alive(&held) {
            let toy = toys.as_mut().map_or(Variant::nil(), |toys| {
                toys.call("toy", &[(index as i64).to_variant()])
            });
            behaviour.set("toy", &toy);
        }
    }
}

fn apply_toys(bridge: &mut Obj, r: &mut Reader) {
    let (map, Some(ids)) = wire::toys(r) else {
        return;
    };
    let Ok(this) = bridge.clone().try_cast::<GSSimZzNetworkNode>() else {
        return;
    };
    release_toys(&this);
    let mut holder = alive(&bridge.get("_toy_holder")).unwrap_or_else(|| {
        let mut holder: Obj = Node3D::new_alloc().upcast();
        add(bridge, &mut holder, "ToyMirrors");
        bridge.set("_toy_holder", &holder.to_variant());
        holder
    });
    bridge.set("_toys_map", &map.to_variant());
    for id in ids {
        toy_entity(bridge, None, Some(&mut holder), id);
    }
    pair_toys(bridge);
}

// ---- Survivors -------------------------------------------------------------------------------

fn join(bridge: &mut Obj, game: &mut Obj, r: &mut Reader) {
    let told = wire::join(r);
    if !told.ok {
        return;
    }
    let id = key(told.id);
    let mut who = match player(game, told.id) {
        Some(mut who) => {
            who.set("display_name", &told.name.to_variant());
            who
        }
        None => {
            let made = game.call(
                "add_player",
                &[id.clone(), told.name.to_variant(), told.team.to_variant()],
            );
            let Some(mut who) = alive(&made) else {
                return;
            };
            who.set("sampler", &Variant::nil());
            who.set("samples_input", &false.to_variant());
            let owner = owner_of(bridge, told.id);
            let identity = bridge.call("_build_entity", &[who.to_variant(), owner.to_variant()]);
            let Some(identity) = alive(&identity) else {
                return;
            };
            if let Some(error) = register(bridge, &identity, told.net_id) {
                godot_warn!("zz.net: could not mirror a survivor: {} {error}", told.id);
                return;
            }
            who
        }
    };
    who.set("avatar", &told.avatar);
    game.get("sides").call("set", &[id, told.team.to_variant()]);
    who.set("team", &told.team.to_variant());
    bridge.emit_signal("roster_changed", &[told.id.to_variant()]);
}

/// The client's structural events; false for a kind this file does not know.
pub(super) fn receive(bridge: &mut Obj, game: &mut Obj, kind: i64, r: &mut Reader) -> bool {
    match kind {
        0 => hello(bridge, game, r),
        1 => {
            if let Some(encoded) = wire::map(r) {
                build_map(bridge, &encoded);
            }
        }
        2 => join(bridge, game, r),
        3 => {
            let id = r.read_varint();
            if r.exhausted {
                return true;
            }
            if let Ok(this) = bridge.clone().try_cast::<GSSimZzNetworkNode>() {
                GSSimZzNetworkNode::_release_entity(this, id);
            }
            game.call("remove_player", &[key(id)]);
            bridge.emit_signal("roster_changed", &[id.to_variant()]);
        }
        37 => apply_toys(bridge, r),
        50 => map_part(bridge, r),
        62 => {
            let sort = r.read_bits(2);
            let (from, to) = (point(r), point(r));
            let seconds = (r.read_varint() as f64 / 100.0).clamp(0.01, 60.0);
            let size = r.read_bits(8) as f64 * SKY_SIZE_STEP;
            if !r.exhausted {
                bridge.emit_signal(
                    "sky_shot",
                    &[
                        sort.to_variant(),
                        from.to_variant(),
                        to.to_variant(),
                        seconds.to_variant(),
                        size.to_variant(),
                    ],
                );
            }
        }
        _ => return false,
    }
    true
}

#[godot_api(secondary)]
impl GSSimZzNetworkNode {
    /// The mirror of a zombie, null when this end has none.
    #[func(gd_self)]
    fn zombie_mirror(this: Gd<Self>, net_id: i64) -> Variant {
        at(&this.get("_zombie_mirrors"), &net_id.to_variant())
            .as_ref()
            .and_then(alive)
            .map_or(Variant::nil(), |held| held.get("body"))
    }

    #[func(gd_self)]
    fn _is_built_prefix(this: Gd<Self>, index: i64, count: i64, piece: PackedByteArray) -> bool {
        built_prefix(&this.upcast(), index, count, piece.as_slice())
    }

    /// A told map, built unless it is the one already standing.
    #[func(gd_self)]
    fn _build_told_map(this: Gd<Self>, encoded: PackedByteArray) {
        build_map(&mut this.upcast(), &encoded);
    }

    #[func(gd_self)]
    fn _adopt_tick_rate(this: Gd<Self>, rate: i64) {
        adopt_rate(&this.upcast(), rate);
    }

    #[func(gd_self)]
    fn _release_toys(this: Gd<Self>) {
        release_toys(&this);
    }

    #[func(gd_self)]
    fn _pair_pending_toys(this: Gd<Self>) {
        pair_toys(&this.upcast());
    }

    /// Client: the old map's toys are about to go; the mirrors stay registered, without them.
    #[func(gd_self)]
    fn _unpair_toys(this: Gd<Self>) {
        for held in toy_nets(&this.upcast()).iter_shared() {
            if let Some(mut behaviour) = alive(&held) {
                behaviour.set("toy", &Variant::nil());
            }
        }
    }

    /// Server: every toy of a new map is an entity, told to everybody in toy order.
    #[func(gd_self)]
    fn _register_toys(this: Gd<Self>) {
        let mut bridge: Obj = this.clone().upcast();
        let Some(game) = obj(&bridge, "game") else {
            return;
        };
        if !obj(&bridge, "net").is_some_and(|net| flag(&net, "is_server")) {
            return;
        }
        release_toys(&this);
        let mut ids = Vec::new();
        if let Some(toys) = obj(&game, "map").and_then(|map| obj(&map, "toys")) {
            for toy in super::super::list(toys.get("toys")) {
                let net = alive(&toy)
                    .and_then(|toy| toy_entity(&bridge, Some(&toy), None, 0))
                    .and_then(|behaviour| obj(&behaviour, "identity"));
                let Some(identity) = net else {
                    break;
                };
                ids.push(int(&identity, "net_id"));
            }
        }
        let map = map_id(&game).unwrap_or_default().to_string();
        let body = wire::toys_body(&map, &ids);
        bridge.set("_toys_body", &body.to_variant());
        broadcast(bridge, 37, body);
    }

    /// How many toys this end replicates (a client: mirrors paired with a toy).
    #[func(gd_self)]
    fn toy_count(this: Gd<Self>) -> i64 {
        let bridge: Obj = this.upcast();
        let server = !is_client(&bridge);
        toy_nets(&bridge)
            .iter_shared()
            .filter_map(|held| alive(&held))
            .filter(|behaviour| server || obj(behaviour, "toy").is_some())
            .count() as i64
    }

    /// Server: one shot of the game's sky, to everybody. Connected to the sky field's `shot`.
    #[func(gd_self)]
    fn _on_sky_shot(
        this: Gd<Self>,
        kind: i64,
        from: Vector3,
        to: Vector3,
        seconds: f64,
        size: f64,
    ) {
        let mut w = Writer::new();
        w.write_bits(kind, 2);
        write_point(&mut w, from);
        write_point(&mut w, to);
        w.write_varint(((seconds * 100.0).round() as i64).clamp(1, 6000));
        w.write_bits(((size / SKY_SIZE_STEP).round() as i64).clamp(1, 255), 8);
        broadcast(this.upcast(), 62, wire::bytes(w));
    }
}
