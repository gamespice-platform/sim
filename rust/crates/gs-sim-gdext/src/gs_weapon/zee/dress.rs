//! First- and third-person attachments share the same socket names and muzzle measurement.
use super::{GSSimRigHooks, Obj};
use crate::stock::Stock;
use godot::classes::{MeshInstance3D, Script};
use godot::prelude::*;

type Model = Gd<Node3D>;
static VIEW: Stock = Stock::new(
    "zee_view_model.gd",
    &[
        "set_fitting",
        "_dress",
        "_measure_muzzle",
        "_fit_sight",
        "_apply_aim",
    ],
);
static WORLD: Stock = Stock::new("zee_world_model.gd", &["set_fitting", "_apply_shadows"]);
static PROVIDER: Stock = Stock::new("zee_art_provider.gd", &["muzzle_distance"]);
const ART: &str = "res://addons/zee_weapons/art/zee_attachment_art.gd";
const DRESS: &str = "res://addons/zee_weapons/view/zee_attachment_dress.gd";

fn entry(id: &StringName) -> VarDictionary {
    if let Ok(class) = godot::tools::try_load::<Script>(ART) {
        for value in class
            .get("_sources")
            .to::<VarDictionary>()
            .values_array()
            .iter_shared()
        {
            if let Ok(source) = value.try_to::<Callable>()
                && source.is_valid()
            {
                let result = source.call(&vslice![id]).to::<VarDictionary>();
                if !result.is_empty() {
                    return result;
                }
            }
        }
    }
    let Ok(mut table) = godot::tools::try_load::<Script>(super::TABLE) else {
        return VarDictionary::new();
    };
    table.call("attachment_art", &vslice![id]).to()
}

pub(in crate::gs_weapon) fn child(model: &Model, name: &str) -> Option<Model> {
    model
        .find_child_ex(name)
        .owned(false)
        .done()?
        .try_cast()
        .ok()
}

pub(in crate::gs_weapon) fn socket(model: &Model, mount: &StringName) -> Option<Model> {
    child(model, format!("socket_{mount}").as_str())
}

fn instance(path: &Variant) -> Option<Model> {
    crate::gs_weapon::model_cache::instance(path, true)
}

pub(in crate::gs_weapon) fn bounds(root: &Model, weapon: &Model) -> Aabb {
    let mut local = Transform3D::IDENTITY;
    let mut node = Some(root.clone().upcast::<Node>());
    while let Some(part) = node {
        if part.instance_id() == weapon.instance_id() {
            break;
        }
        if let Ok(part) = part.clone().try_cast::<Node3D>() {
            local = part.get_transform() * local
        }
        node = part.get_parent();
    }
    let mut pending = vec![(root.clone().upcast::<Node>(), local)];
    let mut bounds = None;
    while let Some((node, at)) = pending.pop() {
        if let Ok(mesh) = node.clone().try_cast::<MeshInstance3D>() {
            let box_ = at * mesh.get_aabb();
            bounds = Some(bounds.map_or(box_, |previous: Aabb| previous.merge(box_)));
        }
        for child in node.get_children().iter_shared() {
            let relative = child
                .clone()
                .try_cast::<Node3D>()
                .map_or(at, |node| at * node.get_transform());
            pending.push((child, relative));
        }
    }
    bounds.unwrap_or_default()
}

pub(in crate::gs_weapon) fn ends(box_: Aabb, axis: Vector3) -> (f32, f32) {
    let middle = box_.position + box_.size * 0.5;
    let radius = box_.size.dot(axis.abs()) * 0.5;
    (middle.dot(axis) - radius, middle.dot(axis) + radius)
}

pub(in crate::gs_weapon) fn mounted(fit: &Obj) -> Vec<(StringName, StringName)> {
    let mut rows = fit
        .get("_fitted")
        .to::<VarDictionary>()
        .iter_shared()
        .map(|(mount, id)| (mount.to::<StringName>(), id.to::<StringName>()))
        .collect::<Vec<_>>();
    rows.sort_by_key(|(mount, _)| mount.to_string());
    rows
}

pub(in crate::gs_weapon) fn clear(state: &VarDictionary) {
    for key in ["parts", "hidden"] {
        if let Some(array) = state.get(key) {
            for part in array.to::<VarArray>().iter_shared() {
                if let Ok(mut part) = part.try_to::<Model>()
                    && part.is_instance_valid()
                {
                    if key == "parts" {
                        part.queue_free()
                    } else {
                        part.set_visible(true)
                    }
                }
            }
        }
    }
}

