use super::*;
use godot::builtin::AnyArray;
use godot::classes::Node3D;
static SLIDE: Stock = Stock::new(
    "gs_game_slide_sounds.gd",
    &[
        "_bind_link",
        "_bind_settings",
        "_keep_followed",
        "bodies",
        "_bind_states",
        "_state_of",
        "_on_setting",
        "_on_cvar",
    ],
);
fn connect(node: &Obj, target: &mut Obj, signal: &str, hook: &str) {
    let callback = Callable::from_object_method(node, hook);
    if target.has_signal(signal) && !target.is_connected(signal, &callback) {
        target.connect(signal, &callback);
    }
}
fn state(node: &mut Obj, body: &Gd<Node3D>) -> Option<Obj> {
    if SLIDE.own(node) & 32 != 0 {
        return node.call("_state_of", vslice![*body]).try_to().ok();
    }
    let controllers = node.get("_controllers");
    for child in body.get_children().iter_shared() {
        if controllers
            .call("has", vslice![child.instance_id().to_i64()])
            .booleanize()
        {
            return obj(&child.clone().upcast(), "state").filter(|s| s.has_method("is_sliding"));
        }
    }
    None
}
fn bodies(host: &mut Obj) -> AnyArray {
    if SLIDE.own(host) & 8 != 0 {
        return host.call("bodies", &[]).to();
    }
    let mut bodies = host.get("_bodies").to::<Array<Gd<Node3D>>>();
    bodies.clear();
    let controllers = host.get("_controllers");
    let keys = controllers.call("keys", &[]).to::<VarArray>();
    for id in keys.iter_shared() {
        let Some(controller) = controllers
            .call("get", vslice![id])
            .call("get_ref", &[])
            .try_to::<Gd<Node>>()
            .ok()
            .filter(Gd::is_instance_valid)
        else {
            controllers.call("erase", vslice![id]);
            continue;
        };
        if controller.is_inside_tree()
            && let Some(body) = controller
                .get_parent()
                .and_then(|n| n.try_cast::<Node3D>().ok())
        {
            bodies.push(&body);
        }
    }
    bodies.upcast_any_array()
}
pub(super) fn keep(host: &mut Obj, slide: &mut Obj) {
    if SLIDE.own(host) & 4 != 0 {
        host.call("_keep_followed", &[]);
        return;
    }
    let surf = obj(host, "surf");
    host.set("_followed_dirty", &false.to_variant());
    host.set("_kept_slide", &slide.to_variant());
    host.set("_kept_surf", &surf.to_variant());
    let followed = bodies(host);
    let mut probes = VarDictionary::new();
    if SLIDE.own(host) & 16 != 0 {
        host.call("_bind_states", vslice![followed]);
    } else {
        let mut states = host.get("_spare_states").to::<VarDictionary>();
        states.clear();
        let previous = host.get("_states").to::<VarDictionary>();
        // A slide node with its own `keep` takes each body's question one at a time, when it can.
        let direct = slide.has_method("track")
            && slide.has_method("untrack")
            && crate::audio_nodes::follow::own_keep(slide);
        for key in followed.iter_shared() {
            let Ok(body) = key.try_to::<Gd<Node3D>>() else {
                continue;
            };
            if let Some(state) = state(host, &body) {
                states.set(&key, &state);
                let probe = Callable::from_object_method(&state, "is_sliding");
                probes.set(&key, &probe);
                if !direct {
                    continue;
                }
                if previous.get(&key) != Some(state.to_variant()) {
                    slide.call("untrack", vslice![body]);
                }
                slide.call("track", vslice![body, probe]);
            }
        }
        if direct {
            for key in previous.keys_array().iter_shared() {
                if !states.contains_key(&key) && key.try_to::<Gd<Node3D>>().is_ok() {
                    slide.call("untrack", vslice![key]);
                }
            }
        }
        let spare_states = host.get("_states");
        host.set("_spare_states", &spare_states);
        host.set("_states", &states.to_variant());
    }
    crate::audio_nodes::follow::slides(slide, &followed, &probes, host);
    if let Some(mut surf) = surf {
        crate::audio_nodes::follow::surfers(&mut surf, &followed);
    }
}

