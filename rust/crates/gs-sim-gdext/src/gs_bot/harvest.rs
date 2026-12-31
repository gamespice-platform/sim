//! Budgeted verification of recorded rides. Each job retains its replay, start
//! and RNG across slices, so the same actions run regardless of the frame budget.
use super::surf_hooks;
use crate::{
    game_frame::{num, obj},
    stock::Stock,
    surf_cache::GSSimSurfCache,
    surf_ride::{ACTIONS, ANCHORED_FROM, HEADING_SPEED, heading_of},
};
use godot::{
    classes::{Os, Time},
    prelude::*,
};
type Obj = Gd<Object>;
fn int(o: &Obj, key: &str) -> i64 {
    o.get(key).try_to().unwrap_or_default()
}
fn set(o: &mut Obj, key: &str, value: impl ToGodot) {
    o.set(key, &value.to_variant())
}
fn flag(o: &Obj, key: &str) -> bool {
    o.get(key).booleanize()
}
fn bump(o: &mut Obj, key: &str) {
    set(o, key, int(o, key) + 1)
}
fn now() -> i64 {
    Time::singleton().get_ticks_usec() as i64
}
fn make(o: &Obj, key: &str) -> Option<Obj> {
    obj(o, key)?.call("new", &[]).try_to().ok()
}
fn stock(o: &Obj, s: &Stock) -> bool {
    s.extends(o) && s.own(o) == 0
}

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimRideHarvest {}

#[godot_api]
impl GSSimRideHarvest {
    #[func]
    fn action_for(yaw: f64, stick: Vector2, jump: bool, velocity: Vector3, reference: f64) -> i64 {
        quantise(yaw, stick, jump, velocity, reference)
    }
    #[func]
    fn entries(episode: Obj, schema: Obj, reference: f64, hold: i64) -> PackedFloat32Array {
        entries(&episode, &schema, reference, hold.max(1) as usize)
    }
    #[func]
    fn advance(mut run: Obj, deadline: i64, limit: i64) -> i64 {
        advance(&mut run, deadline, limit)
    }
    #[func]
    fn command(pilot: Obj, state: Obj) -> Option<Obj> {
        command_stock(&pilot, &state)
    }
    #[func]
    fn slice(mut job: Obj) -> bool {
        slice(&mut job)
    }
}

fn quantise(yaw: f64, stick: Vector2, jump: bool, velocity: Vector3, reference: f64) -> i64 {
    if jump {
        return 8;
    }
    if stick.length() < 0.1 {
        return 0;
    }
    let heading = heading_of(velocity, reference);
    let wish = yaw + f64::from(-stick.x).atan2(f64::from(stick.y)).to_degrees();
    let mut best = 0;
    let mut distance = f64::INFINITY;
    for (i, (angle, jump)) in ACTIONS.iter().enumerate() {
        if *jump {
            continue;
        }
        let Some(angle) = angle else {
            continue;
        };
        let origin = if i >= ANCHORED_FROM {
            reference
        } else {
            heading
        };
        let d = ((origin + angle - wish + 180.).rem_euclid(360.) - 180.).abs();
        if d < distance - 0.001 {
            distance = d;
            best = i as i64;
        }
    }
    best
}

fn entries(ep: &Obj, schema: &Obj, reference: f64, hold: usize) -> PackedFloat32Array {
    let mut offsets = [None; 5];
    let mut cursor = 0;
    for name in ["observation", "action"] {
        for row in schema
            .get(name)
            .try_to::<VarArray>()
            .unwrap_or_default()
            .iter_shared()
        {
            let Ok(row) = row.try_to::<VarArray>() else {
                continue;
            };
            let field = row.at(0).stringify().to_string();
            if let Some(index) = ["position", "velocity", "yaw", "move", "jump"]
                .iter()
                .position(|s| *s == field)
            {
                offsets[index] = Some(cursor);
            }
            cursor += row.at(1).try_to::<i64>().unwrap_or_default().max(0) as usize;
        }
    }
    let [Some(p), Some(v), Some(y), Some(m), Some(j)] = offsets else {
        return PackedFloat32Array::new();
    };
    let frame = int(ep, "frame_size") as usize;
    if frame == 0 || frame < cursor || p + 2 >= frame || v + 2 >= frame || m + 1 >= frame {
        return PackedFloat32Array::new();
    }
    let ticks = ep
        .get("ticks")
        .try_to::<PackedFloat32Array>()
        .unwrap_or_default();
    let mut rows = ticks.as_slice().chunks_exact(frame).peekable();
    let vec = |row: &[f32], i: usize| Vector3::new(row[i], row[i + 1], row[i + 2]);
    let mut result = Vec::new();
    while let Some(row) = rows.next() {
        let point = vec(row, p);
        let velocity = vec(row, v);
        let action = quantise(
            row[y] as f64,
            Vector2::new(row[m], row[m + 1]),
            row[j] > 0.5,
            velocity,
            reference,
        );
        let next = rows.peek().copied().unwrap_or(row);
        for index in 0..if rows.peek().is_some() { hold } else { 1 } {
            let fraction = index as f32 / hold as f32;
            let pos = point.lerp(vec(next, p), fraction);
            let vel = velocity.lerp(vec(next, v), fraction);
            result.extend([pos.x, pos.y, pos.z, vel.x, vel.y, vel.z, action as f32]);
        }
    }
    PackedFloat32Array::from(result)
}

