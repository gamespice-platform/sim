//! Node reference resolution, with the same per-context cache as the inspector resource.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use crate::stock::Stock;
use godot::classes::{Node, Resource, Script};
use godot::prelude::*;
use std::collections::VecDeque;
type Obj = Gd<Object>;
type Target = Gd<Node>;

static REFERENCE: Stock = Stock::new(
    "gs_node_ref.gd",
    &[
        "resolve_or_null",
        "resolve",
        "_find",
        "_matches_type",
        "_find_descendant",
        "_create",
    ],
);
thread_local! {
    static REGISTRY:Option<Gd<Script>>=godot::tools::try_load::<Script>("res://addons/gs_core/core/gs_registry.gd").ok();
    static RESULT:Option<Gd<Script>>=godot::tools::try_load::<Script>("res://addons/gs_core/core/gs_result.gd").ok();
    static ERROR:Option<Gd<Script>>=godot::tools::try_load::<Script>("res://addons/gs_core/core/gs_error.gd").ok();
}

fn new(script: &Option<Gd<Script>>) -> Option<Obj> {
    script.as_ref()?.clone().call("new", &[]).try_to().ok()
}
fn result(node: Option<Target>) -> Option<Obj> {
    let mut result = RESULT.with(new)?;
    result.set("ok", &true.to_variant());
    result.set("_value", &node.to_variant());
    Some(result)
}
fn failure(message: &str, detail: &GString) -> Option<Obj> {
    let mut result = RESULT.with(new)?;
    let mut error = ERROR.with(new)?;
    error.set("code", &"invalid".to_variant());
    error.set("message", &message.to_variant());
    error.set("detail", &detail.to_variant());
    result.set("error", &error.to_variant());
    Some(result)
}

fn matches(reference: &mut Obj, node: &Target, name: &StringName) -> bool {
    if REFERENCE.own(reference) & 8 != 0 {
        return reference
            .call("_matches_type", vslice![*node, *name])
            .booleanize();
    }
    if node.is_class(name.to_string().as_str()) {
        return true;
    }
    let mut script = node.get_script();
    while let Some(s) = script {
        if s.get_global_name() == *name {
            return true;
        }
        script = s.get_base_script();
    }
    false
}
fn find(reference: &mut Obj, context: &Target) -> Option<Target> {
    let hooks = REFERENCE.own(reference);
    if hooks & 4 != 0 {
        return reference.call("_find", vslice![*context]).try_to().ok();
    }
    match reference.get("mode").to::<i64>() {
        0 | 1 => {
            let path = reference.get("path").to::<NodePath>();
            if path.is_empty() {
                return None;
            }
            if reference.get("mode").to::<i64>() == 0 {
                context.get_node_or_null(&path)
            } else {
                crate::tree_root::of(&context.get_tree_or_null()?)?.get_node_or_null(&path)
            }
        }
        2 => Some(context.clone()),
        3 => context.get_parent(),
        4 => {
            let group = reference.get("group").to::<StringName>();
            if group.is_empty() {
                return None;
            }
            context.get_tree_or_null()?.get_first_node_in_group(&group)
        }
        5 => {
            let name = reference.get("service").to::<StringName>();
            if name.is_empty() {
                return None;
            }
            let registry = REGISTRY.with(|s| s.clone())?;
            let table = registry.get("_services").to::<VarDictionary>();
            let item = table.get(&name)?;
            if item.is_nil() {
                registry
                    .get("_services")
                    .call("erase", &[name.to_variant()]);
                return None;
            }
            item.try_to().ok()
        }
        6 | 7 => {
            let name = reference.get("type_name").to::<StringName>();
            if name.is_empty() {
                return None;
            }
            if reference.get("mode").to::<i64>() == 6 {
                let mut node = context.get_parent();
                while let Some(parent) = node {
                    if matches(reference, &parent, &name) {
                        return Some(parent);
                    }
                    node = parent.get_parent();
                }
            } else {
                if hooks & 16 != 0 {
                    return reference
                        .call("_find_descendant", vslice![*context, name])
                        .try_to()
                        .ok();
                }
                let mut queue: VecDeque<_> = context.get_children().iter_shared().collect();
                while let Some(child) = queue.pop_front() {
                    if matches(reference, &child, &name) {
                        return Some(child);
                    }
                    queue.extend(child.get_children().iter_shared());
                }
            }
            None
        }
        8 => context.get_tree_or_null()?.get_current_scene(),
        _ => None,
    }
}
fn lookup(reference: &mut Obj, context: &Target) -> Result<Option<Target>, Obj> {
    let cache = reference.get("_cache");
    let key = context.instance_id().to_i64().to_variant();
    if let Ok(node) = cache
        .call("get", std::slice::from_ref(&key))
        .try_to::<Target>()
        && node.is_inside_tree()
    {
        return Ok(Some(node));
    }
    if cache.call("has", std::slice::from_ref(&key)).booleanize() {
        cache.call("erase", std::slice::from_ref(&key));
    }
    let found = match find(reference, context) {
        Some(node) => node,
        None => match reference.get("on_missing").to::<i64>() {
            1 => return Ok(None),
            2 => {
                let Ok(created) = reference.call("_create", vslice![*context]).try_to::<Obj>()
                else {
                    return Ok(None);
                };
                if !created.get("ok").booleanize() {
                    return Err(created);
                }
                let Ok(node) = created.get("_value").try_to::<Target>() else {
                    return Ok(None);
                };
                node
            }
            _ => {
                let detail = reference.call("describe", &[]).stringify();
                return failure("Could not resolve node reference.", &detail).map_or(Ok(None), Err);
            }
        },
    };
    let required = reference.get("require_type").to::<StringName>();
    if !required.is_empty() && !matches(reference, &found, &required) {
        let message = format!(
            "Node '{}' is a {}, expected {}.",
            found.get_name(),
            found.get_class(),
            required
        );
        let detail = reference.call("describe", &[]).stringify();
        return failure(&message, &detail).map_or(Ok(None), Err);
    }
    cache.call("set", &[key, found.to_variant()]);
    Ok(Some(found))
}

