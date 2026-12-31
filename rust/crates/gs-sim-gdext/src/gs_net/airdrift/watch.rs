//! Replace the watched game objects as a map or cvar changes. The private
//! spectator list is recomputed only on a view change, and only for ready peers.
use super::events::session;
use super::{GSSimAirdriftNet, Obj, broadcast, flag, obj, tell, whole};
use crate::net_bits::stream::write_text;
use crate::net_glue::int;
use godot::classes::Node3D;
use godot::prelude::*;
use gs_sim_snapshot::Writer;

fn wire(bridge: &Obj, old: Option<Obj>, new: Option<Obj>, signals: &[(&str, &str)]) {
    for (signal, method) in signals {
        let callback = Callable::from_object_method(bridge, *method);
        if let Some(mut old) = old.clone()
            && old.is_connected(*signal, &callback)
        {
            old.disconnect(*signal, &callback);
        }
        if let Some(mut new) = new.clone()
            && !new.is_connected(*signal, &callback)
        {
            new.connect(*signal, &callback);
        }
    }
}

pub(super) fn hunters(bridge: &mut Obj, spawner: Option<Obj>) {
    let old = obj(bridge, "_watched_spawner");
    wire(
        bridge,
        old,
        spawner.clone(),
        &[
            ("spawned", "_on_hunter_spawned"),
            ("removed", "_on_hunter_removed"),
        ],
    );
    if let Ok(nets) = bridge.get("_hunter_nets").try_to::<AnyDictionary>() {
        for instance in nets.keys_array().iter_shared() {
            forget(bridge, int(&instance));
        }
    }
    bridge.set("_watched_spawner", &spawner.to_variant());
    if let Some(mut spawner) = spawner
        && let Ok(rows) = spawner.call("all_npcs", &[]).try_to::<AnyArray>()
    {
        for row in rows.iter_shared() {
            if let Ok(npc) = row.try_to::<Obj>() {
                spawn(bridge, npc);
            }
        }
    }
}

pub(super) fn spectate(bridge: &mut Obj, manager: Option<Obj>) {
    let old = obj(bridge, "_watched_spectate");
    wire(
        bridge,
        old,
        manager.clone(),
        &[
            ("view_changed", "_on_view_changed"),
            ("retargeted", "_on_retargeted"),
        ],
    );
    bridge.set("_watched_spectate", &manager.to_variant());
    bridge.get("_sent_spectators").call("clear", &[]);
}

fn create(bridge: &Obj, name: &str) -> Option<Obj> {
    obj(bridge, name)?.call("new", &[]).try_to().ok()
}

fn spawn(bridge: &Obj, npc: Obj) {
    let nets = bridge.get("_hunter_nets");
    let id = npc.get("instance_id");
    if nets.call("has", std::slice::from_ref(&id)).booleanize() {
        return;
    }
    let (Some(net), Some(def), Some(mut body), Some(mut behaviour), Some(mut identity)) = (
        obj(bridge, "net"),
        obj(&npc, "def"),
        obj(&npc, "node").and_then(|node| node.try_cast::<Node3D>().ok()),
        create(bridge, "AirdriftNpcNet"),
        create(bridge, "Identity"),
    ) else {
        return;
    };
    behaviour.set("name", &"Net".to_variant());
    behaviour.set("npc", &npc.to_variant());
    behaviour.set("body", &body.to_variant());
    let Ok(child) = behaviour.clone().try_cast::<Node>() else {
        return;
    };
    body.add_child(&child);
    identity.set("name", &"Identity".to_variant());
    identity.set("owner_peer_id", &0i64.to_variant());
    identity.set("authority", &0i64.to_variant());
    identity.set("always_relevant", &true.to_variant());
    let Ok(child) = identity.clone().try_cast::<Node>() else {
        return;
    };
    body.add_child(&child);
    let (Some(mut registry), Some(clock)) = (obj(&net, "registry"), obj(&net, "clock")) else {
        return;
    };
    let registered = registry.call(
        "register",
        &[
            identity.to_variant(),
            0i64.to_variant(),
            clock.get("tick"),
            net.get("config"),
        ],
    );
    if !crate::net_glue::prop(&registered, "ok").booleanize() {
        godot_warn!(
            "Could not replicate a hunter: {}",
            crate::net_glue::prop(&registered, "error")
        );
        return;
    }
    nets.call("set", &[id, behaviour.to_variant()]);
    crate::body_mirror::pull_one(&mut behaviour);
    let mut w = Writer::new();
    w.write_varint(whole(&identity, "net_id"));
    write_text(&mut w, &def.get("id").stringify().to_string(), 64);
    let p = body.get_global_position();
    w.write_vec3_range([p.x, p.y, p.z], -65536., 65536., 28);
    broadcast(bridge, 11, &PackedByteArray::from(w.bytes));
}