pub(in crate::gs_weapon) fn dress(
    weapon: Option<Model>,
    fit: Option<Obj>,
    forward: Vector3,
    before: VarDictionary,
) -> VarDictionary {
    clear(&before);
    let mut parts = VarArray::new();
    let mut hidden = VarArray::new();
    let mut state = vdict! {"parts"=>&parts,"hidden"=>&hidden,"reach"=>0.0,"scoped"=>false,"zoom"=>0.0,"line"=>VarDictionary::new()};
    let (Some(weapon), Some(fit)) = (weapon, fit) else {
        return state;
    };
    let axis = forward.normalized_or_zero();
    for (mount, id) in mounted(&fit) {
        let row = entry(&id);
        let Some(mut socket) = socket(&weapon, &mount) else {
            continue;
        };
        let Some(part) = row.get("path").and_then(|path| instance(&path)) else {
            continue;
        };
        socket.add_child(&part);
        parts.push(&part.to_variant());
        if let Some(hides) = row.get("hides") {
            for name in hides.to::<VarArray>().iter_shared() {
                if let Some(mut node) = child(&weapon, &name.to_string()) {
                    node.set_visible(false);
                    hidden.push(&node.to_variant());
                }
            }
        }
        if mount == "muzzle" {
            let reach = ends(bounds(&part, &weapon), axis).1;
            state.set("reach", f64::from(reach));
        }
        let aim = row.get("aim").map_or_else(StringName::default, |v| v.to());
        if aim.is_empty() {
            continue;
        }
        let glass = part
            .find_children_ex("*_glass")
            .type_("MeshInstance3D")
            .owned(false)
            .done()
            .get(0)
            .and_then(|node| node.try_cast::<Node3D>().ok())
            .unwrap_or(part);
        let box_ = bounds(&glass, &weapon);
        let middle = box_.position + box_.size * 0.5;
        let middle = middle - axis * middle.dot(axis);
        let (rear, front) = ends(box_, axis);
        state.set(
            "line",
            vdict! {"rear"=>middle+axis*rear,"front"=>middle+axis*front},
        );
        state.set("scoped", aim == "scoped");
        state.set(
            "zoom",
            row.get("zoom").unwrap_or_else(|| 0.0f64.to_variant()),
        );
    }
    state
}

pub(super) fn reach(art: &Obj, fit: &Obj) -> f64 {
    let mount = StringName::from("muzzle");
    let Some(id) = fit.get("_fitted").to::<VarDictionary>().get(&mount) else {
        return 0.0;
    };
    let row = entry(&id.to());
    let Some(path) = row.get("path") else {
        return 0.0;
    };
    let model = art.get("model_path");
    let axis = art.get("model_forward").to::<Vector3>();
    let key = GString::from(
        format!(
            "{}|{}|{}",
            model.stringify(),
            path.stringify(),
            axis.to_variant().stringify()
        )
        .as_str(),
    );
    let Ok(class) = godot::tools::try_load::<Script>(DRESS) else {
        return 0.0;
    };
    let mut cache = class.get("_reach_cache").to::<VarDictionary>();
    if let Some(value) = cache.get(&key) {
        return value.to();
    }
    let Some(mut weapon) = instance(&model) else {
        return 0.0;
    };
    for (mount, at) in art.get("sockets").to::<VarDictionary>().iter_shared() {
        let mount = mount.to::<StringName>();
        if socket(&weapon, &mount).is_none() {
            let mut node = Node3D::new_alloc();
            node.set_name(&GString::from(format!("socket_{mount}").as_str()));
            node.set_transform(at.to());
            weapon.add_child(&node);
        }
    }
    let value = socket(&weapon, &mount).and_then(|mut socket| {
        let part = instance(&path)?;
        socket.add_child(&part);
        Some(f64::from(
            ends(bounds(&part, &weapon), axis.normalized_or_zero()).1,
        ))
    });
    weapon.free();
    if let Some(value) = value {
        cache.set(&key, value)
    }
    value.unwrap_or_default()
}

