//! `GSSimMapVis`: which chunks and props gs-map's `GSMapVisibility` draws, from the camera's
//! clusters (`gs_sim_pvs::map`). The map, items, portals are pushed when they change; the script
//! prepares the walk. Rust follows the camera, resolves shadows and applies just the changes.

use crate::stock::Stock;
use godot::classes::geometry_instance_3d::ShadowCastingSetting;
use godot::classes::light_3d::Param;
use godot::classes::{Camera3D, DisplayServer, GeometryInstance3D, INode, Light3D};
use godot::prelude::*;

use crate::any_dict;
use crate::game_frame::float;
use gs_sim_pvs::map::{Box3, Light, Look, MapData, MapVis, Shadows, State};

static VIEW: Stock = Stock::new(
    "gs_map_visibility.gd",
    &["_look_native", "_all_lights", "_set_shown", "_show_all"],
);
/// The drawn set of one converted map.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimMapVis {
    vis: MapVis,
}

fn p3(v: Vector3) -> [f32; 3] {
    [v.x, v.y, v.z]
}

fn box3(b: Aabb) -> Box3 {
    Box3 {
        at: p3(b.position),
        size: p3(b.size),
    }
}

fn take<T: FromGodot>(d: &VarDictionary, key: &str) -> Option<T> {
    let found = d.get(key).and_then(|v| v.try_to_relaxed::<T>().ok());
    if found.is_none() {
        godot_error!("GSSimMapVis.load_map: {key} is missing or of the wrong type");
    }
    found
}

fn map_data(d: &VarDictionary) -> Option<MapData> {
    let ints = |key: &str| take::<PackedInt32Array>(d, key).map(|a| a.as_slice().to_vec());
    Some(MapData {
        planes: take::<PackedFloat32Array>(d, "planes")?.as_slice().to_vec(),
        nodes: ints("nodes")?,
        leaf_cluster: ints("leaf_cluster")?,
        cluster_area: ints("cluster_area")?,
        pvs_offsets: ints("pvs_offsets")?,
        pvs: take::<PackedByteArray>(d, "pvs")?.as_slice().to_vec(),
        head: i32::try_from(take::<i64>(d, "head")?).ok()?,
        portals: ints("portals")?
            .as_chunks::<3>()
            .0
            .iter()
            .map(|p| [p[0], p[1], p[2]])
            .collect(),
    })
}

#[godot_api]
impl GSSimMapVis {
    /// Copies the map's arrays; false when one is missing or names something past another's end.
    #[func]
    fn load_map(&mut self, map: AnyDictionary) -> bool {
        crate::calls::hit("GSSimMapVis.load_map");
        let map = any_dict::read(map);
        map_data(&map).is_some_and(|data| self.vis.load(data))
    }

    /// `GSMapWorldShadow.mark`: [param visual] on or off for shadows, and its proxy with it.
    #[func]
    fn mark_shadow(mut visual: Gd<Node3D>, on: bool) {
        crate::calls::hit("GSSimMapVis.mark_shadow");
        mark(&mut visual, on);
    }

    /// The drawn items, all shown: [param ends] is where each one's clusters stop in
    /// [param clusters], [param bounds] its position and size (6 floats).
    #[func]
    fn set_items(
        &mut self,
        ends: PackedInt32Array,
        clusters: PackedInt32Array,
        bounds: PackedFloat32Array,
    ) -> bool {
        crate::calls::hit("GSSimMapVis.set_items");
        let bounds: Vec<Box3> = bounds
            .as_slice()
            .as_chunks::<6>()
            .0
            .iter()
            .map(|b| Box3 {
                at: [b[0], b[1], b[2]],
                size: [b[3], b[4], b[5]],
            })
            .collect();
        self.vis
            .set_items(ends.as_slice(), clusters.as_slice(), &bounds)
    }

    #[func]
    fn set_portal_open(&mut self, key: i32, open: bool) {
        crate::calls::hit("GSSimMapVis.set_portal_open");
        self.vis.set_portal_open(key, open);
    }

    /// Resets the visibility walk; show_nodes also restores the nodes themselves.
    #[func]
    fn show_all(&mut self) {
        crate::calls::hit("GSSimMapVis.show_all");
        self.vis.show_all();
    }

    #[func]
    fn clusters_in_box(&mut self, bounds: Aabb) -> PackedInt32Array {
        crate::calls::hit("GSSimMapVis.clusters_in_box");
        PackedInt32Array::from(self.vis.clusters_in_box(box3(bounds)))
    }

