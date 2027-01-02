// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use crate::stock::Stock;
use godot::classes::Resource;
use godot::prelude::*;
type Obj = Gd<Object>;
static VIS: Stock = Stock::new(
    "gs_net_visibility.gd",
    &["is_ready", "cluster_of", "cluster_sees"],
);
pub(super) fn dictionary(set: &Obj) -> VarDictionary {
    let mut out = VarDictionary::new();
    for key in [
        "serial",
        "planes",
        "nodes",
        "head",
        "leaf_cluster",
        "rows",
        "row_bytes",
        "clusters",
        "bounds",
    ] {
        out.set(key, &set.get(key))
    }
    out
}
pub(super) fn cluster(set: &Obj, point: Vector3) -> i64 {
    let bounds = set.get("bounds").to::<Aabb>();
    if bounds.has_volume() {
        let lo = bounds.position;
        let hi = lo + bounds.size;
        if point.x < lo.x
            || point.x > hi.x
            || point.y < lo.y
            || point.y > hi.y
            || point.z < lo.z
            || point.z > hi.z
        {
            return -1;
        }
    }
    let nodes = set.get("nodes").to::<PackedInt32Array>();
    let planes = set.get("planes").to::<PackedFloat32Array>();
    let mut node = super::whole(set, "head");
    let nodes = nodes.as_slice();
    let planes = planes.as_slice();
    for _ in 0..=nodes.len() / 3 {
        if node < 0 {
            let leaves = set.get("leaf_cluster").to::<PackedInt32Array>();
            return leaves
                .as_slice()
                .get((-1 - node) as usize)
                .map_or(-1, |n| i64::from(*n));
        }
        let Some(row) = nodes.get(node as usize * 3..).and_then(|row| row.get(..3)) else {
            return -1;
        };
        let Some(plane) = planes
            .get(row[0] as usize * 4..)
            .and_then(|row| row.get(..4))
        else {
            return -1;
        };
        let distance = f64::from(plane[0]) * f64::from(point.x)
            + f64::from(plane[1]) * f64::from(point.y)
            + f64::from(plane[2]) * f64::from(point.z)
            - f64::from(plane[3]);
        node = i64::from(row[if distance >= 0. { 1 } else { 2 }]);
    }
    -1
}
pub(super) fn sees(set: &Obj, from: i64, to: i64) -> bool {
    let clusters = super::whole(set, "clusters");
    if !(0..clusters).contains(&from) || !(0..clusters).contains(&to) {
        return true;
    }
    let stride = super::whole(set, "row_bytes");
    let rows = set.get("rows").to::<PackedByteArray>();
    rows.as_slice()
        .get((from * stride + (to >> 3)) as usize)
        .is_none_or(|byte| byte & (1 << (to & 7)) != 0)
}
#[derive(GodotClass)]
#[class(base=Resource,init,tool)]
pub struct GSSimNetVisibility {
    base: Base<Resource>,
}
#[godot_api]
impl GSSimNetVisibility {
    #[func(gd_self)]
    fn is_ready(this: Gd<Self>) -> bool {
        super::ready(&this.upcast())
    }
    #[func(gd_self)]
    fn native_dict(this: Gd<Self>) -> VarDictionary {
        dictionary(&this.upcast())
    }
    #[func(gd_self)]
    fn cluster_of(this: Gd<Self>, p: Vector3) -> i64 {
        cluster(&this.upcast(), p)
    }
    #[func(gd_self)]
    fn cluster_sees(this: Gd<Self>, from: i64, to: i64) -> bool {
        sees(&this.upcast(), from, to)
    }
    #[func(gd_self)]
    fn visible(this: Gd<Self>, from: Vector3, to: Vector3) -> bool {
        let mut set = this.upcast::<Object>();
        let hooks = VIS.own(&set);
        let ready = if hooks & 1 != 0 {
            set.call("is_ready", &[]).booleanize()
        } else {
            super::ready(&set)
        };
        if !ready {
            return true;
        }
        let mut at = |p: Vector3| {
            if hooks & 2 != 0 {
                set.call("cluster_of", vslice![p]).to::<i64>()
            } else {
                cluster(&set, p)
            }
        };
        let a = at(from);
        let b = at(to);
        if hooks & 4 != 0 {
            set.call("cluster_sees", vslice![a, b]).booleanize()
        } else {
            sees(&set, a, b)
        }
    }
}
