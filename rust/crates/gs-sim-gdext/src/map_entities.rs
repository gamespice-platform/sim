//! The common input contract of a GSMapEntity and the native event paths.
//! Only a class's own rules and explicit overrides go back to the game.

use crate::map_io::GSSimMapIo;
use godot::builtin::AnyArray;
use godot::classes::CollisionObject3D;
use godot::prelude::*;

use crate::map_movers::{flag, number, whole};
use crate::map_queue::{fire, resolve};
use crate::stock::Stock;

type Obj = Gd<Object>;

static ENTITY: Stock = Stock::new(
    "gs_map_entity.gd",
    &[
        "accept",
        "_input",
        "fire",
        "set_enabled",
        "_enabled_changed",
        "_view_changed",
        "tick_view",
        "set_parent",
        "_reparent_node",
        "add_output",
        "_key_changed",
        "origin",
        "key",
    ],
);
static IO: Stock = Stock::new(
    "gs_map_io.gd",
    &[
        "report_state",
        "kill",
        "kill_hierarchy",
        "rename",
        "event",
        "move_body",
        "damage",
        "_missing",
        "_index_name",
        "cancel_pending",
    ],
);
static MOVER: Stock = Stock::new("gs_map_mover_node.gd", &["tick_view", "_view"]);
static PHYSBOX: Stock = Stock::new("gs_map_physbox.gd", &["tick_view"]);
static RELAY: Stock = Stock::new("gs_map_relay.gd", &["_input", "has_spawnflag", "key"]);
static PUSH: Stock = Stock::new("gs_map_push.gd", &["_input"]);
static SCAPE: Stock = Stock::new("gs_map_soundscape.gd", &["_input"]);

pub(crate) fn output(io: &mut Obj, node: &Obj, name: &str, actor: Variant, param: GString) -> i64 {
    if ENTITY.own(node) & 4 != 0 {
        return node
            .clone()
            .call("fire", vslice![*io, name, actor, param])
            .try_to_relaxed()
            .unwrap_or(0);
    }
    fire(io, node.clone(), name.into(), actor, param)
}

pub(crate) fn event(io: &mut Obj, name: &str, data: VarDictionary) {
    if IO.own(io) & 16 != 0 {
        io.call("event", vslice![name, data]);
        return;
    }
    event_stock(io, name, data);
}

pub(crate) fn send(callback: &Callable, args: &[Variant]) {
    #[cfg(feature = "motor")]
    if callback.get_bound_arguments_count() == 0
        && let Some(method) = callback.method_name()
        && let Some(owner) = callback.object()
        && crate::fc_map_moves::callback(&owner, &method, args)
    {
        return;
    }
    #[cfg(all(feature = "course", feature = "hazards"))]
    if callback.get_bound_arguments_count() == 0
        && let Some(method) = callback.method_name()
        && let Some(mut owner) = callback.object()
        && crate::wipeout::map::callback(&mut owner, &method, args)
    {
        return;
    }
    #[cfg(all(
        feature = "zombie",
        feature = "figure",
        feature = "present",
        feature = "survivors",
        feature = "volumes"
    ))]
    if callback.get_bound_arguments_count() == 0
        && let Some(method) = callback.method_name()
        && let Some(mut owner) = callback.object()
        && (crate::zz::mechanics::events::callback(&mut owner, &method, args)
            || crate::zz::volume_contacts::callback(&mut owner, &method, args))
    {
        return;
    }
    callback.call(args);
}

fn event_stock(io: &mut Obj, name: &str, data: VarDictionary) {
    if let Ok(send) = io.get("event_fn").try_to::<Callable>()
        && send.is_valid()
    {
        self::send(&send, vslice![name, data]);
    } else {
        missing(io, &format!("event.{name}"));
    }
}

pub(crate) fn move_body(io: &mut Obj, body: Variant, motion: Variant) {
    if IO.own(io) & 32 != 0 {
        io.call("move_body", &[body, motion]);
        return;
    }
    move_stock(io, body, motion);
}

fn move_stock(io: &mut Obj, body: Variant, motion: Variant) {
    if let Ok(send) = io.get("move_fn").try_to::<Callable>()
        && send.is_valid()
    {
        self::send(&send, &[body, motion]);
    } else {
        missing(io, "move_body");
    }
}