pub(crate) fn resolve_or_null(
    reference: &mut Obj,
    context: &Target,
    channel: &str,
) -> Option<Target> {
    let hooks = REFERENCE.own(reference);
    if !REFERENCE.extends(reference) || hooks & 1 != 0 {
        return reference
            .call("resolve_or_null", vslice![*context, channel])
            .try_to()
            .ok();
    }
    let answer = if hooks & 2 != 0 {
        let value = reference
            .call("resolve", vslice![*context])
            .try_to::<Obj>()
            .ok()?;
        if value.get("ok").booleanize() {
            Ok(value.get("value").try_to().ok())
        } else {
            Err(value)
        }
    } else {
        lookup(reference, context)
    };
    match answer {
        Ok(node) => node,
        Err(error) => {
            if let Ok(error) = error.get("error").try_to::<Obj>() {
                godot_warn!("{channel}: {}", error.get("message").stringify());
            }
            None
        }
    }
}

#[derive(GodotClass)]
#[class(base=Resource,init)]
pub struct GSSimNodeReference {
    base: Base<Resource>,
}

#[godot_api]
impl GSSimNodeReference {
    #[func(gd_self)]
    fn resolve(this: Gd<Self>, context: Option<Target>) -> Option<Obj> {
        let Some(node) = context else {
            return failure("GSNodeRef.resolve() needs a context node.", &GString::new());
        };
        match lookup(&mut this.upcast(), &node) {
            Ok(found) => result(found),
            Err(error) => Some(error),
        }
    }
    #[func(gd_self)]
    fn resolve_or_null(
        this: Gd<Self>,
        context: Option<Target>,
        #[opt(default=&GString::from("noderef"))] channel: GString,
    ) -> Option<Target> {
        let _entered = crate::stock::entered(&this, "resolve_or_null");
        let Some(node) = context else {
            godot_warn!("{channel}: GSNodeRef.resolve() needs a context node.");
            return None;
        };
        resolve_or_null(&mut this.upcast(), &node, &channel.to_string())
    }
    #[func(gd_self)]
    fn _find(this: Gd<Self>, context: Target) -> Option<Target> {
        let _entered = crate::stock::entered(&this, "_find");
        find(&mut this.upcast(), &context)
    }
    #[func(gd_self)]
    fn _matches_type(this: Gd<Self>, node: Target, wanted: StringName) -> bool {
        let _entered = crate::stock::entered(&this, "_matches_type");
        matches(&mut this.upcast(), &node, &wanted)
    }
}
