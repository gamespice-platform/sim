//! Stock forecasts and pilot turns. Only a game-supplied rule needs a materialized state.
use crate::fps_rows;
use crate::motor::GSSimFpsBody;
use crate::motor_places::at;
use crate::stock::Stock;
use crate::surf_ahead::GSSimAhead;
use crate::surf_cache::GSSimSurfCache;
use crate::surf_pilot::{GSSimSurfPilot, Slot};
use godot::classes::Time;
use godot::prelude::*;

type Obj = Gd<Object>;
static SIM: Stock = Stock::new(
    "gs_fps_simulator.gd",
    &["native_pilot", "pilot_turn", "advance", "step", "command"],
);
static COURSE: Stock = Stock::new("gs_bot_surf_course.gd", &["score", "progress"]);
static PILOT: Stock = Stock::new("gs_bot_surf_pilot.gd", &["_command_ahead", "_worth"]);
const PATH: usize = 55;
const SUMS: usize = 4;
const RAN: usize = 7;

fn time() -> i64 {
    Time::singleton().get_ticks_usec() as i64
}
fn add(o: &mut Obj, key: &str, count: i64) {
    let prev = o.get(key).to::<i64>();
    o.set(key, &(prev + count).to_variant());
}
fn told(sim: &Obj) -> Option<Gd<GSSimAhead>> {
    if sim.get("oracle") != sim.get("_told_oracle")
        || sim.get("mechanics") != sim.get("_told_mechanics")
    {
        return None;
    }
    sim.get("_ahead")
        .try_to::<Obj>()
        .ok()?
        .get("_native")
        .try_to()
        .ok()
}

fn forget(m: &mut Obj) {
    m.set("_rest_valid", &false.to_variant());
    m.set("batch_clocks", &0i64.to_variant());
    m.set("_crouch_pending", &false.to_variant());
}

fn count(sim: &Obj, arr: &[f64], ticks: i64, flags: i64) {
    let mut motor = sim.get("motor").to::<Obj>();
    let mut body = sim.get("body").to::<Obj>();
    add(&mut motor, "ticks_simulated", ticks);
    for (i, key) in [
        "depenetrated_ticks",
        "embedded_ticks",
        "lifted_ticks",
        "stuck_ticks",
        "duplicate_plane_ticks",
        "crease_leg_ticks",
        "split_leg_ticks",
        "world_touches",
        "hull_blocks",
        "hull_stops",
        "slides",
        "launches",
        "dashes",
        "wall_runs",
        "wall_jumps",
        "view_turn",
        "reused_ground_ticks",
        "settled_ground_ticks",
        "stuck_ticks",
    ]
    .iter()
    .enumerate()
    {
        if i == 15 {
            motor.set(key, &arr[i].to_variant());
        } else if !(7..10).contains(&i) && arr[i] != 0.0 {
            add(&mut motor, key, arr[i] as i64);
        }
    }
    if flags & 16 != 0 {
        godot_warn!("[gs_player_controller] velocity became non-finite; reset to zero");
    }
    crate::fps_bodies::batch_done(&mut body, [arr[7] as i64, arr[8] as i64, arr[9] as i64]);
}

fn leave(m: &Obj, s: &mut Obj, cols: PackedFloat64Array, ticks: i64, ground: i64, flags: i64) {
    let t = m.get("tunables").to::<Obj>();
    s.set("_f", &cols.to_variant());
    if flags & 4 != 0 {
        s.set("surface", &StringName::default().to_variant());
    }
    add(s, "tick", ticks);
    let pitch = 0.0f64.clamp(t.get("pitch_min").to(), t.get("pitch_max").to());
    s.set("pitch", &pitch.to_variant());
    s.set("ground_ticks", &ground.to_variant());
    s.set("sprinting", &false.to_variant());
    s.set("stamina", &1.0f64.to_variant());
    s.set("stamina_exhausted", &false.to_variant());
    s.set("stamina_delay_left", &0.0f64.to_variant());
}

