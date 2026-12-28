//! What a tick still asks of script for the bots whose rows are due (`bot_seats`): their rows
//! written anew, a dead bot's intent, the plans and the thinks script has a part in. The loops, the
//! checks and the copies are here; a game's hooks are called by name.
//!
//! Nothing here holds a bind of the seats, a seat or a mind while script runs: script's setters
//! touch the seat, and `row_sit` calls `GSSimBotSeats.row_seat`.

use crate::bot_seats::{GSSimBotSeats, WORD_TOLD};
use crate::brain::GSSimBotMind;
use crate::gs_bot::plain;
use crate::names::{held, names, read, write};
use crate::stock::Stock;
use crate::think_all::opt;
use godot::builtin::AnyArray;
use godot::prelude::*;
use gs_sim_brain::memory::event;

/// `GSBotGoal`'s methods a native think answers for itself.
static GOAL: Stock = Stock::new("gs_bot_goal.gd", &["strays", "presses_on"]);
/// What a subclass may replace of a dead bot's think.
static DEAD: Stock = Stock::new(
    "gs_bot_brain.gd",
    &["think", "_dead", "_row_end", "_forget_target", "_body_out"],
);
/// `GSBotBrain.MAX_STEP`.
const MAX_STEP: f64 = 0.25;
/// The place of the options in a row.
const OPTIONS: usize = 31;
/// The place of the engagement's rolls in an answer.
const ROLLS: usize = 17;
/// `GSBotGoal.GOAL_ROLES`.
const ROLES: [&str; 4] = ["roam", "defend", "attack", "support"];
/// `GSBotGoal.GOAL_KINDS`.
const KINDS: [&str; 8] = [
    "",
    "return",
    "capture",
    "grab",
    "intercept",
    "escort",
    "hold",
    "defend",
];

names!(Names {
    active,
    aim,
    aim_error,
    alive,
    anchor,
    defend_radius,
    dest,
    face,
    fov,
    glance,
    goal,
    goals_native,
    hold_time,
    id,
    kind,
    last,
    leash,
    level,
    map_knowledge,
    memory,
    objective,
    objective_focus,
    pickup,
    pitch,
    policy,
    prediction,
    profile,
    rev,
    revision,
    role,
    row_seat,
    settings,
    sight,
    sight_far,
    sight_far_reuse,
    slide_speed,
    state,
    style,
    target_id,
    team,
    through_walls,
    tricks,
    turn_rate,
    turn_smooth,
    urgent,
    weapon_class,
    yaw,
    batch_looks = "_batch_looks",
    batch_picks = "_batch_picks",
    body_mind = "_body_mind",
    calm_glance = "_calm_glance",
    calm_memory = "_calm_memory",
    calm_prediction = "_calm_prediction",
    calm_rate = "_calm_rate",
    calm_smooth = "_calm_smooth",
    climb = "_climb",
    counter = "_counter",
    dead_plain = "_dead_plain",
    errand_hold = "_errand_hold",
    errand_pickup = "_errand_pickup",
    fight_last = "_fight_last",
    fight_since = "_fight_since",
    fight_spot = "_fight_spot",
    free_until = "_free_until",
    glance_held = "_glance_held",
    held_mind = "_held",
    held_name = "_held_name",
    hold_until = "_hold_until",
    home = "_home",
    last_seen_at = "_last_seen_at",
    last_seen_pos = "_last_seen_pos",
    lod_far = "_lod_far",
    lod_reuse = "_lod_reuse",
    marks_told = "_marks_told",
    me_id = "_me_id",
    mem_dirty = "_mem_dirty",
    mind = "_mind",
    n = "_n",
    next = "_next",
    now = "_now",
    offset = "_offset",
    picks_knowledge = "_picks_knowledge",
    ride_reached = "_ride_reached",
    rng = "_rng",
    road_dirty = "_road_dirty",
    row_dest = "_row_dest",
    row_does = "_row_does",
    row_face = "_row_face",
    row_focus = "_row_focus",
    row_fov = "_row_fov",
    row_goal = "_row_goal",
    row_goal_plain = "_row_goal_plain",
    row_job = "_row_job",
    row_kept = "_row_kept",
    row_mind = "_row_mind",
    row_radius = "_row_radius",
    row_roles = "_row_roles",
    row_sight = "_row_sight",
    row_through = "_row_through",
    row_urgent = "_row_urgent",
    row_world = "_row_world",
    rules_error = "_rules_error",
    rules_id = "_rules_id",
    rules_rev = "_rules_rev",
    rules_settings = "_rules_settings",
    rules_style = "_rules_style",
    rules_team = "_rules_team",
    scan_turn = "_scan_turn",
    stranded_logged = "_stranded_logged",
    table_stamp = "_table_stamp",
    think_slide = "_think_slide",
    unstick = "_unstick",
    was_alive = "_was_alive",
    batch_row,
    batch_take,
    due,
    floor_sync = "_floor_sync",
    hand_to = "_hand_to",
    job_rides = "_job_rides",
    marks_ok = "_marks_ok",
    new,
    role_of,
    row_sit,
    set,
    style_stamp,
    think,
});