fn reset(pilot: &mut Obj) {
    for key in ["_override", "_tracked", "_following", "_grounded_api"] {
        set(pilot, key, -1i64);
    }
    for key in [
        "_override_left",
        "_tracked_left",
        "_tick",
        "_cooldown",
        "_hopeless_streak",
        "_pred_head",
        "_end_event",
        "_end_override_left",
        "_fc_left",
    ] {
        set(pilot, key, 0i64);
    }
    for key in ["_vt_pending", "_drive_asked", "_scripted", "_fc_pending"] {
        set(pilot, key, false);
    }
    for key in ["_vt_state", "_drive", "_end"] {
        pilot.set(key, &Variant::nil());
    }
    set(pilot, "_forecast_tick", -1000i64);
    set(pilot, "_pred_p", PackedVector3Array::new());
    set(pilot, "_pred_v", PackedVector3Array::new());
}

fn pilot(
    harvest: &mut Obj,
    ep: &Obj,
    host: &Obj,
    sim: &Obj,
    cfg: &Obj,
    hold: usize,
) -> Option<Obj> {
    if harvest.get("_pilot_ep") == ep.to_variant()
        && let Some(pilot) = obj(harvest, "_pilot")
    {
        return Some(pilot);
    }
    let mut pilot = make(harvest, "_pilot_type")?;
    static HOST: Stock = Stock::new("fc_surf_rides.gd", &["pilot_setup"]);
    if stock(host, &HOST) {
        let course = obj(&obj(host, "_replay_course")?, "current")?;
        pilot.set("reference_yaw", &course.get("start_yaw"));
        pilot.set("score", &course.get("score"));
    } else {
        host.clone().call("pilot_setup", vslice![&pilot, ep]);
    }
    let rows = entries(
        ep,
        &obj(harvest, "schema")?,
        num(&pilot, "reference_yaw"),
        hold,
    );
    let len = (rows.len() / 7) as i32;
    let ends = PackedInt32Array::from(vec![len; len as usize]);
    let mut index = GSSimSurfCache::new_gd();
    {
        let mut cache = index.bind_mut();
        cache.load(rows.clone());
        cache.set_ride_ends(ends.clone());
        cache.set_moves(
            ACTIONS.iter().map(|(a, _)| a.unwrap_or(f64::NAN)).collect(),
            ACTIONS.iter().map(|(_, jump)| u8::from(*jump)).collect(),
            ANCHORED_FROM as i64,
            HEADING_SPEED,
        );
    }
    set(&mut pilot, "entries", rows);
    set(&mut pilot, "_ride_end", ends);
    set(&mut pilot, "_index", index);
    set(&mut pilot, "sim", sim);
    set(&mut pilot, "tracking", flag(cfg, "pilot_tracking"));
    set(&mut pilot, "horizon", int(cfg, "pilot_horizon"));
    set(harvest, "_pilot_ep", ep);
    set(harvest, "_pilot", &pilot);
    Some(pilot)
}

