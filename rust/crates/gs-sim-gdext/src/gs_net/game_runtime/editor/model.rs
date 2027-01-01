//! Filtered hit selection, snapping and stock editor geometry.
use super::{Obj, bounds, field, flag};
use crate::stock::Stock;
use godot::prelude::*;
static MODEL: Stock = Stock::new(
    "gs_game_map_edit_model.gd",
    &[
        "rows",
        "pick",
        "label_of",
        "area_box",
        "box_label",
        "snapped_pos",
        "snapped_on_ground",
    ],
);
static PROPS: Stock = Stock::new(
    "gs_game_map_edit_props.gd",
    &["placement", "outline", "_item", "_box"],
);
static POINTS: Stock = Stock::new(
    "gs_game_map_edit_points.gd",
    &["placement", "outline", "_points"],
);
static PROVIDER: Stock = Stock::new("gs_game_map_edit_provider.gd", &["placement", "outline"]);
fn text(row: &VarDictionary, key: &str) -> String {
    row.get(key).map_or_else(String::new, |v| v.to_string())
}
fn rows(model: &Obj) -> Array<VarDictionary> {
    let words = model.get("search").to_string().to_lowercase();
    let kind = model.get("kind_filter").to_string();
    let team = model.get("team_filter").to_string();
    let mut out = Array::new();
    for row in model
        .get("_rows")
        .to::<Array<VarDictionary>>()
        .iter_shared()
    {
        let group = text(&row, "kind");
        let side = text(&row, "team");
        if (!kind.is_empty() && group != kind) || (!team.is_empty() && side != team) {
            continue;
        }
        if !words.is_empty() {
            let all = format!("{} {group} {side}", text(&row, "name")).to_lowercase();
            if !words
                .split(' ')
                .filter(|w| !w.is_empty())
                .all(|w| all.contains(w))
            {
                continue;
            }
        }
        out.push(&row);
    }
    out
}
fn row(model: &Obj, id: &GString) -> VarDictionary {
    model
        .get("_by_id")
        .to::<godot::builtin::AnyDictionary>()
        .get(id)
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default()
}
pub(super) fn label(model: &mut Obj, id: &GString) -> GString {
    if MODEL.own(model) & 4 != 0 {
        return model.call("label_of", vslice![*id]).to();
    }
    row(model, id)
        .get("name")
        .map_or_else(|| id.clone(), |v| v.stringify())
}
fn box_of(host: &Obj, prop: &GString) -> Aabb {
    if PROPS.own(host) & 8 != 0 {
        return host.clone().call("_box", vslice![*prop]).to();
    }
    let mut cache = host.get("_boxes");
    if cache.call("has", vslice![*prop]).booleanize() {
        return cache.call("get", vslice![*prop]).to();
    }
    let mut out = Aabb::new(Vector3::new(-0.5, 0., -0.5), Vector3::ONE);
    if let Some(layers) = field(host, "layers")
        && let Some(node) = super::super::props::instantiate(&layers, prop)
    {
        let found = bounds(&node.clone().upcast(), node.get_transform());
        if found.has_surface() {
            out = found;
        }
        node.free();
    }
    cache.call("set", vslice![*prop, out]);
    out
}
fn prop(host: &Obj, id: &GString) -> VarDictionary {
    if PROPS.own(host) & 4 != 0 {
        return host.clone().call("_item", vslice![*id]).to();
    }
    let Some(layer) = field(host, "layers").and_then(|layers| field(&layers, "layer")) else {
        return VarDictionary::new();
    };
    layer
        .get("_items")
        .to::<VarDictionary>()
        .get("props")
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .and_then(|rows| rows.get(id))
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default()
}
fn placement(provider: &mut Obj, id: &GString) -> VarDictionary {
    if PROVIDER.own(provider) & 1 != 0 {
        return provider.call("placement", vslice![*id]).to();
    }
    stock_placement(provider, id)
}
fn stock_placement(provider: &mut Obj, id: &GString) -> VarDictionary {
    if PROPS.extends(provider) && PROPS.own(provider) & 1 == 0 {
        let item = prop(provider, id);
        if item.is_empty() {
            return VarDictionary::new();
        }
        let box_ = box_of(provider, &item.at("prop").to());
        let vec = |key| super::super::props::vec(&item, key);
        return vdict! {"pos"=>vec("pos"),"yaw"=>vec("rot").y,"size"=>(box_.size*vec("scale")).abs(),"turns"=>true,"resizes"=>true};
    }
    if POINTS.extends(provider) && POINTS.own(provider) & 1 == 0 {
        let Some(editor) = field(provider, "editor") else {
            return VarDictionary::new();
        };
        let profile = provider.get("profile").to_string();
        if profile != editor.get("profile_kind").to_string() {
            return VarDictionary::new();
        }
        let points = if POINTS.own(provider) & 4 == 0 {
            editor.get("points")
        } else {
            provider.call("_points", &[])
        };
        let Some(item) = points
            .to::<godot::builtin::AnyDictionary>()
            .get(id)
            .and_then(|v| v.try_to::<VarDictionary>().ok())
        else {
            return VarDictionary::new();
        };
        let zone = profile == "map_zone";
        let size = if !zone {
            Vector3::ZERO
        } else if item.contains_key("size") {
            super::super::props::vec(&item, "size")
        } else {
            editor.get("place_size").to()
        };
        let yaw = item
            .get("yaw")
            .and_then(|v| v.try_to_relaxed::<f64>().ok())
            .unwrap_or_default()
            .to_degrees();
        return vdict! {"pos"=>super::super::props::vec(&item,"pos"),"yaw"=>yaw,"size"=>size,"turns"=>true,"resizes"=>zone};
    }
    VarDictionary::new()
}
fn outline(provider: &mut Obj, id: &GString, spot: &VarDictionary) -> Aabb {
    if !PROVIDER.extends(provider) || PROVIDER.own(provider) & 2 != 0 {
        return provider.call("outline", vslice![*id]).to();
    }
    stock_outline(provider, id, spot)
}
fn stock_outline(provider: &mut Obj, id: &GString, spot: &VarDictionary) -> Aabb {
    if PROPS.extends(provider) && PROPS.own(provider) & 2 == 0 {
        let item = prop(provider, id);
        if item.is_empty() {
            return Aabb::new(Vector3::new(-0.5, 0., -0.5), Vector3::ONE);
        }
        let box_ = box_of(provider, &item.at("prop").to());
        let scale = super::super::props::vec(&item, "scale").abs();
        return Aabb::new(box_.position * scale, box_.size * scale);
    }
    if POINTS.extends(provider) && POINTS.own(provider) & 2 == 0 {
        if provider.get("profile").to_string() == "weapon_spawn" {
            return Aabb::new(Vector3::new(-0.45, 0., -0.3), Vector3::new(0.9, 0.8, 0.6));
        }
    }
    let mut size = spot
        .get("size")
        .and_then(|v| v.try_to::<Vector3>().ok())
        .unwrap_or_default();
    if size == Vector3::ZERO {
        size = Vector3::new(0.8, 1.8, 0.8);
    }
    Aabb::new(Vector3::new(-size.x * 0.5, 0., -size.z * 0.5), size)
}
pub(super) fn shape(model: &Obj, id: &GString) -> VarDictionary {
    let Some(mut provider) = field(model, "active") else {
        return VarDictionary::new();
    };
    let spot = placement(&mut provider, id);
    if spot.is_empty() {
        return spot;
    }
    let box_ = outline(&mut provider, id, &spot);
    vdict! {"pos"=>&spot.at("pos"),"yaw"=>&spot.get("yaw").unwrap_or(0.0.to_variant()),"box"=>box_,"primary"=>false,"turns"=>spot.get("turns").is_some_and(|v|v.booleanize()),"resizes"=>spot.get("resizes").is_some_and(|v|v.booleanize()),"size"=>&spot.get("size").unwrap_or(Vector3::ZERO.to_variant())}
}
fn pick(model: &mut Obj, from: Vector3, dir: Vector3, after: &GString) -> GString {
    let Some(mut provider) = field(model, "active") else {
        return GString::new();
    };
    let choices = if MODEL.own(model) & 1 != 0 {
        model.call("rows", &[]).to()
    } else {
        rows(model)
    };
    let mut hits = Vec::new();
    for row in choices.iter_shared() {
        let id = row.at("id").stringify();
        let spot = placement(&mut provider, &id);
        if spot.is_empty() {
            continue;
        }
        let box_ = outline(&mut provider, &id, &spot);
        let yaw = spot
            .get("yaw")
            .and_then(|v| v.try_to_relaxed::<f64>().ok())
            .unwrap_or_default();
        let turn = Basis::from_axis_angle(Vector3::UP, -(yaw as f32).to_radians());
        let at = turn * (from - spot.at("pos").to::<Vector3>());
        let far = if box_.contains_point(at) {
            100000. + box_.size.length()
        } else if let Some(hit) = box_.intersect_ray(at, turn * dir) {
            at.distance_to(hit)
        } else {
            continue;
        };
        hits.push((far, id));
    }
    hits.sort_by(|a, b| a.0.total_cmp(&b.0));
    if hits.is_empty() {
        return GString::new();
    }
    let next = hits
        .iter()
        .position(|(_, id)| id == after)
        .map_or(0, |n| (n + 1) % hits.len());
    hits[next].1.clone()
}
pub(super) fn under(model: &mut Obj, from: Vector3, dir: Vector3) -> GString {
    if MODEL.own(model) & 2 != 0 {
        return model.call("pick", vslice![from, dir]).to();
    }
    pick(model, from, dir, &GString::new())
}
fn snap(model: &Obj, at: Vector3) -> Vector3 {
    let grid = crate::game_frame::num(model, "grid") as f32;
    if !flag(model, "snap_on") || grid <= 0. {
        return at;
    }
    let round = |n: f32| ((n / grid) + 0.5).floor() * grid;
    Vector3::new(round(at.x), round(at.y), round(at.z))
}
pub(super) fn ground(model: &mut Obj, at: Vector3) -> Vector3 {
    if MODEL.own(model) & 64 != 0 {
        return model.call("snapped_on_ground", vslice![at]).to();
    }
    let p = if MODEL.own(model) & 32 != 0 {
        model.call("snapped_pos", vslice![at]).to()
    } else {
        snap(model, at)
    };
    if flag(model, "flat") {
        p
    } else {
        Vector3::new(p.x, at.y, p.z)
    }
}
pub(super) fn area(model: &mut Obj, a: Vector3, b: Vector3) -> Aabb {
    if MODEL.own(model) & 8 != 0 {
        return model.call("area_box", vslice![a, b]).to();
    }
    let a = ground(model, a);
    let b = ground(model, b);
    let low = a.coord_min(b);
    let high = a.coord_max(b);
    let tall = field(model, "active")
        .filter(|active| active.has_method("area_height"))
        .map_or(3., |mut active| {
            active
                .call("area_height", vslice![model.get("brush")])
                .to::<f64>() as f32
        });
    Aabb::new(
        Vector3::new((low.x + high.x) * 0.5, low.y, (low.z + high.z) * 0.5),
        (high - low).coord_max(Vector3::new(0.5, tall, 0.5)),
    )
}
pub(super) fn area_label(model: &mut Obj, b: Aabb) -> GString {
    if MODEL.own(model) & 16 != 0 {
        return model.call("box_label", vslice![b]).to();
    }
    GString::from(&format!(
        "{} {:.1} x {:.1} m",
        model.get("brush"),
        b.size.x,
        b.size.z
    ))
}

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimMapEditProvider {}
#[godot_api]
impl GSSimMapEditProvider {
    #[func(gd_self)]
    fn placement(this: Gd<Self>, object_id: GString) -> VarDictionary {
        stock_placement(&mut this.upcast(), &object_id)
    }
    #[func(gd_self)]
    fn outline(this: Gd<Self>, object_id: GString) -> Aabb {
        let mut host = this.upcast::<Object>();
        let spot = placement(&mut host, &object_id);
        stock_outline(&mut host, &object_id, &spot)
    }
    #[func(gd_self)]
    fn _box(this: Gd<Self>, prop: GString) -> Aabb {
        let _entered = crate::stock::entered(&this, "_box");
        box_of(&this.upcast(), &prop)
    }
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimMapEditModel {}
#[godot_api]
impl GSSimMapEditModel {
    #[func(gd_self)]
    fn rows(this: Gd<Self>) -> Array<VarDictionary> {
        rows(&this.upcast())
    }
    #[func(gd_self)]
    fn row(this: Gd<Self>, object_id: GString) -> VarDictionary {
        row(&this.upcast(), &object_id)
    }
    #[func(gd_self)]
    fn pick(
        this: Gd<Self>,
        from: Vector3,
        dir: Vector3,
        #[opt(default=&GString::new())] after: GString,
    ) -> GString {
        pick(&mut this.upcast(), from, dir, &after)
    }
    #[func(gd_self)]
    fn label_of(this: Gd<Self>, object_id: GString) -> GString {
        row(&this.upcast(), &object_id)
            .get("name")
            .map_or(object_id, |v| v.stringify())
    }
    #[func(gd_self)]
    fn snapped_pos(this: Gd<Self>, at: Vector3) -> Vector3 {
        snap(&this.upcast(), at)
    }
    #[func(gd_self)]
    fn snapped_on_ground(this: Gd<Self>, at: Vector3) -> Vector3 {
        let _entered = crate::stock::entered(&this, "snapped_on_ground");
        ground(&mut this.upcast(), at)
    }
    #[func(gd_self)]
    fn area_box(this: Gd<Self>, a: Vector3, b: Vector3) -> Aabb {
        let _entered = crate::stock::entered(&this, "area_box");
        area(&mut this.upcast(), a, b)
    }
    #[func(gd_self)]
    fn box_label(this: Gd<Self>, box_: Aabb) -> GString {
        let _entered = crate::stock::entered(&this, "box_label");
        area_label(&mut this.upcast(), box_)
    }
}