struct Known {
    names: Names,
    dead: StringName,
    roles: [StringName; ROLES.len()],
    kinds: [StringName; KINDS.len()],
}

impl Default for Known {
    fn default() -> Self {
        Self {
            names: Names::default(),
            dead: StringName::from("dead"),
            roles: ROLES.map(StringName::from),
            kinds: KINDS.map(StringName::from),
        }
    }
}

thread_local! {
    static KNOWN: Known = Known::default();
}

type Obj = Gd<Object>;

/// What a brain and its goal must leave alone for a seat to stand in for script.
static SEATED: Stock = Stock::new(
    "gs_bot_brain.gd",
    &[
        "row_plain",
        "row_intent",
        "row_sit",
        "_row_sync",
        "_settle",
        "_floor_sync",
    ],
);
static CLOCKED: Stock = Stock::new("gs_bot_goal.gd", &["due"]);

/// What every bot of the tick is checked and written with.
struct Tick {
    world: Obj,
    objective: Option<Obj>,
    now: f64,
    /// Shared with script, whose `batch_row` may write in it.
    per_world: Variant,
    world_id: i64,
    roles: i64,
    drops: Variant,
}

impl Tick {
    fn of(k: &Names, world: Obj, now: f64, per_world: Variant, drops: Variant) -> Self {
        let told = per_world.try_to::<PackedInt64Array>().unwrap_or_default();
        Self {
            objective: held(&world, &k.objective),
            world,
            now,
            world_id: told.get(4).unwrap_or(0),
            roles: told.get(5).unwrap_or(-1),
            per_world,
            drops,
        }
    }
}

fn object(v: &Variant) -> Option<Obj> {
    v.try_to::<Option<Obj>>().ok().flatten()
}

fn num(of: &Obj, name: &StringName) -> f64 {
    of.get(name).try_to_relaxed::<f64>().unwrap_or(0.0)
}

fn none(of: &Obj, name: &StringName) -> bool {
    of.get(name).object_id().is_none()
}

/// Script's `a.x == b.y`.
fn same(a: &Obj, x: &StringName, b: &Obj, y: &StringName) -> bool {
    a.get(x) == b.get(y)
}

fn yes(of: &mut Obj, method: &StringName, args: &[Variant]) -> bool {
    of.call(method, args).try_to::<bool>().unwrap_or(false)
}

fn place(of: &[StringName], word: &StringName) -> i64 {
    of.iter().position(|w| w == word).map_or(-1, |i| i as i64)
}