fn cvar(host: &mut Obj, name: &str, value: &str) {
    if SLIDE.own(host) & 128 != 0 {
        host.call("_on_cvar", vslice![name, value]);
        return;
    }
    if name == "sv_slide_sounds" {
        host.set("enabled", &(value != "0").to_variant());
        return;
    }
    if !name.starts_with("sv_surf_") {
        return;
    }
    let Some(mut rules) = obj(host, "surf_rules") else {
        return;
    };
    static RULES: Stock = Stock::new("gs_audio_surf_rules.gd", &["apply_cvar"]);
    if !RULES.extends(&rules) || RULES.own(&rules) != 0 {
        rules.call("apply_cvar", vslice![name, value]);
        return;
    }
    let Ok(v) = value.parse::<f64>() else {
        return;
    };
    if !v.is_finite() {
        return;
    }
    for row in host.get("_surf_specs").to::<AnyArray>().iter_shared() {
        let spec = row.to::<VarDictionary>();
        if spec.at("name").stringify() != name {
            continue;
        }
        if v < float(&spec.at("min")) || v > float(&spec.at("max")) {
            return;
        }
        let field = spec.at("field").stringify();
        let value = if field == "enabled" || field == "mute_steps" {
            (v >= 0.5).to_variant()
        } else {
            v.to_variant()
        };
        rules.set(&StringName::from(&field), &value);
        break;
    }
}
pub(super) fn bind(host: &mut Obj, mut source: Obj, link: bool) {
    let (key, hook, bit) = if link {
        ("_bound_link", "_bind_link", 1)
    } else {
        ("_bound_settings", "_bind_settings", 2)
    };
    if SLIDE.own(host) & bit != 0 {
        host.call(hook, vslice![source]);
        return;
    }
    host.set(key, &source.to_variant());
    if !link {
        connect(host, &mut source, "changed", "_on_setting");
        if source.has_method("get_float")
            && let Some(mut slide) = obj(host, "slide")
        {
            let level = crate::settings::read(
                &source,
                &StringName::from("slide_volume"),
                1f64.to_variant(),
                "get_float",
            );
            slide.set("volume", &level);
        }
        return;
    }
    if !source.has_method("replicated_cvar") || !source.has_signal("replicated_cvar_changed") {
        return;
    }
    static LINK: Stock = Stock::new("gs_client_link_services.gd", &["replicated_cvar"]);
    let keys = host.get("_surf_specs").to::<AnyArray>();
    let values = source
        .get("replicated_cvars")
        .try_to::<VarDictionary>()
        .ok();
    let custom = !LINK.extends(&source) || LINK.own(&source) != 0;
    for name in std::iter::once(GString::from("sv_slide_sounds")).chain(
        keys.iter_shared()
            .map(|row| row.to::<VarDictionary>().at("name").stringify()),
    ) {
        let value = if custom {
            source
                .call("replicated_cvar", vslice![name, ""])
                .stringify()
        } else {
            values
                .as_ref()
                .and_then(|v| v.get(&name))
                .map_or_else(GString::new, |v| v.stringify())
        };
        if !value.is_empty() {
            cvar(host, &name.to_string(), &value.to_string());
        }
    }
    connect(host, &mut source, "replicated_cvar_changed", "_on_cvar");
}
#[godot_api(secondary)]
impl GSSimGameFrameNode {
    #[func(gd_self)]
    fn _on_cvar(this: Gd<Self>, name: GString, value: GString) {
        let _entered = crate::stock::entered(&this, "_on_cvar");
        cvar(&mut this.upcast(), &name.to_string(), &value.to_string());
    }
    #[func(gd_self)]
    fn _on_setting(this: Gd<Self>, key: StringName, value: Variant, _why: StringName) {
        if key == "slide_volume"
            && let Some(mut slide) = obj(&this.clone().upcast(), "slide")
        {
            slide.set("volume", &float(&value).to_variant());
        }
    }
}
