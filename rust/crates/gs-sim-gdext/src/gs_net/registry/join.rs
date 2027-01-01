//! Entity registration and ownership. Install the table entries before any
//! behaviour callback can inspect its new identity.
use super::{GSSimNetIdentityNode, GSSimNetRegistry, Obj, Stock, add, changed, flag, whole};
use crate::game_frame::obj;
use crate::net_glue::{fail, fail_with, success};
use godot::builtin::AnyArray;
use godot::prelude::*;
static REG: Stock = Stock::new(
    "gs_net_registry.gd",
    &["register", "allocate_id", "_table_changed", "change_owner"],
);
static ID: Stock = Stock::new(
    "gs_net_identity.gd",
    &[
        "_on_registered",
        "set_owner_peer",
        "_settle_roles",
        "_compute_predicted",
        "_compute_simulates",
    ],
);
static BEHAVIOUR: Stock = Stock::new(
    "gs_net_behaviour.gd",
    &[
        "_net_ready",
        "_bind",
        "_register_net_vars",
        "_net_read_property",
        "_net_write_property",
        "_net_state_applied",
        "_overrides",
        "listens_state_applied",
    ],
);
pub(super) fn settle(identity: &mut Obj) {
    let authority = whole(identity, "authority");
    let owner = flag(identity, "is_owner");
    let server = flag(identity, "is_authoritative");
    let hooks = ID.own(identity);
    let predicted = if hooks & 8 != 0 {
        identity.call("_compute_predicted", &[]).booleanize()
    } else {
        authority == 2 && owner && !server
    };
    let simulates = if hooks & 16 != 0 {
        identity.call("_compute_simulates", &[]).booleanize()
    } else {
        match authority {
            0 => server,
            1 => owner,
            2 => server || owner,
            _ => false,
        }
    };
    identity.set("predicted", &predicted.to_variant());
    identity.set("simulates", &simulates.to_variant());
}
fn allocate(reg: &mut Obj, result: &mut Obj) -> Variant {
    if REG.own(reg) & 2 != 0 {
        return reg.call("allocate_id", &[]);
    }
    if !flag(reg, "_is_authority") {
        return fail_with(
            result,
            &"forbidden".to_variant(),
            "Only the authority allocates network ids.",
            "a client that allocates its own would collide with the server's",
        );
    }
    let id = whole(reg, "_next_id");
    if id > 0xff_ffff {
        return fail_with(
            result,
            &"state".to_variant(),
            "The network id space is exhausted.",
            &format!("{id} ids allocated this session; restart or widen ID_BITS"),
        );
    }
    reg.set("_next_id", &(id + 1).to_variant());
    success(result, &id.to_variant())
}
fn owner(reg: &mut Obj, id: i64, peer: i64, old: Option<i64>) {
    let Ok(mut by_owner) = reg.get("_by_owner").try_to::<VarDictionary>() else {
        return;
    };
    if let Some(previous) = old
        && let Some(list) = by_owner
            .get(previous)
            .and_then(|v| v.try_to::<VarArray>().ok())
    {
        list.to_variant().call("erase", vslice![id]);
    }
    let mut ids = by_owner
        .get(peer)
        .and_then(|v| v.try_to::<VarArray>().ok())
        .unwrap_or_default();
    ids.push(&id.to_variant());
    by_owner.set(peer, &ids);
    add(reg, "owners_version", 1);
}
fn joined(identity: &mut Obj, id: i64, tick: i64, server: bool, local: i64) {
    if ID.own(identity) & 1 != 0 {
        identity.call("_on_registered", vslice![id, tick, server, local]);
        return;
    }
    identity.set("net_id", &id.to_variant());
    identity.set("spawn_tick", &tick.to_variant());
    identity.set("is_authoritative", &server.to_variant());
    let is_owner = (whole(identity, "owner_peer_id") == local).to_variant();
    identity.set(
        "is_owner",
        &is_owner,
    );
    identity.set("_registered", &true.to_variant());
    if let Ok(list) = identity.get("behaviours").try_to::<AnyArray>() {
        for mut behaviour in list.iter_shared().filter_map(|v| v.try_to::<Obj>().ok()) {
            if !BEHAVIOUR.extends(&behaviour) || BEHAVIOUR.own(&behaviour) & 1 != 0 {
                behaviour.call("_net_ready", &[]);
            }
        }
    }
    identity.emit_signal("net_spawned", vslice![id]);
    if flag(identity, "is_owner") {
        identity.emit_signal("became_owner", &[]);
    }
}
fn set_owner(identity: &mut Obj, peer: i64, local: i64) {
    if ID.own(identity) & 2 != 0 {
        identity.call("set_owner_peer", vslice![peer, local]);
        return;
    }
    let previous = whole(identity, "owner_peer_id");
    if previous == peer {
        return;
    }
    identity.set("owner_peer_id", &peer.to_variant());
    identity.set("is_owner", &(peer == local).to_variant());
    identity.emit_signal("owner_changed", vslice![previous, peer]);
    if flag(identity, "is_owner") {
        identity.emit_signal("became_owner", &[]);
    }
}
fn bind(behaviour: &mut Obj, config: &Variant) {
    #[cfg(feature = "snapshot")]
    if BEHAVIOUR.extends(behaviour) && BEHAVIOUR.own(behaviour) & 2 == 0 {
        super::super::codec_state::bind(behaviour, config);
        return;
    }
    behaviour.call("_bind", std::slice::from_ref(config));
}
pub(crate) fn register(
    reg: &mut Obj,
    identity: Option<Obj>,
    id: i64,
    tick: i64,
    config: &Variant,
) -> Variant {
    if !REG.extends(reg) || REG.own(reg) & 1 != 0 {
        return reg.call("register", vslice![identity, id, tick, *config]);
    }
    let Some(mut result) = obj(reg, "_registry_result") else {
        return Variant::nil();
    };
    let Some(mut identity) = identity else {
        return fail(&mut result, &"invalid".to_variant(), "Null identity.");
    };
    let id = if id == 0 {
        let allocated = allocate(reg, &mut result);
        let Some(answer) = allocated.try_to::<Obj>().ok().filter(|a| flag(a, "ok")) else {
            return allocated;
        };
        answer.get("value").to::<i64>()
    } else {
        id
    };
    let Ok(mut table) = reg.get("_by_id").try_to::<VarDictionary>() else {
        return Variant::nil();
    };
    if let Some(old) = table.get(id) {
        if old == identity.to_variant() {
            return success(&mut result, &id.to_variant());
        }
        return fail_with(
            &mut result,
            &"state".to_variant(),
            &format!("Network id {id} is already in use."),
            &format!("held by {}", old.stringify()),
        );
    }
    if id >= whole(reg, "_next_id") {
        reg.set("_next_id", &(id + 1).to_variant());
    }
    table.set(id, &identity);
    if REG.own(reg) & 4 != 0 {
        reg.call("_table_changed", &[]);
    } else {
        changed(reg);
    }
    owner(reg, id, whole(&identity, "owner_peer_id"), None);
    if let Ok(list) = identity.get("behaviours").try_to::<AnyArray>() {
        for mut behaviour in list.iter_shared().filter_map(|v| v.try_to::<Obj>().ok()) {
            bind(&mut behaviour, config);
        }
    }
    joined(
        &mut identity,
        id,
        tick,
        flag(reg, "_is_authority"),
        whole(reg, "_local_peer_id"),
    );
    reg.emit_signal("registered", vslice![identity]);
    success(&mut result, &id.to_variant())
}
pub(crate) fn change_owner(reg: &mut Obj, id: i64, peer: i64) -> Variant {
    if !REG.extends(reg) || REG.own(reg) & 8 != 0 {
        return reg.call("change_owner", vslice![id, peer]);
    }
    let Some(mut result) = obj(reg, "_registry_result") else {
        return Variant::nil();
    };
    let Some(mut identity) = reg
        .get("_by_id")
        .try_to::<VarDictionary>()
        .ok()
        .and_then(|d| d.get(id))
        .and_then(|v| v.try_to::<Obj>().ok())
    else {
        return fail(
            &mut result,
            &"invalid".to_variant(),
            &format!("No entity with id {id}."),
        );
    };
    owner(reg, id, peer, Some(whole(&identity, "owner_peer_id")));
    set_owner(&mut identity, peer, whole(reg, "_local_peer_id"));
    success(&mut result, &identity.to_variant())
}
#[godot_api(secondary)]
impl GSSimNetRegistry {
    #[func(gd_self)]
    fn allocate_id(this: Gd<Self>) -> Variant {
        let _entered = crate::stock::entered(&this, "allocate_id");
        let mut reg = this.upcast::<Object>();
        let Some(mut result) = obj(&reg, "_registry_result") else {
            return Variant::nil();
        };
        allocate(&mut reg, &mut result)
    }
    #[func(gd_self)]
    fn register(
        this: Gd<Self>,
        identity: Option<Obj>,
        net_id: i64,
        tick: i64,
        config: Variant,
    ) -> Variant {
        let _entered = crate::stock::entered(&this, "register");
        register(&mut this.upcast(), identity, net_id, tick, &config)
    }
    #[func(gd_self)]
    fn change_owner(this: Gd<Self>, net_id: i64, new_peer_id: i64) -> Variant {
        let _entered = crate::stock::entered(&this, "change_owner");
        change_owner(&mut this.upcast(), net_id, new_peer_id)
    }
}
#[godot_api(secondary)]
impl GSSimNetIdentityNode {
    #[func(gd_self)]
    fn _settle_roles(this: Gd<Self>) {
        settle(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _on_registered(
        this: Gd<Self>,
        assigned_id: i64,
        tick: i64,
        authoritative: bool,
        local_peer: i64,
    ) {
        let _entered = crate::stock::entered(&this, "_on_registered");
        joined(
            &mut this.upcast(),
            assigned_id,
            tick,
            authoritative,
            local_peer,
        );
    }
    #[func(gd_self)]
    fn set_owner_peer(this: Gd<Self>, new_peer_id: i64, local_peer: i64) {
        let _entered = crate::stock::entered(&this, "set_owner_peer");
        set_owner(&mut this.upcast(), new_peer_id, local_peer);
    }
}
