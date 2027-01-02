//! Static brush geometry, shared by the volume sweep, the player's water and
//! ladder lists and queries against a single brush.

use crate::map_volumes::GSSimMapVolumes;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;
use gs_sim_volumes::brushes::{COLUMN_SLACK, Plane as Side, boxed, touches_segment};

use crate::map_movers::{flag, whole};
use crate::stock::Stock;

type Obj = Gd<Object>;
static VOLUME: Stock = Stock::new(
    "gs_map_volume.gd",
    &[
        "brush_boxes",
        "bounds",
        "column_box",
        "culls_columns",
        "touches_column",
        "touches_segment",
    ],
);
static NODE: Stock = Stock::new("gs_map_volume_node.gd", &["active", "cull_box"]);
static VOLUMES: Stock = Stock::new(
    "gs_map_volumes.gd",
    &["ladder_boxes", "water_boxes", "_boxes"],
);
static WORLD: Stock = Stock::new("gs_map_world.gd", &["_push_boxes"]);

fn planes(volume: &Obj) -> impl Iterator<Item = Vec<Plane>> + use<> {
    volume
        .get("_brushes")
        .try_to::<AnyArray>()
        .ok()
        .into_iter()
        .flat_map(|all| all.iter_shared().collect::<Vec<_>>())
        .filter_map(|v| v.try_to::<AnyArray>().ok())
        .map(|set| {
            set.iter_shared()
                .filter_map(|v| v.try_to::<Plane>().ok())
                .collect()
        })
}

pub(crate) fn brushes(volume: &Obj, wide: bool) -> Vec<Vec<Side>> {
    planes(volume)
        .map(|set| {
            let sides = set
                .into_iter()
                .map(|p| [p.normal.x, p.normal.y, p.normal.z, p.d])
                .collect();
            if wide { boxed(sides) } else { sides }
        })
        .collect()
}

fn corners(set: &[Plane]) -> Option<Aabb> {
    let mut room: Option<Aabb> = None;
    for (i, a) in set.iter().enumerate() {
        for (j, b) in set.iter().enumerate().skip(i + 1) {
            for c in set.iter().skip(j + 1) {
                let Some(hit) = a.intersect_3(*b, *c) else {
                    continue;
                };
                if set.iter().any(|p| p.normal.dot(hit) > p.d + 0.001) {
                    continue;
                }
                room =
                    Some(room.map_or(Aabb::new(hit, Vector3::ZERO), |bounds| bounds.expand(hit)));
            }
        }
    }
    room
}

pub(crate) fn boxes(volume: &Obj) -> Array<Aabb> {
    if !VOLUME.extends(volume) || VOLUME.own(volume) & 1 != 0 {
        return volume
            .clone()
            .call("brush_boxes", &[])
            .try_to()
            .unwrap_or_default();
    }
    stock_boxes(volume)
}

fn stock_boxes(volume: &Obj) -> Array<Aabb> {
    if flag(volume, "_boxes_cached") {
        return volume.get("_boxes_cache").to::<Array<Aabb>>();
    }
    let mut list = Array::new();
    for set in planes(volume) {
        if let Some(room) = corners(&set) {
            list.push(room);
        }
    }
    let mut volume = volume.clone();
    volume.set("_boxes_cache", &list.to_variant());
    volume.set("_boxes_cached", &true.to_variant());
    list
}

pub(crate) fn bounds(volume: &Obj) -> Aabb {
    if VOLUME.own(volume) & 2 != 0 || !VOLUME.extends(volume) {
        return volume
            .clone()
            .call("bounds", &[])
            .try_to()
            .unwrap_or_default();
    }
    stock_bounds(volume)
}

fn stock_bounds(volume: &Obj) -> Aabb {
    if flag(volume, "_bounds_cached") {
        return volume.get("_bounds_cache").to::<Aabb>();
    }
    let room = boxes(volume)
        .iter_shared()
        .reduce(Aabb::merge)
        .unwrap_or_default();
    let mut volume = volume.clone();
    volume.set("_bounds_cache", &room.to_variant());
    volume.set("_bounds_cached", &true.to_variant());
    room
}

