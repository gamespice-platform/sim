//! Keep the walkable islands in the order their triangles and directed
//! links occur in the baked mesh. A slice only advances its own stage.
use super::{
    Obj, advance,
    border::{Mesh, out},
    int, real, root, set,
};
use godot::{
    classes::{PhysicsRayQueryParameters3D, World3D},
    prelude::*,
};

fn stage(job: &mut Obj, next: i64) {
    set(job, "_keep_stage", next);
    set(job, "_cursor", 0i64);
}

fn sky(job: &mut Obj) {
    let mut parents = job.get("_island_parent").to::<PackedInt32Array>();
    let centres = job.get("_centres").to::<PackedVector3Array>();
    let cursor = int(job, "_cursor") as usize;
    let roots = if cursor == 0 {
        let mut roots = VarDictionary::new();
        for i in 0..parents.len() {
            roots.set(root(&mut parents, i) as i64, true);
        }
        let list = roots.keys_array();
        set(job, "_island_roots", list.clone());
        list
    } else {
        job.get("_island_roots").to::<VarArray>()
    };
    let mut end = (cursor + (int(job, "slice") as usize / 4).max(1)).min(roots.len());
    let mut sky = job.get("_sky").to::<VarDictionary>();
    let mut solid = job.get("_solid").to::<VarDictionary>();
    let Some(mut world) = job
        .get("_world")
        .to::<Gd<World3D>>()
        .get_direct_space_state()
    else {
        return;
    };
    let mut ray = PhysicsRayQueryParameters3D::new_gd();
    ray.set_collision_mask(int(job, "collision_mask") as u32);
    ray.set_exclude(&job.get("exclude").to::<Array<Rid>>());
    ray.set_hit_from_inside(true);
    let mut rays = int(job, "_rays");
    let stride = (parents.len() / 64).max(1);
    for index in cursor..end {
        let island = roots.at(index).to::<i64>();
        if sky.contains_key(island) {
            continue;
        }
        let (mut tried, mut open, mut inside) = (0, 0, 0);
        for i in (island as usize..parents.len()).step_by(stride) {
            if root(&mut parents, i) != island as usize {
                continue;
            }
            let at = centres[i] + Vector3::UP * 0.5;
            ray.set_from(at);
            ray.set_to(at + Vector3::UP * 2000.);
            rays += 1;
            tried += 1;
            let hit = world.intersect_ray(&ray);
            if hit.is_empty() {
                open += 1;
            } else if hit.at("position").to::<Vector3>().distance_to(at) < 0.01 {
                inside += 1;
            }
            if tried >= 5 {
                break;
            }
        }
        if inside * 2 > tried {
            solid.set(island, true);
        }
        sky.set(island, open * 2 > tried);
        if out(job) {
            end = index + 1;
            break;
        }
    }
    set(job, "_rays", rays);
    set(job, "_island_parent", parents);
    set(job, "_cursor", end as i64);
    if end == roots.len() {
        set(job, "_island_area", VarDictionary::new());
        stage(job, 1);
    }
}

fn areas(job: &mut Obj) {
    let areas = job.get("_tri_area").to::<PackedFloat32Array>();
    let polygons = job.get("_tri_poly").to::<PackedInt32Array>();
    let mut parents = job.get("_island_parent").to::<PackedInt32Array>();
    let mut sums = job.get("_island_area").to::<VarDictionary>();
    let cursor = int(job, "_cursor") as usize;
    let end = (cursor + int(job, "slice") as usize * 40).min(areas.len());
    for i in cursor..end {
        let island = root(&mut parents, polygons[i] as usize) as i64;
        let old = sums.get(island).map_or(0., |v| v.to::<f64>());
        let prev = if i == 0 { 0. } else { f64::from(areas[i - 1]) };
        sums.set(island, old + f64::from(areas[i]) - prev);
    }
    set(job, "_island_parent", parents);
    set(job, "_cursor", end as i64);
    if end == areas.len() {
        let annotations = job.get("annotations").to::<Obj>();
        let mut all = annotations
            .get("links")
            .to::<Array<VarDictionary>>()
            .duplicate_shallow();
        let declared = job.get("_declared").to::<Array<VarDictionary>>();
        for link in declared.iter_shared() {
            all.push(&link);
        }
        set(job, "_keep_all_links", all);
        set(job, "_keep_touched", VarDictionary::new());
        set(job, "_keep_out", VarDictionary::new());
        stage(job, 2);
    }
}