fn forget(bridge: &Obj, instance: i64) {
    let nets = bridge.get("_hunter_nets");
    let value = nets.call("get", &[instance.to_variant()]);
    nets.call("erase", &[instance.to_variant()]);
    let Some(identity) = value
        .try_to::<Obj>()
        .ok()
        .and_then(|behaviour| obj(&behaviour, "identity"))
    else {
        return;
    };
    let Some(mut registry) = obj(bridge, "net").and_then(|net| obj(&net, "registry")) else {
        return;
    };
    let id = whole(&identity, "net_id");
    crate::gs_net::registry::unregister(&mut registry, id);
    let mut w = Writer::new();
    w.write_varint(id);
    broadcast(bridge, 12, &PackedByteArray::from(w.bytes));
}

fn name(bridge: &Obj, key: &GString) -> GString {
    if key.is_empty() {
        return GString::new();
    }
    let Some(game) = obj(bridge, "game") else {
        return GString::new();
    };
    let player = game
        .get("players")
        .call("get", &[StringName::from(key).to_variant()]);
    player.try_to::<Obj>().ok().map_or_else(
        || key.clone(),
        |player| player.get("display_name").stringify(),
    )
}

fn ready(bridge: &Obj, key: &GString) -> Option<i64> {
    let id = session(&StringName::from(key));
    let peer = int(&bridge
        .get("_peer_of_player")
        .call("get", &[id.to_variant()]));
    (peer > 0
        && bridge
            .get("_ready_peers")
            .call("has", &[peer.to_variant()])
            .booleanize())
    .then_some(peer)
}

fn views(bridge: &Obj) -> Vec<(GString, GString)> {
    let Some(manager) = obj(bridge, "_watched_spectate") else {
        return Vec::new();
    };
    let Ok(views) = manager.get("_views").try_to::<AnyDictionary>() else {
        return Vec::new();
    };
    views
        .iter_shared()
        .filter_map(|(id, row)| {
            let view = row.try_to::<Obj>().ok()?;
            let target = view.get("target").stringify();
            (!target.is_empty()).then(|| (id.stringify(), target))
        })
        .collect()
}

fn names(bridge: &Obj, views: &[(GString, GString)], target: &GString) -> PackedStringArray {
    let mut names = PackedStringArray::new();
    for (viewer, watching) in views {
        if watching == target {
            names.push(name(bridge, viewer));
        }
    }
    names.sort();
    names
}

