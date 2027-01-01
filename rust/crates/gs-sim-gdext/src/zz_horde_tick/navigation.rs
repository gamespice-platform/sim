//! Main-thread slices for the map graph, the pruning worker, warm searches
//! and choke plans. A worker's data is handed over only after completion.
use super::GSSimZzHordeTick;
use super::{Obj, Stock, flag, int, num, obj, rows, zz_asks};
use godot::{
    classes::{Script, WorkerThreadPool},
    prelude::*,
};

static HORDE: Stock = Stock::new("zz_horde.gd", &["_poll_nav", "_plan_notes"]);
static JOB: Stock = Stock::new("zz_nav_job.gd", &["advance", "step"]);
static WARM: Stock = Stock::new("zz_nav_warm_thread.gd", &["advance", "done"]);
static PRUNE: Stock = Stock::new("zz_nav_prune_thread.gd", &["advance", "done"]);
static PLAN: Stock = Stock::new("zz_nav_plan_thread.gd", &["done", "finish", "release"]);
const DONE: i64 = 6;

fn complete(job: &Obj) -> bool {
    let task = int(job, "_task");
    task < 0 || WorkerThreadPool::singleton().is_task_completed(task)
}

fn join(job: &mut Obj) {
    let task = int(job, "_task");
    if task >= 0 {
        let _ = WorkerThreadPool::singleton().wait_for_task_completion(task);
        job.set("_task", &(-1i64).to_variant());
    }
}

fn advance(job: &mut Obj, budget: f64) -> bool {
    if !JOB.extends(job) || JOB.own(job) != 0 {
        return job.call("advance", vslice![budget]).booleanize();
    }
    if int(job, "_task") < 0 {
        return crate::zz_ticks::GSSimZzTicks::nav_step(job.clone(), budget);
    }
    let Some(mut lock) = obj(job, "_lock") else {
        return false;
    };
    lock.call("lock", &[]);
    let finished = flag(job, "_finished");
    lock.call("unlock", &[]);
    if !finished {
        return false;
    }
    join(job);
    int(job, "_step") == DONE
}

fn warm(job: &mut Obj, horde: &mut Obj, budget: f64) -> bool {
    if !WARM.extends(job) || WARM.own(job) != 0 {
        return job.call("advance", vslice![budget]).booleanize();
    }
    match int(job, "_stage") {
        -1 => {
            let narrow = job.get("_narrow").to::<Callable>();
            let amount = (budget * 1000.) as i64;
            let ready = if narrow == horde.callable("_mark_narrow") {
                super::notes::narrow(horde, amount)
            } else {
                narrow.call(vslice![amount]).booleanize()
            };
            if ready {
                job.call("_start", &[]);
            }
        }
        0 if complete(job) => {
            job.call("_adopt", &[]);
        }
        1 => {
            job.call("_load_next", &[]);
        }
        _ => {}
    }
    int(job, "_stage") == 2
}

fn copy_bodies(job: &mut Obj, budget: f64) -> bool {
    use godot::classes::{
        CollisionObject3D, PhysicsServer3D,
        physics_server_3d::{BodyMode, BodyState},
    };
    static COPY: Stock = Stock::new("zz_nav_prune_thread.gd", &["_copy_some", "_copy"]);
    if COPY.own(job) != 0 || flag(job, "_record") {
        return job.call("_copy_some", vslice![budget]).booleanize();
    }
    let mut pending = job.get("_pending").to::<godot::builtin::AnyArray>();
    let mut copies = job.get("_copies").to::<Array<Rid>>();
    let source = job.get("_world_space").to::<Rid>();
    let space = job.get("_space").to::<Rid>();
    let mask = int(job, "_mask") as u32;
    let skip = job.get("_skip").to::<VarDictionary>();
    let mut server = PhysicsServer3D::singleton();
    let start = super::usec();
    let deadline = start + (budget.min(1e9) * 1000.) as i64;
    while !pending.is_empty() && super::usec() < deadline {
        let Some(raw) = pending.pop() else { break };
        let Ok(from) = raw.try_to::<Gd<CollisionObject3D>>() else {
            continue;
        };
        if !from.is_instance_valid() || from.is_class("Area3D") {
            continue;
        }
        let original = from.get_rid();
        let layer = from.get_collision_layer();
        if layer & mask == 0
            || skip.contains_key(original)
            || server.body_get_space(original) != source
        {
            continue;
        }
        let body = server.body_create();
        server.body_set_mode(body, BodyMode::STATIC);
        server.body_set_collision_layer(body, layer);
        server.body_set_collision_mask(body, 0);
        let transform = server.body_get_state(original, BodyState::TRANSFORM);
        server.body_set_state(body, BodyState::TRANSFORM, &transform);
        for owner in from.get_shape_owners().as_slice() {
            let owner = *owner as u32;
            if from.is_shape_owner_disabled(owner) {
                continue;
            }
            let at = from.shape_owner_get_transform(owner);
            for i in 0..from.shape_owner_get_shape_count(owner) {
                if let Some(shape) = from.shape_owner_get_shape(owner, i) {
                    server
                        .body_add_shape_ex(body, shape.get_rid())
                        .transform(at)
                        .done();
                }
            }
        }
        server.body_set_space(body, space);
        copies.push(body);
    }
    job.set("bodies", &(copies.len() as i64).to_variant());
    let total = num(job, "copy_ms") + (super::usec() - start) as f64 / 1000.;
    job.set("copy_ms", &total.to_variant());
    pending.is_empty()
}