fn begin(harvest: &mut Obj, ep: &Obj, state: &Obj) -> Option<Obj> {
    let host = obj(harvest, "host")?;
    let sim = obj(harvest, "sim")?;
    let cfg = obj(harvest, "config")?;
    let mut run = make(harvest, "_run_type")?;
    let rate = num(&ep, "rate");
    let delta = num(&sim, "delta");
    let hold = if rate <= 0. || delta <= 0. {
        1
    } else {
        (1. / (delta * rate)).round().max(1.) as i64
    };
    let count = ep.get("ticks").try_to::<PackedFloat32Array>().ok()?.len() as i64
        / int(ep, "frame_size").max(1);
    bump(harvest, "replays");
    if !flag(&cfg, "piloted") || !host.has_method("pilot_setup") {
        set(
            &mut run,
            "verdict",
            open_loop(harvest, ep, state, hold, count),
        );
        return Some(run);
    }
    bump(harvest, "piloted_replays");
    let mut pilot = pilot(harvest, ep, &host, &sim, &cfg, hold as usize)?;
    set(&mut run, "harvest", &*harvest);
    set(&mut run, "ep", ep);
    if pilot
        .get("entries")
        .try_to::<PackedFloat32Array>()
        .ok()?
        .is_empty()
    {
        set(&mut run, "verdict", -1i64);
        return Some(run);
    }
    reset(&mut pilot);
    set(&mut run, "pilot", pilot);
    run.set("state", &crate::surf_sim::duplicate(&state.to_variant()));
    set(&mut run, "left", count * hold + int(&cfg, "settle_ticks"));
    Some(run)
}

fn landing(host: &Obj, state: &Obj, ep: &Obj, event: i64) -> i64 {
    static HOST: Stock = Stock::new("fc_surf_rides.gd", &["landing"]);
    if stock(host, &HOST) {
        let Some(mut course) = obj(host, "_replay_course").and_then(|r| obj(&r, "current")) else {
            return -1;
        };
        return match crate::surf_ride::event_of(&mut course, state) {
            1 => 1,
            2 | 3 => -1,
            _ => 0,
        };
    }
    host.clone()
        .call("landing", vslice![state, event, ep])
        .try_to()
        .unwrap_or_default()
}

fn command(sim: &Obj, yaw: f64, stick: Vector2, jump: bool) -> Option<Obj> {
    static SIM: Stock = Stock::new("gs_fps_simulator.gd", &["command"]);
    if !stock(sim, &SIM) {
        return sim
            .clone()
            .call("command", vslice![yaw, stick, jump])
            .try_to()
            .ok();
    }
    let mut idle = obj(sim, "_idle")?;
    set(&mut idle, "yaw", yaw);
    set(&mut idle, "move", stick);
    set(&mut idle, "buttons", i64::from(jump));
    Some(idle)
}

fn run_tick(host: &Obj, sim: &Obj, ep: &Obj, state: &Obj, input: &Obj) -> i64 {
    let event =
        crate::surf_sim::single(&sim.to_variant(), &state.to_variant(), &input.to_variant())
            .try_to::<i64>()
            .unwrap_or_default();
    let landed = landing(host, state, ep, event);
    if landed != 0 {
        landed
    } else if event != 0 {
        -1
    } else {
        0
    }
}

fn open_loop(harvest: &Obj, ep: &Obj, state: &Obj, hold: i64, count: i64) -> i64 {
    let Some(sim) = obj(harvest, "sim") else {
        return -1;
    };
    let Some(host) = obj(harvest, "host") else {
        return -1;
    };
    let Some(cfg) = obj(harvest, "config") else {
        return -1;
    };
    let Some(schema) = obj(harvest, "schema") else {
        return -1;
    };
    let frame = int(ep, "frame_size") as usize;
    let obs = schema
        .get("observation")
        .try_to::<VarArray>()
        .unwrap_or_default()
        .iter_shared()
        .filter_map(|row| row.try_to::<VarArray>().ok())
        .map(|row| row.at(1).try_to::<i64>().unwrap_or_default().max(0) as usize)
        .sum::<usize>();
    let ticks = ep
        .get("ticks")
        .try_to::<PackedFloat32Array>()
        .unwrap_or_default();
    if count == 0 || frame < obs + 4 {
        return -1;
    }
    let settle = (int(&cfg, "settle_ticks") + hold - 1) / hold;
    static HOST: Stock = Stock::new("fc_surf_rides.gd", &["replay_command"]);
    for i in 0..count + settle {
        let base = i.min(count - 1) as usize * frame;
        let action = &ticks.as_slice()[base + obs..base + frame];
        for _ in 0..hold {
            let input = if stock(&host, &HOST) {
                command(
                    &sim,
                    action[0] as f64,
                    Vector2::new(action[1], action[2]),
                    action[3] > 0.5,
                )
            } else {
                host.clone()
                    .call(
                        "replay_command",
                        vslice![&sim, PackedFloat32Array::from(action), state],
                    )
                    .try_to()
                    .ok()
            };
            let Some(input) = input else {
                return -1;
            };
            let verdict = run_tick(&host, &sim, ep, state, &input);
            if verdict != 0 {
                return verdict;
            }
        }
    }
    0
}