/// Whether everything `brain`'s row and mind were handed is still so. What moves with the body, the
/// mind reads itself. Nothing (false) as well for a brain without the parts a row is made of.
fn holds(k: &Names, brain: &mut Obj, me: &Obj, t: &Tick) -> Option<bool> {
    let mind = brain.get(&k.mind);
    if !read::<bool>(me, &k.alive)
        || !read::<bool>(brain, &k.was_alive)
        || read::<bool>(brain, &k.mem_dirty)
        || !none(brain, &k.policy)
        || mind != brain.get(&k.row_mind)
    {
        return Some(false);
    }
    let aim: Obj = held(brain, &k.aim)?;
    if aim.get(&k.n) != mind
        || !same(&aim, &k.settings, brain, &k.settings)
        || read::<i64>(brain, &k.row_world) != t.world_id
    {
        return Some(false);
    }
    let tricks: Obj = held(brain, &k.tricks)?;
    let unstick: Obj = held(brain, &k.unstick)?;
    let style: Obj = held(brain, &k.style)?;
    if brain.get(&k.body_mind) != mind
        || tricks.get(&k.held_mind) != mind
        || unstick.get(&k.held_mind) != mind
        || brain.get(&k.glance_held) != mind
        || read::<bool>(brain, &k.road_dirty)
        || (read::<bool>(&style, &k.active) && style.get(&k.home) != mind)
    {
        return Some(false);
    }
    let mut goal: Obj = held(brain, &k.goal)?;
    if goal.to_variant() != brain.get(&k.row_goal)
        || !same(&goal, &k.dest, brain, &k.row_dest)
        || !same(&goal, &k.face, brain, &k.row_face)
        || !same(&goal, &k.urgent, brain, &k.row_urgent)
    {
        return Some(false);
    }
    let mut settings: Obj = held(brain, &k.settings)?;
    let p: Obj = held(&settings, &k.profile)?;
    if read::<bool>(brain, &k.row_job) {
        if read::<i64>(brain, &k.row_roles) != t.roles
            || !same(&p, &k.defend_radius, brain, &k.row_radius)
            || !same(&p, &k.objective_focus, brain, &k.row_focus)
        {
            return Some(false);
        }
    } else if t.objective.is_some() && yes(&mut goal, &k.due, &[t.now.to_variant()]) {
        return Some(false);
    }
    if !same(me, &k.id, brain, &k.rules_id)
        || !same(me, &k.team, brain, &k.rules_team)
        || settings.to_variant() != brain.get(&k.rules_settings)
        || !same(&settings, &k.revision, brain, &k.rules_rev)
        || !same(&style, &k.rev, brain, &k.rules_style)
        || !same(&p, &k.aim_error, brain, &k.rules_error)
        || !same(me, &k.weapon_class, &style, &k.held_name)
        || settings.call(&k.style_stamp, &[]) != style.get(&k.table_stamp)
        || !same(&tricks, &k.slide_speed, brain, &k.think_slide)
    {
        return Some(false);
    }
    // By value, as `GSBotBrain._calm_ready` does.
    let turn: Obj = held(&held::<Object>(&aim, &k.settings)?, &k.profile)?;
    if !same(&p, &k.fov, brain, &k.row_fov)
        || !same(&p, &k.sight, brain, &k.row_sight)
        || (num(&p, &k.through_walls) >= 0.5) != read::<bool>(brain, &k.row_through)
        || !same(&p, &k.memory, brain, &k.calm_memory)
        || !same(&p, &k.glance, brain, &k.calm_glance)
        || !same(&turn, &k.prediction, brain, &k.calm_prediction)
        || !same(&turn, &k.turn_smooth, brain, &k.calm_smooth)
        || !same(&turn, &k.turn_rate, brain, &k.calm_rate)
    {
        return Some(false);
    }
    if (read::<bool>(brain, &k.batch_picks)
        && !same(&p, &k.map_knowledge, brain, &k.picks_knowledge))
        || !same(&t.world, &k.sight_far, brain, &k.lod_far)
        || !same(&t.world, &k.sight_far_reuse, brain, &k.lod_reuse)
    {
        return Some(false);
    }
    if !read::<bool>(brain, &k.batch_looks) {
        return Some(true);
    }
    let mut pickup: Obj = held(brain, &k.pickup)?;
    if pickup.to_variant() != brain.get(&k.errand_pickup)
        || pickup.get(&k.held_mind) != mind
        || !same(&pickup, &k.hold_time, brain, &k.errand_hold)
        || t.drops.object_id().is_none()
        || !yes(brain, &k.floor_sync, std::slice::from_ref(&t.drops))
    {
        return Some(false);
    }
    // It has the errand: only the body and the world it asks about.
    Some(yes(
        &mut pickup,
        &k.hand_to,
        &[mind, me.to_variant(), t.world.to_variant()],
    ))
}

/// Readies the mind's row for a think, kept or new; false when `GSBotBrain.think` must think.
/// `row` is the tick's scratch, shared with a brain's own `batch_row`.
fn ready(w: &Known, brain: &mut Obj, me: &Variant, t: &Tick, row: &Variant) -> bool {
    let k = &w.names;
    plain::begin(brain);
    let body = object(me);
    if let Some(body) = &body
        && read::<bool>(brain, &k.row_kept)
        && holds(k, brain, body, t) == Some(true)
    {
        return true;
    }
    // A brain's own `batch_row` writes in the tick's scratch; else the row is written here.
    let written = if brain.has_method(&k.batch_row) {
        let args = [
            me.clone(),
            t.world.to_variant(),
            t.now.to_variant(),
            t.per_world.clone(),
            row.clone(),
        ];
        if !yes(brain, &k.batch_row, &args) {
            return false;
        }
        row.try_to::<PackedFloat64Array>().ok()
    } else {
        let Some(mut contact) = body.clone() else {
            return false;
        };
        let mut world = t.world.clone();
        crate::gs_bot::row::write_row(brain, &mut contact, &mut world, t.now, &t.per_world)
    };
    let Some(row) = written else {
        return false;
    };
    let loaded = body.and_then(|body| load(w, brain, &body, t, row));
    if loaded != Some(true) {
        write(brain, &k.row_kept, false);
        return false;
    }
    true
}

