//! Graph construction for a navigation annotation job. Each slice commits
//! packed arrays once, keeping the original polygon and sample order.
use crate::stock::Stock;
use godot::{
    classes::{AStar3D, NavigationMesh, Time},
    prelude::*,
};
mod border;
mod cover;
mod finish;
mod islands;
pub(crate) mod survey;
type Obj = Gd<Object>;
const PHASES: [&str; 10] = [
    "polygons",
    "edges",
    "border",
    "islands",
    "watchers",
    "spots",
    "pick",
    "routes",
    "chokepoints",
    "finish",
];
static ANNOTATOR: Stock = Stock::new(
    "gs_npc_ai_nav_annotator.gd",
    &[
        "_step_polygons",
        "_step_edges",
        "_step_border",
        "_step_islands",
        "_step_watchers",
        "_step_spots",
        "_step_pick",
        "_step_routes",
        "_step_chokepoints",
        "_step_finish",
        "_complete",
        "_add_triangle",
        "_add_border",
        "_cache_triangle",
        "_next_phase",
        "_union",
        "_find",
    ],
);

fn now() -> i64 {
    Time::singleton().get_ticks_usec() as i64
}
fn int(job: &Obj, name: &str) -> i64 {
    job.get(name).to()
}
fn real(job: &Obj, name: &str) -> f64 {
    job.get(name).to()
}
fn set(job: &mut Obj, name: &str, value: impl ToGodot) {
    job.set(name, &value.to_variant())
}

fn advance(job: &mut Obj) {
    let phase = int(job, "_phase") as usize;
    let at = now();
    let ms = (at - int(job, "_phase_started_us")) as f64 / 1000.;
    let mut times = job.get("_phase_us").to::<VarDictionary>();
    times.set(PHASES[phase], (ms * 10.).round() / 10.);
    set(job, "_phase_started_us", at);
    set(job, "_phase", phase as i64 + 1);
    set(job, "_cursor", 0i64);
}

fn key(a: Vector3, b: Vector3) -> GString {
    let quantize = |v: Vector3| [v.x, v.y, v.z].map(|n| (f64::from(n) * 100.).round() as i32);
    let (mut a, mut b) = (quantize(a), quantize(b));
    if b < a {
        std::mem::swap(&mut a, &mut b);
    }
    GString::from(&format!(
        "{},{},{}|{},{},{}",
        a[0], a[1], a[2], b[0], b[1], b[2]
    ))
}

fn grid(table: &mut VarDictionary, lo: Vector2, hi: Vector2, index: i32) {
    let cell = |x: f32| (x / 2.).floor() as i32;
    for x in cell(lo.x)..=cell(hi.x) {
        for z in cell(lo.y)..=cell(hi.y) {
            let point = Vector2i::new(x, z);
            let mut bucket = table
                .get(point)
                .map_or_else(PackedInt32Array::new, |v| v.to());
            bucket.push(index);
            table.set(point, &bucket);
        }
    }
}

struct Triangles {
    rows: VarArray,
    grid: VarDictionary,
    total: f64,
    areas: PackedFloat32Array,
    edges: PackedVector2Array,
    numbers: PackedFloat64Array,
    polygons: PackedInt32Array,
}

impl Triangles {
    fn read(job: &Obj) -> Self {
        Self {
            rows: job.get("_tris").to(),
            grid: job.get("_tri_grid").to(),
            total: real(job, "_total_area"),
            areas: job.get("_tri_area").to(),
            edges: job.get("_tri_edges").to(),
            numbers: job.get("_tri_num").to(),
            polygons: job.get("_tri_poly").to(),
        }
    }

    fn add(&mut self, a: Vector3, b: Vector3, c: Vector3, polygon: i32) {
        let index = self.rows.len() as i32;
        self.rows.push(&varray![a, b, c, polygon].to_variant());
        let lo = Vector2::new(a.x.min(b.x.min(c.x)), a.z.min(b.z.min(c.z)));
        let hi = Vector2::new(a.x.max(b.x.max(c.x)), a.z.max(b.z.max(c.z)));
        let x = Vector2::new(c.x - a.x, c.z - a.z);
        let y = Vector2::new(b.x - a.x, b.z - a.z);
        let (xx, xy, yy) = (
            f64::from(x.dot(x)),
            f64::from(x.dot(y)),
            f64::from(y.dot(y)),
        );
        let determinant = xx * yy - xy * xy;
        let margin = if determinant >= 1e-3 * xx * yy {
            0.05 * f64::from((hi.x - lo.x).max(hi.y - lo.y)) + 0.05
        } else {
            f64::NAN
        };
        self.edges.push(x);
        self.edges.push(y);
        self.numbers.extend([
            f64::from(lo.x) - margin,
            f64::from(hi.x) + margin,
            f64::from(lo.y) - margin,
            f64::from(hi.y) + margin,
            f64::from(a.x),
            f64::from(a.y),
            f64::from(a.z),
            xx,
            xy,
            yy,
            if determinant.abs() < 1e-9 {
                0.
            } else {
                determinant
            },
            f64::from(c.y) - f64::from(a.y),
            f64::from(b.y) - f64::from(a.y),
        ]);
        self.polygons.push(polygon);
        self.total += f64::from((b - a).cross(c - a).length()) * 0.5;
        self.areas.push(self.total as f32);
        grid(&mut self.grid, lo, hi, index);
    }

