//! One editor frame: aim, update the live preview, then upload both outline layers.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::outlines;
use crate::{
    game_frame::{num, obj},
    stock::Stock,
};
use godot::{
    builtin::AnyArray,
    classes::{INode, Node, PhysicsRayQueryParameters3D, World3D},
    prelude::*,
};
type Obj = Gd<Object>;
static TOOL: Stock = Stock::new(
    "gs_timer_zone_tool.gd",
    &["update", "preview_zone", "snap", "selected", "zones"],
);
static EDITOR: Stock = Stock::new("gs_timer_zone_editor.gd", &["camera_view", "zones"]);
static OUTLINES: Stock = Stock::new("gs_timer_zone_outlines.gd", &["redraw"]);
fn camera(editor: &Gd<Node>, mut view: VarDictionary) {
    let Some(camera) = editor.get_viewport().and_then(|v| v.get_camera_3d()) else {
        view.set("world", &Variant::nil());
        return;
    };
    view.set("origin", camera.get_global_position());
    view.set("direction", -camera.get_global_basis().col_c());
    view.set("yaw", camera.get_global_rotation().y.to_degrees());
    view.set("world", &camera.get_world_3d().to_variant());
}
fn snap(tool: &Obj, at: Vector3) -> Vector3 {
    let step = num(tool, "unit_metres") * num(tool, "snap_units");
    if step <= 0. {
        return at;
    }
    let snap = |v: f32| ((v as f64 / step + 0.5).floor() * step) as f32;
    Vector3::new(snap(at.x), at.y, snap(at.z))
}
fn update(tool: &mut Obj) {
    tool.set("aim_ok", &false.to_variant());
    let view_fn = tool.get("view_fn").to::<Callable>();
    if !view_fn.is_valid() {
        return;
    }
    let view = tool.get("_view").to::<VarDictionary>();
    if view_fn.method_name().is_some_and(|n| n == "camera_view")
        && let Some(owner) = view_fn
            .object()
            .filter(|o| EDITOR.extends(o) && EDITOR.own(o) & 1 == 0)
        && let Ok(editor) = owner.try_cast::<Node>()
    {
        camera(&editor, view.clone());
    } else {
        view_fn.callv(&varray![&view]);
    }
    let Some(world) = view
        .get("world")
        .and_then(|v| v.try_to::<Gd<World3D>>().ok())
    else {
        return;
    };
    let Some(mut space) = world.get_direct_space_state() else {
        return;
    };
    let mut query = tool
        .get("_query")
        .try_to::<Gd<PhysicsRayQueryParameters3D>>()
        .unwrap_or_else(|_| {
            let mut query = PhysicsRayQueryParameters3D::new_gd();
            query.set_collide_with_areas(false);
            tool.set("_query", &query.to_variant());
            query
        });
    let origin = view.at("origin").to::<Vector3>();
    let target = origin
        + view.at("direction").to::<Vector3>()
            * (num(tool, "reach_units") * num(tool, "unit_metres")) as f32;
    query.set_from(origin);
    query.set_to(target);
    query.set_collision_mask(view.get("mask").map_or(u32::MAX, |v| v.to::<i64>() as u32));
    if let Some(exclude) = view.get("exclude") {
        query.set_exclude(&exclude.to::<Array<Rid>>());
    }
    let Some(point) = space.intersect_ray(&query).get("position") else {
        return;
    };
    let at = if TOOL.own(tool) & 4 != 0 {
        tool.call("snap", &[point])
    } else {
        snap(tool, point.to()).to_variant()
    };
    tool.set("aim", &at);
    tool.set("aim_ok", &true.to_variant());
}
fn zones(tool: &mut Obj) -> AnyArray {
    let get = tool.get("zones_fn").to::<Callable>();
    let set = if TOOL.own(tool) & 16 != 0 {
        tool.call("zones", &[]).try_to::<Obj>().ok()
    } else if get.method_name().is_some_and(|m| m == "zones")
        && let Some(owner) = get
            .object()
            .filter(|o| EDITOR.extends(o) && EDITOR.own(o) & 2 == 0)
    {
        if let Some(manager) = obj(&owner, "manager") {
            obj(&manager, "zones")
        } else {
            obj(&owner, "_remote")
        }
    } else if get.is_valid() {
        get.callv(&VarArray::new()).try_to::<Obj>().ok()
    } else {
        None
    };
    set.map_or_else(crate::any_dict::no_array, |set| set.get("zones").to())
}
fn number(tool: &mut Obj, kind: i64, track: i64) -> f64 {
    let value = num(tool, "number");
    if value > 0. {
        return value;
    }
    match kind {
        6 => 5.5,
        11 => 150.,
        13 => 0.5,
        12 | 17 | 19 | 20 => {
            let target = if kind == 20 { 19 } else { kind };
            let mut highest = 0;
            for item in zones(tool).iter_shared() {
                let Ok(zone) = item.try_to::<Obj>() else {
                    continue;
                };
                if zone.get("track").to::<i64>() == track && zone.get("kind").to::<i64>() == target
                {
                    highest = highest.max(num(&zone, "number") as i64);
                }
            }
            if kind == 20 {
                highest.max(1) as f64
            } else {
                highest as f64 + 1.
            }
        }
        _ => 0.,
    }
}
fn radius(at: Vector3, from: Vector3, unit: f32) -> f32 {
    Vector2::new(at.x - from.x, at.z - from.z)
        .length()
        .max(8. * unit)
}
fn draw(tool: &mut Obj, first: Vector3, at: Vector3, unit: f32) -> Option<Obj> {
    let mut zone = obj(tool, "_preview")?;
    let kind = tool.get("kind").to::<i64>();
    let track = tool.get("track").to::<i64>();
    let shape = tool.get("shape").to::<i64>();
    zone.set("id", &0.to_variant());
    zone.set("kind", &kind.to_variant());
    zone.set("track", &track.to_variant());
    zone.set("shape", &shape.to_variant());
    zone.set("destination", &Vector3::ZERO.to_variant());
    zone.set("destination_yaw", &0.0.to_variant());
    zone.set(
        "direction",
        &(if kind == 14 {
            Vector3::UP * 10.
        } else {
            Vector3::ZERO
        })
        .to_variant(),
    );
    zone.set("comment", &GString::new().to_variant());
    zone.set("payload", &VarDictionary::new().to_variant());
    if shape == 1 {
        zone.set("from", &first.to_variant());
        zone.set("number", &radius(at, first, unit).to_variant());
    } else {
        let lo = first.coord_min(at);
        let mut hi = first.coord_max(at);
        hi.y = lo.y + num(tool, "height_units") as f32 * unit;
        zone.set("number", &number(tool, kind, track).to_variant());
        zone.set("from", &lo.to_variant());
        zone.set("to", &hi.to_variant());
    }
    Some(zone)
}
fn selected(tool: &mut Obj) -> Option<Obj> {
    if TOOL.own(tool) & 8 != 0 {
        return tool.call("selected", &[]).try_to().ok();
    }
    let id = tool.get("selected_id").to::<i64>();
    if id <= 0 {
        return None;
    }
    zones(tool)
        .iter_shared()
        .filter_map(|v| v.try_to::<Obj>().ok())
        .find(|z| z.get("id").to::<i64>() == id)
}
fn preview(tool: &mut Obj) -> Option<Obj> {
    let mode = tool.get("mode").to::<i64>();
    if mode == 0 || !tool.get("aim_ok").booleanize() {
        return None;
    }
    let first = tool.get("_first").to::<Vector3>();
    let at = tool.get("aim").to::<Vector3>();
    let unit = num(tool, "unit_metres") as f32;
    if mode == 1 {
        return draw(tool, first, at, unit);
    }
    let zone = selected(tool)?;
    let mut copy = obj(tool, "_preview")?;
    for key in [
        "id",
        "kind",
        "track",
        "shape",
        "from",
        "to",
        "number",
        "destination",
        "destination_yaw",
        "direction",
        "comment",
    ] {
        copy.set(key, &zone.get(key));
    }
    copy.set(
        "payload",
        &zone
            .get("payload")
            .to::<VarDictionary>()
            .duplicate_deep()
            .to_variant(),
    );
    let lift = num(tool, "_lift") as f32 * unit;
    let kind = zone.get("kind").to::<i64>();
    let sphere = zone.get("shape").to::<i64>() == 1;
    let from = zone.get("from").to::<Vector3>();
    let to = zone.get("to").to::<Vector3>();
    if mode == 2 {
        let dest = at + Vector3::UP * lift;
        if kind == 8 {
            copy.set("destination", &dest.to_variant());
        } else {
            let bottom = if sphere {
                from - Vector3::UP * num(&zone, "number") as f32
            } else {
                Vector3::new((from.x + to.x) * 0.5, from.y, (from.z + to.z) * 0.5)
            };
            let by = dest - bottom;
            copy.set("from", &(from + by).to_variant());
            copy.set("to", &(to + by).to_variant());
            let door = zone.get("destination").to::<Vector3>();
            if door != Vector3::ZERO && kind != 7 {
                copy.set("destination", &(door + by).to_variant());
            }
        }
    } else if sphere {
        copy.set("number", &radius(at, from, unit).to_variant());
    } else {
        let mut low = first.coord_min(at);
        let mut high = first.coord_max(at);
        low.y = from.y;
        high.y = (to.y + lift).max(from.y + unit);
        copy.set("from", &low.to_variant());
        copy.set("to", &high.to_variant());
    }
    Some(copy)
}
fn frame(editor: &mut Obj) {
    let Some(mut tool) = obj(editor, "tool") else {
        return;
    };
    let hooks = TOOL.own(&tool);
    if hooks & 1 != 0 {
        tool.call("update", &[]);
    } else {
        update(&mut tool);
    }
    let hit = tool.get("aim_ok").booleanize();
    let at = if hit {
        tool.get("aim").to::<Vector3>()
    } else {
        Vector3::INF
    };
    let dirty = editor.get("_dirty").booleanize();
    if !dirty && at == editor.get("_last_aim").to::<Vector3>() {
        return;
    }
    editor.set("_dirty", &false.to_variant());
    editor.set("_last_aim", &at.to_variant());
    let Some(mut view) = obj(editor, "outlines").filter(|v| {
        v.clone()
            .try_cast::<Node>()
            .is_ok_and(|n| n.is_inside_tree())
    }) else {
        return;
    };
    let shape = if hooks & 2 != 0 {
        tool.call("preview_zone", &[])
    } else {
        preview(&mut tool).to_variant()
    };
    view.set("preview", &shape);
    let half = Vector3::ONE * 4. * num(&tool, "unit_metres") as f32;
    let marker = if hit {
        Aabb::new(at - half, half * 2.)
    } else {
        Aabb::default()
    };
    view.set("marker", &marker.to_variant());
    if OUTLINES.own(&view) != 0 {
        view.call("redraw", &[]);
    } else {
        outlines::redraw(&view);
    }
    if dirty && let Some(mut menu) = obj(editor, "menu") {
        menu.call("refresh", &[]);
    }
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimTimerZoneEditor {
    base: Base<Node>,
}
#[godot_api]
impl INode for GSSimTimerZoneEditor {
    fn process(&mut self, _delta: f64) {
        let mut editor = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        frame(&mut editor);
    }
}
#[godot_api]
impl GSSimTimerZoneEditor {
    #[func(gd_self)]
    fn camera_view(this: Gd<Self>, view: VarDictionary) {
        camera(&this.upcast(), view);
    }
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimTimerZoneTool {}
#[godot_api]
impl GSSimTimerZoneTool {
    #[func(gd_self)]
    fn update(this: Gd<Self>) {
        update(&mut this.upcast());
    }
    #[func(gd_self)]
    fn snap(this: Gd<Self>, at: Vector3) -> Vector3 {
        snap(&this.upcast(), at)
    }
    #[func(gd_self)]
    fn preview_zone(this: Gd<Self>) -> Option<Obj> {
        preview(&mut this.upcast())
    }
}
