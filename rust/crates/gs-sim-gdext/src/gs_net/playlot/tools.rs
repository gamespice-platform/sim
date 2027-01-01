//! Server-side tool commands share the same charging and refusal path as pickups.
use super::{
    GSSimPlaylotNet, Obj,
    events::{net_id, obj_from, peer, session},
    flag, gear, obj, tell,
};
use crate::{
    gs_net::{arena_join as join, moderation},
    net_bits::stream::write_text,
    stock::Stock,
};
use godot::{
    classes::{Json, PhysicsDirectSpaceState3D},
    prelude::*,
};
use gs_sim_snapshot::Writer;
static ASK: Stock = Stock::new(
    "playlot_net_bridge_ask.gd",
    &[
        "_spawn_for",
        "_set_tool_mode",
        "_toy_result",
        "_set_multi_spawn",
        "_set_multi_mode",
        "_multi_pick_refusal",
    ],
);
static BRIDGE: Stock = Stock::new("playlot_net_bridge.gd", &["_on_arm", "_on_grab_pressed"]);
static BASE: Stock = Stock::new("playlot_net_bridge_base.gd", &["_charge", "_may_charge"]);
static MID: Stock = Stock::new("playlot_net_bridge_mid.gd", &["_tell_selection"]);
pub(super) fn notice(bridge: &Obj, id: i64, text: &str) {
    let mut writer = Writer::new();
    writer.write_varint(id);
    write_text(&mut writer, text, 256);
    tell(
        bridge,
        peer(bridge, id),
        10,
        &PackedByteArray::from(writer.bytes),
    );
}
fn error(result: &Variant) -> Option<String> {
    let result = result.try_to::<Obj>().ok()?;
    if flag(&result, "ok") {
        return None;
    }
    Some(
        obj(&result, "error")?
            .get("message")
            .stringify()
            .to_string(),
    )
}
fn payment(bridge: &Obj, id: &Variant, item: &StringName, preview: bool) -> Variant {
    let (hook, method, field) = if preview {
        (2, "_may_charge", "may_charge_fn")
    } else {
        (1, "_charge", "charge_fn")
    };
    if BASE.own(bridge) & hook != 0 {
        return bridge.clone().call(method, vslice![*id, *item]);
    }
    if let Ok(charge) = bridge.get(field).try_to::<Callable>()
        && charge.is_valid()
    {
        return charge.call(vslice![*id, *item]);
    }
    moderation::success(Variant::nil()).to_variant()
}
pub(super) fn charge(
    bridge: &Obj,
    id: &Variant,
    item: &StringName,
    preview: bool,
) -> Result<(), String> {
    error(&payment(bridge, id, item, preview)).map_or(Ok(()), Err)
}
fn refund(bridge: &Obj, game: &Obj, id: i64, spawned: &Obj, reason: &str) {
    if let Some(mut props) = obj(game, "props") {
        props.call(
            "remove",
            vslice![spawned.get("instance_id"), StringName::from("cleanup")],
        );
    }
    notice(bridge, id, reason);
}
fn catalogue(game: &Obj) -> Option<Obj> {
    obj(game, "props").and_then(|props| obj(&props, "catalogue"))
}
fn prop(game: &Obj, item: &StringName) -> Option<Obj> {
    catalogue(game)?
        .call("get_prop", vslice![*item])
        .try_to()
        .ok()
}
fn aim(player: &mut Obj) -> Option<Vector3> {
    #[cfg(all(
        feature = "killview",
        feature = "motor",
        feature = "players",
        feature = "events",
        feature = "weapon",
        feature = "present",
        feature = "volumes",
        feature = "net_pull_batch"
    ))]
    if let Some((from, aim)) = crate::playlot_port::hands::sight_line(player) {
        return Some(from + aim * 3.);
    }
    Some(
        player.call("eye_position", &[]).try_to::<Vector3>().ok()?
            + player.call("aim_direction", &[]).try_to::<Vector3>().ok()? * 3.,
    )
}
pub(super) fn spawn(bridge: &mut Obj, game: &Obj, id: &Variant, item: &StringName) {
    if ASK.own(bridge) & 1 != 0 {
        bridge.call("_spawn_for", vslice![*id, *item]);
        return;
    }
    let Some(mut player) = join::player(game, id) else {
        return;
    };
    let Some(mut props) = obj(game, "props") else {
        return;
    };
    if obj(&props, "catalogue").is_none() {
        return;
    }
    let session = session(&id.to::<StringName>());
    let Some(def) = prop(game, item) else {
        notice(bridge, session, &format!("No such prop: {item}"));
        return;
    };
    let item = def.get("id").to::<StringName>();
    let bag = obj(bridge, "inventory_net")
        .map(|inv| super::inventory::bag(&inv, session))
        .filter(|key| !key.is_empty());
    let carried = bag.and_then(|key| {
        let mut inv = obj(game, "inventory")?;
        (super::inventory::carries(&mut inv, &key, &item) > 0).then_some((inv, key))
    });
    if carried.is_none()
        && let Err(reason) = charge(bridge, id, &item, true)
    {
        notice(bridge, session, &reason);
        return;
    }
    let Some(at) = aim(&mut player) else { return };
    let Ok(spawned) = props.call("spawn", vslice![item, *id, at]).try_to::<Obj>() else {
        return;
    };
    if let Some((mut inv, key)) = carried {
        if let Some(reason) = error(&super::inventory::take(&mut inv, &key, &item)) {
            godot_warn!(
                "A prop spawned from a bag that then refused to give it up: {}",
                reason
            );
        }
    } else if let Err(reason) = charge(bridge, id, &item, false) {
        refund(bridge, game, session, &spawned, &reason);
        godot_warn!("A spawn was refused its charge after placement: {}", reason);
    }
}
fn selection(bridge: &mut Obj, id: i64, report: VarDictionary) {
    if MID.own(bridge) != 0 {
        bridge.call("_tell_selection", vslice![id, report]);
        return;
    }
    let node = report.get("node").unwrap_or_default();
    let index = if node.try_to::<Gd<Node>>().is_ok() {
        net_id(bridge, &node)
    } else {
        0
    };
    let value = |name: &str| {
        report
            .get(name)
            .map_or_else(String::new, |v| v.stringify().to_string())
    };
    let settings = report
        .get("settings")
        .unwrap_or_else(|| VarDictionary::new().to_variant());
    let mut writer = Writer::new();
    writer.write_varint(index.max(0));
    write_text(&mut writer, &value("name"), 64);
    write_text(&mut writer, &Json::stringify(&settings).to_string(), 512);
    write_text(&mut writer, &value("refused"), 256);
    tell(
        bridge,
        peer(bridge, id),
        21,
        &PackedByteArray::from(writer.bytes),
    );
}
fn tool_mode(bridge: &mut Obj, id: i64, mode: StringName, payload: GString) {
    if ASK.own(bridge) & 2 != 0 {
        bridge.call("_set_tool_mode", vslice![id, mode, payload]);
        return;
    }
    let settings = if payload.is_empty() {
        VarDictionary::new()
    } else {
        Json::parse_string(&payload)
            .try_to::<VarDictionary>()
            .unwrap_or_default()
    };
    bridge
        .get("_tool_settings_of")
        .to::<VarDictionary>()
        .set(id, &varray![&mode, &settings]);
    let Some(mut toy) = obj_from(bridge, "_toy_of", id).filter(|t| t.has_method("set_mode")) else {
        return;
    };
    if let Some(reason) = error(&toy.call("set_mode", vslice![mode, settings])) {
        notice(bridge, id, &reason);
        return;
    }
    if toy.has_method("current")
        && let Ok(mut tool) = toy.call("current", &[]).try_to::<Obj>()
        && tool.has_method("selection_report")
        && let Ok(report) = tool.call("selection_report", &[]).try_to::<VarDictionary>()
        && (report.get("node").is_some_and(|v| !v.is_nil())
            || report
                .get("refused")
                .is_some_and(|v| !v.stringify().is_empty()))
    {
        selection(bridge, id, report);
    }
}
pub(crate) fn result(bridge: &mut Obj, args: &[Variant]) -> bool {
    if !ASK.extends(bridge) || ASK.own(bridge) & 4 != 0 {
        return false;
    }
    let id = args[0].to::<i64>();
    if let Some(reason) = error(&args[3]) {
        if !reason.is_empty() {
            notice(bridge, id, &reason);
        }
        return true;
    }
    let Ok(result) = args[3].try_to::<Obj>() else {
        return true;
    };
    let value = result.get("value");
    if let Ok(report) = value.try_to::<VarDictionary>()
        && report.contains_key("settings")
    {
        selection(bridge, id, report);
    } else if let Ok(spawned) = value.try_to::<Obj>() {
        static INSTANCE: Stock = Stock::new("gs_prop_instance.gd", &[]);
        if INSTANCE.extends(&spawned)
            && let Some(game) = obj(bridge, "game")
        {
            let item = obj(&spawned, "def").map_or_else(
                || crate::net_glue::prop(&args[2], "armed"),
                |def| def.get("id"),
            );
            if let Err(reason) = charge(bridge, &args[1], &item.to(), false) {
                refund(bridge, &game, id, &spawned, &reason);
            }
        }
    }
    true
}
pub(crate) fn grab(bridge: &mut Obj, args: &[Variant]) -> bool {
    if !BRIDGE.extends(bridge) || BRIDGE.own(bridge) & 2 != 0 {
        return false;
    }
    let Some(mut game) = obj(bridge, "game") else {
        return true;
    };
    let grabbed = game.call(
        "phys_gun_grab",
        &[
            args[1].clone(),
            args[2].clone(),
            args[3].clone(),
            args[4].clone(),
            Basis::IDENTITY.to_variant(),
            args[5].clone(),
        ],
    );
    if let Some(reason) = error(&grabbed)
        && crate::net_glue::prop(&crate::net_glue::prop(&grabbed, "error"), "context")
            .call("has", vslice!["pickup"])
            .booleanize()
    {
        notice(bridge, args[0].to(), &reason);
    }
    true
}
fn pickup(item: &StringName) -> StringName {
    StringName::from(format!("pickup_{}", item.to_string().replace(':', "_")).as_str())
}
fn refusal(bridge: &mut Obj, game: &Obj, kind: &GString, item: &StringName) -> String {
    if ASK.own(bridge) & 32 != 0 {
        return bridge
            .call("_multi_pick_refusal", vslice![*kind, *item])
            .stringify()
            .to_string();
    }
    if item.is_empty() {
        return "Pick something for the spawn mode.".to_owned();
    }
    match kind.to_string().as_str() {
        "prop" if prop(game, item).is_none() => format!("There is no prop '{item}'."),
        "weapon"
            if game.clone().call("weapon_def", vslice![*item]).is_nil()
                || prop(game, &pickup(item)).is_none() =>
        {
            format!("There is no weapon '{item}' to put down.")
        }
        "addon"
            if obj(game, "addons")
                .is_none_or(|mut a| a.call("find", vslice![item.to_string()]).is_nil()) =>
        {
            format!("There is no addon item '{item}'.")
        }
        "prop" | "weapon" | "addon" | "build" => String::new(),
        _ => format!("The spawn mode cannot put down a '{kind}'."),
    }
}
fn multi_spawn(
    bridge: &mut Obj,
    game: &Obj,
    peer_id: i64,
    id: i64,
    player_id: &Variant,
    kind: GString,
    item: StringName,
) {
    if ASK.own(bridge) & 8 != 0 {
        bridge.call(
            "_set_multi_spawn",
            vslice![peer_id, id, *player_id, kind, item],
        );
        return;
    }
    let reason = refusal(bridge, game, &kind, &item);
    if !reason.is_empty() {
        godot_warn!("{}", reason);
        notice(bridge, id, &reason);
        return;
    }
    let picked = StringName::from(format!("{kind}:{item}").as_str());
    bridge
        .get("_multi_pick_of")
        .to::<VarDictionary>()
        .set(id, &picked);
    if let Some(mut toy) = obj_from(bridge, "_toy_of", id)
        && !toy.get("place_build").is_nil()
    {
        toy.set("armed", &picked.to_variant());
    }
}
fn mode(
    bridge: &mut Obj,
    game: &Obj,
    peer_id: i64,
    id: i64,
    player_id: &Variant,
    item: StringName,
) {
    if ASK.own(bridge) & 16 != 0 {
        bridge.call("_set_multi_mode", vslice![peer_id, id, *player_id, item]);
        return;
    }
    let mode = item.to_string();
    if !gear::MODES.contains(&mode.as_str()) {
        let reason = format!("The multi-tool has no mode '{item}'.");
        godot_warn!("{}", reason);
        notice(bridge, id, &reason);
    } else if matches!(mode.as_str(), "phys" | "grav") {
        gear::select(bridge, game, id, player_id, &item)
    } else {
        gear::give(bridge, game, id, player_id, &item)
    }
}
pub(super) fn point(text: &GString) -> Vector3 {
    if text.is_empty() {
        return Vector3::ZERO;
    }
    let Ok(values) = Json::parse_string(text).try_to::<VarArray>() else {
        return Vector3::ZERO;
    };
    if values.len() != 3 {
        return Vector3::ZERO;
    }
    let mut axes = [0f32; 3];
    for (axis, value) in axes.iter_mut().zip(values.iter_shared()) {
        *axis = match value.get_type() {
            VariantType::INT => value.to::<i64>() as f32,
            VariantType::FLOAT => value.to::<f64>() as f32,
            _ => return Vector3::ZERO,
        };
        if !axis.is_finite() {
            return Vector3::ZERO;
        }
    }
    Vector3::new(axes[0], axes[1], axes[2])
}
pub(super) fn arm(
    bridge: &mut Obj,
    game: &mut Obj,
    peer_id: i64,
    id: i64,
    player_id: &Variant,
    arm: VarDictionary,
) {
    if BRIDGE.own(bridge) & 1 != 0 {
        bridge.call("_on_arm", vslice![peer_id, id, *player_id, arm]);
        return;
    }
    let item = arm.at("id").to::<StringName>();
    let text = arm.at("payload").stringify();
    match arm.at("sub").to::<i64>() {
        1 => tool_mode(bridge, id, item, text),
        2 => {
            if let Some(reason) =
                error(&game.call("set_npc_weapon_choice", vslice![*player_id, item]))
            {
                notice(bridge, id, &reason);
            }
        }
        3 => {
            if !game.call("weapon_def", vslice![item]).is_nil() {
                spawn(bridge, game, player_id, &pickup(&item));
            }
        }
        4 => {
            bridge.emit_signal("builds_requested", vslice![peer_id]);
        }
        5 => {
            bridge.emit_signal("build_load_requested", vslice![peer_id, item.to_string()]);
        }
        6 => {
            let started = game.call(
                "activate_addon_item",
                vslice![item.to_string(), id, point(&text), *player_id],
            );
            if let Some(reason) = error(&started) {
                notice(bridge, id, &reason);
            }
        }
        7 => {
            if let Some(mut layer) = obj(game, "weapon_layer") {
                layer.call("throw_for", vslice![*player_id]);
            }
        }
        8 => {
            game.call("toggle_flashlight", vslice![*player_id]);
        }
        9 => mode(bridge, game, peer_id, id, player_id, item),
        10 => {
            if let Some(mut player) = join::player(game, player_id) {
                player.set("multi_raised", &(text.to_string() == "1").to_variant());
            }
        }
        11 => multi_spawn(bridge, game, peer_id, id, player_id, text, item),
        _ => {
            if prop(game, &item).is_some() {
                for field in ["_armed_of", "_multi_pick_of"] {
                    bridge.get(field).to::<VarDictionary>().set(id, &item);
                }
                if let Some(mut toy) = obj_from(bridge, "_toy_of", id) {
                    toy.set("armed", &item.to_variant());
                }
            }
        }
    }
}
#[godot_api(secondary)]
impl GSSimPlaylotNet {
    #[func(gd_self)]
    fn _charge(this: Gd<Self>, id: StringName, thing_id: StringName) -> Variant {
        let _entered = crate::stock::entered(&this, "_charge");
        payment(&this.upcast(), &id.to_variant(), &thing_id, false)
    }
    #[func(gd_self)]
    fn _may_charge(this: Gd<Self>, id: StringName, thing_id: StringName) -> Variant {
        let _entered = crate::stock::entered(&this, "_may_charge");
        payment(&this.upcast(), &id.to_variant(), &thing_id, true)
    }
    #[func(gd_self)]
    fn _on_arm(
        this: Gd<Self>,
        peer_id: i64,
        session_id: i64,
        id: StringName,
        request: VarDictionary,
    ) {
        let _entered = crate::stock::entered(&this, "_on_arm");
        let mut bridge = this.upcast();
        if let Some(mut game) = obj(&bridge, "game") {
            arm(
                &mut bridge,
                &mut game,
                peer_id,
                session_id,
                &id.to_variant(),
                request,
            );
        }
    }
    #[func(gd_self)]
    fn _spawn_for(this: Gd<Self>, id: StringName, prop_id: StringName) {
        let _entered = crate::stock::entered(&this, "_spawn_for");
        let mut bridge = this.upcast();
        if let Some(game) = obj(&bridge, "game") {
            spawn(&mut bridge, &game, &id.to_variant(), &prop_id);
        }
    }
    #[func(gd_self)]
    fn _set_tool_mode(this: Gd<Self>, session_id: i64, mode: StringName, payload: GString) {
        let _entered = crate::stock::entered(&this, "_set_tool_mode");
        tool_mode(&mut this.upcast(), session_id, mode, payload)
    }
    #[func(gd_self)]
    fn _tell_selection(this: Gd<Self>, session_id: i64, report: VarDictionary) {
        let _entered = crate::stock::entered(&this, "_tell_selection");
        selection(&mut this.upcast(), session_id, report)
    }
    #[func(gd_self)]
    fn _toy_result(this: Gd<Self>, session_id: i64, id: StringName, toy: Obj, res: Variant) {
        result(&mut this.upcast(), vslice![session_id, id, toy, res]);
    }
    #[func(gd_self)]
    fn _on_grab_pressed(
        this: Gd<Self>,
        session_id: i64,
        player: Obj,
        space: Gd<PhysicsDirectSpaceState3D>,
        origin: Vector3,
        aim: Vector3,
        may_touch: bool,
    ) {
        grab(
            &mut this.upcast(),
            vslice![session_id, player, space, origin, aim, may_touch],
        );
    }
    #[func(gd_self)]
    fn _set_multi_spawn(
        this: Gd<Self>,
        peer_id: i64,
        session_id: i64,
        id: StringName,
        kind: GString,
        item_id: StringName,
    ) {
        let _entered = crate::stock::entered(&this, "_set_multi_spawn");
        let mut bridge = this.upcast();
        if let Some(game) = obj(&bridge, "game") {
            multi_spawn(
                &mut bridge,
                &game,
                peer_id,
                session_id,
                &id.to_variant(),
                kind,
                item_id,
            );
        }
    }
    #[func(gd_self)]
    fn _set_multi_mode(
        this: Gd<Self>,
        peer_id: i64,
        session_id: i64,
        id: StringName,
        tool: StringName,
    ) {
        let _entered = crate::stock::entered(&this, "_set_multi_mode");
        let mut bridge = this.upcast();
        if let Some(game) = obj(&bridge, "game") {
            mode(
                &mut bridge,
                &game,
                peer_id,
                session_id,
                &id.to_variant(),
                tool,
            );
        }
    }
    #[func(gd_self)]
    fn _multi_pick_refusal(this: Gd<Self>, kind: GString, item_id: StringName) -> GString {
        let _entered = crate::stock::entered(&this, "_multi_pick_refusal");
        let mut bridge = this.upcast();
        obj(&bridge, "game").map_or_else(GString::new, |game| {
            GString::from(refusal(&mut bridge, &game, &kind, &item_id).as_str())
        })
    }
}