fn parts(sim: &Obj, s: &Obj) -> Option<Slot> {
    let mut motor = sim.get("motor").try_to::<Obj>().ok()?;
    let cols = s.get("_f").try_to::<PackedFloat64Array>().ok()?;
    if cols.len() != 32 {
        return None;
    }
    let mut tun = Vec::new();
    let mut extra = Vec::new();
    let t = motor.get("tunables").to::<Obj>();
    let mut idle = sim.get("_idle").to::<Obj>();
    idle.set("yaw", &cols[12].to_variant());
    idle.set("buttons", &0i64.to_variant());
    idle.set("move", &Vector2::ZERO.to_variant());
    let plain = cols[30] == 0.0 && cols[31] == 0.0 && t.get("aim_button").to::<i64>() & 1 == 0;
    if plain
        && motor
            .get_script()
            .is_some_and(|s| s.get_path().to_string().ends_with("/gs_fps_motor.gd"))
    {
        crate::player_controller::step::effects(&mut motor, s);
        if crate::player_controller::step::can_wait(&motor, s, &idle, &t) {
            let head = fps_rows::tick(&mut motor);
            tun = fps_rows::full(&mut motor, head).to_vec();
            extra.resize(27, 0.0);
            fps_rows::extra(
                &mut motor,
                s,
                &idle,
                sim.get("delta").to(),
                false,
                &mut extra,
            );
        }
    }
    Some(Slot {
        template: s.to_variant(),
        c: cols.to_vec(),
        tun,
        extra,
        reuse: motor.get("reuse_settled_ground").booleanize(),
        ground_ticks: s.get("ground_ticks").to(),
        jump_button: 1,
        ticks: 0,
        flags: 0,
    })
}

fn body(sim: &Obj) -> Option<(Gd<GSSimFpsBody>, [i64; 3])> {
    let mut body = sim.get("body").try_to::<Obj>().ok()?;
    let meta = PackedInt64Array::from([0, 0, 0]).to_variant();
    let native = crate::fps_bodies::batch_open(&mut body, &meta, 0)
        .try_to()
        .ok()?;
    let meta = meta.to::<PackedInt64Array>();
    Some((native, meta.as_slice().try_into().ok()?))
}

pub(crate) fn duplicate(state: &Variant) -> Variant {
    if let Ok(s) = state.try_to::<Obj>()
        && s.has_method("duplicate_state")
        && s.has_method("columns")
    {
        return copy_state(&s).to_variant();
    }
    state.call("duplicate_state", &[])
}

pub(crate) fn single(sim: &Variant, state: &Variant, command: &Variant) -> Variant {
    if let (Ok(sim), Ok(state), Ok(command)) = (
        sim.try_to::<Obj>(),
        state.try_to::<Obj>(),
        command.try_to::<Obj>(),
    ) && SIM.extends(&sim)
    {
        return step(&sim, &state, &command).to_variant();
    }
    sim.call("step", &[state.clone(), command.clone()])
}

fn copy_state(from: &Obj) -> Option<Obj> {
    let mut script = from.get_script()?;
    let mut state = script.call("new", &[]).try_to::<Obj>().ok()?;
    for key in [
        "_f",
        "pitch",
        "surface",
        "ground_ticks",
        "stamina",
        "stamina_exhausted",
        "stamina_delay_left",
        "sprinting",
        "tick",
    ] {
        state.set(key, &from.get(key));
    }
    let held = from.get("modifiers").to::<Array<Vector2i>>();
    if !held.is_empty() {
        state.set("modifiers", &held.duplicate_shallow().to_variant());
    }
    Some(state)
}

pub(crate) struct Runner {
    sim: Obj,
    ridden: Obj,
    act: Callable,
    worth: Callable,
}

impl Runner {
    pub(crate) fn origin(&self) -> Option<Slot> {
        parts(&self.sim, &self.ridden)
    }
    pub(crate) fn open(&self) -> Option<(Gd<GSSimFpsBody>, [i64; 3])> {
        forget(&mut self.sim.get("motor").to());
        body(&self.sim)
    }