pub(crate) fn damage(io: &mut Obj, body: Variant, amount: f64, kind: &Variant, by: &Variant) {
    if IO.own(io) & 64 != 0 {
        io.call("damage", vslice![body, amount, *kind, *by]);
        return;
    }
    damage_stock(io, body, amount, kind, by);
}

fn damage_stock(io: &mut Obj, body: Variant, amount: f64, kind: &Variant, by: &Variant) {
    let args = [body, amount.to_variant(), kind.clone(), by.clone()];
    if let Ok(send) = io.get("damage_fn").try_to::<Callable>()
        && send.is_valid()
    {
        self::send(&send, &args);
    } else {
        missing(io, "damage");
    }
}

pub(crate) fn missing(io: &mut Obj, what: &str) {
    if IO.own(io) & 128 != 0 {
        io.call("_missing", &[what.to_variant()]);
    } else {
        crate::map_queue::count(io, "missing_callables", &what.to_variant());
    }
}

pub(crate) fn solid(node: Gd<Node>, on: bool) {
    if let Ok(mut body) = node.clone().try_cast::<CollisionObject3D>() {
        if !body.has_meta("dm_layers") {
            let layers = varray![body.get_collision_layer(), body.get_collision_mask()];
            body.set_meta("dm_layers", &layers.to_variant());
        }
        let layers = body
            .get_meta("dm_layers")
            .try_to::<VarArray>()
            .unwrap_or_default();
        let get = |index| {
            if on {
                layers
                    .get(index)
                    .and_then(|v| v.try_to_relaxed::<u32>().ok())
                    .unwrap_or(0)
            } else {
                0
            }
        };
        body.set_collision_layer(get(0));
        body.set_collision_mask(get(1));
    }
    for child in node.get_children().iter_shared() {
        solid(child, on);
    }
}

pub(crate) fn set_active(mut model: Gd<Node3D>, on: bool) {
    model.set_visible(on);
    solid(model.upcast(), on);
}

pub(crate) fn report(io: &mut Obj, node: &Obj, key: &str, value: Variant) {
    if IO.own(io) & 1 != 0 || !IO.extends(io) {
        io.call("report_state", vslice![*node, key, value]);
        return;
    }
    report_stock(io, node, key, value);
}

fn report_stock(io: &mut Obj, node: &Obj, key: &str, value: Variant) {
    let hooks = ENTITY.own(node);
    if crate::map_charges::target(node) && hooks & 32 == 0 {
        crate::map_charges::view(node);
    } else if !crate::map_shots::view(node, key, &value)
        && !crate::map_actions::view(node, key)
        && hooks & 32 != 0
    {
        node.clone().call("_view_changed", vslice![key, value]);
    } else if key == "alive"
        && !value.booleanize()
        && let Ok(model) = node.get("node").try_to::<Gd<Node3D>>()
    {
        set_active(model, false);
    }
    if flag(node, "animated") {
        if MOVER.extends(node) && MOVER.own(node) == 0 {
            if !io.get("_mover_views").is_nil() {
                crate::map_movers::show(io, node);
            }
        } else if PHYSBOX.extends(node) && PHYSBOX.own(node) == 0 {
            crate::map_movers::show_body(
                &mut node.clone(),
                &crate::map_movers::Now::read(io.clone()),
            );
        } else if hooks & 64 != 0 {
            node.clone().call("tick_view", &[io.to_variant()]);
        }
    }
    let now = whole(io, "now");
    io.emit_signal("state_changed", vslice![*node, key, value, now]);
    if flag(io, "record_history") {
        let entry = vdict! {"tick":now,"entity":&node.get("index"),"name":&node.get("targetname"),"key":key,"value":&value};
        if let Ok(mut history) = io.get("history").try_to::<VarArray>() {
            history.push(&entry.to_variant());
        }
    }
}

pub(crate) fn kill(io: &mut Obj, node: &mut Obj) {
    if IO.own(io) & 2 != 0 {
        io.call("kill", &[node.to_variant()]);
        return;
    }
    kill_stock(io, node);
}

fn kill_stock(io: &mut Obj, node: &mut Obj) {
    if flag(node, "alive") {
        node.set("alive", &false.to_variant());
        report(io, node, "alive", false.to_variant());
    }
}

