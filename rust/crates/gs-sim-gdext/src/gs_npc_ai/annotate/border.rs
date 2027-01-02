//! Measure wall samples, ledges, gaps and cover against the live physics
//! space. Reuse the job's ray query and spatial indices between slices.
use super::{Obj, Stock, advance, int, now, real, root, set};
use godot::{
    classes::{AStar3D, PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D, World3D},
    prelude::*,
};

static HOOKS: Stock = Stock::new(
    "gs_npc_ai_nav_annotator.gd",
    &[
        "_step_border",
        "_classify",
        "_landing",
        "_try_gap",
        "_offer_link",
        "_keep_link",
        "_walk_length",
        "_ray",
        "_poly_under",
        "_has_link_near",
        "_step_spots",
        "_clear",
    ],
);

pub(super) fn out(job: &Obj) -> bool {
    let budget = real(job, "slice_ms");
    budget > 0. && (now() - int(job, "_step_began_us")) as f64 / 1000. >= budget
}

struct Rays {
    world: Gd<PhysicsDirectSpaceState3D>,
    query: Gd<PhysicsRayQueryParameters3D>,
    count: i64,
    los: Callable,
}

impl Rays {
    fn new(job: &mut Obj) -> Option<Self> {
        let world = job
            .get("_world")
            .try_to::<Gd<World3D>>()
            .ok()?
            .get_direct_space_state()?;
        let query = if let Ok(query) = job
            .get("_query")
            .try_to::<Gd<PhysicsRayQueryParameters3D>>()
        {
            query
        } else {
            let mut query = PhysicsRayQueryParameters3D::new_gd();
            query.set_collision_mask(int(job, "collision_mask") as u32);
            query.set_exclude(&job.get("exclude").to::<Array<Rid>>());
            set(job, "_query", query.clone());
            query
        };
        Some(Self {
            world,
            query,
            count: int(job, "_rays"),
            los: job.get("los_fn").to(),
        })
    }

    fn hit(&mut self, from: Vector3, to: Vector3) -> Option<Vector3> {
        self.count += 1;
        self.query.set_from(from);
        self.query.set_to(to);
        self.world
            .intersect_ray(&self.query)
            .get("position")
            .map(|v| v.to())
    }

    fn clear(&mut self, from: Vector3, to: Vector3) -> bool {
        if self.los.is_valid() {
            return self.los.call(vslice![from, to]).booleanize();
        }
        self.hit(from, to).is_none()
    }
}

pub(super) struct Mesh {
    grid: VarDictionary,
    polys: PackedInt32Array,
    edges: PackedVector2Array,
    numbers: PackedFloat64Array,
    pub(super) parents: PackedInt32Array,
    pub(super) graph: Gd<AStar3D>,
    pub(super) centres: PackedVector3Array,
    pub(super) last: f64,
}

impl Mesh {
    pub(super) fn read(job: &Obj) -> Self {
        Self {
            grid: job.get("_tri_grid").to(),
            polys: job.get("_tri_poly").to(),
            edges: job.get("_tri_edges").to(),
            numbers: job.get("_tri_num").to(),
            parents: job.get("_island_parent").to(),
            graph: job.get("_graph").to(),
            centres: job.get("_centres").to(),
            last: real(job, "_last_height"),
        }
    }

