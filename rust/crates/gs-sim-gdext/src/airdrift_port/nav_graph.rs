//! `GSSimAirdriftNav`: the graph and the search behind Airdrift's bot routes
//! (`game/airdrift_bot_nav.gd`): the walkable mesh's polygons joined by their shared edges, the
//! annotator's links as nodes of their own, the way from the spawn to the goal and its thinning
//! into route points.
//!
//! The script keeps what is the game's: the bake and the annotator, the weights, and the rule
//! about where no bot may go (it answers `load`'s centres and the links' ends with one mask each).

use std::collections::HashMap;

use godot::builtin::AnyArray;
use godot::classes::{AStar3D, NavigationMesh};
use godot::prelude::*;

/// Metres within which a spawn off the mesh still takes the nearest polygon.
const SPAWN_REACH: f32 = 8.0;
/// A floor this far under or over a point is not the floor it stands on, metres.
const FLOOR: f64 = 1.0;

struct Link {
    id: i64,
    from: Vector3,
    to: Vector3,
    kind: i64,
}

/// Metres apart seen from above.
fn flat(a: Vector3, b: Vector3) -> f32 {
    Vector2::new(a.x - b.x, a.z - b.z).length()
}

#[allow(clippy::cast_possible_truncation)] // a bucket index
fn bucket(v: f32, grid: f64) -> i32 {
    (f64::from(v) / grid).floor() as i32
}

#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub(super) struct GSSimAirdriftNav {
    vertices: Vec<Vector3>,
    polygons: Vec<Vec<usize>>,
    centres: Vec<Vector3>,
    blocked: Vec<bool>,
    adjacent: Vec<Vec<usize>>,
    buckets: HashMap<(i32, i32), Vec<usize>>,
    linked: Vec<Link>,
    graph: Option<Gd<AStar3D>>,
    grid: f64,
    snap: f32,
}

impl GSSimAirdriftNav {
    /// Polygon `i`'s floor under `at` seen from above, or None when `at` is not over it.
    fn height_in(&self, i: usize, at: Vector3) -> Option<f64> {
        let polygon = &self.polygons[i];
        let point = |v: usize| {
            let p = self.vertices[v];
            (f64::from(p.x), f64::from(p.y), f64::from(p.z))
        };
        let a = point(*polygon.first()?);
        let (x, z) = (f64::from(at.x), f64::from(at.z));
        for k in 1..polygon.len().saturating_sub(1) {
            let b = point(polygon[k]);
            let c = point(polygon[k + 1]);
            let d = (b.2 - c.2) * (a.0 - c.0) + (c.0 - b.0) * (a.2 - c.2);
            if d.abs() < 0.000_001 {
                continue;
            }
            let u = ((b.2 - c.2) * (x - c.0) + (c.0 - b.0) * (z - c.2)) / d;
            let v = ((c.2 - a.2) * (x - c.0) + (a.0 - c.0) * (z - c.2)) / d;
            if u >= -0.01 && v >= -0.01 && u + v <= 1.01 {
                return Some(u * a.1 + v * b.1 + (1.0 - u - v) * c.1);
            }
        }
        None
    }

    /// The polygons in the nine buckets round `at`, in the order the buckets hold them.
    fn around(&self, at: Vector3) -> impl Iterator<Item = usize> + '_ {
        let (cx, cz) = (bucket(at.x, self.grid), bucket(at.z, self.grid));
        (-1..2)
            .flat_map(move |dx| (-1..2).map(move |dz| (cx + dx, cz + dz)))
            .filter_map(|key| self.buckets.get(&key))
            .flatten()
            .copied()
    }

    /// The polygon under `at`, or else the nearest centre within the snap.
    fn polygon_at(&self, at: Vector3) -> Option<usize> {
        let mut best = None;
        let mut best_dy = FLOOR;
        for i in self.around(at) {
            if let Some(height) = self.height_in(i, at) {
                let dy = (f64::from(at.y) - height).abs();
                if dy < best_dy {
                    best_dy = dy;
                    best = Some(i);
                }
            }
        }
        if best.is_some() {
            return best;
        }
        let mut near = self.snap;
        for i in self.around(at) {
            let c = self.centres[i];
            let d = flat(c, at);
            if d < near && (c.y - at.y).abs() < self.snap {
                near = d;
                best = Some(i);
            }
        }
        best
    }

    /// Every polygon `from` reaches over walks and links, in the order it is reached.
    fn reachable(&self, from: usize) -> (Vec<usize>, Vec<bool>) {
        let mut seen = vec![false; self.polygons.len()];
        seen[from] = true;
        let mut queue = vec![from];
        let mut head = 0;
        while head < queue.len() {
            let at = queue[head];
            head += 1;
            for &next in &self.adjacent[at] {
                if !seen[next] && !self.blocked[next] {
                    seen[next] = true;
                    queue.push(next);
                }
            }
        }
        (queue, seen)
    }
}