    /// 0: the same clusters as last time, 1: new ones (ask `resolve`), 2: in no cluster.
    #[func]
    fn look(&mut self, local: Vector3, margin: f32, force: bool) -> i64 {
        crate::calls::hit("GSSimMapVis.look");
        match self.vis.look(p3(local), margin, force) {
            Look::Same => 0,
            Look::Moved => 1,
            Look::Outside => 2,
        }
    }

    #[func]
    fn camera_clusters(&self) -> PackedInt32Array {
        crate::calls::hit("GSSimMapVis.camera_clusters");
        PackedInt32Array::from(self.vis.camera_clusters())
    }

    /// Whether the last look draws cluster [param c].
    #[func]
    fn sees(&self, c: i32) -> bool {
        crate::calls::hit("GSSimMapVis.sees");
        self.vis.sees(c)
    }

    /// The items whose state is new after a look, as pairs of index and state (0 hidden, 1 shown,
    /// 2 hidden and casting). [param lights] is 8 floats a light: position, reach, 1 for a sun,
    /// the way it points.
    #[func]
    fn resolve(&mut self, shadows: i64, lights: PackedFloat32Array) -> PackedInt32Array {
        crate::calls::hit("GSSimMapVis.resolve");
        let lights: Vec<Light> = lights
            .as_slice()
            .as_chunks::<8>()
            .0
            .iter()
            .map(|l| Light {
                at: [l[0], l[1], l[2]],
                reach: l[3],
                sun: (l[4] != 0.0).then_some([l[5], l[6], l[7]]),
            })
            .collect();
        let shadows = match shadows {
            0 => Shadows::None,
            1 => Shadows::All,
            _ => Shadows::Reaching,
        };
        let mut out: Vec<i32> = Vec::new();
        self.vis.resolve(shadows, &lights, |i, state| {
            out.extend([i as i32, state as i32]);
        });
        PackedInt32Array::from(out)
    }

    /// The node, a child of [param node] (a `GSMapVisibility`), that runs [`Self::frame`] on every drawn frame.
    #[func(gd_self)]
    fn ticker(this: Gd<Self>, node: Gd<Node>) -> Gd<Node> {
        crate::calls::hit("GSSimMapVis.ticker");
        let mut ticker = GSSimMapVisTicker::new_alloc();
        ticker.bind_mut().of = Some((this, node));
        ticker.upcast()
    }

    #[func(gd_self)]
    fn show_nodes(mut this: Gd<Self>, mut view: Gd<Node>) {
        show_all(&mut this, &mut view);
    }

    #[func(gd_self)]
    fn apply_look(mut this: Gd<Self>, mut view: Gd<Node>, local: Vector3, outside: bool) {
        update(&mut this, &mut view, local, outside);
    }

    #[func]
    fn show_item(&self, item: VarDictionary, show: bool, cast: bool) {
        crate::calls::hit("GSSimMapVis.show_item");
        shown(item, show, cast);
    }

    #[func]
    fn light_added(&self, node: Gd<Node>, view: Gd<Node>) {
        crate::calls::hit("GSSimMapVis.light_added");
        let Ok(light) = node.try_cast::<Light3D>() else {
            return;
        };
        let Ok(mut list) = view.get("_light_nodes").try_to::<Array<Gd<Light3D>>>() else {
            return;
        };
        if !list.contains(&light) {
            list.push(&light);
        }
    }

    #[func]
    fn light_removed(&self, node: Gd<Node>, view: Gd<Node>) {
        crate::calls::hit("GSSimMapVis.light_removed");
        let Ok(light) = node.try_cast::<Light3D>() else {
            return;
        };
        let Ok(mut list) = view.get("_light_nodes").try_to::<Array<Gd<Light3D>>>() else {
            return;
        };
        list.erase(&light);
    }

    /// One drawn frame of a `GSMapVisibility`: follows its camera, in the drawn tree's space.
    #[func(gd_self)]
    fn frame(this: Gd<Self>, view: Gd<Node>) {
        crate::calls::hit("GSSimMapVis.frame");
        if !pvs_on(&view) || (headless() && !view.get("run_headless").booleanize()) {
            return;
        }
        let Ok(root) = view.get("root").try_to::<Gd<Node3D>>() else {
            return;
        };
        let camera = camera(&view);
        if let Some(camera) = camera {
            let local = root.to_local(camera.get_global_position());
            step(this, view, local);
        }
    }

    /// `GSMapVisibility.update_from`: looks again once the camera has moved a step and
    /// updates the visibility and shadow proxies only when the clusters change.
    #[func(gd_self)]
    fn update_from(this: Gd<Self>, view: Gd<Node>, local: Vector3) {
        crate::calls::hit("GSSimMapVis.update_from");
        if pvs_on(&view) {
            step(this, view, local);
        }
    }
}