    fn materialize(&self, slot: &Slot) -> Option<Obj> {
        let mut state = copy_state(&slot.template.try_to().ok()?)?;
        if slot.ticks > 0 {
            leave(
                &self.sim.get("motor").to(),
                &mut state,
                PackedFloat64Array::from(slot.c.as_slice()),
                slot.ticks,
                slot.ground_ticks,
                slot.flags,
            );
        }
        Some(state)
    }

    pub(crate) fn step(
        &self,
        slot: &mut Slot,
        first: i64,
        policy: &Gd<GSSimSurfCache>,
        yaw: f64,
    ) -> Option<i64> {
        let state = self.materialize(slot)?;
        let command = if self.act.method_name() == Some(StringName::from("_command_ahead"))
            && self
                .act
                .object()
                .is_some_and(|p| PILOT.extends(&p) && PILOT.own(&p) & 1 == 0)
        {
            let policy = policy.bind();
            let v = at(&slot.c, 3);
            let action = if first >= 0 {
                first
            } else {
                policy.action(at(&slot.c, 0), v)
            };
            let command = policy.moves.as_ref()?.command(action as usize, v, yaw)?;
            let mut idle = self.sim.get("_idle").to::<Obj>();
            idle.set("yaw", &command.yaw.to_variant());
            idle.set(
                "move",
                &Vector2::new(command.stick[0], command.stick[1]).to_variant(),
            );
            idle.set("buttons", &i64::from(command.jump).to_variant());
            idle
        } else {
            self.act.call(&vslice![&state, first]).try_to().ok()?
        };
        let event = step(&self.sim, &state, &command);
        *slot = parts(&self.sim, &state)?;
        Some(event)
    }

    pub(crate) fn score(&self, slot: &Slot) -> f64 {
        let mut score = self.worth.clone();
        if score.method_name() == Some(StringName::from("_worth"))
            && let Some(pilot) = score.object()
            && PILOT.extends(&pilot)
            && PILOT.own(&pilot) & 2 == 0
        {
            score = pilot.get("score").to();
        }
        if !score.is_valid() {
            return 0.0;
        }
        if score.method_name() == Some(StringName::from("score"))
            && let Some(course) = score.object()
            && COURSE.extends(&course)
            && scored(&course)
        {
            let pos = at(&slot.c, 0);
            let vel = at(&slot.c, 3);
            let p = Vector3::new(pos.x, pos.y, pos.z);
            let v = Vector3::new(vel.x, vel.y, vel.z);
            let penalty = course.get("unsupported_fn").to::<Callable>();
            let unsupported = penalty.is_valid()
                && self
                    .materialize(slot)
                    .is_some_and(|s| penalty.call(&[s.to_variant()]).booleanize());
            return worth(&course, p, v, unsupported);
        }
        self.materialize(slot).map_or(0.0, |s| {
            score
                .call(&[s.to_variant()])
                .try_to_relaxed()
                .unwrap_or_default()
        })
    }
}

/// Whether the course scores a state the stock way, or Airdrift's.
fn scored(course: &Obj) -> bool {
    #[cfg(feature = "airdrift")]
    if crate::airdrift_port::course::scores(course) {
        return true;
    }
    COURSE.own(course) == 0
}

/// Airdrift's guide in place of the stock one: metres along it on the floor plan, and what being under it costs.
fn guided(course: &Obj, p: Vector3) -> Option<(f64, f64)> {
    #[cfg(feature = "airdrift")]
    if crate::airdrift_port::course::scores(course) {
        use crate::airdrift_port::course::{along, under_guide};
        return Some((along(course, p)?, under_guide(course, p)));
    }
    let _ = (course, p);
    None
}