/// Douglas-Peucker: the points a polyline needs to stay within `tolerance` of itself.
fn thin(line: &[Vector3], tolerance: f32) -> Vec<Vector3> {
    let mut keep = vec![false; line.len()];
    keep[0] = true;
    keep[line.len() - 1] = true;
    let mut stack = vec![(0, line.len() - 1)];
    while let Some((first, last)) = stack.pop() {
        let mut far = None;
        let mut far_d = tolerance;
        let (a, b) = (line[first], line[last]);
        let n = b - a;
        let l2 = n.length_squared();
        for (i, &point) in line.iter().enumerate().take(last).skip(first + 1) {
            let seg = if l2 < 1e-20 {
                a
            } else {
                a + n * (n.dot(point - a) / l2).clamp(0.0, 1.0)
            };
            let d = seg.distance_to(point);
            if d > far_d {
                far_d = d;
                far = Some(i);
            }
        }
        if let Some(far) = far {
            keep[far] = true;
            stack.push((first, far));
            stack.push((far, last));
        }
    }
    line.iter()
        .zip(keep)
        .filter_map(|(p, kept)| kept.then_some(*p))
        .collect()
}

fn point(at: Vector3, radius: f64, walk: bool, hop: bool) -> VarDictionary {
    let mut out = VarDictionary::new();
    out.set("at", at);
    out.set("radius", radius);
    out.set("max", 0.0_f64);
    out.set("walk", walk);
    out.set("hop", hop);
    out.set("land", true);
    out.set("door", false);
    out
}

fn setting(settings: &VarDictionary, key: &str) -> f64 {
    settings
        .get(key)
        .and_then(|v| v.try_to_relaxed::<f64>().ok())
        .unwrap_or(0.0)
}

#[godot_api]
impl GSSimAirdriftNav {
    /// Reads `mesh` and returns each polygon's centre, for the script's rule to judge.
    #[func]
    #[allow(clippy::cast_precision_loss)] // a polygon's corner count
    fn load(&mut self, mesh: Gd<NavigationMesh>) -> PackedVector3Array {
        crate::calls::hit("GSSimAirdriftNav.load");
        self.vertices = mesh.get_vertices().as_slice().to_vec();
        let count = mesh.get_polygon_count();
        self.polygons = (0..count)
            .map(|i| {
                mesh.clone()
                    .get_polygon(i)
                    .as_slice()
                    .iter()
                    .filter_map(|&v| usize::try_from(v).ok())
                    .filter(|&v| v < self.vertices.len())
                    .collect()
            })
            .collect();
        self.centres = self
            .polygons
            .iter()
            .map(|polygon| {
                let sum = polygon
                    .iter()
                    .fold(Vector3::ZERO, |sum, &v| sum + self.vertices[v]);
                sum / (polygon.len().max(1) as f32)
            })
            .collect();
        PackedVector3Array::from(self.centres.as_slice())
    }