fn links(job: &mut Obj, filter: bool) {
    let mut mesh = Mesh::read(job);
    let mut annotations = job.get("annotations").to::<Obj>();
    let rows = if filter {
        annotations.get("links")
    } else {
        job.get("_keep_all_links")
    }
    .to::<Array<VarDictionary>>();
    let kept = job.get("_kept").to::<VarDictionary>();
    let mut usable = job.get("_keep_usable").to::<VarArray>();
    let mut touched = job.get("_keep_touched").to::<VarDictionary>();
    let mut outgoing = job.get("_keep_out").to::<VarDictionary>();
    let cursor = int(job, "_cursor") as usize;
    let end = (cursor + (int(job, "slice") as usize / 2).max(1)).min(rows.len());
    for i in cursor..end {
        let link = rows.at(i);
        let mut island = |name: &str| {
            let point = link.at(name).to::<Vector3>() + Vector3::UP * 0.2;
            mesh.under(point, 0.6)
                .map(|polygon| root(&mut mesh.parents, polygon) as i64)
        };
        let from = island("from");
        if filter {
            if from.is_some_and(|a| kept.contains_key(a)) {
                usable.push(&link.to_variant());
            }
            continue;
        }
        let to = island("to");
        for id in [from, to].into_iter().flatten() {
            touched.set(id, true);
        }
        if let (Some(a), Some(b)) = (from, to)
            && a != b
        {
            let mut exits = outgoing.get(a).map_or_else(VarArray::new, |v| v.to());
            exits.push(&b.to_variant());
            outgoing.set(a, &exits);
        }
    }
    set(job, "_island_parent", mesh.parents);
    set(job, "_last_height", mesh.last);
    set(job, "_cursor", end as i64);
    if end < rows.len() {
        return;
    }
    if filter {
        let mut rows = Array::<VarDictionary>::new();
        for link in usable.iter_shared() {
            rows.push(&link.to::<VarDictionary>());
        }
        set(&mut annotations, "links", rows);
        set(job, "_kept_tris", PackedInt32Array::new());
        set(job, "_kept_area", PackedFloat32Array::new());
        set(job, "_keep_total", 0.0f64);
        stage(job, 6);
    } else {
        stage(job, 3);
    }
}

fn reach(job: &mut Obj) {
    let mut mesh = Mesh::read(job);
    let seeds = job.get("seeds").to::<PackedVector3Array>();
    let mut reached = VarDictionary::new();
    for &point in seeds.as_slice() {
        if let Some(polygon) = mesh.under(point + Vector3::UP * 0.2, 1.5) {
            reached.set(root(&mut mesh.parents, polygon) as i64, true);
        }
    }
    let areas = job.get("_island_area").to::<VarDictionary>();
    let mut largest = -1;
    let mut size = f64::NEG_INFINITY;
    for (key, value) in areas.iter_shared() {
        if value.to::<f64>() > size {
            size = value.to();
            largest = key.to();
        }
    }
    let empty = reached.is_empty();
    let sky = job.get("_sky").to::<VarDictionary>();
    let roofed = if empty {
        largest >= 0 && !sky.at(largest).booleanize()
    } else {
        reached
            .keys_array()
            .iter_shared()
            .any(|id| !sky.at(&id).booleanize())
    };
    let mut queue = reached.keys_array();
    let outgoing = job.get("_keep_out").to::<VarDictionary>();
    while let Some(id) = queue.pop() {
        if let Some(exits) = outgoing.get(&id) {
            for other in exits.to::<VarArray>().iter_shared() {
                if !reached.contains_key(&other) {
                    reached.set(&other, true);
                    queue.push(&other);
                }
            }
        }
    }
    set(job, "_island_parent", mesh.parents);
    set(job, "_last_height", mesh.last);
    set(job, "_keep_roofed", roofed);
    set(job, "_keep_seeded_empty", empty);
    set(job, "_keep_largest", largest);
    set(job, "_keep_reached", reached);
    set(job, "_keep_roots", areas.keys_array());
    set(job, "_kept", VarDictionary::new());
    stage(job, 4);
}