pub(crate) fn pilot_command(pilot: &Obj, state: &Obj) -> Option<Obj> {
    static PILOT: Stock = Stock::new("gs_bot_surf_pilot.gd", &["command", "action"]);
    if !stock(pilot, &PILOT) {
        return pilot.clone().call("command", vslice![state]).try_to().ok();
    }
    command_stock(pilot, state)
}

fn command_stock(pilot: &Obj, state: &Obj) -> Option<Obj> {
    let sim = obj(pilot, "sim")?;
    let reference = num(pilot, "reference_yaw");
    let heading = heading_of(state.get("velocity").try_to().ok()?, reference);
    let action = surf_hooks::action(pilot.clone(), state.to_variant()) as usize;
    let (angle, jump) = ACTIONS.get(action).copied().unwrap_or(ACTIONS[0]);
    let stick = angle.map_or(Vector2::ZERO, |a| {
        let r = (a + if action >= ANCHORED_FROM {
            reference - heading
        } else {
            0.
        })
        .to_radians();
        Vector2::new(-r.sin() as f32, r.cos() as f32)
    });
    command(&sim, heading, stick, jump)
}

fn advance(run: &mut Obj, deadline: i64, limit: i64) -> i64 {
    let mut verdict = int(run, "verdict");
    if verdict != 2 {
        return verdict;
    }
    let Some(harvest) = obj(run, "harvest") else {
        return -1;
    };
    let Some(sim) = obj(&harvest, "sim") else {
        return -1;
    };
    let Some(host) = obj(&harvest, "host") else {
        return -1;
    };
    let Some(ep) = obj(run, "ep") else {
        return -1;
    };
    let Some(state) = obj(run, "state") else {
        return -1;
    };
    let Some(pilot) = obj(run, "pilot") else {
        return -1;
    };
    let mut left = int(run, "left");
    let mut done = 0;
    while verdict == 2 {
        if left <= 0 {
            verdict = 0;
            break;
        }
        left -= 1;
        done += 1;
        let Some(input) = pilot_command(&pilot, &state) else {
            verdict = -1;
            break;
        };
        let landed = run_tick(&host, &sim, &ep, &state, &input);
        if landed != 0 {
            verdict = landed;
        }
        if (limit > 0 && done >= limit) || (deadline > 0 && now() >= deadline) {
            break;
        }
    }
    set(run, "left", left);
    set(run, "steps", int(run, "steps") + done);
    set(run, "verdict", verdict);
    verdict
}

fn perturb(host: &Obj, state: &Obj, job: &Obj, cfg: &Obj) -> Option<Obj> {
    let mut rng = obj(job, "_rng")?;
    let metres = num(cfg, "perturb_metres");
    let speed = num(cfg, "perturb_speed");
    static HOST: Stock = Stock::new("fc_surf_rides.gd", &["perturb"]);
    if !stock(host, &HOST) {
        return host
            .clone()
            .call("perturb", vslice![state, &rng, metres, speed])
            .try_to()
            .ok();
    }
    let mut moved = crate::surf_sim::duplicate(&state.to_variant())
        .try_to::<Obj>()
        .ok()?;
    let mut draw = |limit: f64| (limit * (crate::random::next_unit(&mut rng) * 2. - 1.)) as f32;
    let at = moved.get("position").try_to::<Vector3>().ok()?;
    set(
        &mut moved,
        "position",
        at + Vector3::new(draw(metres), 0., draw(metres)),
    );
    let v = moved.get("velocity").try_to::<Vector3>().ok()?;
    let flat = Vector2::new(v.x, v.z);
    if flat.length() > 0.01 {
        let scale = (flat.length() + draw(speed)).max(0.) / flat.length();
        set(
            &mut moved,
            "velocity",
            Vector3::new(v.x * scale, v.y, v.z * scale),
        );
    }
    Some(moved)
}
fn finish(job: &mut Obj, ep: &Obj, cfg: &Obj, landed: bool) {
    let starts = int(cfg, "starts");
    let start = int(job, "_start");
    let rate = if starts > 0 && start > 0 {
        int(job, "_landed") as f64 / starts as f64
    } else if landed {
        1.
    } else {
        0.
    };
    let ok = landed && rate >= num(cfg, "min_score");
    let score = if ok { rate } else { 0. };
    let verdict = vdict! {"episode":ep,"ok":ok,"score":score,"landed":landed,"starts":start};
    if let Ok(mut rows) = job.get("verdicts").try_to::<VarArray>() {
        rows.push(&verdict.to_variant());
    }
    bump(job, "_index");
    set(job, "_start", -1i64);
}

