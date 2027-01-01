//! Ownership transfer for stowed first-person guns and their saved poses.
use super::rig_hooks::GSSimRigHooks;
use crate::stock::Stock;
use godot::classes::{Script, SubViewport};
use godot::prelude::*;
type Obj = Gd<Object>;
const CORE: &str = "res://addons/fc_weapons/view/aw_view_model_core.gd";
const CACHE: &str = "res://addons/fc_weapons/view/aw_equip_cache.gd";
const GLASS: &str = "res://addons/fc_weapons/view/aw_scope_glass.gd";
const MODEL: &str = "res://addons/fc_weapons/art/aw_model_cache.gd";
static HOOKS: Stock = Stock::new(
    "aw_view_model_core.gd",
    &[
        "_equip_key",
        "_stow",
        "_unstow",
        "_stow_roots",
        "_note_built",
        "_reach_state",
        "_set_reach_state",
    ],
);
const REACH: [&str; 17] = [
    "_has_well",
    "_well",
    "_feeds",
    "_entry",
    "_bolted",
    "_bolt",
    "_bolt_back",
    "_grip_at",
    "_fore_at",
    "_fore_aimed_at",
    "_feed_keys",
    "_grip_axis",
    "_fore_axis",
    "_grip_radius",
    "_fore_flank",
    "_fore_radius",
    "_fore_lift",
];
const SINGLE: [&str; 9] = [
    "weapon",
    "magazine",
    "sight",
    "belt",
    "carved",
    "ads_stock",
    "sight_line",
    "sight_aim",
    "muzzle",
];
const MULTI: [&str; 3] = ["attachments", "rear_rings", "sight_plugs"];
fn script(path: &str) -> Option<Gd<Script>> {
    godot::tools::try_load::<Script>(path).ok()
}
fn shared() -> Option<Obj> {
    script(CORE)?.get("prewarmed").try_to().ok()
}
fn take(cache: &Obj, key: &GString) -> VarDictionary {
    let mut slots = cache.get("_slots").to::<VarDictionary>();
    let slot = slots.get(key).map_or_else(VarDictionary::new, |v| v.to());
    slots.remove(key);
    slot
}
fn free(slot: VarDictionary) {
    let Some(roots) = slot.get("roots") else {
        return;
    };
    for item in roots.to::<VarArray>().iter_shared() {
        if let Ok(node) = item.try_to::<Gd<Node>>()
            && node.is_instance_valid()
            && !node.is_inside_tree()
        {
            node.free();
        }
    }
}
fn put(cache: &Obj, key: GString, slot: VarDictionary) {
    let mut slots = cache.get("_slots").to::<VarDictionary>();
    if slots.contains_key(&key) {
        free(take(cache, &key));
    }
    slots.set(&key, &slot);
    let limit = cache.get("limit").to::<i64>();
    if limit <= 0 || slots.len() <= limit as usize {
        return;
    }
    let Some(script) = script(CACHE) else { return };
    let pinned = crate::any_dict::element(&script.get("pinned"));
    while slots.len() > limit as usize {
        let oldest = slots.iter_shared().find_map(|(key, slot)| {
            let id = slot
                .to::<VarDictionary>()
                .get("id")
                .unwrap_or_else(|| StringName::default().to_variant());
            (!pinned.contains_key(&id)).then(|| key.to::<GString>())
        });
        let Some(key) = oldest else { break };
        let gone = take(cache, &key);
        if !key.is_empty()
            && script.get("spill_evicted").booleanize()
            && !script.get("closing").booleanize()
            && let Ok(spill) = cache.get("spill").try_to::<Obj>()
            && spill != *cache
        {
            put(&spill, key, gone);
        } else {
            free(gone);
        }
    }
}
fn describe(object: Option<Obj>, exclude: &str) -> String {
    let Some(object) = object else {
        return "null".into();
    };
    let mut parts = Vec::new();
    for prop in object.get_property_list().iter_shared() {
        let name = prop.at("name").stringify().to_string();
        if prop.at("usage").to::<i64>() & 4096 != 0 && name != exclude {
            parts.push(format!("{name}={}", object.get(name.as_str()).stringify()));
        }
    }
    parts.join(";")
}
pub(super) fn key(view: &mut Obj, art: &Obj) -> GString {
    if HOOKS.own(view) & 1 != 0 {
        return view.call("_equip_key", vslice![*art]).to();
    }
    let path = art.get("model_path").stringify().to_string();
    let root = script(MODEL).map_or_else(
        || "res://".into(),
        |s| s.get("_asset_root").stringify().to_string(),
    );
    let resolved = if root != "res://" && path.starts_with("res://assets/") {
        format!("{root}{}", &path[6..])
    } else {
        path
    };
    let ads = view.get("ads_rules").try_to::<Obj>().map_or_else(
        |_| "null".into(),
        |mut rules| super::ads::build_key(&mut rules, &art.get("id").to()).to_string(),
    );
    let mut parts = vec![
        describe(Some(art.clone()), "reload_keys"),
        resolved,
        ads,
        describe(view.get("feel_rules").try_to().ok(), ""),
    ];
    for key in [
        "view_layer",
        "_reveal",
        "finish_materials",
        "finish_metal",
        "finish_metal_roughness",
        "finish_polymer_roughness",
        "finish_wood_roughness",
        "finish_lift",
    ] {
        parts.push(view.get(key).stringify().to_string());
    }
    parts.push(view.get("_fitting").try_to::<Obj>().map_or_else(
        |_| String::new(),
        |fit| super::fitting::key(&fit).to_string(),
    ));
    GString::from(parts.join("|").as_str())
}
fn roots(view: &mut Obj) -> VarArray {
    if HOOKS.own(view) & 8 != 0 {
        return view.call("_stow_roots", &[]).to();
    }
    let mut out = VarArray::new();
    let holder = view.get("_holder").to::<Gd<Node>>();
    let parts = view.get("_attachments").to::<Array<Gd<Node3D>>>();
    let wanted = ["_weapon", "_magazine", "_sight"].map(|name| view.get(name));
    for child in holder.get_children().iter_shared() {
        let node = child.to_variant();
        if wanted.contains(&node) || parts.iter_shared().any(|part| part.to_variant() == node) {
            out.push(&node);
        }
    }
    out
}
fn snapshot(roots: VarArray) -> VarDictionary {
    let mut out = VarDictionary::new();
    let mut stack: Vec<_> = roots
        .iter_shared()
        .filter_map(|item| item.try_to::<Gd<Node>>().ok())
        .collect();
    while let Some(node) = stack.pop() {
        if !node.is_instance_valid() {
            continue;
        }
        stack.extend(node.get_children().iter_shared());
        if let Ok(part) = node.try_cast::<Node3D>() {
            out.set(&part, &varray![part.is_visible(), part.get_transform()]);
        }
    }
    out
}
fn restore(shape: VarDictionary) {
    for (node, state) in shape.iter_shared() {
        if let Ok(mut part) = node.try_to::<Gd<Node3D>>()
            && part.is_instance_valid()
        {
            let state = state.to::<VarArray>();
            part.set_visible(state.at(0).to());
            part.set_transform(state.at(1).to());
        }
    }
}
pub(super) fn note(view: &mut Obj, art: &Obj) {
    if HOOKS.own(view) & 16 != 0 {
        view.call("_note_built", vslice![*art]);
        return;
    }
    if !view.get("cache_equips").booleanize() || view.get("_prewarming").booleanize() {
        view.set("_build_key", &GString::new().to_variant());
        return;
    }
    let key = key(view, art);
    let pose = snapshot(roots(view));
    view.set("_build_key", &key.to_variant());
    view.set("_build_shape", &pose.to_variant());
}
pub(super) fn keep(view: &mut Obj) {
    if !view.get("keep_prewarmed").booleanize()
        || !view.get("cache_equips").booleanize()
        || !view.get("_fitting").is_nil()
    {
        return;
    }
    let Ok(weapon) = view.get("_weapon").try_to::<Gd<Node3D>>() else {
        return;
    };
    if !weapon.is_instance_valid() {
        return;
    }
    let Ok(art) = view.get("_art").try_to::<Obj>() else {
        return;
    };
    let key = key(view, &art);
    let pose = snapshot(roots(view));
    view.set("_build_key", &key.to_variant());
    view.set("_build_shape", &pose.to_variant());
    stow(view);
    view.set("_build_key", &GString::new().to_variant());
    if let Some(store) = shared() {
        let slot = take(&view.get("_equip_cache").to(), &key);
        put(&store, key, slot);
    }
}
fn release(mut glass: Gd<Node3D>) {
    if !script(GLASS).is_some_and(|s| s.get("release_stowed").booleanize()) {
        return;
    }
    if let Some(mut port) = glass
        .get_node_or_null("Port")
        .and_then(|port| port.try_cast::<SubViewport>().ok())
    {
        port.set("render_target_update_mode", &0i64.to_variant());
        port.set_size(Vector2i::ONE);
        glass.remove_meta("lens_armed");
    }
}
fn reach(view: &mut Obj) -> VarArray {
    if HOOKS.own(view) & 32 != 0 {
        return view.call("_reach_state", &[]).to();
    }
    REACH.iter().map(|name| view.get(*name)).collect()
}
fn set_reach(view: &mut Obj, state: VarArray) {
    if HOOKS.own(view) & 64 != 0 {
        view.call("_set_reach_state", vslice![state]);
        return;
    }
    for (index, name) in REACH.iter().enumerate() {
        if index < state.len() {
            view.set(*name, &state.at(index));
        }
    }
    super::glove::fit(view, false);
    super::reach::place(view, false);
}
pub(super) fn stow(view: &mut Obj) {
    if HOOKS.own(view) & 2 != 0 {
        view.call("_stow", &[]);
        return;
    }
    super::reload::end(view);
    let dressed = view.get("_dressed").to::<VarDictionary>();
    for key in ["parts", "hidden"] {
        if let Some(parts) = dressed.get(key) {
            for item in crate::any_dict::array(parts.to()).iter_shared() {
                if let Ok(mut node) = item.try_to::<Gd<Node3D>>()
                    && node.is_instance_valid()
                {
                    if key == "parts" {
                        node.queue_free();
                    } else {
                        node.set_visible(true);
                    }
                }
            }
        }
    }
    let roots = roots(view);
    let mut holder = view.get("_holder").to::<Gd<Node>>();
    for item in roots.iter_shared() {
        holder.remove_child(&item.to::<Gd<Node>>());
    }
    for part in view
        .get("_attachments")
        .to::<Array<Gd<Node3D>>>()
        .iter_shared()
    {
        if part.get_name() == "ScopeGlass" {
            release(part);
        }
    }
    let mut cache = view.get("_equip_cache").to::<Obj>();
    if let Some(store) = shared() {
        cache.set("spill", &store.to_variant());
        if let Some(tree) = holder.get_tree_or_null()
            && let Some(mut script) = script(CACHE)
        {
            script.call("free_at_exit", vslice![tree, store]);
        }
    }
    let mut slot = VarDictionary::new();
    slot.set("id", &view.get("_id"));
    slot.set("roots", &roots);
    slot.set("shape", &view.get("_build_shape"));
    slot.set("reach", &reach(view));
    for key in SINGLE {
        slot.set(key, &view.get(format!("_{key}").as_str()));
    }
    for key in MULTI {
        let parts = view.get(format!("_{key}").as_str());
        slot.set(key, &parts.call("duplicate", &[]));
        parts.call("clear", &[]);
    }
    put(&cache, view.get("_build_key").to(), slot);
    for name in [
        "_weapon",
        "_magazine",
        "_sight",
        "_belt",
        "_carved",
        "_scope_glass",
        "_ads_stock",
    ] {
        view.set(name, &Variant::nil());
    }
}
pub(super) fn unstow(view: &mut Obj, key: GString) -> bool {
    if HOOKS.own(view) & 4 != 0 {
        return view.call("_unstow", vslice![key]).booleanize();
    }
    let mut slot = take(&view.get("_equip_cache").to(), &key);
    if slot.is_empty()
        && let Some(store) = shared()
    {
        slot = take(&store, &key);
    }
    if slot.is_empty() {
        return false;
    }
    let mut holder = view.get("_holder").to::<Gd<Node>>();
    for item in slot.at("roots").to::<VarArray>().iter_shared() {
        holder.add_child(&item.to::<Gd<Node>>());
    }
    restore(slot.at("shape").to());
    for name in SINGLE {
        view.set(format!("_{name}").as_str(), &slot.at(name));
    }
    for name in MULTI {
        view.get(format!("_{name}").as_str())
            .call("assign", &[slot.at(name)]);
    }
    view.set("_scope_glass", &Variant::nil());
    for part in view
        .get("_attachments")
        .to::<Array<Gd<Node3D>>>()
        .iter_shared()
    {
        if part.get_name() == "ScopeGlass" {
            view.set("_scope_glass", &part.to_variant());
        }
    }
    view.set("_ring_fade", &(-1.0f64).to_variant());
    set_reach(view, slot.at("reach").to());
    view.set("_worn_key", &GString::new().to_variant());
    view.set("_build_key", &key.to_variant());
    view.set("_build_shape", &slot.at("shape"));
    true
}
#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn equip_cache_take(cache: Obj, key: GString) -> VarDictionary {
        take(&cache, &key)
    }
    #[func]
    fn equip_cache_put(cache: Obj, key: GString, slot: VarDictionary) {
        put(&cache, key, slot)
    }
    #[func]
    fn equip_cache_free(slot: VarDictionary) {
        free(slot)
    }
    #[func]
    fn equip_cache_snapshot(roots: VarArray) -> VarDictionary {
        snapshot(roots)
    }
    #[func]
    fn equip_cache_restore(shape: VarDictionary) {
        restore(shape)
    }
    #[func]
    fn equip_cache_key(mut view: Obj, art: Obj) -> GString {
        let _entered = crate::stock::entered(&view, "_equip_key");
        key(&mut view, &art)
    }
    #[func]
    fn equip_cache_note(mut view: Obj, art: Obj) {
        let _entered = crate::stock::entered(&view, "_note_built");
        note(&mut view, &art)
    }
    #[func]
    fn equip_cache_stow(mut view: Obj) {
        let _entered = crate::stock::entered(&view, "_stow");
        stow(&mut view)
    }
    #[func]
    fn equip_cache_unstow(mut view: Obj, key: GString) -> bool {
        let _entered = crate::stock::entered(&view, "_unstow");
        unstow(&mut view, key)
    }
}
