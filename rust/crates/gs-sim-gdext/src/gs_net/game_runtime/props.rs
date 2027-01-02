//! Budgeted builds of map layer cells. An in-flight edit may cancel a queued prop.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use crate::stock::Stock;
use godot::classes::{
    ConcavePolygonShape3D, ConvexPolygonShape3D, INode3D, MeshInstance3D, Node, Node3D,
    PackedScene, ResourceLoader, Shape3D, StaticBody3D, Time,
};
use godot::prelude::*;
type Obj = Gd<Object>;
static PROPS: Stock = Stock::new(
    "gs_game_map_layer_props.gd",
    &[
        "build_step",
        "_key_of",
        "_place",
        "_draw_cell",
        "_draw_dirty",
        "_collide",
        "_shapes_of",
        "_meshes_of",
        "_gather",
    ],
);
static LAYER: Stock = Stock::new("gs_game_map_layer.gd", &["table"]);
static CATALOGUE: Stock = Stock::new("gs_game_prop_catalogue.gd", &["instance", "scene"]);
fn table(host: &Obj, key: &str) -> VarDictionary {
    host.get(key).try_to().unwrap_or_default()
}
fn field(host: &Obj, key: &str) -> Option<Obj> {
    host.get(key).try_to().ok()
}
fn flag(host: &Obj, key: &str) -> bool {
    host.get(key).booleanize()
}
fn number(host: &Obj, key: &str) -> i64 {
    host.get(key).try_to().unwrap_or_default()
}
pub(super) fn vec(item: &VarDictionary, key: &str) -> Vector3 {
    let Some(values) = item.get(key).and_then(|v| v.try_to::<VarArray>().ok()) else {
        return Vector3::ZERO;
    };
    if values.len() != 3 {
        return Vector3::ZERO;
    }
    let n = |i| values.at(i).try_to_relaxed::<f64>().unwrap_or_default() as f32;
    Vector3::new(n(0), n(1), n(2))
}
fn pose(item: &VarDictionary) -> Transform3D {
    let turn = vec(item, "rot") * (std::f32::consts::PI / 180.);
    Transform3D::new(
        Basis::from_euler(godot::builtin::EulerOrder::YXZ, turn),
        vec(item, "pos"),
    )
}
fn key(host: &Obj, item: &VarDictionary) -> Vector3i {
    let p = (vec(item, "pos") / crate::game_frame::num(host, "cell") as f32).floor();
    Vector3i::new(p.x as i32, p.y as i32, p.z as i32)
}
fn cell(host: &Obj, item: &VarDictionary) -> Vector3i {
    if PROPS.own(host) & 2 != 0 {
        return host.clone().call("_key_of", vslice![*item]).to();
    }
    key(host, item)
}
fn items(host: &Obj) -> VarDictionary {
    let Some(mut layer) = field(host, "_layer") else {
        return VarDictionary::new();
    };
    if !LAYER.extends(&layer) || LAYER.own(&layer) != 0 {
        return layer.call("table", vslice!["props"]).to();
    }
    table(&layer, "_items")
        .get("props")
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default()
}
pub(super) fn instantiate(host: &Obj, prop: &GString) -> Option<Gd<Node3D>> {
    let mut catalogue = field(host, "catalogue")?;
    if !CATALOGUE.extends(&catalogue) || CATALOGUE.own(&catalogue) & 1 != 0 {
        return catalogue.call("instance", vslice![*prop]).try_to().ok();
    }
    let meta = table(&catalogue, "_props").get(prop)?.to::<VarDictionary>();
    let packed = if CATALOGUE.own(&catalogue) & 2 != 0 {
        catalogue
            .call("scene", vslice![*prop])
            .try_to::<Gd<PackedScene>>()
            .ok()?
    } else {
        let mut scenes = table(&catalogue, "_scenes");
        if !scenes.contains_key(prop) {
            let path = meta.at("path").to::<GString>();
            let mut loader = ResourceLoader::singleton();
            let scene = if !path.is_empty() && loader.exists(&path) {
                loader.load(&path)
            } else {
                None
            };
            scenes.set(prop, &scene.to_variant());
        }
        scenes.get(prop)?.try_to::<Gd<PackedScene>>().ok()?
    };
    let mut model = match packed.instantiate()?.try_cast::<Node3D>() {
        Ok(node) => node,
        Err(node) => {
            node.free();
            return None;
        }
    };
    let scale = model.get_scale() * meta.at("scale").try_to_relaxed::<f64>().unwrap_or(1.) as f32;
    model.set_scale(scale);
    Some(model)
}
fn gather(node: Gd<Node>, at: Transform3D, exact: bool, out: &mut Array<PackedVector3Array>) {
    if let Ok(mi) = node.clone().try_cast::<MeshInstance3D>()
        && let Some(mesh) = mi.get_mesh()
    {
        let points = if exact {
            mesh.get_faces()
        } else {
            mesh.create_convex_shape_ex()
                .clean(true)
                .simplify(false)
                .done()
                .map_or_else(PackedVector3Array::new, |hull| hull.get_points())
        };
        if !points.is_empty() {
            out.push(
                &points
                    .as_slice()
                    .iter()
                    .map(|v| at * *v)
                    .collect::<PackedVector3Array>(),
            );
        }
    }
    for child in node.get_children().iter_shared() {
        let next = child
            .clone()
            .try_cast::<Node3D>()
            .map_or(at, |node| at * node.get_transform());
        gather(child, next, exact, out);
    }
}
fn meshes(host: &mut Obj, prop: &GString) -> Array<PackedVector3Array> {
    if PROPS.own(host) & 128 != 0 {
        return host.call("_meshes_of", vslice![*prop]).to();
    }
    let mut cache = table(host, "_meshes");
    if let Some(found) = cache.get(prop) {
        return found.to();
    }
    let mut out = Array::new();
    if let Some(root) = instantiate(host, prop) {
        if PROPS.own(host) & 256 != 0 {
            host.call("_gather", vslice![root, root.get_transform(), out]);
        } else {
            gather(
                root.clone().upcast(),
                root.get_transform(),
                flag(host, "exact"),
                &mut out,
            );
        }
        root.free();
    } else {
        host.call("_say_missing", vslice![*prop]);
    }
    cache.set(prop, &out);
    out
}
fn directions() -> Vec<Vector3> {
    let mut dirs = vec![
        Vector3::RIGHT,
        Vector3::LEFT,
        Vector3::UP,
        Vector3::DOWN,
        Vector3::BACK,
        Vector3::FORWARD,
    ];
    for x in -1i32..=1 {
        for y in -1i32..=1 {
            for z in -1i32..=1 {
                if x.abs() + y.abs() + z.abs() > 1 {
                    dirs.push(Vector3::new(x as f32, y as f32, z as f32).normalized());
                }
            }
        }
    }
    dirs
}
fn fewer(points: PackedVector3Array, tolerance: f32) -> PackedVector3Array {
    let dirs = directions();
    let mut far = Vec::with_capacity(dirs.len());
    let mut have = vec![f32::NEG_INFINITY; dirs.len()];
    for &dir in &dirs {
        let mut best = points[0];
        for &point in points.as_slice() {
            if point.dot(dir) > best.dot(dir) {
                best = point;
            }
        }
        far.push(best);
    }
    let mut kept = PackedVector3Array::new();
    let mut next = Some(0);
    while let Some(index) = next.take() {
        let corner = far[index];
        kept.push(corner);
        let mut worst = tolerance;
        for (i, &dir) in dirs.iter().enumerate() {
            have[i] = have[i].max(corner.dot(dir));
            let short = if i < 6 {
                f32::INFINITY
            } else {
                far[i].dot(dir) - have[i]
            };
            if short > worst && !kept.as_slice().contains(&far[i]) {
                next = Some(i);
                worst = short;
            }
        }
    }
    kept
}
fn shapes(host: &mut Obj, prop: &GString, size: Vector3) -> Array<Gd<Shape3D>> {
    if PROPS.own(host) & 64 != 0 {
        return host.call("_shapes_of", vslice![*prop, size]).to();
    }
    let mut all = table(host, "_shapes");
    let mut by_size = all
        .get(prop)
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .unwrap_or_default();
    if let Some(known) = by_size.get(size) {
        return known.to();
    }
    let mut made = Array::new();
    let tolerance = crate::game_frame::num(host, "hull_tolerance") as f32;
    for mesh in meshes(host, prop).iter_shared() {
        let points = mesh
            .as_slice()
            .iter()
            .map(|p| *p * size)
            .collect::<PackedVector3Array>();
        if points.is_empty() {
            continue;
        }
        if flag(host, "exact") {
            let mut faces = ConcavePolygonShape3D::new_gd();
            faces.set_backface_collision_enabled(size.x * size.y * size.z < 0.);
            faces.set_faces(&points);
            made.push(&faces.upcast::<Shape3D>());
        } else {
            let mut hull = ConvexPolygonShape3D::new_gd();
            let points = if tolerance > 0. {
                fewer(points, tolerance)
            } else {
                points
            };
            hull.set_points(&points);
            made.push(&hull.upcast::<Shape3D>());
        }
    }
    by_size.set(size, &made);
    all.set(prop, &by_size);
    made
}