fn after(job: &mut Obj, ep: &Obj, host: &Obj, cfg: &Obj, verdict: i64) {
    let landed = verdict == 1;
    if int(job, "_start") < 0 {
        set(job, "_base_ok", landed);
        set(job, "_start", 0i64);
        set(job, "_landed", 0i64);
        if let Some(mut class) = obj(job, "_stream_type") {
            let rng = class.call("new", vslice![int(cfg, "seed") + int(ep, "id")]);
            job.set("_rng", &rng);
        }
        if !landed || int(cfg, "starts") == 0 || !host.has_method("perturb") {
            finish(job, ep, cfg, landed);
        }
        return;
    }
    if landed {
        bump(job, "_landed");
    }
    bump(job, "_start");
    if int(job, "_start") >= int(cfg, "starts") {
        finish(job, ep, cfg, true);
    }
}

fn one(
    job: &mut Obj,
    harvest: &mut Obj,
    host: &Obj,
    cfg: &Obj,
    ep: &Obj,
    deadline: i64,
    limit: i64,
) -> i64 {
    set(job, "_stopped", false);
    let mut run = if let Some(run) = obj(job, "_run") {
        run
    } else {
        let Some(state) = host
            .clone()
            .call("replay_start", vslice![ep])
            .try_to::<Obj>()
            .ok()
        else {
            finish(job, ep, cfg, false);
            return 0;
        };
        let state = if int(job, "_start") < 0 {
            Some(state)
        } else {
            perturb(host, &state, job, cfg)
        };
        let Some(run) = state.and_then(|state| begin(harvest, ep, &state)) else {
            after(job, ep, host, cfg, -1);
            return 0;
        };
        set(job, "_run", &run);
        run
    };
    let before = int(&run, "steps");
    let verdict = advance(&mut run, deadline, limit);
    let used = int(&run, "steps") - before;
    if verdict == 2 {
        set(job, "_stopped", true);
    } else {
        job.set("_run", &Variant::nil());
        after(job, ep, host, cfg, verdict);
    }
    used
}

fn slice(job: &mut Obj) -> bool {
    let Some(mut harvest) = obj(job, "_harvest") else {
        return false;
    };
    let Some(host) = obj(&harvest, "host") else {
        return false;
    };
    let Some(cfg) = obj(&harvest, "config") else {
        return false;
    };
    let deadline = now() + (num(&cfg, "budget_msec") * 1000.) as i64;
    let limit = int(&cfg, "slice_steps");
    let mut used = 0;
    let episodes = job
        .get("_episodes")
        .try_to::<godot::builtin::AnyArray>()
        .unwrap_or_default();
    while let Some(ep) = episodes
        .get(int(job, "_index") as usize)
        .and_then(|v| v.try_to::<Obj>().ok())
    {
        used += one(
            job,
            &mut harvest,
            &host,
            &cfg,
            &ep,
            deadline,
            (limit - used).max(0),
        );
        if flag(job, "_stopped") || now() >= deadline || (limit > 0 && used >= limit) {
            break;
        }
    }
    (int(job, "_index") as usize) < episodes.len()
}

/// GSJob's recursive lock protects a slice. Send its completion only once the
/// outermost owner has released the lock.
pub(crate) fn step(job: &mut Obj) {
    static JOB: Stock = Stock::new(
        "gs_bot_ride_harvest_job.gd",
        &["step", "_step", "_setup", "_teardown"],
    );
    if !stock(job, &JOB) || flag(job, "cancel_requested") {
        if !job.call("is_settled", &[]).booleanize() {
            job.call("step", &[]);
        }
        return;
    }
    let Some(mut lock) = obj(job, "_lock") else {
        return;
    };
    lock.call("lock", &[]);
    bump(job, "_held");
    if int(job, "state") == 0 {
        set(job, "state", 1i64);
    }
    if int(job, "state") == 1
        && !slice(job)
        && let Some(mut result) = make(job, "_result_type")
    {
        set(&mut result, "ok", true);
        result.set("_value", &job.get("verdicts"));
        set(job, "state", 2i64);
        set(job, "result", &result);
        set(job, "_unsent", result);
    }
    let depth = int(job, "_held") - 1;
    set(job, "_held", depth);
    let send = if depth == 0 {
        obj(job, "_unsent")
    } else {
        None
    };
    if send.is_some() {
        job.set("_unsent", &Variant::nil());
    }
    lock.call("unlock", &[]);
    if let Some(result) = send {
        let os = Os::singleton();
        if os.get_thread_caller_id() == os.get_main_thread_id() {
            job.emit_signal("finished", vslice![result]);
        } else {
            job.call_deferred("emit_signal", vslice!["finished", result]);
        }
    }
}