    pub(super) fn under(&mut self, at: Vector3, reach: f64) -> Option<usize> {
        let key = Vector2i::new((at.x / 2.).floor() as i32, (at.z / 2.).floor() as i32);
        let bucket = self.grid.get(key)?.to::<PackedInt32Array>();
        let mut closest = None;
        let mut best = f64::INFINITY;
        for &row in bucket.as_slice() {
            let i = row as usize;
            let n = &self.numbers.as_slice()[i * 13..i * 13 + 13];
            let (x, z) = (f64::from(at.x), f64::from(at.z));
            if x < n[0] || x > n[1] || z < n[2] || z > n[3] || n[10] == 0. {
                continue;
            }
            let offset = Vector2::new((x - n[4]) as f32, (z - n[6]) as f32);
            let d20 = f64::from(offset.dot(self.edges[i * 2]));
            let d21 = f64::from(offset.dot(self.edges[i * 2 + 1]));
            let u = (n[9] * d20 - n[8] * d21) / n[10];
            let v = (n[7] * d21 - n[8] * d20) / n[10];
            if u < -0.001 || v < -0.001 || u + v > 1.001 {
                continue;
            }
            let height = n[5] + u * n[11] + v * n[12];
            let gap = (f64::from(at.y) - height).abs();
            if gap <= reach && gap < best {
                best = gap;
                closest = Some(self.polys[i] as usize);
                self.last = height;
            }
        }
        closest
    }

    fn landing(&mut self, ground: Vector3, normal: Vector3, radius: f32) -> Option<Vector3> {
        for step in [0., radius + 0.15, radius * 2. + 0.3] {
            let mut at = ground + normal * step;
            if self.under(at + Vector3::UP * 0.2, 0.5).is_some() {
                at.y = self.last as f32;
                return Some(at);
            }
        }
        None
    }

    fn worthwhile(&mut self, from: Vector3, to: Vector3) -> bool {
        let a = self.under(from + Vector3::UP * 0.2, 0.6);
        let b = self.under(to + Vector3::UP * 0.2, 0.6);
        if a == b {
            return false;
        }
        let (Some(a), Some(b)) = (a, b) else {
            return true;
        };
        if root(&mut self.parents, a) != root(&mut self.parents, b) {
            return true;
        }
        let ids = self.graph.get_id_path(a as i64, b as i64);
        if ids.len() < 2 {
            return true;
        }
        let walk = ids
            .as_slice()
            .windows(2)
            .map(|pair| {
                f64::from(
                    self.centres[pair[0] as usize].distance_to(self.centres[pair[1] as usize]),
                )
            })
            .sum::<f64>();
        walk > f64::from(from.distance_to(to)) * 1.5 + 3.
    }
}

pub(super) fn worthwhile(job: &mut Obj, from: Vector3, to: Vector3) -> bool {
    let mut mesh = Mesh::read(job);
    let result = mesh.worthwhile(from, to);
    set(job, "_last_height", mesh.last);
    set(job, "_island_parent", mesh.parents);
    result
}

struct Links {
    rows: Array<VarDictionary>,
    cells: VarDictionary,
    spacing: f32,
    cell: f32,
    indexed: usize,
}

impl Links {
    fn read(job: &Obj) -> Self {
        let rows = job
            .get("annotations")
            .to::<Obj>()
            .get("links")
            .to::<Array<VarDictionary>>();
        let spacing = real(job, "link_spacing") as f32;
        let cell = spacing * 1.01;
        let indexed = int(job, "_link_cells_done") as usize;
        let keep = indexed <= rows.len()
            && real(job, "_link_cell") as f32 == cell
            && job.get("_link_cells_of") == rows.to_variant();
        Self {
            rows,
            spacing,
            cell,
            indexed: if keep { indexed } else { 0 },
            cells: if keep {
                job.get("_link_cells").to()
            } else {
                VarDictionary::new()
            },
        }
    }

    fn cell_at(&self, p: Vector3) -> Vector3i {
        Vector3i::new(
            (p.x / self.cell).floor() as i32,
            (p.y / self.cell).floor() as i32,
            (p.z / self.cell).floor() as i32,
        )
    }