pub(in crate::gs_weapon) fn measure(model: &mut Obj, art: &Obj) -> Vector3 {
    let socket = art.get("muzzle_socket").to::<Vector3>();
    if socket.is_finite() {
        return socket;
    }
    let forward = art.get("model_forward").to::<Vector3>();
    let mut distance = art.get("muzzle_distance").to::<f64>();
    if distance <= 0.0
        && let Ok(mut provider) = model.get("art_provider").try_to::<Obj>()
    {
        distance = if PROVIDER.extends(&provider) && PROVIDER.own(&provider) == 0 {
            super::distance_for(art)
        } else {
            provider
                .call("muzzle_distance", &vslice![art.get("model_path"), forward])
                .to()
        };
    }
    let reach = model
        .get("_dressed")
        .to::<VarDictionary>()
        .get("reach")
        .map_or(0.0, |v| v.to::<f64>());
    forward.normalized_or_zero() * distance.max(reach) as f32
        + art.get("muzzle_offset").to::<Vector3>()
}

pub(in crate::gs_weapon) fn shadows(model: &mut Obj) {
    if WORLD.own(model) & 2 != 0 {
        model.call("_apply_shadows", &[]);
        return;
    }
    let Some(node) = model.clone().try_cast::<Node>().ok() else {
        return;
    };
    let cast = i64::from(model.get("cast_shadow").booleanize());
    for mut part in node
        .find_children_ex("*")
        .type_("MeshInstance3D")
        .owned(false)
        .done()
        .iter_shared()
    {
        part.set("cast_shadow", &cast.to_variant());
    }
}
pub(in crate::gs_weapon) fn set(model: &mut Obj, fit: Option<Obj>, world: bool) {
    let hooks = if world { &WORLD } else { &VIEW };
    if !hooks.extends(model) || hooks.own(model) & 1 != 0 {
        model.call("set_fitting", &vslice![fit]);
        return;
    }
    stock_set(model, fit, world)
}

fn stock_set(model: &mut Obj, fit: Option<Obj>, world: bool) {
    if world {
        if super::world(model, 64) {
            super::reset(model, true)
        } else {
            model.call("_reset_slot", &[]);
        }
    }
    let fit = fit.and_then(|fit| super::super::fitting::duplicate(&fit, &fit.get("_fitted").to()));
    model.set("_fitting", &fit.to_variant());
    let (Ok(weapon), Ok(art)) = (
        model.get("_weapon").try_to::<Model>(),
        model.get("_art").try_to::<Obj>(),
    ) else {
        return;
    };
    let hooks = if world {
        WORLD.own(model)
    } else {
        VIEW.own(model)
    };
    if !world && hooks & 2 != 0 {
        model.call("_dress", &[]);
    } else {
        let state = dress(
            Some(weapon),
            fit,
            art.get("model_forward").to(),
            model.get("_dressed").to(),
        );
        if !world {
            for part in state.at("parts").to::<VarArray>().iter_shared() {
                if let Ok(node) = part.try_to::<Gd<Node>>() {
                    crate::gs_weapon::materials::on_top(model, node, true);
                }
            }
        }
        model.set("_dressed", &state.to_variant());
    }
    if world {
        shadows(model);
        return;
    }
    let muzzle = if hooks & 4 != 0 {
        model.call("_measure_muzzle", &vslice![art]).to()
    } else {
        measure(model, &art)
    };
    model.set("_muzzle", &muzzle.to_variant());
    if let Ok(mut sight) = model.get("_sight").try_to::<Model>() {
        sight.queue_free();
        model.set("_sight", &Variant::nil())
    }
    crate::gs_weapon::sight_fit::sight(model, &art, true);
    let f = model.get("_aim_fraction").to::<f64>();
    let eased = f * f * (3.0 - 2.0 * f);
    if hooks & 16 != 0 {
        crate::gs_weapon::sight_fit::aim(model, eased, true);
    } else if let Ok(native) = model
        .get("_view")
        .try_to::<Gd<crate::zee_weapons::view::GSSimZeeView>>()
        && let Ok(view) = model.clone().try_cast::<Model>()
    {
        native.bind().apply(view, eased)
    }
}

#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn zee_shadows(mut model: Obj) {
        shadows(&mut model)
    }
    #[func]
    fn zee_set_fitting(mut model: Obj, fit: Option<Obj>, world: bool) {
        stock_set(&mut model, fit, world)
    }
    #[func]
    fn zee_dress(
        weapon: Option<Model>,
        fit: Option<Obj>,
        forward: Vector3,
        before: VarDictionary,
    ) -> VarDictionary {
        dress(weapon, fit, forward, before)
    }
    #[func]
    fn zee_reach(art: Option<Obj>, fit: Option<Obj>) -> f64 {
        art.zip(fit).map_or(0.0, |(art, fit)| reach(&art, &fit))
    }
}