    fn store(self, job: &mut Obj) {
        set(job, "_total_area", self.total);
        set(job, "_tri_area", self.areas);
        set(job, "_tri_edges", self.edges);
        set(job, "_tri_num", self.numbers);
        set(job, "_tri_poly", self.polygons);
    }
}

fn polygons(job: &mut Obj) {
    let mesh = job.get("_mesh").to::<Gd<NavigationMesh>>();
    let mut graph = job.get("_graph").to::<Gd<AStar3D>>();
    let count = mesh.get_polygon_count() as usize;
    let cursor = int(job, "_cursor") as usize;
    let end = (cursor + int(job, "slice") as usize * 8).min(count);
    let mut parents = job.get("_island_parent").to::<PackedInt32Array>();
    let mut centres = job.get("_centres").to::<PackedVector3Array>();
    let mut edges = job.get("_edges").to::<VarDictionary>();
    let mut triangles = Triangles::read(job);
    let vertices = if cursor == 0 {
        let vertices = mesh.get_vertices();
        parents.resize(count);
        set(job, "_vertices", vertices.clone());
        vertices
    } else {
        job.get("_vertices").to::<PackedVector3Array>()
    };
    for i in cursor..end {
        parents[i] = i as i32;
        let vertices_of = mesh.get_polygon(i as i32);
        let ids = vertices_of.as_slice();
        let mut centre = Vector3::ZERO;
        for &id in ids {
            centre += vertices[id as usize];
        }
        centre /= ids.len().max(1) as f32;
        centres.push(centre);
        graph.add_point(i as i64, centre);
        for pair in ids.get(1..).unwrap_or_default().windows(2) {
            triangles.add(
                vertices[ids[0] as usize],
                vertices[pair[0] as usize],
                vertices[pair[1] as usize],
                i as i32,
            );
        }
        for j in 0..ids.len() {
            let a = ids[j];
            let b = ids[(j + 1) % ids.len()];
            let id = key(vertices[a as usize], vertices[b as usize]);
            if let Some(row) = edges.get(&id) {
                row.to::<VarArray>().push(&(i as i64).to_variant());
            } else {
                edges.set(&id, &varray![i as i64, a, b]);
            }
        }
    }
    triangles.store(job);
    set(job, "_centres", centres);
    set(job, "_island_parent", parents);
    set(job, "_cursor", end as i64);
    if end == count {
        set(job, "_edge_keys", edges.keys_array());
        advance(job);
    }
}

fn root(parents: &mut PackedInt32Array, mut node: usize) -> usize {
    while parents[node] as usize != node {
        let next = parents[parents[node] as usize];
        parents[node] = next;
        node = next as usize;
    }
    node
}

struct Border {
    rows: VarArray,
    grid: VarDictionary,
    samples: VarArray,
    spacing: f64,
}

impl Border {
    fn add(&mut self, a: Vector3, b: Vector3, centre: Vector3, polygon: i64) {
        let index = self.rows.len() as i32;
        self.rows.push(&varray![a, b].to_variant());
        let lo = Vector2::new(a.x.min(b.x), a.z.min(b.z));
        let hi = Vector2::new(a.x.max(b.x), a.z.max(b.z));
        grid(&mut self.grid, lo, hi, index);
        let along = Vector3::new(b.x - a.x, 0., b.z - a.z);
        let length = along.length();
        if length < 0.05 {
            return;
        }
        let mut normal = Vector3::new(along.z, 0., -along.x) / length;
        if normal.dot(centre - (a + b) * 0.5) > 0. {
            normal = -normal;
        }
        let count = (f64::from(length) / self.spacing).round().max(1.) as usize;
        for k in 0..count {
            let point = a.lerp(b, (k as f32 + 0.5) / count as f32);
            self.samples
                .push(&varray![point, normal, polygon].to_variant());
        }
    }
}