fn collide(host: &mut Obj, key: Vector3i, id: &GString, item: &VarDictionary) {
    let shapes = shapes(host, &item.at("prop").to(), vec(item, "scale"));
    if shapes.is_empty() {
        return;
    }
    let mut row = table(host, "_cells").at(key).to::<VarDictionary>();
    let mut body = if let Ok(body) = row.at("body").try_to::<Gd<StaticBody3D>>() {
        body
    } else {
        let mut body = StaticBody3D::new_alloc();
        body.set_meta("cell", &key.to_variant());
        body.set_collision_layer(number(host, "collision_layer") as u32);
        body.set_collision_mask(0);
        row.set("body", &body);
        body
    };
    let owner = body.create_shape_owner(&*host);
    body.shape_owner_set_transform(owner, pose(item));
    for shape in shapes.iter_shared() {
        body.shape_owner_add_shape(owner, &shape);
    }
    row.at("owners").to::<VarDictionary>().set(owner as i64, id);
    table(host, "_owners").set(id, owner as i64);
}
fn place(host: &mut Obj, id: &GString, item: &VarDictionary) {
    let key = cell(host, item);
    let mut cells = table(host, "_cells");
    if !cells.contains_key(key) {
        cells.set(key,&vdict!{"ids"=>&VarDictionary::new(),"owners"=>&VarDictionary::new(),"view"=>&Variant::nil(),"body"=>&Variant::nil()});
    }
    cells
        .at(key)
        .to::<VarDictionary>()
        .at("ids")
        .to::<VarDictionary>()
        .set(id, true);
    table(host, "_cell_of").set(id, key);
    table(host, "_dirty").set(key, true);
    if flag(host, "collisions")
        && item.get("collide").is_none_or(|v| v.booleanize())
        && !table(host, "_carried").contains_key(id)
    {
        if PROPS.own(host) & 32 != 0 {
            host.call("_collide", vslice![key, *id, *item]);
        } else {
            collide(host, key, id, item);
        }
    }
}
fn draw(host: &mut Obj, key: Vector3i) {
    let mut cells = table(host, "_cells");
    let Some(mut row) = cells
        .get(key)
        .and_then(|v| v.try_to::<VarDictionary>().ok())
    else {
        return;
    };
    if let Ok(old) = row.at("view").try_to::<Gd<Node3D>>() {
        old.free();
        row.set("view", &Variant::nil());
    }
    let ids = row.at("ids").to::<VarDictionary>();
    let body = row.at("body").try_to::<Gd<StaticBody3D>>().ok();
    if ids.is_empty() {
        if let Some(body) = body {
            body.free();
        }
        cells.remove(key);
        return;
    }
    let mut node = host.clone().cast::<Node3D>();
    if let Some(body) = body
        && !body.is_inside_tree()
    {
        node.add_child(&body);
    }
    if !flag(host, "visuals") {
        return;
    }
    let mut view = Node3D::new_alloc();
    let items = items(host);
    let carried = table(host, "_carried");
    for (id, _) in ids.iter_shared() {
        if carried.contains_key(&id) {
            continue;
        }
        let Some(item) = items
            .get(&id)
            .and_then(|v| v.try_to::<VarDictionary>().ok())
        else {
            continue;
        };
        let prop = item.at("prop").to::<GString>();
        let Some(mut model) = instantiate(host, &prop) else {
            host.call("_say_missing", vslice![prop]);
            continue;
        };
        let mut transform = pose(&item);
        transform.basis = transform.basis * Basis::from_scale(vec(&item, "scale"));
        let transform_now = transform * model.get_transform();
        model.set_transform(transform_now);
        view.add_child(&model);
    }
    if let Some(mut script) = field(host, "_batcher")
        && let Ok(mut batcher) = script.call("new", &[]).try_to::<Obj>()
    {
        let cell = host.get("cell");
        batcher.set("cell", &cell);
        batcher.set("instance_cell", &cell);
        static BATCH: Stock = Stock::new("gs_map_prop_batch.gd", &["batch"]);
        if BATCH.extends(&batcher) && BATCH.own(&batcher) == 0 {
            crate::map_prop_batch::GSSimMapPropBatch {}.batch(batcher, view.clone());
        } else {
            batcher.call("batch", vslice![view]);
        }
    }
    row.set("view", &view);
    node.add_child(&view);
}
fn draw_cell(host: &mut Obj, key: Vector3i) {
    if PROPS.own(host) & 8 != 0 {
        host.call("_draw_cell", vslice![key]);
    } else {
        draw(host, key);
    }
}
fn dirty(host: &mut Obj) {
    host.set("_queued", &false.to_variant());
    let mut dirty = table(host, "_dirty");
    let n = dirty.len();
    for key in dirty.keys_array().iter_shared() {
        draw_cell(host, key.to());
    }
    dirty.clear();
    if n > 0 {
        host.emit_signal("rebuilt", vslice![n as i64]);
    }
}
fn build(host: &mut Obj, budget: f64) -> bool {
    let mut order = host.get("_order").to::<PackedStringArray>();
    let mut next = number(host, "_next") as usize;
    let mut built = number(host, "_built");
    let mut waiting = table(host, "_waiting");
    let until = Time::singleton().get_ticks_usec() + (budget.max(0.) * 1000.) as u64;
    while next < order.len() {
        let id = &order[next];
        next += 1;
        if waiting.remove(id).is_none() {
            continue;
        }
        let rows = items(host);
        let Some(item) = rows.get(id).and_then(|v| v.try_to::<VarDictionary>().ok()) else {
            continue;
        };
        let key = cell(host, &item);
        if PROPS.own(host) & 4 != 0 {
            host.call("_place", vslice![*id, item]);
        } else {
            place(host, id, &item);
        }
        let adjacent = order
            .as_slice()
            .get(next)
            .and_then(|next| rows.get(next))
            .and_then(|v| v.try_to::<VarDictionary>().ok());
        if adjacent.is_none_or(|item| cell(host, &item) != key) {
            draw_cell(host, key);
            table(host, "_dirty").remove(key);
            built += 1;
        }
        if budget > 0. && Time::singleton().get_ticks_usec() >= until {
            break;
        }
    }
    if next < order.len() {
        host.set("_next", &(next as i64).to_variant());
        host.set("_built", &built.to_variant());
        return false;
    }
    order.clear();
    waiting.clear();
    host.set("_order", &order.to_variant());
    host.set("_next", &0.to_variant());
    host.set("_built", &0.to_variant());
    host.clone().cast::<Node3D>().set_process(false);
    if PROPS.own(host) & 16 != 0 {
        host.call("_draw_dirty", &[]);
    } else {
        dirty(host);
    }
    if built > 0 {
        host.emit_signal("rebuilt", vslice![built]);
    }
    true
}
#[derive(GodotClass)]
#[class(base=Node3D,init)]
pub struct GSSimGameMapProps {
    base: Base<Node3D>,
}
#[godot_api]
impl INode3D for GSSimGameMapProps {
    fn process(&mut self, _delta: f64) {
        let mut host = self.to_gd().upcast::<Object>();
        let budget = crate::game_frame::num(&host, "frame_ms");
        if PROPS.own(&host) & 1 != 0 {
            host.call("build_step", vslice![budget]);
        } else {
            build(&mut host, budget);
        }
    }
}
#[godot_api]
impl GSSimGameMapProps {
    #[func(gd_self)]
    fn build_step(this: Gd<Self>, budget_ms: f64) -> bool {
        build(&mut this.upcast(), budget_ms)
    }
    #[func(gd_self)]
    fn _draw_dirty(this: Gd<Self>) {
        dirty(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _draw_cell(this: Gd<Self>, key: Vector3i) {
        draw(&mut this.upcast(), key);
    }
    #[func(gd_self)]
    fn _place(this: Gd<Self>, id: GString, item: VarDictionary) {
        place(&mut this.upcast(), &id, &item);
    }
    #[func(gd_self)]
    fn _key_of(this: Gd<Self>, item: VarDictionary) -> Vector3i {
        key(&this.upcast(), &item)
    }
    #[func(gd_self)]
    fn _collide(this: Gd<Self>, key: Vector3i, id: GString, item: VarDictionary) {
        collide(&mut this.upcast(), key, &id, &item);
    }
    #[func(gd_self)]
    fn _shapes_of(this: Gd<Self>, prop: GString, size: Vector3) -> Array<Gd<Shape3D>> {
        let _entered = crate::stock::entered(&this, "_shapes_of");
        shapes(&mut this.upcast(), &prop, size)
    }
    #[func(gd_self)]
    fn _meshes_of(this: Gd<Self>, prop: GString) -> Array<PackedVector3Array> {
        let _entered = crate::stock::entered(&this, "_meshes_of");
        meshes(&mut this.upcast(), &prop)
    }
    #[func(gd_self)]
    fn _gather(
        this: Gd<Self>,
        node: Gd<Node>,
        at: Transform3D,
        mut out: Array<PackedVector3Array>,
    ) {
        gather(node, at, flag(&this.upcast(), "exact"), &mut out);
    }
    #[func]
    fn _fewer(points: PackedVector3Array, tolerance: f64) -> PackedVector3Array {
        if points.is_empty() {
            return points;
        }
        fewer(points, tolerance as f32)
    }
    #[func]
    fn _directions() -> Array<Vector3> {
        directions().into_iter().collect()
    }
}