fn kill_hierarchy(io: &mut Obj, node: &mut Obj) {
    if IO.own(io) & 4 != 0 {
        io.call("kill_hierarchy", &[node.to_variant()]);
        return;
    }
    hierarchy_stock(io, node);
}

fn hierarchy_stock(io: &mut Obj, node: &mut Obj) {
    kill(io, node);
    let name = node
        .get("targetname")
        .stringify()
        .to_string()
        .to_lowercase();
    if name.is_empty() {
        return;
    }
    let Ok(entities) = io.get("entities").try_to::<AnyArray>() else {
        return;
    };
    for item in entities.iter_shared() {
        if let Ok(mut child) = item.try_to::<Obj>()
            && flag(&child, "alive")
            && child
                .get("parentname")
                .stringify()
                .to_string()
                .to_lowercase()
                == name
        {
            kill_hierarchy(io, &mut child);
        }
    }
}

pub(crate) fn key(node: &Obj, name: &str) -> GString {
    if ENTITY.own(node) & 4096 != 0 {
        return node.clone().call("key", &[name.to_variant()]).stringify();
    }
    node.get("keys")
        .try_to::<VarDictionary>()
        .ok()
        .and_then(|d| d.get(name))
        .map(|v| v.stringify())
        .unwrap_or_default()
}

pub(crate) fn origin(node: &mut Obj, io: &Obj) -> Vector3 {
    if ENTITY.own(node) & 2048 != 0 {
        return node
            .call("origin", &[io.to_variant()])
            .try_to()
            .unwrap_or_default();
    }
    origin_stock(node, io)
}

fn origin_stock(node: &mut Obj, io: &Obj) -> Vector3 {
    let text = key(node, "origin");
    let scale = number(io, "unit_scale");
    let offset = io
        .get("world_offset")
        .try_to::<Vector3>()
        .unwrap_or_default();
    if node.get("_origin_text") == text.to_variant()
        && number(node, "_origin_scale") == scale
        && node.get("_origin_offset") == offset.to_variant()
    {
        return node.get("_origin_at").try_to().unwrap_or_default();
    }
    let value = text.to_string();
    let mut fields = value
        .split_whitespace()
        .map(|part| GString::from(part).to_float() as f32);
    let mut at = offset;
    if let (Some(x), Some(y), Some(z)) = (fields.next(), fields.next(), fields.next()) {
        at += Vector3::new(x, z, -y) * scale as f32;
    }
    node.set("_origin_text", &text.to_variant());
    node.set("_origin_scale", &scale.to_variant());
    node.set("_origin_offset", &offset.to_variant());
    node.set("_origin_at", &at.to_variant());
    at
}

pub(crate) fn reparent(io: &mut Obj, node: &mut Obj) {
    if ENTITY.own(node) & 256 != 0 {
        node.call("_reparent_node", &[io.to_variant()]);
        return;
    }
    let Ok(mut model) = node.get("node").try_to::<Gd<Node3D>>() else {
        return;
    };
    if !model.is_inside_tree() || model.is_class("RigidBody3D") {
        return;
    }
    let name = node.get("parentname").stringify();
    let parent = if name.is_empty() {
        None
    } else {
        resolve(io, name, node.to_variant(), Variant::nil())
            .iter_shared()
            .filter_map(|v| v.try_to::<Obj>().ok())
            .filter(|p| p.instance_id() != node.instance_id())
            .filter_map(|p| p.get("node").try_to::<Gd<Node>>().ok())
            .find(|p| p.is_inside_tree() && !model.is_ancestor_of(p))
    };
    if let Some(parent) = parent {
        if !model.has_meta("dm_home_parent")
            && let Some(home) = model.get_parent()
        {
            model.set_meta("dm_home_parent", &home.to_variant());
        }
        if model.get_parent().as_ref() != Some(&parent) {
            model.reparent(&parent);
        }
    } else if model.has_meta("dm_home_parent")
        && let Ok(home) = model.get_meta("dm_home_parent").try_to::<Gd<Node>>()
        && home.is_inside_tree()
        && model.get_parent().as_ref() != Some(&home)
    {
        model.reparent(&home);
    }
}

fn parent(io: &mut Obj, node: &mut Obj, param: &GString) {
    if ENTITY.own(node) & 128 != 0 {
        node.call("set_parent", vslice![*io, *param]);
        return;
    }
    parent_stock(io, node, param);
}

