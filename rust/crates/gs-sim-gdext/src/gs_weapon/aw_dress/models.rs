//! Generic attachment models placed in named sockets.
use super::GSSimRigHooks;
use crate::stock::Stock;
use godot::classes::{Node, PackedScene};
use godot::prelude::*;

type Obj = Gd<Object>;
static CATALOGUE: Stock = Stock::new("gs_weapon_attachments.gd", &["get_attachment"]);
static FIT: Stock = Stock::new("gs_weapon_fitting.gd", &["mounts", "attachment_on", "ids"]);

fn part(catalogue: &mut Obj, id: &StringName) -> Option<Obj> {
    if !CATALOGUE.extends(catalogue) || CATALOGUE.own(catalogue) != 0 {
        return catalogue.call("get_attachment", vslice![*id]).try_to().ok();
    }
    catalogue
        .get("_by_id")
        .to::<VarDictionary>()
        .get(id)?
        .try_to()
        .ok()
}

pub(crate) fn fitted(mut catalogue: Obj, mut fit: Obj, key: &str) -> Option<Variant> {
    let mut ids = if !FIT.extends(&fit) || FIT.own(&fit) & 4 != 0 {
        fit.call("ids", &[])
            .to::<Array<StringName>>()
            .iter_shared()
            .collect::<Vec<_>>()
    } else {
        fit.get("_fitted")
            .to::<VarDictionary>()
            .values_array()
            .iter_shared()
            .filter_map(|v| v.try_to_relaxed::<StringName>().ok())
            .collect()
    };
    ids.sort_by_cached_key(ToString::to_string);
    for id in ids {
        if let Some(att) = part(&mut catalogue, &id)
            && let Some(value) = att.get("params_set").to::<VarDictionary>().get(key)
        {
            return Some(value);
        }
    }
    None
}

pub(crate) fn dress(root: &Gd<Node>, catalogue: Option<Obj>, fit: Option<Obj>) -> i64 {
    for mut node in root.find_children_ex("*").owned(false).done().iter_shared() {
        if node.has_meta("gs_attachment_model") {
            if let Some(mut parent) = node.get_parent() {
                parent.remove_child(&node);
            }
            node.queue_free();
        }
    }
    let (Some(mut catalogue), Some(mut fit)) = (catalogue, fit) else {
        return 0;
    };
    let own = if FIT.extends(&fit) {
        FIT.own(&fit)
    } else {
        u32::MAX
    };
    let pairs = fit.get("_fitted").to::<VarDictionary>();
    let mut mounts = if own & 1 != 0 {
        fit.call("mounts", &[])
            .to::<Array<StringName>>()
            .iter_shared()
            .collect::<Vec<_>>()
    } else {
        pairs
            .keys_shared()
            .filter_map(|v| v.try_to_relaxed::<StringName>().ok())
            .collect()
    };
    mounts.sort_by_cached_key(ToString::to_string);
    let mut placed = 0;
    for mount in mounts {
        let id = if own & 2 != 0 {
            fit.call("attachment_on", vslice![mount])
        } else {
            pairs.get(&mount).unwrap_or_default()
        };
        let Ok(id) = id.try_to_relaxed::<StringName>() else {
            continue;
        };
        let Some(att) = part(&mut catalogue, &id) else {
            continue;
        };
        let path = att.get("model").to::<GString>();
        if path.is_empty() {
            continue;
        }
        let Some(mut socket) = root
            .find_child_ex(&format!("socket_{mount}"))
            .owned(false)
            .done()
        else {
            continue;
        };
        let Some(mut node) = godot::tools::try_load::<PackedScene>(&path)
            .ok()
            .and_then(|scene| scene.instantiate())
        else {
            continue;
        };
        node.set_meta("gs_attachment_model", &att.get("id"));
        socket.add_child(&node);
        placed += 1;
    }
    placed
}

#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn attachment_models(root: Option<Gd<Node>>, catalogue: Option<Obj>, fit: Option<Obj>) -> i64 {
        root.map_or(0, |root| dress(&root, catalogue, fit))
    }
}
