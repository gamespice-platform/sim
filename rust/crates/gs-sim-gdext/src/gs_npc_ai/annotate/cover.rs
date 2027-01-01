//! The same seeded draws and ordered portal crossings as the annotation job.
use super::{
    Obj, Stock, advance,
    border::{Mesh, out},
    int, real, root, set,
};
use godot::prelude::*;
use std::collections::HashSet;

struct Samples {
    stream: Obj,
    areas: PackedFloat32Array,
    kept: PackedInt32Array,
    triangles: VarArray,
}

impl Samples {
    fn read(job: &Obj) -> Self {
        let kept = job.get("_kept_tris").to::<PackedInt32Array>();
        let areas = job
            .get(if kept.is_empty() {
                "_tri_area"
            } else {
                "_kept_area"
            })
            .to();
        Self {
            stream: job.get("_rng").to(),
            areas,
            kept,
            triangles: job.get("_tris").to(),
        }
    }

    fn unit(&mut self) -> f64 {
        crate::random::next_unit(&mut self.stream)
    }

    fn point(&mut self) -> Vector3 {
        let Some(total) = self.areas.as_slice().last().copied() else {
            return Vector3::ZERO;
        };
        let draw = self.unit() * f64::from(total);
        let index = self
            .areas
            .as_slice()
            .partition_point(|&area| f64::from(area) < draw)
            .min(self.areas.len() - 1);
        let index = if self.kept.is_empty() {
            index
        } else {
            self.kept[index] as usize
        };
        let row = self.triangles.at(index).to::<VarArray>();
        let (mut u, mut v) = (self.unit(), self.unit());
        if u + v > 1. {
            u = 1. - u;
            v = 1. - v;
        }
        let a = row.at(0).to::<Vector3>();
        a + (row.at(1).to::<Vector3>() - a) * u as f32 + (row.at(2).to::<Vector3>() - a) * v as f32
    }
}

fn cell(at: Vector3, space: f32) -> Vector3i {
    Vector3i::new(
        (at.x / space).floor() as i32,
        (at.y / space).floor() as i32,
        (at.z / space).floor() as i32,
    )
}

fn crowds(grid: &VarDictionary, at: Vector3, origin: Vector3i, spacing: f32) -> bool {
    for x in -1..=1 {
        for y in -1..=1 {
            for z in -1..=1 {
                if let Some(bucket) = grid.get(origin + Vector3i::new(x, y, z))
                    && bucket
                        .to::<VarArray>()
                        .iter_shared()
                        .any(|other| other.to::<Vector3>().distance_to(at) < spacing)
                {
                    return true;
                }
            }
        }
    }
    false
}

pub(super) fn watchers(job: &mut Obj) {
    let mut samples = Samples::read(job);
    let cursor = int(job, "_cursor") as usize;
    if cursor == 0 {
        let mut positions = job.get("_watchers").to::<PackedVector3Array>();
        let eye = Vector3::UP * real(job, "eye_height") as f32;
        for _ in 0..int(job, "watchers") {
            positions.push(samples.point() + eye);
        }
        set(job, "_watchers", positions);
        set(job, "_thin_kept", VarArray::new());
        set(job, "_thin_cells", VarDictionary::new());
    }
    let spacing = real(job, "spot_spacing") as f32 * 0.4;
    let walls = job.get("_wall_samples").to::<VarArray>();
    let end = (cursor + int(job, "slice") as usize * 4).min(walls.len());
    let mut parents = job.get("_island_parent").to::<PackedInt32Array>();
    let islands = job.get("_kept").to::<VarDictionary>();
    let mut kept = job.get("_thin_kept").to::<VarArray>();
    let mut grid = job.get("_thin_cells").to::<VarDictionary>();
    for i in cursor..end {
        let raw = walls.at(i);
        let row = raw.to::<VarArray>();
        if !islands.contains_key(root(&mut parents, row.at(2).to::<i64>() as usize) as i64) {
            continue;
        }
        let at = row.at(0).to::<Vector3>();
        let origin = cell(at, spacing);
        if crowds(&grid, at, origin, spacing) {
            continue;
        }
        kept.push(&raw);
        let mut bucket = grid.get(origin).map_or_else(VarArray::new, |v| v.to());
        bucket.push(&at.to_variant());
        grid.set(origin, &bucket);
    }
    set(job, "_island_parent", parents);
    set(job, "_cursor", end as i64);
    if end < walls.len() {
        return;
    }
    let limit = int(job, "max_candidates").max(0) as usize;
    if kept.len() > limit {
        let mut thin = VarArray::new();
        let stride = kept.len() as f64 / limit.max(1) as f64;
        let mut point = samples.unit() * stride;
        while (point as usize) < kept.len() && thin.len() < limit {
            thin.push(&kept.at(point as usize));
            point += stride;
        }
        kept = thin;
    }
    set(job, "_wall_samples", kept);
    set(job, "_thin_kept", VarArray::new());
    set(job, "_thin_cells", VarDictionary::new());
    advance(job);
}