fn edges(job: &mut Obj) {
    let mut graph = job.get("_graph").to::<Gd<AStar3D>>();
    let keys = job.get("_edge_keys").to::<VarArray>();
    let vertices = job.get("_vertices").to::<PackedVector3Array>();
    let centres = job.get("_centres").to::<PackedVector3Array>();
    let edges = job.get("_edges").to::<VarDictionary>();
    let mut parents = job.get("_island_parent").to::<PackedInt32Array>();
    let mut portals = job.get("_portals").to::<VarDictionary>();
    let mut border = Border {
        rows: job.get("_border").to(),
        grid: job.get("_border_grid").to(),
        samples: job.get("_samples").to(),
        spacing: real(job, "sample_spacing"),
    };
    let cursor = int(job, "_cursor") as usize;
    let end = (cursor + int(job, "slice") as usize * 8).min(keys.len());
    for i in cursor..end {
        let row = edges.at(&keys.at(i)).to::<VarArray>();
        let p = row.at(0).to::<i64>();
        let a = vertices[row.at(1).to::<i64>() as usize];
        let b = vertices[row.at(2).to::<i64>() as usize];
        if row.len() == 3 {
            border.add(a, b, centres[p as usize], p);
            continue;
        }
        let q = row.at(3).to::<i64>();
        if p == q {
            continue;
        }
        if !graph.are_points_connected(p, q) {
            graph.connect_points(p, q);
        }
        let x = root(&mut parents, p as usize);
        let y = root(&mut parents, q as usize);
        if x != y {
            parents[x.max(y)] = x.min(y) as i32;
        }
        portals.set(
            Vector2i::new(p.min(q) as i32, p.max(q) as i32),
            (a + b) * 0.5,
        );
    }
    set(job, "_island_parent", parents);
    set(job, "_cursor", end as i64);
    if end == keys.len() {
        advance(job);
    }
}

fn slice(job: &mut Obj) -> bool {
    if !ANNOTATOR.extends(job) || ANNOTATOR.own(job) != 0 {
        return false;
    }
    match int(job, "_phase") {
        0 => polygons(job),
        1 => edges(job),
        2 => border::classify(job),
        3 => islands::step(job),
        4 => cover::watchers(job),
        5 => border::spots(job),
        6 => cover::pick(job),
        7 => cover::routes(job),
        8 => cover::chokes(job),
        9 => finish::slice(job),
        _ => return false,
    }
    true
}

/// A job owns its mutable geometry while a slice runs. Preserve GSJob's
/// nested lock and defer a finished notification until the outer release.
pub(crate) fn step(job: &mut Obj) -> bool {
    static HOOKS: Stock = Stock::new(
        "gs_npc_ai_nav_annotator.gd",
        &["step", "_step", "_enter", "_leave"],
    );
    if !HOOKS.extends(job)
        || HOOKS.own(job) != 0
        || int(job, "state") != 1
        || job.get("cancel_requested").booleanize()
        || !matches!(int(job, "_phase"), 0..=9)
    {
        return job.call("step", &[]).booleanize();
    }
    let Some(mut lock) = job.get("_lock").try_to::<Obj>().ok() else {
        return job.call("step", &[]).booleanize();
    };
    lock.call("lock", &[]);
    let held = int(job, "_held");
    set(job, "_held", held + 1);
    let start = now();
    set(job, "_step_began_us", start);
    let phase = int(job, "_phase");
    let ran = slice(job);
    let elapsed = (now() - start) as f64 / 1000.;
    if ran && elapsed > real(job, "_slowest_ms") {
        set(job, "_slowest_ms", elapsed);
        set(job, "_slowest_phase", PHASES[phase as usize]);
    }
    let complete = ran && int(job, "_phase") == 10;
    if complete {
        finish::complete(job);
    }
    set(job, "_held", held);
    let result = if held == 0 {
        let result = job.get("_unsent");
        job.set("_unsent", &Variant::nil());
        result
    } else {
        Variant::nil()
    };
    lock.call("unlock", &[]);
    if !result.is_nil() {
        job.emit_signal("finished", &[result]);
    }
    if complete {
        return false;
    }
    ran || job.call("step", &[]).booleanize()
}

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimNpcAiAnnotator {}

#[godot_api]
impl GSSimNpcAiAnnotator {
    #[func]
    fn polygons(mut job: Obj) {
        polygons(&mut job)
    }
    #[func]
    fn border(mut job: Obj) {
        border::classify(&mut job);
    }
    #[func]
    fn keep_link(mut job: Obj, from: Vector3, to: Vector3) -> bool {
        border::worthwhile(&mut job, from, to)
    }
    #[func]
    fn islands(mut job: Obj) {
        islands::step(&mut job);
    }
    #[func]
    fn watchers(mut job: Obj) {
        cover::watchers(&mut job);
    }
    #[func]
    fn pick(mut job: Obj) {
        cover::pick(&mut job);
    }
    #[func]
    fn routes(mut job: Obj) {
        cover::routes(&mut job);
    }
    #[func]
    fn chokes(mut job: Obj) {
        cover::chokes(&mut job);
    }
    #[func]
    fn spots(mut job: Obj) {
        border::spots(&mut job);
    }
    #[func]
    fn finish_slice(mut job: Obj) {
        finish::slice(&mut job);
    }
    #[func]
    fn complete(mut job: Obj) {
        finish::complete(&mut job);
    }
    #[func]
    fn edges(mut job: Obj) {
        edges(&mut job)
    }
}