fn column_box(volume: &Obj) -> Aabb {
    if VOLUME.own(volume) & 4 != 0 {
        return volume
            .clone()
            .call("column_box", &[])
            .try_to()
            .unwrap_or_default();
    }
    stock_column_box(volume)
}

fn stock_column_box(volume: &Obj) -> Aabb {
    if flag(volume, "_column_box_cached") {
        return volume.get("_column_box").to::<Aabb>();
    }
    let room = bounds(volume).grow(COLUMN_SLACK as f32 + 0.01);
    let mut volume = volume.clone();
    volume.set("_column_box", &room.to_variant());
    volume.set("_column_box_cached", &true.to_variant());
    room
}

/// Whether every brush of `volume` has corners to box.
fn culls(volume: &Obj) -> bool {
    let count = volume.get("_brushes").to::<AnyArray>().len();
    count > 0 && boxes(volume).len() == count
}

pub(crate) fn cull(node: &mut Obj) -> Aabb {
    if NODE.own(node) & 2 != 0 || !NODE.extends(node) {
        return node.call("cull_box", &[]).try_to().unwrap_or_default();
    }
    let Ok(volume) = node.get("volume").try_to::<Obj>() else {
        return Aabb::default();
    };
    if whole(node, "_culls") < 0 {
        let valid = if VOLUME.own(&volume) & 8 != 0 {
            volume.clone().call("culls_columns", &[]).booleanize()
        } else {
            culls(&volume)
        };
        node.set("_culls", &i64::from(valid).to_variant());
    }
    column_box(&volume)
}

pub(crate) fn touches(volume: &Obj, feet: Vector3, height: f64) -> bool {
    if VOLUME.own(volume) & 48 != 0 || !VOLUME.extends(volume) {
        return volume
            .clone()
            .call("touches_column", vslice![feet, height])
            .booleanize();
    }
    stock_touches(volume, feet, height)
}

fn stock_touches(volume: &Obj, feet: Vector3, height: f64) -> bool {
    let from = feet - Vector3::UP * COLUMN_SLACK as f32;
    segment(volume, from, Vector3::UP * (height + COLUMN_SLACK) as f32)
}

fn segment(volume: &Obj, from: Vector3, span: Vector3) -> bool {
    touches_segment(
        &brushes(volume, false),
        [from.x, from.y, from.z],
        [span.x, span.y, span.z],
    )
}

fn active(node: &Obj, volume: &Obj) -> bool {
    if NODE.own(node) & 1 != 0 {
        return node.clone().call("active", &[]).booleanize();
    }
    match node.get("entity").try_to::<Obj>() {
        Ok(entity) => flag(&entity, "alive") && flag(&entity, "enabled"),
        Err(_) => !flag(volume, "disabled"),
    }
}

#[derive(Default)]
pub(crate) struct BoxList {
    count: Option<usize>,
    nodes: Vec<(Obj, Obj, bool)>,
    rooms: Array<Aabb>,
}

impl BoxList {
    pub(crate) fn current(&mut self, owner: &Obj, kind: &str) -> Array<Aabb> {
        let Ok(nodes) = owner.get("nodes").try_to::<AnyArray>() else {
            return Array::new();
        };
        let mut changed = self.count != Some(nodes.len());
        if changed {
            self.count = Some(nodes.len());
            self.nodes.clear();
            for item in nodes.iter_shared() {
                let Ok(node) = item.try_to::<Obj>() else {
                    continue;
                };
                let Ok(volume) = node.get("volume").try_to::<Obj>() else {
                    continue;
                };
                if volume.get("kind").to_string() == kind {
                    self.nodes.push((node, volume, false));
                }
            }
        }
        for (node, volume, on) in &mut self.nodes {
            let now = active(node, volume);
            changed |= now != *on;
            *on = now;
        }
        if changed {
            let mut rooms = Array::new();
            for (_, volume, on) in &self.nodes {
                if *on {
                    for room in boxes(volume).iter_shared() {
                        rooms.push(room);
                    }
                }
            }
            self.rooms = rooms;
        }
        self.rooms.clone()
    }
}