fn before(scores: &PackedFloat64Array, a: usize, b: usize) -> bool {
    scores[a] > scores[b] || (scores[a] == scores[b] && a < b)
}

fn score(job: &mut Obj, spots: &Array<VarDictionary>, whole: bool) {
    static PICK: Stock = Stock::new("gs_npc_ai_nav_annotator.gd", &["_hide_score"]);
    let custom = PICK.own(job) != 0;
    let mut scores = job.get("_pick_scores").to::<PackedFloat64Array>();
    let mut cursor = int(job, "_cursor") as usize;
    while cursor < spots.len() {
        let spot = spots.at(cursor);
        let value = if custom {
            job.call("_hide_score", vslice![spot]).to()
        } else {
            (1. - spot.at("exposure").to::<f64>()) * 2. + spot.at("enclosure").to::<f64>() * 1.5
        };
        scores.push(value);
        cursor += 1;
        if !whole && out(job) {
            break;
        }
    }
    set(job, "_pick_scores", scores);
    set(job, "_cursor", cursor as i64);
    if cursor == spots.len() {
        set(job, "_pick_stage", 1i64);
        set(job, "_cursor", 0i64);
    }
}

fn runs(job: &mut Obj, whole: bool) {
    let scores = job.get("_pick_scores").to::<PackedFloat64Array>();
    let mut runs = job.get("_pick_runs").to::<VarArray>();
    let mut cursor = int(job, "_cursor") as usize;
    let step = (int(job, "slice") as usize * 8).max(8);
    while cursor < scores.len() {
        let end = (cursor + step).min(scores.len());
        let mut run = (cursor..end).collect::<Vec<_>>();
        run.sort_by(|&a, &b| scores[b].total_cmp(&scores[a]).then(a.cmp(&b)));
        let row = run
            .into_iter()
            .map(|i| (i as i64).to_variant())
            .collect::<VarArray>();
        runs.push(&row.to_variant());
        cursor = end;
        if !whole && out(job) {
            break;
        }
    }
    set(job, "_cursor", cursor as i64);
    if cursor == scores.len() {
        set(job, "_pick_stage", 2i64);
        set(job, "_cursor", 0i64);
    }
}

fn merge(job: &mut Obj, whole: bool) {
    let scores = job.get("_pick_scores").to::<PackedFloat64Array>();
    let mut runs = job.get("_pick_runs").to::<VarArray>();
    let mut next = job.get("_pick_next").to::<VarArray>();
    let mut left = job.get("_pick_left").to::<VarArray>();
    let mut right = job.get("_pick_right").to::<VarArray>();
    let mut output = job.get("_pick_out").to::<VarArray>();
    let (mut i, mut j) = (int(job, "_pick_i") as usize, int(job, "_pick_j") as usize);
    let mut merging = job.get("_pick_merging").booleanize();
    'work: loop {
        if !merging {
            if runs.len() >= 2 {
                left = runs.pop_front().unwrap().to();
                right = runs.pop_front().unwrap().to();
                output = VarArray::new();
                (i, j) = (0, 0);
                merging = true;
            } else if let Some(last) = runs.pop() {
                next.push(&last);
                continue;
            } else if next.len() <= 1 {
                set(
                    job,
                    "_pick_order",
                    next.get(0).unwrap_or_else(|| VarArray::new().to_variant()),
                );
                set(job, "_pick_stage", 3i64);
                set(job, "_cursor", 0i64);
                break;
            } else {
                runs = next;
                next = VarArray::new();
                continue;
            }
        }
        while i < left.len() && j < right.len() {
            let x = left.at(i).to::<i64>();
            let y = right.at(j).to::<i64>();
            if before(&scores, y as usize, x as usize) {
                output.push(&y.to_variant());
                j += 1;
            } else {
                output.push(&x.to_variant());
                i += 1;
            }
            if !whole && (i + j) % 64 == 0 && out(job) {
                break 'work;
            }
        }
        for index in i..left.len() {
            output.push(&left.at(index));
        }
        for index in j..right.len() {
            output.push(&right.at(index));
        }
        next.push(&output.to_variant());
        left = VarArray::new();
        right = VarArray::new();
        output = VarArray::new();
        merging = false;
        if !whole && out(job) {
            break;
        }
    }
    set(job, "_pick_runs", runs);
    set(job, "_pick_next", next);
    set(job, "_pick_left", left);
    set(job, "_pick_right", right);
    set(job, "_pick_out", output);
    set(job, "_pick_i", i as i64);
    set(job, "_pick_j", j as i64);
    set(job, "_pick_merging", merging);
}

