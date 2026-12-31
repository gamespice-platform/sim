//! `GSSimFlatTrace`: GameSpice Combat's `GSTraceFlat` box walk natively. Stateless (the boxes
//! come in each call as a packed array the script keeps), so brains on worker threads may share it.

use godot::prelude::*;

/// Rebuild the stock hierarchy only when its box list changed. Keep the engine
/// mutex shared with a level loader or an extension that calls the script API.
pub(crate) fn prepare(trace: &mut Gd<Object>) -> Option<Gd<GSSimFlatBvh>> {
    static TRACE: crate::stock::Stock =
        crate::stock::Stock::new("gs_trace_flat.gd", &["prepare", "is_native", "repack"]);
    if !TRACE.extends(trace) || TRACE.own(trace) != 0 {
        if trace.has_method("is_native") && !trace.call("is_native", &[]).booleanize() {
            return None;
        }
        trace.call("prepare", &[]);
        return trace.get("_bvh").try_to().ok();
    }
    let mut bvh = trace.get("_bvh").try_to::<Gd<GSSimFlatBvh>>().ok()?;
    let boxes = trace.get("boxes").to::<Array<Aabb>>();
    let corners = trace.get("_corners").to::<PackedVector3Array>();
    if !trace.get("_bvh_stale").booleanize() && corners.len() == boxes.len() * 2 {
        return Some(bvh);
    }
    let mut lock = trace.get("_bvh_lock").to::<Gd<Object>>();
    lock.call("lock", &[]);
    let boxes = trace.get("boxes").to::<Array<Aabb>>();
    let mut corners = trace.get("_corners").to::<PackedVector3Array>();
    let changed = corners.len() != boxes.len() * 2;
    if changed {
        corners.clear();
        for b in boxes.iter_shared() {
            corners.push(b.position);
            corners.push(b.position + b.size);
        }
        trace.set("_corners", &corners.to_variant());
    }
    if changed || trace.get("_bvh_stale").booleanize() {
        bvh.bind_mut().build(corners);
        trace.set("_bvh_stale", &false.to_variant());
    }
    lock.call("unlock", &[]);
    Some(bvh)
}

fn arr(v: Vector3) -> [f32; 3] {
    [v.x, v.y, v.z]
}

/// The nearest box along a ray over a caller's packed box corners.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFlatTrace {}

#[godot_api]
impl GSSimFlatTrace {
    /// The index of the box the ray from [param from] along [param direction] enters first within
    /// [param limit], or -1. [param corners] holds each box as `position` then `position + size`.
    #[func]
    fn nearest(
        &self,
        corners: PackedVector3Array,
        from: Vector3,
        direction: Vector3,
        limit: f64,
    ) -> i64 {
        crate::calls::hit("GSSimFlatTrace.nearest");
        let c = corners.as_slice();
        let hit = gs_sim_trace::nearest_by(
            c.len() / 2,
            |i| (arr(c[2 * i]), arr(c[2 * i + 1])),
            arr(from),
            arr(direction),
            limit,
        );
        hit.map_or(-1, |(i, _)| i as i64)
    }
}

/// A box world's bounding-volume hierarchy, built once by [method build] and then read-only: a ray
/// visits the few boxes near its line, and a whole tick's rays go in one call. Same answers as
/// [method GSSimFlatTrace.nearest] (the least entry distance, a later box winning a tie).
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFlatBvh {
    bvh: Option<gs_sim_trace::Bvh>,
}

impl GSSimFlatBvh {
    /// The floor at `floor_y` (negative infinity for none) or the box a ray enters first.
    pub(crate) fn world_ray(
        &self,
        floor_y: f64,
        from: [f32; 3],
        direction: [f32; 3],
        limit: f64,
    ) -> gs_sim_trace::Found {
        match &self.bvh {
            Some(bvh) => bvh.world_ray(floor_y, from, direction, limit),
            None => gs_sim_trace::Bvh::new(&[]).world_ray(floor_y, from, direction, limit),
        }
    }
}

#[godot_api]
impl GSSimFlatBvh {
    /// Builds over [param corners], each box as `position` then `position + size`.
    #[func]
    fn build(&mut self, corners: PackedVector3Array) {
        crate::calls::hit("GSSimFlatBvh.build");
        let c: Vec<[f32; 3]> = corners.as_slice().iter().map(|v| arr(*v)).collect();
        self.bvh = Some(gs_sim_trace::Bvh::new(&c));
    }

    /// How many boxes it was built over.
    #[func]
    fn size(&self) -> i64 {
        crate::calls::hit("GSSimFlatBvh.size");
        self.bvh.as_ref().map_or(0, |b| b.len() as i64)
    }

    /// The index of the box the ray enters first within [param limit], or -1.
    #[func]
    pub(crate) fn nearest(&self, from: Vector3, direction: Vector3, limit: f64) -> i64 {
        crate::calls::hit("GSSimFlatBvh.nearest");
        self.bvh
            .as_ref()
            .and_then(|b| b.nearest(arr(from), arr(direction), limit))
            .map_or(-1, |(i, _)| i as i64)
    }

    /// Every ray's world hit at once, struct-of-arrays in and out: ray `k` runs from `froms[k]`
    /// along `directions[k]` for at most `limits[k]`, over the ground at [param floor_y] (pass
    /// `-INF` for none) and the boxes. Returns `kind` (a PackedByteArray: 0 miss, 1 ground, 2 box),
    /// `index` (the box, else -1) and `t` (the distance, else the limit), parallel to the rays.
    #[func]
    fn world_rays(
        &self,
        floor_y: f64,
        froms: PackedVector3Array,
        directions: PackedVector3Array,
        limits: PackedFloat64Array,
    ) -> VarDictionary {
        crate::calls::hit("GSSimFlatBvh.world_rays");
        let n = froms.len().min(directions.len()).min(limits.len());
        let (f, d, l) = (froms.as_slice(), directions.as_slice(), limits.as_slice());
        let mut kind = vec![0u8; n];
        let mut index = vec![-1i32; n];
        let mut t = l[..n].to_vec();
        if let Some(bvh) = self.bvh.as_ref() {
            for k in 0..n {
                match bvh.world_ray(floor_y, arr(f[k]), arr(d[k]), l[k]) {
                    gs_sim_trace::Found::Miss => {}
                    gs_sim_trace::Found::Floor(dist) => {
                        kind[k] = 1;
                        t[k] = dist;
                    }
                    gs_sim_trace::Found::Box(i, dist) => {
                        kind[k] = 2;
                        index[k] = i as i32;
                        t[k] = dist;
                    }
                }
            }
        }
        let mut out = VarDictionary::new();
        out.set("kind", &PackedByteArray::from(kind.as_slice()).to_variant());
        out.set(
            "index",
            &PackedInt32Array::from(index.as_slice()).to_variant(),
        );
        out.set("t", &PackedFloat64Array::from(t.as_slice()).to_variant());
        out
    }
}
