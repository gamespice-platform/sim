//! Receives an avatar action and retains a pending loop until the figure or uploaded clip is ready.
use super::*;

/// Milliseconds before a model whose fetch failed is asked for again (`gs_game_avatar_models.gd` has the same).
const REFETCH_MS: i64 = 60000;

pub(crate) fn live_net(node: &mut Obj) -> Option<Obj> {
    if !CLIENT.extends(node) || CLIENT.own(node) & 64 != 0 {
        return node.call("_live_net", &[]).try_to().ok();
    }
    current(node)
}
fn current(node: &mut Obj) -> Option<Obj> {
    if let Some(net) = obj(node, "net") {
        return Some(net);
    }
    node.set("net", &Variant::nil());
    node.set("_online", &false.to_variant());
    node.set("_ask_tries", &0.to_variant());
    None
}
fn ask_stock(node: &mut Obj) {
    add(node, "_ask_tries", -1);
    let gap = number(node, "_ask_gap");
    node.set("_ask_wait", &gap.to_variant());
    node.set("_ask_gap", &(gap * 2.0).to_variant());
    if let (Some(mut net), Some(message)) = (obj(node, "net"), make(node, "_ask_type")) {
        send(&mut net, message, 0);
    }
}
pub(crate) fn ask(node: &mut Obj) {
    if !CLIENT.extends(node) || CLIENT.own(node) & 16 != 0 {
        node.call("_ask", &[]);
    } else {
        ask_stock(node);
    }
}
/// The figure of `peer`, its bridge told who that is first. None while it is not drawn.
fn figure_of(node: &mut Obj, peer: i64) -> Option<Obj> {
    if has(node, "userids", peer) {
        learn(node, peer);
    }
    let figure = node.get("figure_fn").try_to::<Callable>().ok()?;
    if !figure.is_valid() {
        return None;
    }
    figure.call(&[peer.to_variant()]).try_to().ok()
}
/// Whether `wear` has something to hang: the figure is drawn, and is not the one these wearables hang on.
fn wear_wanted(node: &mut Obj, peer: i64) -> bool {
    let Some(mut figure) = figure_of(node, peer).filter(|f| f.has_method("skeleton")) else {
        return false;
    };
    if figure.call("skeleton", &[]).is_nil() {
        return false;
    }
    let on = varray![figure.instance_id().to_i64(), &get(node, "worn", peer)];
    get(node, "_worn_on", peer) != on.to_variant()
}
/// Whether `wear_model` has something to do: a drawn figure without its model, whose file is here or may be asked for.
fn model_wanted(node: &mut Obj, models: &Obj, peer: i64) -> bool {
    let Some(figure) = figure_of(node, peer).filter(|f| f.has_method("wear_model")) else {
        return false;
    };
    let id = get(models, "ids", peer);
    let on = varray![figure.instance_id().to_i64(), &id];
    if get(models, "_on", peer) == on.to_variant() {
        return false;
    }
    if id.stringify().is_empty()
        || !node
            .get("_scenes")
            .call("get", std::slice::from_ref(&id))
            .is_nil()
    {
        return true;
    }
    let tried = models.get("_tried").call("get", &[id]);
    tried.is_nil() || Time::singleton().get_ticks_msec() as i64 - int(&tried) > REFETCH_MS
}
/// A game's `figure_fn` maps peer to player through its bridge (`player_for_peer` or `key_of_peer`), whose map
/// add_player fills on the server only; a client's is filled here from `userids`. A bridge with
/// `learn_peer(peer, userid)` does it itself (userid 0: forget).
fn learn(node: &mut Obj, peer: i64) {
    if live_net(node).is_none_or(|net| flag(&net, "is_server")) {
        return;
    }
    let figure = node.get("figure_fn").try_to::<Callable>();
    let Some(owner) = figure
        .ok()
        .filter(Callable::is_valid)
        .and_then(|figure| figure.object())
    else {
        return;
    };
    let Some(mut bridge) = obj(&owner, "bridge") else {
        return;
    };
    let told = get(node, "userids", peer);
    let userid = if told.is_nil() { 0 } else { int(&told) };
    if bridge.has_method("learn_peer") {
        bridge.call("learn_peer", vslice![peer, userid]);
        return;
    }
    let keyed = bridge.has_method("key_of_peer");
    if !keyed && !bridge.has_method("player_for_peer") {
        return;
    }
    let table = |name: &str| {
        let map = bridge.get(name);
        (map.get_type() == VariantType::DICTIONARY).then_some(name.to_string())
    };
    let Some(table) = keyed
        .then(|| table("_key_of_peer"))
        .flatten()
        .or_else(|| table("_player_of_peer"))
    else {
        return;
    };
    // The game's own entries are left alone: only what was written here is written again.
    if has(&bridge, &table, peer)
        && !(has(node, "_seeded", peer) && get(&bridge, &table, peer) == get(node, "_seeded", peer))
    {
        return;
    }
    if userid <= 0 {
        erase(&bridge, &table, peer);
        erase(node, "_seeded", peer);
        return;
    }
    let value = if !keyed {
        userid.to_variant()
    } else if bridge.has_method("session_key") {
        bridge.call("session_key", &[userid.to_variant()])
    } else {
        get(node, "_keys", peer)
    };
    set(&bridge, &table, peer, &value);
    set(node, "_seeded", peer, &value);
}
fn retry_stock(node: &mut Obj) {
    if let Some(models) = obj(node, "models") {
        let own = CLIENT.own(node) & 1024 != 0;
        for peer in keys(&models, "ids") {
            if own || model_wanted(node, &models, peer) {
                node.call("wear_model", &[peer.to_variant()]);
            }
        }
    }
    let own = CLIENT.own(node) & 512 != 0;
    for peer in keys(node, "worn") {
        if own || wear_wanted(node, peer) {
            node.call("wear", &[peer.to_variant()]);
        }
    }
    for peer in keys(node, "_waiting") {
        waiting(node, peer);
    }
}
pub(crate) fn retry(node: &mut Obj) {
    if !CLIENT.extends(node) || CLIENT.own(node) & 32 != 0 {
        node.call("_wear_again", &[]);
    } else {
        retry_stock(node);
    }
}
fn waiting(node: &mut Obj, peer: i64) {
    if CLIENT.own(node) & 256 != 0 {
        node.call("_play_waiting", &[peer.to_variant()]);
    } else {
        play_waiting(node, peer);
    }
}
fn play_waiting(node: &mut Obj, peer: i64) {
    let row = get(node, "_waiting", peer);
    if row.is_nil() {
        return;
    }
    let elapsed = (Time::singleton().get_ticks_msec() as i64 - int(&at(&row, 3))) as f64 / 1000.;
    if elapsed > 20. {
        erase(node, "_waiting", peer);
        return;
    }
    play(
        node,
        peer,
        at(&row, 0).to(),
        at(&row, 1).booleanize(),
        at(&row, 2).to::<f64>() + elapsed,
    );
    if has(node, "_waiting", peer) {
        set(node, "_waiting", peer, &row);
    }
}
fn play(node: &mut Obj, peer: i64, id: GString, looping: bool, elapsed: f64) {
    if CLIENT.own(node) & 128 != 0 {
        node.call("_play", vslice![peer, id, looping, elapsed]);
    } else {
        play_stock(node, peer, id, looping, elapsed);
    }
}
fn queue(node: &Obj, peer: i64, id: &GString, looping: bool, elapsed: f64) {
    let row = varray![
        id,
        looping,
        elapsed,
        Time::singleton().get_ticks_msec() as i64
    ];
    set(node, "_waiting", peer, &row.to_variant());
}
fn play_stock(node: &mut Obj, peer: i64, id: GString, looping: bool, elapsed: f64) {
    erase(node, "_waiting", peer);
    if has(node, "userids", peer) {
        learn(node, peer);
    }
    let figure = node.get("figure_fn");
    let figure = if figure.call("is_valid", &[]).booleanize() {
        figure
            .call("call", &[peer.to_variant()])
            .try_to::<Obj>()
            .ok()
    } else {
        None
    };
    let Some(mut figure) = figure.filter(|f| f.has_method("play_action")) else {
        if looping && peer != live_net(node).map_or(0, |net| whole(&net, "local_peer_id")) {
            queue(node, peer, &id, looping, elapsed);
        }
        return;
    };
    if looping
        && elapsed >= 1.0
        && figure
            .get("action")
            .try_to_relaxed::<StringName>()
            .is_ok_and(|current| current.to_string() == id.to_string())
    {
        return;
    }
    let args = [
        StringName::from(&id).to_variant(),
        looping.to_variant(),
        elapsed.to_variant(),
    ];
    if figure.call("play_action", &args).booleanize()
        || !id.to_string().contains('/')
        || !figure.has_method("add_action_scene")
    {
        return;
    }
    let row = entry_of(node, peer, &id).to_variant();
    let clip = prop(&row, "clip")
        .try_to_relaxed::<GString>()
        .unwrap_or_default();
    let scene = node.get("_scenes").call("get", &[id.to_variant()]);
    if scene.is_nil() || len(&row) == 0 {
        queue(node, peer, &id, looping, elapsed);
        if !clip.is_empty() {
            node.call("fetch_clip", &[row]);
        }
        return;
    }
    if clip.is_empty() {
        return;
    }
    let added = figure.call(
        "add_action_scene",
        vslice![StringName::from(&id), scene, clip, prop(&row, "loop")],
    );
    if !added.is_nil() && prop(&added, "ok").booleanize() {
        figure.call("play_action", &args);
    }
}
fn entry_of(node: &mut Obj, actor: i64, id: &GString) -> VarDictionary {
    let row = get(node, "loadouts", actor);
    if !row.is_nil() {
        for i in 0..len(&row) {
            let entry = at(&row, i);
            if prop(&entry, "id") == id.to_variant() {
                return entry.to();
            }
        }
    }
    if actor == live_net(node).map_or(0, |net| whole(&net, "local_peer_id")) {
        return node
            .get("_own")
            .call("get", &[id.to_variant()])
            .try_to()
            .unwrap_or_default();
    }
    VarDictionary::new()
}
fn received(node: &mut Obj, message: &Obj) {
    let Some(net) = obj(node, "net") else { return };
    let actor = whole(message, "actor");
    if actor == whole(&net, "local_peer_id") {
        return;
    }
    let Some(clock) = obj(&net, "clock") else {
        return;
    };
    let late = (whole(&clock, "tick") - whole(message, "start_tick")).max(0);
    let elapsed = late as f64 / whole(&clock, "tick_rate").max(1) as f64;
    play(
        node,
        actor,
        message.get("id").to(),
        flag(message, "loop"),
        elapsed,
    );
}
fn peer(node: &mut Obj, message: &Obj) {
    let actor = whole(message, "actor");
    let userid = whole(message, "userid");
    if userid > 0 {
        set(node, "userids", actor, &userid.to_variant());
        set(
            node,
            "_keys",
            actor,
            &StringName::from(&format!("u{userid}")).to_variant(),
        );
    } else {
        for table in ["userids", "_waiting", "_worn_on", "_wearers"] {
            erase(node, table, actor);
        }
        if let Some(mut models) = obj(node, "models") {
            models.call("forget", &[actor.to_variant()]);
        }
    }
    learn(node, actor);
}
fn model_rx(node: &mut Obj, message: &Obj) {
    let actor = whole(message, "actor");
    if let Some(mut models) = obj(node, "models") {
        models.call("told", &[actor.to_variant(), message.get("id")]);
    }
    node.call("wear_model", &[actor.to_variant()]);
}
fn loadout_rx(node: &mut Obj, message: &Obj) {
    let actor = whole(message, "actor");
    let me = obj(node, "net").map_or(0, |net| whole(&net, "local_peer_id"));
    if has(node, "userids", me) {
        node.set("_ask_tries", &0.to_variant());
    }
    let worn = message.get("wearables");
    if len(&worn) == 0 {
        erase(node, "worn", actor);
    } else {
        set(node, "worn", actor, &worn);
        erase(node, "_worn_on", actor);
    }
    node.call("wear", &[actor.to_variant()]);
    let entries = message.get("entries");
    if len(&entries) == 0 {
        erase(node, "loadouts", actor);
        return;
    }
    set(node, "loadouts", actor, &entries);
    if me == actor {
        node.call("apply_to_input", std::slice::from_ref(&entries));
    }
    for i in 0..len(&entries) {
        let row = at(&entries, i);
        if prop(&row, "clip")
            .try_to_relaxed::<GString>()
            .is_ok_and(|clip| !clip.is_empty())
        {
            node.call("fetch_clip", &[row]);
        }
    }
    waiting(node, actor);
}
pub(super) fn dispatch(node: &mut Obj, method: &StringName, message: &Obj) -> bool {
    let hooks = CLIENT.own(node);
    match method.to_string().as_str() {
        "_on_message" if hooks & 1 == 0 => received(node, message),
        "_on_peer" if hooks & 2 == 0 => peer(node, message),
        "_on_model" if hooks & 4 == 0 => model_rx(node, message),
        "_on_loadout" if hooks & 8 == 0 => loadout_rx(node, message),
        _ => return false,
    }
    true
}
#[godot_api(secondary)]
impl GSSimGameFrameNode {
    #[func(gd_self)]
    fn entry_of(this: Gd<Self>, peer_id: i64, id: GString) -> VarDictionary {
        entry_of(&mut this.upcast(), peer_id, &id)
    }
    #[func(gd_self)]
    fn _on_requested(this: Gd<Self>, entry: VarDictionary) {
        let mut node = this.upcast::<Object>();
        let id = entry
            .get("id")
            .and_then(|v| v.try_to_relaxed::<GString>().ok())
            .unwrap_or_default();
        let looping = entry.get("loop").is_some_and(|v| v.booleanize());
        let peer = live_net(&mut node).map_or(0, |net| whole(&net, "local_peer_id"));
        play(&mut node, peer, id.clone(), looping, 0.);
        if flag(&node, "_online")
            && let (Some(mut net), Some(mut out)) = (obj(&node, "net"), make(&node, "_action_type"))
        {
            out.set("id", &id.to_variant());
            out.set("loop", &looping.to_variant());
            send(&mut net, out, 0);
        }
    }
    #[func(gd_self)]
    fn _ask(this: Gd<Self>) {
        ask_stock(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _learn(this: Gd<Self>, peer_id: i64) {
        learn(&mut this.upcast(), peer_id);
    }
    #[func(gd_self)]
    fn _live_net(this: Gd<Self>) -> Option<Obj> {
        current(&mut this.upcast())
    }
    #[func(gd_self)]
    fn _wear_again(this: Gd<Self>) {
        retry_stock(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _play(this: Gd<Self>, peer_id: i64, id: GString, looping: bool, elapsed: f64) {
        play_stock(&mut this.upcast(), peer_id, id, looping, elapsed);
    }
    #[func(gd_self)]
    fn _play_waiting(this: Gd<Self>, peer_id: i64) {
        play_waiting(&mut this.upcast(), peer_id);
    }
    #[func(gd_self)]
    fn _on_message(this: Gd<Self>, message: Obj) {
        received(&mut this.upcast(), &message);
    }
    #[func(gd_self)]
    fn _on_peer(this: Gd<Self>, message: Obj) {
        peer(&mut this.upcast(), &message);
    }
    #[func(gd_self)]
    fn _on_model(this: Gd<Self>, message: Obj) {
        model_rx(&mut this.upcast(), &message);
    }
    #[func(gd_self)]
    fn _on_loadout(this: Gd<Self>, message: Obj) {
        loadout_rx(&mut this.upcast(), &message);
    }
}