    /// Joins the loaded polygons and `links` into the graph. `blocked` is one byte per polygon,
    /// `link_blocked` one per link (the script's rule at either end). `settings` holds `grid` and
    /// `snap`, and `weights` maps each followed link kind to its cost. Returns the links joined.
    #[func]
    fn build(
        &mut self,
        blocked: PackedByteArray,
        links: AnyArray,
        link_blocked: PackedByteArray,
        weights: VarDictionary,
        settings: VarDictionary,
    ) -> i64 {
        crate::calls::hit("GSSimAirdriftNav.build");
        self.grid = setting(&settings, "grid").max(0.01);
        #[allow(clippy::cast_possible_truncation)]
        {
            self.snap = setting(&settings, "snap") as f32;
        }
        let count = self.polygons.len();
        self.blocked = (0..count)
            .map(|i| blocked.get(i).is_some_and(|b| b != 0))
            .collect();
        self.adjacent = vec![Vec::new(); count];
        self.buckets.clear();
        self.linked.clear();

        let mut graph = AStar3D::new_gd();
        let nodes = i64::try_from(count + links.len()).unwrap_or(0);
        if nodes > 0 {
            graph.reserve_space(nodes);
        }

        // Vertices at one place get one id, so two polygons meeting along an edge are
        // neighbours whether or not the bake shared a vertex index.
        let mut seen: HashMap<(i64, i64, i64), usize> = HashMap::new();
        #[allow(clippy::cast_possible_truncation)]
        let cell = |v: f32| (f64::from(v) * 50.0).round() as i64;
        let canon: Vec<usize> = self
            .vertices
            .iter()
            .enumerate()
            .map(|(i, v)| *seen.entry((cell(v.x), cell(v.y), cell(v.z))).or_insert(i))
            .collect();

        let mut owners: HashMap<(usize, usize), usize> = HashMap::new();
        for i in 0..count {
            let id = i as i64;
            graph.add_point(id, self.centres[i]);
            if self.blocked[i] {
                graph.set_point_disabled(id);
            }
            let polygon = &self.polygons[i];
            for k in 0..polygon.len() {
                let a = canon[polygon[k]];
                let b = canon[polygon[(k + 1) % polygon.len()]];
                let key = (a.min(b), a.max(b));
                if let Some(&other) = owners.get(&key) {
                    if other != i && !graph.are_points_connected(id, other as i64) {
                        graph.connect_points(id, other as i64);
                        self.adjacent[i].push(other);
                        self.adjacent[other].push(i);
                    }
                } else {
                    owners.insert(key, i);
                }
            }
        }

        for (i, polygon) in self.polygons.iter().enumerate() {
            if polygon.is_empty() {
                continue;
            }
            let mut lo = (f32::INFINITY, f32::INFINITY);
            let mut hi = (f32::NEG_INFINITY, f32::NEG_INFINITY);
            for &v in polygon {
                let p = self.vertices[v];
                lo = (lo.0.min(p.x), lo.1.min(p.z));
                hi = (hi.0.max(p.x), hi.1.max(p.z));
            }
            for cx in bucket(lo.0, self.grid)..=bucket(hi.0, self.grid) {
                for cz in bucket(lo.1, self.grid)..=bucket(hi.1, self.grid) {
                    self.buckets.entry((cx, cz)).or_default().push(i);
                }
            }
        }

        for (index, value) in links.iter_shared().enumerate() {
            let Ok(link) = value.try_to::<VarDictionary>() else {
                continue;
            };
            let kind = link.get("kind").and_then(|v| v.try_to::<i64>().ok());
            let from = link.get("from").and_then(|v| v.try_to::<Vector3>().ok());
            let to = link.get("to").and_then(|v| v.try_to::<Vector3>().ok());
            let (Some(kind), Some(from), Some(to)) = (kind, from, to) else {
                continue;
            };
            let Some(weight) = weights
                .get(kind)
                .and_then(|v| v.try_to_relaxed::<f32>().ok())
            else {
                continue;
            };
            if link_blocked.get(index).is_some_and(|b| b != 0) {
                continue;
            }
            let (Some(a), Some(b)) = (self.polygon_at(from), self.polygon_at(to)) else {
                continue;
            };
            if a == b || self.blocked[a] || self.blocked[b] {
                continue;
            }
            let id = (count + index) as i64;
            graph
                .add_point_ex(id, (from + to) * 0.5)
                .weight_scale(weight)
                .done();
            graph
                .connect_points_ex(a as i64, id)
                .bidirectional(false)
                .done();
            graph
                .connect_points_ex(id, b as i64)
                .bidirectional(false)
                .done();
            self.adjacent[a].push(b);
            self.linked.push(Link { id, from, to, kind });
        }
        self.graph = Some(graph);
        self.linked.len() as i64
    }