fn worth(course: &Obj, p: Vector3, v: Vector3, unsupported: bool) -> f64 {
    let start = course.get("start").to::<Vector3>();
    let guide = course.get("guide").to::<PackedVector3Array>();
    let own = guided(course, p);
    let progress = if let Some((along, _)) = own {
        along
    } else if guide.len() < 2 {
        if course.get("toward_goal").booleanize() {
            let goal = course.get("goal_centre").to::<Vector3>();
            let distance = |a: Vector3| Vector2::new(goal.x - a.x, goal.z - a.z).length() as f64;
            distance(start) - distance(p)
        } else {
            (p - start).dot(course.get("_dir").to()) as f64
        }
    } else {
        let mut along = 0.0;
        let mut best = 0.0;
        let mut nearest = f32::INFINITY;
        for pair in guide.as_slice().windows(2) {
            let seg = pair[1] - pair[0];
            let len = seg.length() as f64;
            let t = ((p - pair[0]).dot(seg) as f64 / (len * len).max(0.0001)).clamp(0.0, 1.0);
            let d = p.distance_squared_to(pair[0] + seg * t as f32);
            if d < nearest {
                nearest = d;
                best = along + t * len;
            }
            along += len;
        }
        best
    };
    let get = |name: &str| course.get(name).to::<f64>();
    let energy = p.y as f64 + v.length_squared() as f64 / (2.0 * get("gravity"));
    get("progress_weight") * progress + get("energy_weight") * energy
        - if unsupported {
            get("unsupported_penalty")
        } else {
            0.0
        }
        - own.map_or(0.0, |(_, under)| under)
}

fn step(sim: &Obj, s: &Obj, c: &Obj) -> i64 {
    if SIM.own(sim) & 8 != 0 {
        return sim.clone().call("step", &vslice![s, c]).to();
    }
    let mut sim = sim.clone();
    let mut motor = sim.get("motor").to::<Obj>();
    let delta = sim.get("delta").to::<f64>();
    let start = s.get("position");
    let began = time();
    crate::player_controller::step::simulate(&mut motor, s.clone(), c.clone(), delta);
    let mechanics = sim.get("mechanics").to::<Callable>();
    let mut event = if mechanics.is_valid() {
        mechanics
            .call(&vslice![s, &motor, delta, &start])
            .to::<i64>()
    } else {
        0
    };
    add(&mut sim, "steps", 1);
    add(&mut sim, "usec", time() - began);
    let oracle = sim.get("oracle").to::<Callable>();
    if event == 0 && oracle.is_valid() {
        event = if oracle.method_name() == Some(StringName::from("event_at"))
            && let Some(mut course) = oracle.object()
            && COURSE.extends(&course)
        {
            crate::surf_ride::event_of(&mut course, s)
        } else {
            oracle.call(&[s.to_variant()]).to()
        };
    }
    event
}

#[godot_api(secondary)]
impl GSSimAhead {
    #[func(gd_self)]
    fn pilot(
        this: Gd<Self>,
        policy: Gd<GSSimSurfCache>,
        rules: PackedInt64Array,
        reference: f64,
    ) -> Option<Gd<GSSimSurfPilot>> {
        let mut pilot = GSSimSurfPilot::new_gd();
        let ready = pilot.bind_mut().setup(
            this,
            policy,
            rules,
            reference,
            VarArray::new().upcast_any_array(),
        );
        ready.then_some(pilot)
    }