fn parent_stock(io: &mut Obj, node: &mut Obj, param: &GString) {
    let text = param.to_string();
    let name = text.trim().split(' ').next().unwrap_or_default();
    let name = if name.starts_with('!') { "" } else { name };
    if name.to_lowercase() == node.get("parentname").to_string().to_lowercase() {
        return;
    }
    node.set("parentname", &name.to_variant());
    reparent(io, node);
    report(io, node, "parent", name.to_variant());
}

fn rename(io: &mut Obj, node: &mut Obj, name: &str) {
    if IO.own(io) & 8 != 0 || IO.own(io) & 256 != 0 {
        io.call("rename", vslice![*node, name]);
        return;
    }
    rename_stock(io, node, name);
}

fn rename_stock(io: &mut Obj, node: &mut Obj, name: &str) {
    let Ok(mut names) = io.get("_by_name").try_to::<VarDictionary>() else {
        return;
    };
    let old = node.get("targetname").to_string().to_lowercase();
    if let Some(mut entries) = names
        .get(old.as_str())
        .and_then(|v| v.try_to::<VarArray>().ok())
    {
        entries.erase(&node.to_variant());
    }
    node.set("targetname", &name.to_variant());
    if name.is_empty() {
        return;
    }
    let key = name.to_lowercase();
    let mut entries = names
        .get(key.as_str())
        .and_then(|v| v.try_to::<VarArray>().ok())
        .unwrap_or_default();
    entries.push(&node.to_variant());
    names.set(key.as_str(), &entries.to_variant());
}

fn changed(io: &Obj) {
    if let Ok(mut script) = io.get("_entity_type").try_to::<Obj>() {
        let next = whole(&script, "state_rev") + 1;
        script.set("state_rev", &next.to_variant());
    }
}

fn add_output(io: &mut Obj, node: &mut Obj, param: &GString) {
    if ENTITY.own(node) & 512 != 0 {
        node.call("add_output", vslice![*io, *param]);
        return;
    }
    add_output_stock(io, node, param);
}

fn add_output_stock(io: &mut Obj, node: &mut Obj, param: &GString) {
    let text = param.to_string();
    let Some((key, value)) = text.trim().split_once(' ') else {
        return;
    };
    let key = key.to_lowercase();
    let value = value.trim();
    changed(io);
    let sep = if value.matches(':').count() >= 4 {
        ':'
    } else {
        ','
    };
    if key.starts_with("on") && value.matches(sep).count() >= 4 {
        let fields = value.split(sep).collect::<Vec<_>>();
        let link = vdict! {"output":key,"target":fields[0],"input":fields[1],"param":fields[2],
        "delay":GString::from(fields[3]).to_float(),"times":GString::from(fields[4]).to_float() as i64};
        if let Ok(mut links) = node.get("links").try_to::<VarArray>() {
            links.push_front(&link.to_variant());
        }
        return;
    }
    if let Ok(mut keys) = node.get("keys").try_to::<VarDictionary>() {
        keys.set(key.as_str(), value);
    }
    if key == "targetname" {
        rename(io, node, value);
    } else if ENTITY.own(node) & 1024 != 0 {
        node.call("_key_changed", vslice![*io, key, value]);
    }
}

pub(crate) fn enable(io: &mut Obj, node: &mut Obj, on: bool) {
    if flag(node, "enabled") == on {
        return;
    }
    if ENTITY.own(node) & 8 != 0 {
        node.call("set_enabled", vslice![*io, on]);
        return;
    }
    enable_stock(io, node, on);
}

fn enable_stock(io: &mut Obj, node: &mut Obj, on: bool) {
    if flag(node, "enabled") == on {
        return;
    }
    node.set("enabled", &on.to_variant());
    enabled_hooks(io, node, on);
    report(io, node, "enabled", on.to_variant());
}

/// What a class does once it is turned on or off, here or by the authority.
pub(crate) fn enabled_hooks(io: &mut Obj, node: &mut Obj, on: bool) {
    if !crate::map_timers::enabled(io, node, on)
        && !crate::map_triggers::enabled(io, node, on)
        && !crate::map_actions::enabled(io, node, on)
    {
        #[cfg(all(
            feature = "zombie",
            feature = "figure",
            feature = "present",
            feature = "survivors",
            feature = "volumes"
        ))]
        if crate::zz::maker::manages(node) {
            crate::zz::maker::enable(node, io, on);
            return;
        }
        if ENTITY.own(node) & 16 != 0 {
            node.call("_enabled_changed", vslice![*io, on]);
        }
    }
}