fn step(mut this: Gd<GSSimMapVis>, mut view: Gd<Node>, local: Vector3) {
    let last: Vector3 = view.get("_last_pos").try_to().unwrap_or(Vector3::INF);
    if f64::from(local.distance_to(last)) < num(&view, "move_step") {
        return;
    }
    view.set("_last_pos", &local.to_variant());
    let margin = num(&view, "margin") as f32;
    let force = view.get("_dirty").booleanize();
    let found = this.bind_mut().vis.look(p3(local), margin, force);
    let outside = match found {
        Look::Same => return,
        Look::Moved => false,
        Look::Outside => true,
    };
    if VIEW.own(&view) & 1 != 0 {
        view.call("_look_native", &[local.to_variant(), outside.to_variant()]);
    } else {
        update(&mut this, &mut view, local, outside);
    }
}

/// A node reference caches one node per context. An invalidated reference or
/// a custom resolver is resolved through its public API at the point of change.
fn camera(view: &Gd<Node>) -> Option<Gd<Camera3D>> {
    let Ok(mut reference) = view.get("camera_ref").try_to::<Gd<Object>>() else {
        return view
            .get_viewport()
            .and_then(|viewport| viewport.get_camera_3d());
    };
    crate::node_ref::resolve_or_null(&mut reference, view, "gs_map.visibility")?
        .try_cast()
        .ok()
}

fn lights(view: &mut Gd<Node>, local: Vector3) -> Vec<Light> {
    let Ok(root) = view.get("root").try_to::<Gd<Node3D>>() else {
        return Vec::new();
    };
    if !root.is_inside_tree() {
        return Vec::new();
    }
    let inverse = root.get_global_transform().affine_inverse();
    let list = if VIEW.own(view) & 2 != 0 {
        view.call("_all_lights", &[])
    } else {
        view.get("_light_nodes")
    };
    let Ok(list) = list.try_to::<godot::builtin::AnyArray>() else {
        return Vec::new();
    };
    let mut lights = Vec::new();
    for node in list.iter_shared() {
        let Ok(light) = node.try_to::<Gd<Light3D>>() else {
            continue;
        };
        if !light.has_shadow() || !light.is_visible_in_tree() {
            continue;
        }
        if light.is_class("DirectionalLight3D") {
            let direction =
                (inverse.basis * -light.get_global_basis().col_c()).normalized_or_zero();
            lights.push(Light {
                at: p3(local),
                reach: light.get_param(Param::SHADOW_MAX_DISTANCE),
                sun: Some(p3(direction)),
            });
        } else if light.is_class("OmniLight3D") || light.is_class("SpotLight3D") {
            lights.push(Light {
                at: p3(inverse * light.get_global_position()),
                reach: light.get_param(Param::RANGE),
                sun: None,
            });
        } else {
            lights.push(Light {
                at: p3(local),
                reach: f32::INFINITY,
                sun: None,
            });
        }
    }
    lights
}

/// A folded shadow proxy stays up until its last shown or shadow-only member leaves.
fn mark(node: &mut Gd<Node3D>, mut on: bool) {
    node.set_meta("shadow_on", &on.to_variant());
    if !node.has_meta("shadow_proxy") {
        return;
    }
    let Ok(mut proxy) = node.get_meta("shadow_proxy").try_to::<Gd<Node3D>>() else {
        return;
    };
    if !on
        && proxy.has_meta("shadow_members")
        && let Ok(members) = proxy
            .get_meta("shadow_members")
            .try_to::<godot::builtin::AnyArray>()
    {
        on = members
            .iter_shared()
            .filter_map(|m| m.try_to::<Gd<Node>>().ok())
            .any(|member| {
                !member.has_meta("shadow_on") || member.get_meta("shadow_on").booleanize()
            });
    }
    proxy.set_visible(on);
}

fn geometry(mut node: Gd<GeometryInstance3D>, cast: bool) {
    if node.has_meta("shadow_cell") {
        node.set_visible(!cast);
        if cast {
            return;
        }
    }
    if cast {
        if !node.has_meta("vis_cast") {
            let old = node.get_cast_shadows_setting();
            node.set_meta("vis_cast", &old.to_variant());
        }
        node.set_cast_shadows_setting(ShadowCastingSetting::SHADOWS_ONLY);
    } else if node.has_meta("vis_cast") {
        if let Ok(old) = node.get_meta("vis_cast").try_to::<ShadowCastingSetting>() {
            node.set_cast_shadows_setting(old);
        }
        node.remove_meta("vis_cast");
    }
}