/// Notes what the row is written from and hands it to the mind.
fn load(
    w: &Known,
    brain: &mut Obj,
    me: &Obj,
    t: &Tick,
    mut row: PackedFloat64Array,
) -> Option<bool> {
    let k = &w.names;
    let mut mind: Gd<GSSimBotMind> = held(brain, &k.mind)?;
    let goal: Obj = held(brain, &k.goal)?;
    let p: Obj = held(&held::<Object>(brain, &k.settings)?, &k.profile)?;
    let pickup: Obj = held(brain, &k.pickup)?;
    let unstick: Obj = held(brain, &k.unstick)?;
    brain.set(&k.me_id, &me.get(&k.id));
    write(brain, &k.row_mind, mind.clone());
    write(brain, &k.row_world, t.world_id);
    brain.set(&k.row_dest, &goal.get(&k.dest));
    brain.set(&k.row_face, &goal.get(&k.face));
    brain.set(&k.row_urgent, &goal.get(&k.urgent));
    brain.set(&k.row_fov, &p.get(&k.fov));
    brain.set(&k.row_sight, &p.get(&k.sight));
    write(brain, &k.row_through, num(&p, &k.through_walls) >= 0.5);
    if goal.to_variant() != brain.get(&k.row_goal) {
        brain.set(&k.row_goal, &goal.to_variant());
        write(brain, &k.row_goal_plain, GOAL.own(&goal) == 0);
    }
    let does = brain
        .call(
            &k.marks_ok,
            &[t.world.to_variant(), t.world_id.to_variant()],
        )
        .try_to::<i64>()
        .unwrap_or(0);
    write(brain, &k.row_does, does);
    let looks = read::<bool>(brain, &k.batch_looks);
    let kept = (looks || read::<bool>(&goal, &k.urgent))
        && none(brain, &k.policy)
        && none(brain, &k.climb)
        && num(brain, &k.ride_reached) < 0.0
        && (does & opt::FREES != 0
            || (num(&unstick, &k.level) == 0.0 && !read::<bool>(brain, &k.stranded_logged)))
        && read::<bool>(brain, &k.row_goal_plain);
    write(brain, &k.row_kept, kept);
    let more = [
        num(brain, &k.now),
        MAX_STEP,
        num(brain, &k.scan_turn),
        num(brain, &k.id),
        f64::from(u8::from(same(&pickup, &k.held_mind, brain, &k.mind))),
        num(&goal, &k.leash),
        num(brain, &k.fight_since),
        num(brain, &k.fight_last),
    ];
    let options = row.as_mut_slice().get_mut(OPTIONS)?;
    *options = (*options as i64 | does) as f64;
    let took = mind.bind_mut().row_load(
        row,
        0,
        PackedFloat64Array::from(more),
        read(&goal, &k.anchor),
        read(brain, &k.fight_spot),
        kept,
    );
    if took {
        begin_job(w, brain, me, t, looks, &goal, &p, &mut mind);
    }
    Some(took)
}

/// Hands the row's mind the job to plan from now on, where the tick has given it the objective.
#[allow(clippy::too_many_arguments)]
fn begin_job(
    w: &Known,
    brain: &mut Obj,
    me: &Obj,
    t: &Tick,
    looks: bool,
    goal: &Obj,
    p: &Obj,
    mind: &mut Gd<GSSimBotMind>,
) {
    let k = &w.names;
    let objective = t
        .objective
        .clone()
        .filter(|_| looks && yes(brain, &k.job_rides, std::slice::from_ref(&t.per_world)));
    write(brain, &k.row_job, objective.is_some());
    let Some(mut objective) = objective else {
        return;
    };
    write(brain, &k.row_roles, t.roles);
    brain.set(&k.row_radius, &p.get(&k.defend_radius));
    brain.set(&k.row_focus, &p.get(&k.objective_focus));
    let told = [
        place(&w.kinds, &read(goal, &k.kind)) as f64,
        num(goal, &k.free_until),
        num(goal, &k.hold_until),
        num(goal, &k.next),
        num(goal, &k.offset),
        num(p, &k.defend_radius),
        num(p, &k.objective_focus),
    ];
    let role = objective
        .call(&k.role_of, &[me.get(&k.id)])
        .try_to::<StringName>()
        .unwrap_or_default();
    mind.bind_mut().row_job(
        place(&w.roles, &role).max(0),
        PackedFloat64Array::from(told),
    );
}