fn select(job: &mut Obj, spots: &Array<VarDictionary>, whole: bool) {
    let order = job.get("_pick_order").to::<VarArray>();
    let mut chosen = job.get("_pick_chosen").to::<Array<Vector3>>();
    let mut annotations = job.get("annotations").to::<Obj>();
    let mut hiding = annotations.get("hiding").to::<PackedInt32Array>();
    let spacing = real(job, "spot_spacing") as f32;
    let cutoff = (order.len() / 3).max(1);
    let limit = int(job, "max_hiding").max(0) as usize;
    let mut cursor = int(job, "_cursor") as usize;
    while cursor < order.len() {
        if hiding.len() >= limit {
            cursor = order.len();
            break;
        }
        let rank = cursor;
        cursor += 1;
        let id = order.at(rank).to::<i64>() as usize;
        let spot = spots.at(id);
        if rank < cutoff || spot.at("exposure").to::<f64>() <= 0.33 {
            let at = spot.at("at").to::<Vector3>();
            if !chosen
                .iter_shared()
                .any(|other| other.distance_to(at) < spacing)
            {
                chosen.push(at);
                hiding.push(id as i32);
            }
        }
        if !whole && out(job) {
            break;
        }
    }
    set(&mut annotations, "hiding", hiding);
    set(job, "_cursor", cursor as i64);
    if cursor == order.len() {
        advance(job);
    }
}

pub(super) fn pick(job: &mut Obj) {
    let whole = job.get("reference").booleanize();
    let spots = job
        .get("annotations")
        .to::<Obj>()
        .get("spots")
        .to::<Array<VarDictionary>>();
    loop {
        match int(job, "_pick_stage") {
            0 => score(job, &spots, whole),
            1 => runs(job, whole),
            2 => merge(job, whole),
            _ => {
                select(job, &spots, whole);
                break;
            }
        }
        if !whole {
            break;
        }
    }
}

struct Outline {
    grid: VarDictionary,
    segments: VarArray,
    limit: f32,
}

impl Outline {
    fn distance(&self, at: Vector3, dir: Vector2) -> f32 {
        let origin = Vector2::new(at.x, at.z);
        let side = dir * self.limit;
        let mut best = self.limit;
        let mut seen = HashSet::new();
        let steps = (self.limit / 2.).ceil() as i32 + 1;
        for step in 0..=steps {
            let probe = origin + dir * step as f32 * 2.;
            let first = Vector2i::new((probe.x / 2.).floor() as i32, (probe.y / 2.).floor() as i32);
            for x in -1..=1 {
                for z in -1..=1 {
                    let Some(bucket) = self.grid.get(first + Vector2i::new(x, z)) else {
                        continue;
                    };
                    for &id in bucket.to::<PackedInt32Array>().as_slice() {
                        if !seen.insert(id) {
                            continue;
                        }
                        let row = self.segments.at(id as usize).to::<VarArray>();
                        let a = row.at(0).to::<Vector3>();
                        let b = row.at(1).to::<Vector3>();
                        if ((a.y + b.y) * 0.5 - at.y).abs() > 1.5 {
                            continue;
                        }
                        let offset = Vector2::new(a.x, a.z) - origin;
                        let segment = Vector2::new(b.x - a.x, b.z - a.z);
                        let denominator = side.cross(segment);
                        if denominator == 0. {
                            continue;
                        }
                        let t = offset.cross(segment) / denominator;
                        let u = offset.cross(side) / denominator;
                        if (0.0..=1.).contains(&t) && (0.0..=1.).contains(&u) {
                            best = best.min(t * self.limit);
                        }
                    }
                }
            }
        }
        best
    }