fn shown(mut item: VarDictionary, show: bool, cast: bool) {
    if item.get("shown").is_some_and(|v| v.booleanize() == show)
        && item.get("cast").is_some_and(|v| v.booleanize() == cast)
    {
        return;
    }
    item.set("shown", show);
    item.set("cast", cast);
    let Some(mut node) = item.get("node").and_then(|v| v.try_to::<Gd<Node3D>>().ok()) else {
        return;
    };
    if node.has_meta("shadow_proxy") {
        mark(&mut node, show || cast);
        node.set_visible(show);
        return;
    }
    if cast {
        node.set_visible(true);
    }
    if let Ok(mesh) = node.clone().try_cast::<GeometryInstance3D>() {
        geometry(mesh, cast);
    } else {
        for mesh in node
            .find_children_ex("*")
            .type_("GeometryInstance3D")
            .owned(false)
            .done()
            .iter_shared()
        {
            if let Ok(mesh) = mesh.try_cast::<GeometryInstance3D>() {
                geometry(mesh, cast);
            }
        }
    }
    if !cast {
        node.set_visible(show);
    }
}

fn display(view: &mut Gd<Node>, item: Variant, show: bool, cast: bool) {
    if VIEW.own(view) & 4 != 0 {
        view.call("_set_shown", vslice![item, show, cast]);
    } else if let Ok(item) = item.try_to::<VarDictionary>() {
        shown(item, show, cast);
    }
}

fn show_all(this: &mut Gd<GSSimMapVis>, view: &mut Gd<Node>) {
    if let Ok(items) = view.get("_items").try_to::<godot::builtin::AnyArray>() {
        for item in items.iter_shared() {
            display(view, item, true, false);
        }
    }
    this.bind_mut().vis.show_all();
    view.set("_camera_clusters", &PackedInt32Array::new().to_variant());
    view.set("_dirty", &true.to_variant());
}

fn update(this: &mut Gd<GSSimMapVis>, view: &mut Gd<Node>, local: Vector3, outside: bool) {
    view.set("_dirty", &false.to_variant());
    let clusters = this.bind().camera_clusters();
    view.set("_camera_clusters", &clusters.to_variant());
    let updates = ((num(view, "_updates") as i64) + 1).to_variant();
    view.set(
        "_updates",
        &updates,
    );
    if outside {
        if VIEW.own(view) & 8 != 0 {
            view.call("_show_all", &[]);
        } else {
            show_all(this, view);
        }
    } else {
        let shadows = match num(view, "shadows") as i64 {
            0 => Shadows::None,
            1 => Shadows::All,
            _ => Shadows::Reaching,
        };
        let lights = if shadows == Shadows::Reaching {
            lights(view, local)
        } else {
            Vec::new()
        };
        let mut changed = Vec::new();
        this.bind_mut()
            .vis
            .resolve(shadows, &lights, |index, state| {
                changed.push((index, state))
            });
        if let Ok(items) = view.get("_items").try_to::<godot::builtin::AnyArray>() {
            for (index, state) in changed {
                if let Some(item) = items.get(index) {
                    display(view, item, state == State::Shown, state == State::Casting);
                }
            }
        }
    }
    let clusters = view.get("_camera_clusters");
    view.emit_signal("clusters_changed", &[clusters]);
}

/// `GSMapVisibility.Mode` PVS or BOTH, with clusters.
fn pvs_on(view: &Gd<Node>) -> bool {
    num(view, "_clusters") > 0.0 && matches!(num(view, "mode") as i64, 1 | 3)
}

fn num(view: &Gd<Node>, name: &str) -> f64 {
    float(&view.get(name))
}

fn headless() -> bool {
    static KNOWN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *KNOWN.get_or_init(|| DisplayServer::singleton().get_name() == "headless")
}

/// `GSSimMapVisTicker`: follows the camera of its `GSMapVisibility` on every drawn frame.
#[derive(GodotClass)]
#[class(base = Node, init)]
pub struct GSSimMapVisTicker {
    of: Option<(Gd<GSSimMapVis>, Gd<Node>)>,
}

#[godot_api]
impl INode for GSSimMapVisTicker {
    fn process(&mut self, _delta: f64) {
        if let Some((vis, view)) = self.of.as_ref().filter(|(_, v)| v.is_instance_valid()) {
            GSSimMapVis::frame(vis.clone(), view.clone());
        }
    }
}
