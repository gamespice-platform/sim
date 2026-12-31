//! Finalize the mesh's cache key and count the directed links between
//! distinct islands. Keep the polygon order and the settings' text format.
use super::{
    Obj, Stock, advance,
    border::{Mesh, out},
    int, now, real, root, set,
};
use godot::{
    classes::{HashingContext, NavigationMesh, hashing_context::HashType},
    prelude::*,
};

fn hashing(job: &mut Obj) {
    let mesh = job.get("_mesh").to::<Gd<NavigationMesh>>();
    let cursor = int(job, "_cursor") as i32;
    let mut ctx = if cursor == 0 {
        let mut ctx = HashingContext::new_gd();
        let _ = ctx.start(HashType::SHA256);
        let _ = ctx.update(&PackedByteArray::from(&b"gs_npc_ai_nav_annotations/1|"[..]));
        let _ = ctx.update(&mesh.get_vertices().to_byte_array());
        set(job, "_key_ctx", &ctx);
        ctx
    } else {
        job.get("_key_ctx").to::<Gd<HashingContext>>()
    };
    let count = mesh.get_polygon_count();
    let end = (cursor + int(job, "slice") as i32 * 40).min(count);
    for i in cursor..end {
        let _ = ctx.update(&mesh.get_polygon(i).to_byte_array());
    }
    set(job, "_cursor", i64::from(end));
    if end == count {
        set(job, "_finish_stage", 1i64);
        set(job, "_cursor", 0i64);
        let mut links = job
            .get("annotations")
            .to::<Obj>()
            .get("links")
            .to::<Array<VarDictionary>>();
        for link in job
            .get("_declared")
            .to::<Array<VarDictionary>>()
            .iter_shared()
        {
            links.push(&link);
        }
    }
}

pub(super) fn slice(job: &mut Obj) {
    if int(job, "_finish_stage") == 0 {
        hashing(job);
        return;
    }
    let links = job
        .get("annotations")
        .to::<Obj>()
        .get("links")
        .to::<Array<VarDictionary>>();
    let mut mesh = Mesh::read(job);
    let cursor = int(job, "_cursor") as usize;
    let mut end = (cursor + (int(job, "slice") as usize / 2).max(1)).min(links.len());
    let mut joining = int(job, "_joining");
    for i in cursor..end {
        let row = links.at(i);
        let a = mesh.under(row.at("from").to::<Vector3>() + Vector3::UP * 0.2, 0.6);
        let b = mesh.under(row.at("to").to::<Vector3>() + Vector3::UP * 0.2, 0.6);
        if let (Some(a), Some(b)) = (a, b)
            && root(&mut mesh.parents, a) != root(&mut mesh.parents, b)
        {
            joining += 1;
        }
        if out(job) {
            end = i + 1;
            break;
        }
    }
    set(job, "_last_height", mesh.last);
    set(job, "_island_parent", mesh.parents);
    set(job, "_joining", joining);
    set(job, "_cursor", end as i64);
    if end == links.len() {
        advance(job);
    }
}

fn digest(job: &mut Obj) -> GString {
    let mut ctx = job.get("_key_ctx").to::<Gd<HashingContext>>();
    let settings = job.call("settings", &[]).to::<VarDictionary>();
    let mut keys = settings.keys_array().iter_shared().collect::<Vec<_>>();
    keys.sort_by_key(|key| key.to_string());
    for key in keys {
        let field = format!("{}={};", key.stringify(), settings.at(&key).stringify());
        let _ = ctx.update(&PackedByteArray::from(field.as_bytes()));
    }
    let bytes = ctx.finish();
    job.set("_key_ctx", &Variant::nil());
    let mut text = String::with_capacity(bytes.len() * 2);
    use std::fmt::Write;
    for byte in bytes.as_slice() {
        let _ = write!(text, "{byte:02x}");
    }
    GString::from(&text)
}

pub(super) fn complete(job: &mut Obj) {
    let mut annotations = job.get("annotations").to::<Obj>();
    set(&mut annotations, "key", digest(job));
    let ms = (now() - int(job, "_started_us")) as f64 / 1000.;
    let mut parents = job.get("_island_parent").to::<PackedInt32Array>();
    let mut islands = std::collections::HashSet::new();
    for i in 0..parents.len() {
        islands.insert(root(&mut parents, i));
    }
    set(job, "_island_parent", parents);
    let count = |field: &str| job.get(field).to::<VarArray>().len() as i64;
    let stats = vdict! {
        "ms"=>(ms*10.).round()/10.,"phases_ms"=>&job.get("_phase_us"),
        "slowest_slice_ms"=>(real(job,"_slowest_ms")*10.).round()/10.,
        "slowest_slice_phase"=>&job.get("_slowest_phase"),
        "polygons"=>job.get("_mesh").to::<Gd<NavigationMesh>>().get_polygon_count(),
        "outline"=>count("_border"),"samples"=>count("_samples"),"wall_samples"=>count("_wall_samples"),
        "islands"=>islands.len() as i64,"islands_kept"=>job.get("_kept").to::<VarDictionary>().len() as i64,
        "links_joining_islands"=>int(job,"_joining"),"routes"=>int(job,"_routes_done"),"rays"=>int(job,"_rays")
    };
    set(&mut annotations, "stats", stats);
    let Some(mut result) = crate::zz_tick::global("GSResult")
        .and_then(|mut script| script.call("new", &[]).try_to::<Obj>().ok())
    else {
        return;
    };
    set(&mut result, "ok", true);
    set(&mut result, "_value", annotations);
    static JOB: Stock = Stock::new("gs_job.gd", &["_finish", "_settle", "_teardown"]);
    if JOB.own(job) != 0 {
        job.call("_finish", vslice![result]);
        return;
    }
    set(job, "state", 2i64);
    set(job, "result", &result);
    set(job, "_unsent", result);
}