    fn width(&self, at: Vector3, travel: Vector3) -> f64 {
        let side = Vector2::new(-travel.z, travel.x);
        if side.length() < 0.001 {
            return f64::INFINITY;
        }
        let dir = side.normalized();
        f64::from(self.distance(at, dir)) + f64::from(self.distance(at, -dir))
    }
}

pub(super) fn routes(job: &mut Obj) {
    let mut samples = Samples::read(job);
    let mut mesh = Mesh::read(job);
    let mut traffic = job.get("_traffic").to::<VarDictionary>();
    let kept = job.get("_kept").to::<VarDictionary>();
    let portals = job.get("_portals").to::<VarDictionary>();
    let outline = Outline {
        grid: job.get("_border_grid").to(),
        segments: job.get("_border").to(),
        limit: real(job, "choke_width") as f32 * 2.,
    };
    let mut done = int(job, "_routes_done");
    let cursor = int(job, "_cursor");
    let routes = int(job, "routes");
    let mut end = (cursor + (int(job, "slice") / 8).max(1)).min(routes);
    for i in cursor..end {
        let a = mesh.under(samples.point() + Vector3::UP * 0.2, 0.5);
        let b = mesh.under(samples.point() + Vector3::UP * 0.2, 0.5);
        let (Some(a), Some(b)) = (a, b) else { continue };
        let first = root(&mut mesh.parents, a);
        if a == b || root(&mut mesh.parents, b) != first || !kept.contains_key(first as i64) {
            continue;
        }
        let path = mesh.graph.get_id_path(a as i64, b as i64);
        if path.len() < 2 {
            continue;
        }
        done += 1;
        let mut passed = HashSet::new();
        for ids in path.as_slice().windows(2) {
            let (p, q) = (ids[0] as usize, ids[1] as usize);
            let key = Vector2i::new(p.min(q) as i32, p.max(q) as i32);
            let mid = portals
                .get(key)
                .map_or((mesh.centres[p] + mesh.centres[q]) * 0.5, |v| v.to());
            let cell = cell(mid, 2.);
            if !passed.insert(cell) {
                continue;
            }
            let mut entry = traffic.get(cell).map_or_else(
                || vdict! {"count"=>0i64,"at"=>mid,"width"=>f64::INFINITY},
                |v| v.to(),
            );
            let count = entry.at("count").to::<i64>();
            entry.set("count", count + 1);
            let width = outline.width(mid, mesh.centres[q] - mesh.centres[p]);
            if width < entry.at("width").to::<f64>() {
                entry.set("width", width);
                entry.set("at", mid);
            }
            traffic.set(cell, &entry);
        }
        if out(job) {
            end = i + 1;
            break;
        }
    }
    set(job, "_routes_done", done);
    set(job, "_cursor", end);
    set(job, "_island_parent", mesh.parents);
    set(job, "_last_height", mesh.last);
    if end >= routes {
        advance(job);
    }
}

pub(super) fn chokes(job: &mut Obj) {
    let done = int(job, "_routes_done");
    let floor = (done as f64 * real(job, "choke_traffic")).ceil().max(3.) as i64;
    let maximum = real(job, "choke_width");
    let traffic = job.get("_traffic").to::<VarDictionary>();
    let mut found = Vec::new();
    for (_, value) in traffic.iter_shared() {
        let row = value.to::<VarDictionary>();
        let count = row.at("count").to::<i64>();
        let width = row.at("width").to::<f64>();
        if count >= floor && width <= maximum {
            found.push((count, width, row.at("at").to::<Vector3>()));
        }
    }
    found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.total_cmp(&b.1)));
    let mut chosen = job
        .get("annotations")
        .to::<Obj>()
        .get("chokepoints")
        .to::<Array<VarDictionary>>();
    for (count, width, at) in found {
        if chosen
            .iter_shared()
            .any(|row| row.at("at").to::<Vector3>().distance_to(at) < 5.)
        {
            continue;
        }
        chosen.push(&vdict! {"at"=>at,"width"=>width,"traffic"=>count as f64/done.max(1) as f64});
    }
    advance(job);
}