/// The intent of a bot a whole think already found dead: the last view held. Nothing while it needs
/// that think.
fn dead(w: &Known, brain: &mut Obj, now: f64, clock_on: bool, script: &mut Obj) -> Option<Variant> {
    let k = &w.names;
    if read::<i64>(brain, &k.dead_plain) < 0 {
        write(brain, &k.dead_plain, i64::from(DEAD.own(brain) == 0));
    }
    if clock_on
        || read::<bool>(brain, &k.was_alive)
        || read::<i64>(brain, &k.dead_plain) == 0
        || read::<i64>(brain, &k.target_id) != -1
        || read::<Vector3>(brain, &k.last_seen_pos) != Vector3::INF
        || num(brain, &k.last_seen_at) != f64::NEG_INFINITY
    {
        return None;
    }
    let aim: Obj = held(brain, &k.aim)?;
    write(brain, &k.now, now);
    let intent = script.call(&k.new, &[]);
    let mut out = object(&intent)?;
    write(&mut out, &k.state, w.dead.clone());
    out.set(&k.yaw, &aim.get(&k.yaw));
    out.set(&k.pitch, &aim.get(&k.pitch));
    brain.set(&k.last, &intent);
    Some(intent)
}

/// Takes the plan `r` (`GSSimBotMind`'s job record) into the bot's `GSBotGoal`. The mind has all of
/// it already, so the seat does not hear of it.
fn jobbed(w: &Known, brain: &mut Obj, r: &[f64], objective: Option<&mut Obj>) {
    let k = &w.names;
    let Some(mut g) = held::<Object>(brain, &k.goal) else {
        return;
    };
    let v = |at: usize| Vector3::new(r[at] as f32, r[at + 1] as f32, r[at + 2] as f32);
    let seat = g.get(&k.row_seat);
    g.set(&k.row_seat, &Variant::nil());
    if let Some(objective) = objective
        && read::<bool>(objective, &k.active)
    {
        let role = objective.call(&k.role_of, &[brain.get(&k.me_id)]);
        g.set(&k.role, &role);
    }
    if let Some(kind) = w.kinds.get(r[1] as usize) {
        write(&mut g, &k.kind, kind.clone());
    }
    write(&mut g, &k.urgent, r[2] != 0.0);
    write(&mut g, &k.dest, v(3));
    write(&mut g, &k.anchor, v(6));
    write(&mut g, &k.leash, r[9]);
    write(&mut g, &k.face, v(10));
    write(&mut g, &k.free_until, r[13]);
    write(&mut g, &k.hold_until, r[14]);
    write(&mut g, &k.next, r[15]);
    g.set(&k.row_seat, &seat);
    brain.set(&k.row_dest, &g.get(&k.dest));
    brain.set(&k.row_face, &g.get(&k.face));
    brain.set(&k.row_urgent, &g.get(&k.urgent));
    let native = read::<i64>(brain, &k.goals_native);
    write(brain, &k.goals_native, native + 1);
}

/// One told think: what a brain's own `batch_take` is handed.
struct Think<'a> {
    me: Variant,
    world: &'a Obj,
    now: f64,
    senses: &'a Variant,
    answers: &'a Variant,
    /// Where this bot's answer starts in `answers`.
    at: i64,
    /// `GSBotIntent`.
    intent: Option<&'a Obj>,
}

/// The brain's own `batch_take` where it has one, else the same written here.
fn finish(k: &Names, brain: &mut Obj, think: &Think, r: &[f64]) -> Variant {
    let mut world = think.world.clone();
    if brain.has_method(&k.batch_take) {
        let args = [
            think.me.clone(),
            world.to_variant(),
            think.now.to_variant(),
            think.senses.clone(),
            think.answers.clone(),
            think.at.to_variant(),
        ];
        return brain.call(&k.batch_take, &args);
    }
    let Some(mut intent) = think.intent.cloned() else {
        return Variant::nil();
    };
    let (me, now, senses) = (&think.me, think.now, think.senses);
    crate::gs_bot::take::take(brain, me, &mut world, now, senses, r, &mut intent)
}

