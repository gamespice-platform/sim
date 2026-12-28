//! `GSSimNavBuild`: the heavy passes of GameSpice NPC's `GSNpcNavBuilder` (placing points clear of the obstacle
//! boxes, joining neighbours, the cover beside each point), state kept here between calls so the script's
//! time-sliced phases still slice. The script stays the fallback (no library, the web build, or the builder's
//! `use_native` off) and GameSpice NPC's selftest holds the two to the same points, edges and cover.

use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_navbuild::{Builder, Params, graph};

static DATA: crate::stock::Stock = crate::stock::Stock::new("gs_npc_nav_data.gd", &["add_cover"]);

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNavBuild {
    build: Option<Builder>,
}

#[inline]
fn v3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

#[inline]
fn gd(v: Vec3) -> Vector3 {
    Vector3::new(v.x, v.y, v.z)
}

/// Threads a pass may use: none beyond the caller's on the web, whose builds are single-threaded.
fn threads(workers: i64) -> usize {
    if cfg!(target_family = "wasm") {
        return 1;
    }
    workers.max(1) as usize
}

#[godot_api]
impl GSSimNavBuild {
    /// Starts a build with the builder's settings (`under_feet` and `overhead` already resolved) over the obstacle
    /// boxes [param boxes] given as (position, size) pairs. Drops any build before it.
    #[allow(clippy::too_many_arguments)]
    #[func]
    fn begin(
        &mut self,
        spacing: f64,
        clearance: f64,
        neighbour_reach: f64,
        under_feet: f64,
        overhead: f64,
        centre_narrow_floors: bool,
        cover_range: f64,
        boxes: PackedVector3Array,
    ) {
        crate::calls::hit("GSSimNavBuild.begin");
        let flat = boxes.as_slice();
        let pairs: Vec<(Vec3, Vec3)> = flat
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&[a, b]| (v3(a), v3(b)))
            .collect();
        let params = Params {
            spacing,
            clearance,
            neighbour_reach,
            under_feet,
            overhead,
            centre_narrow_floors,
            cover_range,
        };
        self.build = Some(Builder::new(params, &pairs));
    }

    /// Places the grid of one floor rectangle (its X and Z) at [param height]; returns the points it placed.
    #[func]
    fn place_floor(&mut self, area: Aabb, height: f64, area_id: i32, point_flags: i32) -> i64 {
        crate::calls::hit("GSSimNavBuild.place_floor");
        let Some(b) = self.build.as_mut() else {
            return 0;
        };
        b.place_floor(
            f64::from(area.position.x),
            f64::from(area.size.x),
            f64::from(area.position.z),
            f64::from(area.size.z),
            height,
            area_id,
            point_flags,
        ) as i64
    }

    /// Places [param points] from index [param from] up to [param to] (loose points on uneven ground), in order.
    #[func]
    fn place_points(
        &mut self,
        points: PackedVector3Array,
        from: i64,
        to: i64,
        max_slope: f64,
        area_id: i32,
        point_flags: i32,
    ) {
        crate::calls::hit("GSSimNavBuild.place_points");
        let Some(b) = self.build.as_mut() else {
            return;
        };
        let all = points.as_slice();
        let to = (to.max(0) as usize).min(all.len());
        let from = (from.max(0) as usize).min(to);
        let list: Vec<Vec3> = all[from..to].iter().map(|&p| v3(p)).collect();
        b.place_points(&list, max_slope, area_id, point_flags);
    }

    /// How many points are placed.
    #[func]
    fn count(&self) -> i64 {
        crate::calls::hit("GSSimNavBuild.count");
        self.build.as_ref().map_or(0, |b| b.positions.len() as i64)
    }

    #[func]
    fn positions(&self) -> PackedVector3Array {
        crate::calls::hit("GSSimNavBuild.positions");
        let Some(b) = self.build.as_ref() else {
            return PackedVector3Array::new();
        };
        b.positions.iter().map(|&p| gd(p)).collect()
    }

    #[func]
    fn areas(&self) -> PackedInt32Array {
        crate::calls::hit("GSSimNavBuild.areas");
        self.build.as_ref().map_or_else(PackedInt32Array::new, |b| {
            PackedInt32Array::from(b.areas.as_slice())
        })
    }

    #[func]
    fn flags(&self) -> PackedInt32Array {
        crate::calls::hit("GSSimNavBuild.flags");
        self.build.as_ref().map_or_else(PackedInt32Array::new, |b| {
            PackedInt32Array::from(b.flags.as_slice())
        })
    }

    /// Per point, the slope its set allowed (0 for a floor point), as the script's `PackedFloat32Array` stores it.
    #[func]
    fn slopes(&self) -> PackedFloat32Array {
        crate::calls::hit("GSSimNavBuild.slopes");
        self.build
            .as_ref()
            .map_or_else(PackedFloat32Array::new, |b| {
                PackedFloat32Array::from(b.slopes.as_slice())
            })
    }

    /// Buckets the placed points for [method edges]; call once after the last point is placed.
    #[func]
    fn index_neighbours(&mut self) {
        crate::calls::hit("GSSimNavBuild.index_neighbours");
        if let Some(b) = self.build.as_mut() {
            b.index_neighbours();
        }
    }

    /// The neighbour edges (pairs, lower index first) from point [param from] up to [param to], in the script's
    /// order, split across [param workers] threads (the same answer at any count).
    #[func]
    fn edges(&self, from: i64, to: i64, workers: i64) -> PackedInt32Array {
        crate::calls::hit("GSSimNavBuild.edges");
        let Some(b) = self.build.as_ref() else {
            return PackedInt32Array::new();
        };
        let pairs = b.edges_parallel(from.max(0) as usize, to.max(0) as usize, threads(workers));
        PackedInt32Array::from(pairs.as_slice())
    }

    /// Whether [param p] is inside an obstacle box grown by the clearance, within the box's height band.
    #[func]
    fn blocked(&self, p: Vector3) -> bool {
        crate::calls::hit("GSSimNavBuild.blocked");
        self.build.as_ref().is_some_and(|b| b.blocked(v3(p)))
    }

    /// Whether a sample on the straight line from [param a] to [param b] is blocked.
    #[func]
    fn crosses(&self, a: Vector3, b: Vector3) -> bool {
        crate::calls::hit("GSSimNavBuild.crosses");
        self.build.as_ref().is_some_and(|x| x.crosses(v3(a), v3(b)))
    }

    /// The cover pass for points [param from] up to [param to]: `{"normals": PackedVector3Array, "has":
    /// PackedByteArray}`, one entry per point. [param point_flags] are the points' flags now; [param no_hide] the
    /// flag bit that rules a point out.
    #[func]
    fn cover(
        &mut self,
        point_flags: PackedInt32Array,
        no_hide: i32,
        from: i64,
        to: i64,
        workers: i64,
    ) -> VarDictionary {
        crate::calls::hit("GSSimNavBuild.cover");
        let mut out = VarDictionary::new();
        let Some(b) = self.build.as_mut() else {
            return out;
        };
        let found = b.cover(
            point_flags.as_slice(),
            no_hide,
            from.max(0) as usize,
            to.max(0) as usize,
            threads(workers),
        );
        let normals: PackedVector3Array = found.iter().map(|&(n, _)| gd(n)).collect();
        let has: PackedByteArray = found.iter().map(|&(_, h)| u8::from(h)).collect();
        out.set("normals", &normals.to_variant());
        out.set("has", &has.to_variant());
        out
    }

    /// The undirected edge list [param edges] (flat pairs) over [param count] points as the script graph's
    /// adjacency: each point index to its neighbours, both ways, in edge order.
    #[func]
    fn adjacency(&self, count: i64, edges: PackedInt32Array) -> VarDictionary {
        crate::calls::hit("GSSimNavBuild.adjacency");
        let lists = graph::adjacency(count.max(0) as usize, edges.as_slice());
        let mut out = VarDictionary::new();
        for i in 0..lists.len() {
            let row: Vec<i32> = lists.of(i).iter().map(|&t| t as i32).collect();
            out.set(i as i64, &PackedInt32Array::from(row.as_slice()));
        }
        out
    }

    /// The strongly connected pieces of the graph a walker has: the edge list [param edges] both ways, without the
    /// edges rising more than [param max_rise] between [param points] (INF cuts none), plus the one-way
    /// [param links] (flat from/to pairs). "component" is each point's piece, "pieces" how many, "reach" which
    /// leads to which as "words" 64-bit words of bits a piece (empty when no edge leaves a piece).
    #[func]
    fn label(
        &self,
        points: PackedVector3Array,
        edges: PackedInt32Array,
        links: PackedInt32Array,
        max_rise: f64,
    ) -> VarDictionary {
        crate::calls::hit("GSSimNavBuild.label");
        let height: Vec<f32> = points.as_slice().iter().map(|p| p.y).collect();
        let both = graph::adjacency(height.len(), edges.as_slice());
        let walk = graph::walkable(&both, &height, max_rise, links.as_slice());
        let (component, pieces) = graph::strong_pieces(&walk);
        let (reach, words) = graph::reach(&walk, &component, pieces);
        let mut out = VarDictionary::new();
        out.set("component", &PackedInt32Array::from(component.as_slice()));
        out.set("pieces", pieces as i64);
        out.set("reach", &PackedInt64Array::from(reach.as_slice()));
        out.set("words", words as i64);
        out
    }

    /// One-way link [param tables] (dictionaries, point to the PackedInt32Array it links to) as the flat from/to
    /// pairs [method label] takes.
    #[func]
    fn link_pairs(&self, tables: VarArray) -> PackedInt32Array {
        crate::calls::hit("GSSimNavBuild.link_pairs");
        let mut out: Vec<i32> = Vec::new();
        for table in tables.iter_shared() {
            for (from, to) in table.to::<VarDictionary>().iter_shared() {
                let from = from.to::<i64>() as i32;
                for &to in to.to::<PackedInt32Array>().as_slice() {
                    out.extend([from, to]);
                }
            }
        }
        PackedInt32Array::from(out.as_slice())
    }

    /// Drops the build's state.
    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimNavBuild.clear");
        self.build = None;
    }

    /// `GSNpcNavBuilder._begin_native` with the library loaded: the builder's passes object (made from `passes`,
    /// `GSNpcNavNativePasses`, the first time) takes its settings and boxes.
    #[func]
    fn begin_native(mut builder: Gd<Object>, mut passes: Gd<godot::classes::Script>) -> bool {
        crate::calls::hit("GSSimNavBuild.begin_native");
        let mut held = builder.get("_native");
        if held.is_nil() {
            held = passes.call("new", &[]);
            builder.set("_native", &held);
        }
        held.call("begin", &[builder.to_variant()]);
        true
    }

    /// `GSNpcNavBuilder._worker_count`: `resolved` workers, at least one.
    #[func]
    fn worker_count(resolved: i64) -> i64 {
        crate::calls::hit("GSSimNavBuild.worker_count");
        resolved.max(1)
    }

    /// `GSNpcNavBuilder._apply_cover`: a cover spot on the builder's data for each point the cover pass marked.
    #[func]
    fn apply_cover(builder: Gd<Object>) {
        crate::calls::hit("GSSimNavBuild.apply_cover");
        let has = builder
            .get("_cover_has")
            .try_to::<PackedByteArray>()
            .unwrap_or_default();
        let normals = builder
            .get("_cover_normal")
            .try_to::<PackedVector3Array>()
            .unwrap_or_default();
        let Ok(Some(mut nav)) = builder.get("_nav").try_to::<Option<Gd<Object>>>() else {
            return;
        };
        let points = nav
            .get("points")
            .try_to::<PackedVector3Array>()
            .unwrap_or_default();
        let marked = has
            .as_slice()
            .iter()
            .zip(points.as_slice().iter().zip(normals.as_slice()))
            .filter(|(mark, _)| **mark != 0)
            .map(|(_, pair)| pair);
        const IN_COVER: i32 = 1;
        if DATA.own(&nav) != 0 {
            for (at, normal) in marked {
                nav.call(
                    "add_cover",
                    &[at.to_variant(), normal.to_variant(), IN_COVER.to_variant()],
                );
            }
            return;
        }
        let mut positions = nav
            .get("cover_positions")
            .try_to::<PackedVector3Array>()
            .unwrap_or_default();
        let mut facing = nav
            .get("cover_normals")
            .try_to::<PackedVector3Array>()
            .unwrap_or_default();
        let mut flags = nav
            .get("cover_flags")
            .try_to::<PackedInt32Array>()
            .unwrap_or_default();
        for (&at, &normal) in marked {
            positions.push(at);
            facing.push(if normal.length_squared() > 0.0 {
                normal.normalized()
            } else {
                Vector3::FORWARD
            });
            flags.push(IN_COVER);
        }
        nav.set("cover_positions", &positions.to_variant());
        nav.set("cover_normals", &facing.to_variant());
        nav.set("cover_flags", &flags.to_variant());
    }

    /// The bridge candidates of `GSNpcNavLinks`: pairs of `points` within `gap` in different pieces (`parent`, a
    /// union-find), no further apart in height than the floor or slope allows and with nothing between, as
    /// `(distance, i, j)`, shortest first.
    #[func]
    fn bridge_pairs(
        &self,
        points: PackedVector3Array,
        parent: PackedInt32Array,
        slopes: PackedFloat32Array,
        spacing: f64,
        gap: f64,
    ) -> PackedVector3Array {
        crate::calls::hit("GSSimNavBuild.bridge_pairs");
        let p = points.as_slice();
        let parent = parent.as_slice();
        let slopes = slopes.as_slice();
        let Some(build) = self.build.as_ref() else {
            return PackedVector3Array::new();
        };
        if parent.len() != p.len() || slopes.len() != p.len() || gap <= 0.0 {
            return PackedVector3Array::new();
        }
        let piece = |mut i: usize| {
            while parent[i] as usize != i {
                i = parent[i] as usize;
            }
            i
        };
        let pieces: Vec<usize> = (0..p.len()).map(piece).collect();
        let cell = |v: Vector3| {
            let c = |x: f32| (f64::from(x) / gap).floor() as i64;
            (c(v.x), c(v.y), c(v.z))
        };
        let mut grid: std::collections::HashMap<(i64, i64, i64), Vec<usize>> = Default::default();
        for (i, &v) in p.iter().enumerate() {
            grid.entry(cell(v)).or_default().push(i);
        }
        let mut found = Vec::new();
        for (i, &a) in p.iter().enumerate() {
            let (x, y, z) = cell(a);
            for (dx, dy, dz) in (0..27).map(|n| (n / 9 - 1, n / 3 % 3 - 1, n % 3 - 1)) {
                for &j in grid.get(&(x + dx, y + dy, z + dz)).into_iter().flatten() {
                    let b = p[j];
                    if j <= i || pieces[i] == pieces[j] || f64::from(a.distance_to(b)) > gap {
                        continue;
                    }
                    let rise = if slopes[i] <= 0.0 || slopes[j] <= 0.0 {
                        spacing * 0.5
                    } else {
                        let flat = Vector2::new(a.x - b.x, a.z - b.z).length();
                        f64::from(slopes[i].min(slopes[j])) * f64::from(flat)
                    };
                    if f64::from((a.y - b.y).abs()) > rise || build.crosses(v3(a), v3(b)) {
                        continue;
                    }
                    found.push(Vector3::new(a.distance_to(b), i as f32, j as f32));
                }
            }
        }
        found.sort_by(|a, b| {
            a.x.total_cmp(&b.x)
                .then(a.y.total_cmp(&b.y))
                .then(a.z.total_cmp(&b.z))
        });
        PackedVector3Array::from(found.as_slice())
    }
}