fn relay(io: &mut Obj, node: &mut Obj, name: &str, actor: &Variant) -> bool {
    match name {
        "trigger" => {
            if flag(node, "enabled") && !flag(node, "_spent") {
                output(io, node, "OnTrigger", actor.clone(), GString::new());
                let spent = ((key(node, "spawnflags").to_float() as i64) & 1 != 0).to_variant();
                node.set(
                    "_spent",
                    &spent,
                );
            }
        }
        "cancelpending" => {
            if IO.own(io) & 512 != 0 {
                io.call("cancel_pending", &[node.to_variant()]);
            } else {
                crate::map_queue::cancel(io, node.clone());
            }
        }
        _ => return false,
    }
    true
}

fn push(io: &Obj, node: &mut Obj, name: &str, param: &GString) -> bool {
    match name {
        "setpushspeed" => node.set(
            "speed",
            &(param.to_float() * number(io, "unit_scale")).to_variant(),
        ),
        "setpushdirection" => {
            let text = param.to_string();
            let mut angles = text
                .split_whitespace()
                .map(|v| GString::from(v).to_float().to_radians());
            if let (Some(pitch), Some(yaw)) = (angles.next(), angles.next()) {
                let direction = Vector3::new(
                    (pitch.cos() * yaw.cos()) as f32,
                    -pitch.sin() as f32,
                    -(pitch.cos() * yaw.sin()) as f32,
                );
                node.set("direction", &direction.to_variant());
            }
        }
        _ => return false,
    }
    true
}

pub(crate) fn accept(
    io: &mut Obj,
    node: &mut Obj,
    input: &Variant,
    param: &Variant,
    actor: &Variant,
    caller: &Variant,
) -> bool {
    if ENTITY.own(node) & 1 != 0 || !ENTITY.extends(node) {
        return node
            .call("accept", vslice![*io, *input, *param, *actor, *caller])
            .booleanize();
    }
    accept_stock(io, node, input, param, actor, caller)
}

fn accept_stock(
    io: &mut Obj,
    node: &mut Obj,
    input: &Variant,
    param: &Variant,
    actor: &Variant,
    caller: &Variant,
) -> bool {
    if !flag(node, "alive") {
        return false;
    }
    let name = input.to_string().to_lowercase();
    let value = param.stringify();
    #[cfg(all(
        feature = "zombie",
        feature = "figure",
        feature = "present",
        feature = "survivors",
        feature = "volumes"
    ))]
    if let Some(answer) = crate::zz::maker::input(node, io, &name, &value, actor)
        && answer
    {
        return true;
    }
    let handled = if crate::map_orders::stock(node) {
        crate::map_orders::input(io, node, &name, &value, actor.clone())
    } else if let Some(answer) = crate::map_timers::input(io, node, &name, &value, actor) {
        answer
    } else if let Some(answer) = crate::map_triggers::input(io, node, &name, &value, actor) {
        answer
    } else if let Some(answer) = crate::map_shots::input(io, node, &name, &value, actor) {
        answer
    } else if let Some(answer) = crate::map_charges::input(io, node, &name, &value, actor) {
        answer
    } else if let Some(answer) = crate::map_logic::input(io, node, &name, &value, actor) {
        answer
    } else if let Some(answer) = crate::map_actions::input(io, node, &name, &value, actor) {
        answer
    } else if let Some(answer) = crate::map_runtime::input(io, node, &name, &value, actor, caller) {
        answer
    } else if RELAY.extends(node) && RELAY.own(node) == 0 {
        relay(io, node, &name, actor)
    } else if PUSH.extends(node) && PUSH.own(node) == 0 {
        push(io, node, &name, &value)
    } else if SCAPE.extends(node) && SCAPE.own(node) == 0 {
        match name.as_str() {
            "startplay" | "play" | "stopplay" => {
                node.set("_heard", &(name != "stopplay").to_variant());
                true
            }
            _ => false,
        }
    } else {
        ENTITY.own(node) & 2 != 0
            && node
                .call("_input", vslice![*io, name, value, *actor, *caller])
                .booleanize()
    };
    if handled {
        return true;
    }
    match name.as_str() {
        "kill" => kill(io, node),
        "killhierarchy" => kill_hierarchy(io, node),
        "addoutput" => add_output(io, node, &value),
        "fireuser1" | "fireuser2" | "fireuser3" | "fireuser4" => {
            output(
                io,
                node,
                &format!("OnUser{}", &name[8..]),
                actor.clone(),
                GString::new(),
            );
        }
        "enable" | "turnon" => enable(io, node, true),
        "disable" | "turnoff" => enable(io, node, false),
        "toggle" => {
            let on = !flag(node, "enabled");
            enable(io, node, on);
        }
        "setparent" => parent(io, node, &value),
        "clearparent" => parent(io, node, &GString::new()),
        "color" => {
            let color = value.to_string().trim().to_variant();
            node.set("color", &color);
            report(io, node, "color", color);
        }
        _ => return false,
    }
    true
}