    fn near(&mut self, from: Vector3, to: Vector3, kind: i64) -> bool {
        if self.spacing < 0.001 || self.spacing.is_nan() {
            return false;
        }
        for i in self.indexed..self.rows.len() {
            let cell = self.cell_at(self.rows.at(i).at("from").to());
            let mut bucket = self
                .cells
                .get(cell)
                .map_or_else(PackedInt32Array::new, |v| v.to());
            bucket.push(i as i32);
            self.cells.set(cell, &bucket);
        }
        self.indexed = self.rows.len();
        let centre = self.cell_at(from);
        for x in -1..=1 {
            for y in -1..=1 {
                for z in -1..=1 {
                    let Some(bucket) = self.cells.get(centre + Vector3i::new(x, y, z)) else {
                        continue;
                    };
                    for &i in bucket.to::<PackedInt32Array>().as_slice() {
                        let row = self.rows.at(i as usize);
                        if row.at("kind").to::<i64>() == kind
                            && row.at("from").to::<Vector3>().distance_to(from) < self.spacing
                            && row.at("to").to::<Vector3>().distance_to(to) < self.spacing
                        {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }

    fn offer(
        &mut self,
        job: &mut Obj,
        mesh: &mut Mesh,
        from: Vector3,
        to: Vector3,
        kind: i64,
        cost: f64,
    ) {
        if self.near(from, to, kind) {
            return;
        }
        let keep = if HOOKS.own(job) & 32 != 0 {
            job.call("_keep_link", vslice![from, to, kind]).booleanize()
        } else {
            mesh.worthwhile(from, to)
        };
        if keep {
            self.rows
                .push(&vdict! {"from"=>from,"to"=>to,"kind"=>kind,"cost"=>cost});
        }
    }

    fn store(self, job: &mut Obj) {
        set(job, "_link_cell", self.cell);
        set(job, "_link_cells_done", self.indexed as i64);
        set(job, "_link_cells", self.cells);
        set(job, "_link_cells_of", self.rows);
    }
}

struct Outline {
    mesh: Mesh,
    rays: Rays,
    links: Links,
    radius: f32,
    stand: f32,
    drop: f32,
    climb: f32,
    jump: f32,
    gap: f32,
}

impl Outline {
    fn jump_gap(&mut self, job: &mut Obj, p: Vector3, n: Vector3) {
        if self.gap <= 0. {
            return;
        }
        let lift = Vector3::UP * (self.stand * 0.5).min(0.9);
        let mut dist = self.radius + 0.6;
        while dist <= self.gap + self.radius {
            let at = p + n * dist;
            if let Some(hit) = self.rays.hit(
                at + Vector3::UP * (self.jump * 0.6 + 0.3),
                at + Vector3::DOWN,
            ) {
                let Some(land) = self.mesh.landing(hit, n, self.radius) else {
                    return;
                };
                if self.rays.hit(p + lift, land + lift).is_none() {
                    self.links
                        .offer(job, &mut self.mesh, p, land, 2, 1.5 + f64::from(dist) * 0.3);
                    return;
                }
            }
            dist += 0.5;
        }
    }

    fn classify(&mut self, job: &mut Obj, p: Vector3, n: Vector3) -> bool {
        let knee = p + Vector3::UP * (self.stand * 0.3).min(0.5);
        if self
            .rays
            .hit(knee, knee + n * (self.radius + 0.45))
            .is_some()
        {
            return true;
        }
        let past = p + n * (self.radius + 0.3);
        let hit = self.rays.hit(
            past + Vector3::UP * 0.3,
            past + Vector3::DOWN * (self.drop + 0.3),
        );
        if hit.is_some_and(|hit| p.y - hit.y <= self.climb + 0.25) {
            return false;
        }
        self.jump_gap(job, p, n);
        let Some(land) = hit.and_then(|hit| self.mesh.landing(hit, n, self.radius)) else {
            return false;
        };
        let depth = p.y - land.y;
        if depth > self.climb + 0.1 {
            self.links.offer(
                job,
                &mut self.mesh,
                p,
                land,
                0,
                1. + f64::from(depth) * 0.15,
            );
            if depth <= self.jump {
                self.links
                    .offer(job, &mut self.mesh, land, p, 1, 1.5 + f64::from(depth));
            }
        }
        false
    }
}

pub(super) fn classify(job: &mut Obj) {
    let Some(rays) = Rays::new(job) else { return };
    let mut outline = Outline {
        mesh: Mesh::read(job),
        links: Links::read(job),
        rays,
        radius: real(job, "agent_radius") as f32,
        stand: real(job, "stand_height") as f32,
        drop: real(job, "drop_max") as f32,
        climb: real(job, "climb") as f32,
        jump: real(job, "jump_up") as f32,
        gap: real(job, "gap_max") as f32,
    };
    let samples = job.get("_samples").to::<VarArray>();
    let mut walls = job.get("_wall_samples").to::<VarArray>();
    let cursor = int(job, "_cursor") as usize;
    let mut end = (cursor + int(job, "slice") as usize).min(samples.len());
    for i in cursor..end {
        let raw = samples.at(i);
        let sample = raw.to::<VarArray>();
        if outline.classify(job, sample.at(0).to(), sample.at(1).to()) {
            walls.push(&raw);
        }
        if out(job) {
            end = i + 1;
            break;
        }
    }
    set(job, "_cursor", end as i64);
    set(job, "_rays", outline.rays.count);
    set(job, "_island_parent", outline.mesh.parents);
    set(job, "_last_height", outline.mesh.last);
    outline.links.store(job);
    if end == samples.len() {
        advance(job);
    }
}

fn direction(i: i32, count: i32) -> Vector3 {
    let angle = f64::from(i) * std::f64::consts::TAU / f64::from(count);
    Vector3::new(angle.cos() as f32, 0., angle.sin() as f32)
}

pub(super) fn spots(job: &mut Obj) {
    let Some(mut rays) = Rays::new(job) else {
        return;
    };
    let samples = job.get("_wall_samples").to::<VarArray>();
    let watchers = job.get("_watchers").to::<PackedVector3Array>();
    let mut spots = job
        .get("annotations")
        .to::<Obj>()
        .get("spots")
        .to::<Array<VarDictionary>>();
    let cursor = int(job, "_cursor") as usize;
    let mut end = (cursor + (int(job, "slice") as usize / 4).max(1)).min(samples.len());
    let crouch = real(job, "crouch_height") as f32;
    let head = Vector3::UP * (crouch * 0.85);
    let low = Vector3::UP * (crouch * 0.6);
    let high = Vector3::UP * (real(job, "stand_height") as f32 * 0.72);
    let radius = real(job, "agent_radius") as f32 + 0.9;
    let reach = real(job, "reach") as f32;
    for i in cursor..end {
        let sample = samples.at(i).to::<VarArray>();
        let mut at = sample.at(0).to::<Vector3>();
        if let Some(hit) = rays.hit(at + Vector3::UP * 0.3, at + Vector3::DOWN * 0.6) {
            at.y = hit.y;
        }
        let target = at + head;
        let (mut near, mut seen) = (0i64, 0i64);
        for &eye in watchers.as_slice() {
            let distance = eye.distance_to(target);
            if distance > reach || distance < 1. {
                continue;
            }
            near += 1;
            if rays.clear(eye, target) {
                seen += 1;
            }
        }
        let blocked = (0..16)
            .filter(|&i| rays.hit(target, target + direction(i, 16) * 2.).is_some())
            .count();
        let (mut lower, mut upper) = (0i64, 0i64);
        for i in 0..8 {
            let delta = direction(i, 8) * radius;
            if rays.hit(at + low, at + low + delta).is_some() {
                lower |= 1 << i;
            }
            if rays.hit(at + high, at + high + delta).is_some() {
                upper |= 1 << i;
            }
        }
        let exposure = if near > 0 {
            seen as f64 / near as f64
        } else {
            0.5
        };
        spots.push(&vdict!{"at"=>&sample.at(0),"normal"=>-sample.at(1).to::<Vector3>(),"exposure"=>exposure,
            "seen_by"=>seen,"enclosure"=>blocked as f64/16.,"low"=>lower,"high"=>upper});
        if out(job) {
            end = i + 1;
            break;
        }
    }
    set(job, "_cursor", end as i64);
    set(job, "_rays", rays.count);
    if end == samples.len() {
        advance(job);
    }
}