pub(crate) fn push(world: &mut Obj) {
    if WORLD.own(world) != 0 || !WORLD.extends(world) {
        world.call("_push_boxes", &[]);
        return;
    }
    let Ok(owner) = world.get("volumes").try_to::<Obj>() else {
        return;
    };
    for (name, kind, method, bit) in [
        ("ladder_fn", "ladder", "ladder_boxes", 1),
        ("swim_fn", "water", "water_boxes", 2),
    ] {
        let Ok(send) = world.get(name).try_to::<Callable>() else {
            continue;
        };
        if !send.is_valid() {
            continue;
        }
        let rooms = if VOLUMES.own(&owner) & (bit | 4) != 0 || !VOLUMES.extends(&owner) {
            owner.clone().call(method, &[])
        } else if let Ok(mut native) = owner
            .get("_native")
            .try_to::<Gd<crate::map_volumes::GSSimMapVolumes>>()
        {
            native.bind_mut().boxes(&owner, kind).to_variant()
        } else {
            continue;
        };
        send.call(&[rooms]);
    }
}

#[godot_api(secondary)]
impl GSSimMapVolumes {
    #[func]
    fn brush_boxes(volume: Obj) -> Array<Aabb> {
        crate::calls::hit("GSSimMapVolumes.brush_boxes");
        stock_boxes(&volume)
    }
    #[func]
    fn brush_bounds(volume: Obj) -> Aabb {
        crate::calls::hit("GSSimMapVolumes.brush_bounds");
        stock_bounds(&volume)
    }
    #[func]
    fn column_box(volume: Obj) -> Aabb {
        crate::calls::hit("GSSimMapVolumes.column_box");
        stock_column_box(&volume)
    }

    #[func]
    fn culls_columns(volume: Obj) -> bool {
        crate::calls::hit("GSSimMapVolumes.culls_columns");
        culls(&volume)
    }

    #[func]
    fn contains(volume: Obj, point: Vector3) -> bool {
        crate::calls::hit("GSSimMapVolumes.contains");
        planes(&volume).any(|set| set.iter().all(|p| p.normal.dot(point) <= p.d + 0.0001))
    }

    #[func]
    fn touches_column(volume: Obj, feet: Vector3, height: f64) -> bool {
        crate::calls::hit("GSSimMapVolumes.touches_column");
        stock_touches(&volume, feet, height)
    }

    #[func]
    fn touches_segment(volume: Obj, from: Vector3, span: Vector3) -> bool {
        crate::calls::hit("GSSimMapVolumes.touches_segment");
        segment(&volume, from, span)
    }
    /// Whether a volume node acts now: its entity is alive and enabled, or it does not start disabled.
    #[func]
    fn is_active(node: Obj) -> bool {
        crate::calls::hit("GSSimMapVolumes.is_active");
        node.get("volume")
            .try_to::<Obj>()
            .is_ok_and(|volume| active(&node, &volume))
    }
    /// Whether the filter a volume node names lets the body [param info] in, of the runtime [param io].
    #[func]
    fn filter_passes(node: Obj, mut io: Obj, info: AnyDictionary) -> bool {
        crate::calls::hit("GSSimMapVolumes.filter_passes");
        crate::map_touch::volume_passes(&node, &mut io, &info)
    }
    /// Whether a volume node lets the body [param info] count, by its spawnflags and its filter.
    #[func]
    fn admits(node: Obj, mut io: Obj, info: AnyDictionary) -> bool {
        crate::calls::hit("GSSimMapVolumes.admits");
        crate::map_touch::volume_admits(&node, &mut io, &info)
    }
    #[func]
    fn active_boxes(&mut self, owner: Obj, kind: GString) -> Array<Aabb> {
        crate::calls::hit("GSSimMapVolumes.active_boxes");
        self.boxes(&owner, &kind.to_string())
    }
}