/// Finishes a think the mind handed back to script: its intent, null for one that did not run. `r` is this
/// bot's answer.
fn take(k: &Names, brain: &mut Obj, think: &Think, r: &[f64]) -> Variant {
    plain::begin(brain);
    plain::settle(brain);
    let marks = read::<i64>(brain, &k.row_does) & opt::MARKS != 0;
    if !marks || r[0] as i64 != 2 {
        return finish(k, brain, think, r);
    }
    if r[2] as i64 & i64::from(event::ENGAGED) != 0
        && let Some(style) = held::<Object>(brain, &k.style)
        && read::<bool>(&style, &k.active)
        && let Some(mut rng) = held::<Object>(&style, &k.rng)
    {
        // The mind drew the engagement's rolls.
        write(&mut rng, &k.counter, r[ROLLS] as i64);
    }
    write(brain, &k.marks_told, true);
    let out = finish(k, brain, think, r);
    write(brain, &k.marks_told, false);
    out
}

/// `out[i] = value` for script's own typed array.
fn put(k: &Names, out: &Variant, i: i64, value: Variant) {
    out.call(&k.set, &[i.to_variant(), value]);
}

#[godot_api(secondary)]
impl GSSimBotSeats {
    /// Readies every bot at the places `due` ([`Self::rows_due`]) for [`Self::think_due`]: its row
    /// kept or written anew (`GSBotBrain.batch_row`, a game's to replace) and its seat taken
    /// (`row_sit`); a dead one gets its intent in `out` instead, from `think` where it needs it.
    /// Returns the places of the dead. `per_world` and `row` are `GSBotThinkAll`'s, written by
    /// script; `vouch` is asked whether the seat of a brain that overrides a hook may stand in for
    /// script; `clock_on` whether thinks are being timed; `intent_script` is `GSBotIntent`.
    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn ready_due(
        this: Gd<Self>,
        brains: AnyArray,
        mes: AnyArray,
        due: PackedInt32Array,
        world: Gd<Object>,
        now: f64,
        per_world: Variant,
        drops: Variant,
        row: Variant,
        clock_on: bool,
        mut intent_script: Gd<Object>,
        vouch: Callable,
        out: AnyArray,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimBotSeats.ready_due");
        this.clone().bind_mut().intent = Some(intent_script.clone());
        KNOWN.with(|w| {
            let k = &w.names;
            let t = Tick::of(k, world, now, per_world, drops);
            let out = out.to_variant();
            let mut gone = PackedInt32Array::new();
            for &at in due.as_slice() {
                let i = at as usize;
                let (Some(brain), Some(me)) = (brains.get(i), mes.get(i)) else {
                    continue;
                };
                let Some(mut brain) = object(&brain) else {
                    continue;
                };
                if object(&me).is_some_and(|me| !read::<bool>(&me, &k.alive)) {
                    let intent = dead(w, &mut brain, now, clock_on, &mut intent_script)
                        .unwrap_or_else(|| {
                            let args = [me, t.world.to_variant(), now.to_variant()];
                            brain.call(&k.think, &args)
                        });
                    put(k, &out, i64::from(at), intent);
                    gone.push(at);
                } else if ready(w, &mut brain, &me, &t, &row) {
                    let stock = SEATED.own(&brain) == 0
                        && held::<Object>(&brain, &k.goal)
                            .is_some_and(|goal| CLOCKED.own(&goal) == 0);
                    let sure = stock || vouch.call(&[brain.to_variant()]).booleanize();
                    if brain.has_method(&k.row_sit) {
                        let args = [this.to_variant(), at.to_variant(), me, sure.to_variant()];
                        brain.call(&k.row_sit, &args);
                    } else if let Some(mut body) = object(&me) {
                        let mut seats = this.clone();
                        let at = i64::from(at);
                        crate::gs_bot::row::sit(&mut seats, at, &mut brain, &mut body, sure);
                    }
                }
            }
            gone
        })
    }