#[godot_api(secondary)]
impl GSSimMapIo {
    #[func]
    fn accept_entity(
        &self,
        mut io: Obj,
        mut node: Obj,
        input: GString,
        param: GString,
        actor: Variant,
        caller: Variant,
    ) -> bool {
        crate::calls::hit("GSSimMapIo.accept_entity");
        accept_stock(
            &mut io,
            &mut node,
            &input.to_variant(),
            &param.to_variant(),
            &actor,
            &caller,
        )
    }
    #[func]
    fn report_state(&self, mut io: Obj, node: Obj, key: GString, value: Variant) {
        crate::calls::hit("GSSimMapIo.report_state");
        report_stock(&mut io, &node, &key.to_string(), value);
    }
    #[func]
    fn set_enabled(&self, mut io: Obj, mut node: Obj, on: bool) {
        crate::calls::hit("GSSimMapIo.set_enabled");
        enable_stock(&mut io, &mut node, on);
    }
    #[func]
    fn set_parent(&self, mut io: Obj, mut node: Obj, param: GString) {
        crate::calls::hit("GSSimMapIo.set_parent");
        parent_stock(&mut io, &mut node, &param);
    }
    #[func]
    fn add_output(&self, mut io: Obj, mut node: Obj, param: GString) {
        crate::calls::hit("GSSimMapIo.add_output");
        add_output_stock(&mut io, &mut node, &param);
    }
    #[func]
    fn origin(&self, io: Obj, mut node: Obj) -> Vector3 {
        crate::calls::hit("GSSimMapIo.origin");
        let _entered = crate::stock::entered(&node, "origin");
        origin_stock(&mut node, &io)
    }
    #[func]
    fn kill(&self, mut io: Obj, mut node: Obj) {
        crate::calls::hit("GSSimMapIo.kill");
        kill_stock(&mut io, &mut node);
    }
    #[func]
    fn kill_hierarchy(&self, mut io: Obj, mut node: Obj) {
        crate::calls::hit("GSSimMapIo.kill_hierarchy");
        let _entered = crate::stock::entered(&io, "kill_hierarchy");
        hierarchy_stock(&mut io, &mut node);
    }
    #[func]
    fn rename(&self, mut io: Obj, mut node: Obj, name: GString) {
        crate::calls::hit("GSSimMapIo.rename");
        rename_stock(&mut io, &mut node, &name.to_string());
    }
    #[func]
    fn event(&self, mut io: Obj, name: GString, data: VarDictionary) {
        crate::calls::hit("GSSimMapIo.event");
        event_stock(&mut io, &name.to_string(), data);
    }
    #[func]
    fn move_body(&self, mut io: Obj, body: Variant, motion: Variant) {
        crate::calls::hit("GSSimMapIo.move_body");
        let _entered = crate::stock::entered(&io, "move_body");
        move_stock(&mut io, body, motion);
    }
    #[func]
    fn damage(&self, mut io: Obj, body: Variant, amount: f64, kind: GString, attacker: Variant) {
        crate::calls::hit("GSSimMapIo.damage");
        let _entered = crate::stock::entered(&io, "damage");
        damage_stock(&mut io, body, amount, &kind.to_variant(), &attacker);
    }
}