    /// The way from `start` to `goal`, or to the reachable polygon nearest it. `settings` holds
    /// the link kinds `drop` and `gap`, `tolerance`, and the radii `walk`, `ledge` and `landing`.
    /// Returns `failure` (empty when planned), `points`, `reachable` and `reached_goal`.
    #[func]
    fn plan(&mut self, start: Vector3, goal: Vector3, settings: VarDictionary) -> VarDictionary {
        crate::calls::hit("GSSimAirdriftNav.plan");
        let mut out = VarDictionary::new();
        out.set("failure", "");
        out.set("points", &VarArray::new());
        out.set("reachable", 0_i64);
        out.set("reached_goal", false);

        let mut from = self.polygon_at(start);
        if from.is_none() {
            let mut best = SPAWN_REACH;
            for (i, c) in self.centres.iter().enumerate() {
                let d = c.distance_to(start);
                if d < best {
                    best = d;
                    from = Some(i);
                }
            }
        }
        let (Some(from), Some(graph)) = (from, self.graph.clone()) else {
            let nearest = self
                .centres
                .iter()
                .fold(f32::INFINITY, |n, c| n.min(c.distance_to(start)));
            let why = format!(
                "the spawn is not on the mesh (start {start}, {} polygons, nearest centre {nearest:.2} m, {} buckets)",
                self.polygons.len(),
                self.buckets.len()
            );
            out.set("failure", why.as_str());
            return out;
        };

        let under_goal = self.polygon_at(goal);
        let (order, seen) = self.reachable(from);
        out.set("reachable", order.len() as i64);
        let reached = under_goal.filter(|&i| seen[i]);
        out.set("reached_goal", reached.is_some());
        let target = reached.or_else(|| {
            let mut best = None;
            let mut best_d = f64::INFINITY;
            for &i in &order {
                let c = self.centres[i];
                let d = f64::from(flat(c, goal)) + f64::from((c.y - goal.y).abs()) * 0.25;
                if d < best_d {
                    best_d = d;
                    best = Some(i);
                }
            }
            best
        });
        let Some(target) = target else {
            out.set("failure", "nothing reachable");
            return out;
        };

        let graph = graph;
        let ids = graph.get_id_path(from as i64, target as i64);
        let drop_kind = setting(&settings, "drop") as i64;
        let gap_kind = setting(&settings, "gap") as i64;
        #[allow(clippy::cast_possible_truncation)]
        let tolerance = setting(&settings, "tolerance") as f32;
        let walk_radius = setting(&settings, "walk");
        let ledge_radius = setting(&settings, "ledge");
        let landing_radius = setting(&settings, "landing");

        let mut points = VarArray::new();
        let mut walk: Vec<Vector3> = Vec::new();
        let flush = |walk: &[Vector3], points: &mut VarArray| {
            if walk.len() < 2 {
                return;
            }
            for p in thin(walk, tolerance) {
                points.push(&point(p, walk_radius, false, false).to_variant());
            }
        };
        let count = self.polygons.len() as i64;
        for &id in ids.as_slice() {
            if id < count {
                if let Ok(i) = usize::try_from(id) {
                    walk.push(self.centres[i]);
                }
                continue;
            }
            let Some(link) = self.linked.iter().find(|l| l.id == id) else {
                continue;
            };
            flush(&walk, &mut points);
            let ledge = point(link.from, ledge_radius, false, link.kind == gap_kind);
            points.push(&ledge.to_variant());
            let landing = point(link.to, landing_radius, link.kind == drop_kind, false);
            points.push(&landing.to_variant());
            walk.clear();
        }
        flush(&walk, &mut points);
        out.set("points", &points);
        out
    }
}