    /// Hands script its part of what [`Self::think_due`] answered (`thought`): with `jobs` the
    /// plans it made, into each `GSBotGoal`, then every told think through `GSBotBrain.batch_take`,
    /// its intent into `out`. Returns the tick's words, 1 as well for the dead at `gone`.
    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn take_told(
        mut this: Gd<Self>,
        brains: AnyArray,
        mes: AnyArray,
        world: Gd<Object>,
        now: f64,
        senses: Variant,
        thought: VarArray,
        gone: PackedInt32Array,
        jobs: bool,
        out: AnyArray,
    ) -> PackedByteArray {
        crate::calls::hit("GSSimBotSeats.take_told");
        let part = |i: usize| thought.get(i).unwrap_or_default();
        let mut words = part(0).try_to::<PackedByteArray>().unwrap_or_default();
        let told = part(1).try_to::<PackedInt32Array>().unwrap_or_default();
        let answers = part(2);
        let rows = answers.try_to::<PackedFloat64Array>().unwrap_or_default();
        let script = this.bind().intent.clone();
        KNOWN.with(|w| {
            let k = &w.names;
            if jobs {
                let planned = this.bind_mut().take_planned();
                let mut objective: Option<Obj> = held(&world, &k.objective);
                for r in planned.as_chunks::<{ crate::bot_jobs::RECORD }>().0 {
                    if let Some(mut brain) = brains.get(r[0] as usize).and_then(|b| object(&b)) {
                        jobbed(w, &mut brain, r, objective.as_mut());
                    }
                }
            }
            let out = out.to_variant();
            let answers_each = rows
                .as_slice()
                .as_chunks::<{ crate::think_all::ANSWER }>()
                .0;
            for (j, (&at, r)) in told.as_slice().iter().zip(answers_each).enumerate() {
                let i = at as usize;
                let (Some(brain), Some(me)) = (brains.get(i), mes.get(i)) else {
                    continue;
                };
                let Some(mut brain) = object(&brain) else {
                    continue;
                };
                let think = Think {
                    me,
                    world: &world,
                    now,
                    senses: &senses,
                    answers: &answers,
                    at: (j * crate::think_all::ANSWER) as i64,
                    intent: script.as_ref(),
                };
                let intent = take(k, &mut brain, &think, r);
                if intent.object_id().is_some() {
                    put(k, &out, i64::from(at), intent);
                    if let Some(word) = words.as_mut_slice().get_mut(i) {
                        *word = WORD_TOLD;
                    }
                }
            }
        });
        for &i in gone.as_slice() {
            if let Some(word) = words.as_mut_slice().get_mut(i as usize) {
                *word = WORD_TOLD;
            }
        }
        words
    }

    /// The intent into `out` of every bot whose word says its think was the mind's alone (`GSBotThinkAll.run`).
    #[func(gd_self)]
    fn plain_intents(_this: Gd<Self>, brains: AnyArray, words: PackedByteArray, out: AnyArray) {
        crate::calls::hit("GSSimBotSeats.plain_intents");
        KNOWN.with(|w| {
            let out = out.to_variant();
            for (i, brain) in brains.iter_shared().enumerate() {
                if words.get(i) == Some(crate::bot_seats::WORD_PLAIN)
                    && let Some(mut brain) = object(&brain)
                {
                    put(&w.names, &out, i as i64, plain::intent(&mut brain));
                }
            }
        });
    }

    /// The bots not at the places `due` that would have had to write a new row, though their seats
    /// vouched for them: `GSBotThinkAll.audit`'s question, for a suite.
    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn stale(
        _this: Gd<Self>,
        brains: AnyArray,
        mes: AnyArray,
        due: PackedInt32Array,
        world: Gd<Object>,
        now: f64,
        per_world: Variant,
        drops: Variant,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimBotSeats.stale");
        KNOWN.with(|w| {
            let k = &w.names;
            let t = Tick::of(k, world, now, per_world, drops);
            let mut stale = PackedInt32Array::new();
            for (i, brain) in brains.iter_shared().enumerate() {
                let at = i as i32;
                let Some(mut brain) = object(&brain).filter(|_| !due.as_slice().contains(&at))
                else {
                    continue;
                };
                let Some(me) = mes.get(i).and_then(|me| object(&me)) else {
                    continue;
                };
                let kept = read::<bool>(&brain, &k.row_kept);
                if !kept || holds(k, &mut brain, &me, &t) != Some(true) {
                    stale.push(at);
                }
            }
            stale
        })
    }
}
