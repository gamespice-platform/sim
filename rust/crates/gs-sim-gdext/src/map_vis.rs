//! `GSSimMapVis`: which chunks and props gs-map's `GSMapVisibility` draws, from the camera's
//! clusters (`gs_sim_pvs::map`). The map, items, portals are pushed when they change; the script
//! asks `look` once the camera has moved a step and applies only the items `resolve` lists.

use godot::classes::{Camera3D, DisplayServer, INode};
use godot::prelude::*;

use crate::any_dict;
use crate::game_frame::float;
use gs_sim_pvs::map::{Box3, Light, Look, MapData, MapVis, Shadows};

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
    let found = d.get(key).and_then(|v| v.try_to::<T>().ok());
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

    /// Everything is drawn again (the script shows its nodes itself).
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
        let camera = match view.get("camera_ref").try_to::<Gd<Object>>() {
            Ok(mut held) => held
                .call(
                    "resolve_or_null",
                    &[view.to_variant(), "gs_map.visibility".to_variant()],
                )
                .try_to::<Gd<Camera3D>>()
                .ok(),
            Err(_) => view.get_viewport().and_then(|v| v.get_camera_3d()),
        };
        if let Some(camera) = camera {
            let local = root.to_local(camera.get_global_position());
            step(this, view, local);
        }
    }

    /// `GSMapVisibility.update_from`: looks again once the camera, at [param local], has moved a step, and calls the
    /// script's `_look_native` only when its clusters changed.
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
    view.call("_look_native", &[local.to_variant(), outside.to_variant()]);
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