    #[func]
    fn forecast(
        &self,
        sim: Obj,
        mut state: Obj,
        policy: Gd<GSSimSurfCache>,
        steps: i64,
        first: i64,
        held: i64,
        reference: f64,
        path: bool,
    ) -> PackedFloat64Array {
        let Some(slot) = parts(&sim, &state).filter(|slot| !slot.tun.is_empty()) else {
            return PackedFloat64Array::new();
        };
        let Some((body, [hulls, collision, pass])) = body(&sim) else {
            return PackedFloat64Array::new();
        };
        let plan = PackedInt64Array::from([
            steps,
            first,
            held,
            hulls,
            collision,
            pass,
            i64::from(slot.reuse),
            slot.ground_ticks,
            i64::from(path),
            1,
        ]);
        let out = self.run(
            body,
            policy,
            PackedFloat64Array::from(slot.tun),
            PackedFloat64Array::from(slot.c),
            PackedFloat64Array::from(slot.extra),
            plan,
            reference,
        );
        if out.len() < PATH || out[1] < 1.0 {
            return PackedFloat64Array::new();
        }
        let mut m = sim.get("motor").to::<Obj>();
        leave(
            &m,
            &mut state,
            PackedFloat64Array::from(&out.as_slice()[23..PATH]),
            out[1] as i64,
            out[2] as i64,
            out[3] as i64,
        );
        forget(&mut m);
        count(&sim, &out.as_slice()[SUMS..], out[1] as i64, out[3] as i64);
        out
    }

    #[func]
    fn pilot_turn(
        &self,
        mut pilot: Gd<GSSimSurfPilot>,
        sim: Obj,
        state: Obj,
        act: Callable,
        worth: Callable,
    ) -> PackedFloat64Array {
        let columns = state.get("_f").to();
        let runner = Runner {
            sim: sim.clone(),
            ridden: state,
            act,
            worth,
        };
        let out = pilot.bind_mut().decide(columns, Some(&runner));
        if out.len() >= RAN + 21 && out[RAN] > 0.0 {
            count(
                &sim,
                &out.as_slice()[RAN + 2..],
                out[RAN] as i64,
                out[RAN + 1] as i64,
            );
        }
        out
    }
}

pub(crate) fn pilot(
    sim: &mut Obj,
    index: Variant,
    rules: PackedInt64Array,
    yaw: Variant,
) -> Variant {
    if !SIM.extends(sim) || SIM.own(sim) & 1 != 0 {
        return sim.call("native_pilot", &vslice![index, rules, yaw]);
    }
    let Some(ahead) = told(sim) else {
        return Variant::nil();
    };
    let Ok(policy) = index.try_to() else {
        return Variant::nil();
    };
    GSSimAhead::pilot(ahead, policy, rules, yaw.to()).to_variant()
}

pub(crate) fn turn(sim: &Variant, args: &[Variant; 4]) -> Variant {
    let Ok(mut sim) = sim.try_to::<Obj>() else {
        return Variant::nil();
    };
    if !SIM.extends(&sim) || SIM.own(&sim) & 2 != 0 {
        return sim.call("pilot_turn", args);
    }
    let (Some(ahead), Ok(pilot), Ok(state)) = (told(&sim), args[0].try_to(), args[1].try_to())
    else {
        return Variant::nil();
    };
    let start = time();
    let prev = sim.get("usec").to::<i64>();
    let out = ahead
        .bind()
        .pilot_turn(pilot, sim.clone(), state, args[2].to(), args[3].to());
    if !out.is_empty() {
        add(&mut sim, "steps", out[RAN] as i64);
        sim.set("usec", &(prev + time() - start).to_variant());
    }
    out.to_variant()
}

pub(crate) fn advance(sim: &Variant, args: &[Variant; 7]) -> Variant {
    let Ok(mut sim) = sim.try_to::<Obj>() else {
        return Variant::nil();
    };
    if !SIM.extends(&sim) || SIM.own(&sim) & 4 != 0 {
        return sim.call("advance", args);
    }
    let (Some(ahead), Ok(state), Ok(policy)) = (told(&sim), args[0].try_to(), args[1].try_to())
    else {
        return Variant::nil();
    };
    let start = time();
    let out = ahead.bind().forecast(
        sim.clone(),
        state,
        policy,
        args[2].to(),
        args[3].to(),
        args[4].to(),
        args[5].to(),
        args[6].to(),
    );
    if !out.is_empty() {
        add(&mut sim, "steps", out[1] as i64);
        add(&mut sim, "usec", time() - start);
    }
    out.to_variant()
}