fn decide(job: &mut Obj) {
    let roots = job.get("_keep_roots").to::<VarArray>();
    let areas = job.get("_island_area").to::<VarDictionary>();
    let mut kept = job.get("_kept").to::<VarDictionary>();
    let reached = job.get("_keep_reached").to::<VarDictionary>();
    let touched = job.get("_keep_touched").to::<VarDictionary>();
    let solid = job.get("_solid").to::<VarDictionary>();
    let sky = job.get("_sky").to::<VarDictionary>();
    let roofed = job.get("_keep_roofed").booleanize();
    let empty = job.get("_keep_seeded_empty").booleanize();
    let required = job.get("reach_only").booleanize() && !empty;
    let largest = int(job, "_keep_largest");
    let minimum = real(job, "min_island_area");
    let cursor = int(job, "_cursor") as usize;
    let end = (cursor + int(job, "slice") as usize * 8).min(roots.len());
    for i in cursor..end {
        let id = roots.at(i).to::<i64>();
        if reached.contains_key(id)
            || (!required
                && !solid.contains_key(id)
                && !(roofed && sky.at(id).booleanize())
                && (touched.contains_key(id)
                    || areas.at(id).to::<f64>() >= minimum
                    || (empty && id == largest)))
        {
            kept.set(id, true);
        }
    }
    set(job, "_cursor", end as i64);
    if end == roots.len() {
        set(job, "_keep_usable", VarArray::new());
        stage(job, 5);
    }
}

fn table(job: &mut Obj) {
    let areas = job.get("_tri_area").to::<PackedFloat32Array>();
    let polygons = job.get("_tri_poly").to::<PackedInt32Array>();
    let mut parents = job.get("_island_parent").to::<PackedInt32Array>();
    let kept = job.get("_kept").to::<VarDictionary>();
    let mut triangles = job.get("_kept_tris").to::<PackedInt32Array>();
    let mut weights = job.get("_kept_area").to::<PackedFloat32Array>();
    let mut total = real(job, "_keep_total");
    let cursor = int(job, "_cursor") as usize;
    let end = (cursor + int(job, "slice") as usize * 40).min(areas.len());
    for i in cursor..end {
        if !kept.contains_key(root(&mut parents, polygons[i] as usize) as i64) {
            continue;
        }
        let prev = if i == 0 { 0. } else { f64::from(areas[i - 1]) };
        total += f64::from(areas[i]) - prev;
        triangles.push(i as i32);
        weights.push(total as f32);
    }
    set(job, "_island_parent", parents);
    set(job, "_kept_tris", triangles);
    set(job, "_kept_area", weights);
    set(job, "_keep_total", total);
    set(job, "_cursor", end as i64);
    if end == areas.len() {
        set(job, "_keep_all_links", Array::<VarDictionary>::new());
        set(job, "_keep_usable", VarArray::new());
        for name in ["_keep_touched", "_keep_out", "_keep_reached"] {
            set(job, name, VarDictionary::new());
        }
        stage(job, 0);
        advance(job);
    }
}

pub(super) fn step(job: &mut Obj) {
    match int(job, "_keep_stage") {
        0 => sky(job),
        1 => areas(job),
        2 => links(job, false),
        3 => reach(job),
        4 => decide(job),
        5 => links(job, true),
        _ => table(job),
    }
}
