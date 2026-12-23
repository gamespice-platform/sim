//! `GSSimMapVis`: which chunks and props gs-map's `GSMapVisibility` draws, from the camera's
//! clusters (`gs_sim_pvs::map`). The map, items, portals are pushed when they change; the script
//! asks `look` once the camera has moved a step and applies only the items `resolve` lists.

use godot::prelude::*;

use crate::any_dict;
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
}