fn prune(job: &mut Obj, budget: f64) -> bool {
    if !PRUNE.extends(job) || PRUNE.own(job) != 0 {
        return job.call("advance", vslice![budget]).booleanize();
    }
    let action = job.get("_run_task").to::<Callable>();
    if action.is_valid() {
        if !copy_bodies(job, budget) {
            return false;
        }
        let task = WorkerThreadPool::singleton()
            .add_task_ex(&action)
            .description("zz nav prune")
            .done();
        job.set("_task", &task.to_variant());
        job.set("_run_task", &Callable::invalid().to_variant());
    }
    complete(job)
}

pub(super) fn plan_ready(job: &mut Obj) -> bool {
    if !PLAN.extends(job) || PLAN.own(job) & 1 != 0 {
        return job.call("done", &[]).booleanize();
    }
    complete(job)
}

pub(super) fn release(job: &mut Obj) {
    if !PLAN.extends(job) || PLAN.own(job) & 4 != 0 {
        job.call("release", &[]);
    } else {
        join(job);
        job.set("_twin", &Variant::nil());
    }
}

pub(super) fn land(job: &mut Obj) -> bool {
    if !PLAN.extends(job) || PLAN.own(job) & 2 != 0 {
        return job.call("finish", &[]).booleanize();
    }
    join(job);
    let adopt_now = job.get("graph");
    let adopt_value = job.get("_twin");
    let adopted = job
        .call("_adopt", vslice![adopt_now, adopt_value])
        .booleanize();
    job.set("_twin", &Variant::nil());
    if adopted {
        let routes = job.get("_found");
        job.set("routes", &routes);
    }
    adopted
}

fn constant(horde: &Obj, name: &str) -> Option<Variant> {
    let mut script = horde.get_script()?;
    loop {
        if let Some(value) = script.get_script_constant_map().get(name) {
            return Some(value);
        }
        script = script.get_base_script()?;
    }
}

fn start(horde: &Obj, class: &str, args: &[Variant]) -> Option<Obj> {
    let mut script = constant(horde, class)?.try_to::<Gd<Script>>().ok()?;
    script.call("begin", args).try_to().ok()
}

pub(super) fn poll(horde: &mut Obj) {
    if HORDE.own(horde) & 1 != 0 {
        horde.call("_poll_nav", &[]);
        return;
    }
    let Some(config) = obj(horde, "config") else {
        return;
    };
    let budget = num(&config, "nav_budget_ms");
    if let Some(mut job) = obj(horde, "_warming")
        && warm(&mut job, horde, budget)
    {
        let landed = job.call("land", vslice![horde.get("sections")]);
        horde.set("_warming", &landed);
        horde.call("_finish_map_build", &[]);
    }
    let Some(mut job) = obj(horde, "_nav_job") else {
        return;
    };
    let mut pruning = obj(horde, "_pruning");
    if pruning.is_none() {
        if !advance(&mut job, budget) {
            return;
        }
        if flag(&config, "nav_prune_thread") {
            let version = constant(horde, "PRUNE_VERSION").unwrap_or_else(|| 13i64.to_variant());
            pruning = start(
                horde,
                "ZzNavPruneThread",
                vslice![
                    horde.get("game"),
                    job,
                    horde.callable("_required_spots"),
                    version
                ],
            );
            if let Some(pruning) = pruning {
                horde.set("_pruning", &pruning.to_variant());
                return;
            }
        }
    }
    if let Some(mut worker) = pruning {
        if !prune(&mut worker, budget) {
            return;
        }
        worker.call("finish", vslice![horde.get("sections")]);
        horde.set("_pruning", &Variant::nil());
    }
    horde.set("_nav_job", &Variant::nil());
    job.call("flush_log", &[]);
    let result = horde.call("_apply_nav", vslice![job.get("nav"), job]);
    if !result
        .try_to::<Obj>()
        .ok()
        .is_some_and(|result| flag(&result, "ok"))
    {
        godot_error!("The horde has nowhere to walk on this map");
        horde.set("_map_nav_pending", &false.to_variant());
        return;
    }
    let pending = flag(horde, "_map_nav_pending");
    let mut warming = None;
    let os = godot::classes::Os::singleton();
    if pending
        && flag(&config, "nav_warm_bots")
        && (!os.has_feature("web") || os.has_feature("threads"))
    {
        let graph = obj(horde, "spawner").and_then(|s| obj(&s, "nav"));
        warming = start(
            horde,
            "ZzNavWarmThread",
            vslice![graph, horde.callable("_mark_narrow")],
        );
    }
    horde.set("_warming", &warming.to_variant());
    if pending && warming.is_none() {
        horde.call("_finish_map_build", &[]);
    }
}

pub(super) fn plan(horde: &mut Obj) {
    if HORDE.own(horde) & 2 != 0 {
        horde.call("_plan_notes", &[]);
        return;
    }
    let Some(mut notes) = obj(horde, "notes") else {
        return;
    };
    let mut posts = PackedVector3Array::new();
    for raw in rows(&zz_asks::usable_posts(horde)) {
        let values = rows(&raw);
        if let [x, y, z, ..] = values.as_slice() {
            posts.push(Vector3::new(
                super::float(x) as f32,
                super::float(y) as f32,
                super::float(z) as f32,
            ));
        }
    }
    super::notes::narrow(horde, 0);
    let graph = obj(horde, "spawner").and_then(|s| obj(&s, "nav"));
    notes.call("plan", vslice![graph, horde.get("spawn_ground"), posts]);
}

#[godot_api(secondary)]
impl GSSimZzHordeTick {
    #[func]
    fn poll_nav(mut horde: Obj) {
        let _entered = crate::stock::entered(&horde, "_poll_nav");
        poll(&mut horde);
    }
    #[func]
    fn plan_notes(mut horde: Obj) {
        let _entered = crate::stock::entered(&horde, "_plan_notes");
        plan(&mut horde);
    }
}