fn lists(mut bridge: Obj, force: bool) {
    if !obj(&bridge, "net").is_some_and(|net| flag(&net, "is_server"))
        || obj(&bridge, "_watched_spectate").is_none()
    {
        return;
    }
    let Some(game) = obj(&bridge, "game") else {
        return;
    };
    let enabled = obj(&game, "config").is_some_and(|config| flag(&config, "spectator_list"));
    let views = views(&bridge);
    let mut now = VarDictionary::new();
    if enabled {
        for (_, target) in &views {
            if !now.contains_key(target) {
                now.set(target, names(&bridge, &views, target));
            }
        }
    }
    let Ok(old) = bridge.get("_sent_spectators").try_to::<VarDictionary>() else {
        return;
    };
    let mut targets = old.duplicate_shallow();
    targets.extend_dictionary(&now, true);
    for (key, _) in targets.iter_shared() {
        let list = now
            .get(&key)
            .and_then(|row| row.try_to::<PackedStringArray>().ok())
            .unwrap_or_default();
        if !force && old.get(&key).is_some_and(|row| row == list.to_variant()) {
            continue;
        }
        let target = key.stringify();
        let mut w = Writer::new();
        write_text(&mut w, &target.to_string(), 64);
        let count = list.len().min(32);
        w.write_varint(count as i64);
        for item in &list.as_slice()[..count] {
            write_text(&mut w, &item.to_string(), 64);
        }
        let body = PackedByteArray::from(w.bytes);
        let mut sent = Vec::new();
        if let Some(own) = ready(&bridge, &target) {
            tell(&bridge, own, 17, &body);
            sent.push(own);
        }
        for (viewer, watching) in &views {
            if watching == &target
                && let Some(peer) = ready(&bridge, viewer)
                && !sent.contains(&peer)
            {
                tell(&bridge, peer, 17, &body);
                sent.push(peer);
            }
        }
    }
    bridge.set("_sent_spectators", &now.to_variant());
}

fn changed(bridge: Obj, key: GString, mode: i64, target: GString) {
    if target.is_empty()
        && mode != 0
        && mode != 6
        && let Some(mut manager) = obj(&bridge, "_watched_spectate")
    {
        manager.call("stop", &[key.to_variant()]);
        return;
    }
    if let Some(peer) = ready(&bridge, &key) {
        let mut w = Writer::new();
        write_text(&mut w, &target.to_string(), 64);
        w.write_bits(mode.clamp(0, 255), 8);
        write_text(&mut w, &name(&bridge, &target).to_string(), 64);
        tell(&bridge, peer, 16, &PackedByteArray::from(w.bytes));
    }
    lists(bridge, false);
}

#[godot_api(secondary)]
impl GSSimAirdriftNet {
    #[func(gd_self)]
    fn _on_hunter_spawned(this: Gd<Self>, npc: Obj) {
        spawn(&this.upcast(), npc);
    }
    #[func(gd_self)]
    fn _on_hunter_removed(this: Gd<Self>, npc: Obj, _reason: StringName) {
        forget(&this.upcast(), whole(&npc, "instance_id"));
    }
    #[func(gd_self)]
    fn _forget_hunter(this: Gd<Self>, instance_id: i64) {
        forget(&this.upcast(), instance_id)
    }
    #[func(gd_self)]
    fn _on_view_changed(this: Gd<Self>, key: GString, mode: i64, target: GString) {
        changed(this.upcast(), key, mode, target)
    }
    #[func(gd_self)]
    fn _on_retargeted(
        this: Gd<Self>,
        key: GString,
        _from: GString,
        to: GString,
        _reason: StringName,
    ) {
        let bridge = this.upcast::<Object>();
        let view = obj(&bridge, "_watched_spectate").and_then(|manager| {
            manager
                .get("_views")
                .call("get", &[key.to_variant()])
                .try_to::<Obj>()
                .ok()
        });
        changed(bridge, key, view.map_or(0, |view| whole(&view, "mode")), to);
    }
    #[func(gd_self)]
    fn _name_of(this: Gd<Self>, key: GString) -> GString {
        name(&this.upcast(), &key)
    }
    #[func(gd_self)]
    fn spectators_of(this: Gd<Self>, target: GString) -> PackedStringArray {
        let bridge = this.upcast::<Object>();
        names(&bridge, &views(&bridge), &target)
    }
    #[func(gd_self)]
    fn _send_spectator_lists(this: Gd<Self>, #[opt(default = false)] force: bool) {
        lists(this.upcast(), force)
    }
    #[func(gd_self)]
    fn broadcast_spectators(this: Gd<Self>) {
        lists(this.upcast(), true)
    }
}
