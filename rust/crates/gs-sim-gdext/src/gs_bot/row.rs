//! A think's row (`GSSimBotThinkAll.ROW` numbers) written from the brain and its contact, and the seat that
//! vouches for it.

use crate::bot_seats::{GSSimBotSeat, GSSimBotSeats};
use crate::brain::GSSimBotMind;
use crate::names::{held, names, read, write};
use crate::stock::Stock;
use godot::prelude::*;

/// `GSBotBrain.MAX_STEP`.
const MAX_STEP: f64 = 0.25;
/// The numbers of a row (`GSSimBotThinkAll.ROW`).
const ROW: usize = 40;
/// `GSBotBrain.F_SKIP_SCAN`.
const F_SKIP_SCAN: i64 = 8;

/// `GSBotBrain`'s O_* bits.
mod option {
    pub const URGENT: i64 = 1;
    pub const PRESSES: i64 = 2;
    pub const TETHERED: i64 = 4;
    pub const STYLE: i64 = 8;
    pub const FETCH: i64 = 16;
    pub const WAYS: i64 = 32;
    pub const RIDING: i64 = 64;
    pub const GROUNDED: i64 = 128;
    pub const WALL_RUNNING: i64 = 256;
    pub const AIR_JUMP: i64 = 512;
    pub const BLIND: i64 = 1024;
    pub const PICKS: i64 = 4096;
}

/// What the batch answers without asking a brain; a subclass that defines one of these keeps its own think.
static HOOKS: Stock = Stock::new(
    "gs_bot_brain.gd",
    &[
        "think",
        "_act",
        "_sense",
        "_perceive",
        "_hear",
        "_notice_hurt",
        "_think_native",
        "_fight",
        "_roam",
        "_calm_native",
        "_sense_can",
        "_scan_waits",
        "_quiet",
    ],
);
/// What a subclass may replace of picking a waypoint and walking to it.
static PICK: Stock = Stock::new(
    "gs_bot_brain.gd",
    &[
        "_pick_waypoint",
        "_waypoint_native",
        "_nearest_enemy",
        "_prey",
        "_walk",
        "_toward_route",
        "_roam_native",
    ],
);

names!(Names {
    active,
    aim,
    air_jump_ready,
    alive,
    dest,
    face,
    fov,
    goal,
    grounded,
    health,
    id,
    last_sound,
    magazine,
    map_knowledge,
    objective,
    pickup,
    pitch,
    position,
    presses_on,
    profile,
    refresh,
    row_seat,
    row_touch,
    set_places,
    settings,
    sight,
    strays,
    style,
    target_id,
    team,
    through_walls,
    tricks,
    urgent,
    velocity,
    view_from,
    view_pitch,
    view_yaw,
    wall_running,
    waypoints,
    yaw,
    aim_styled = "_aim_styled",
    batch_blind = "_batch_blind",
    batch_dt = "_batch_dt",
    batch_looks = "_batch_looks",
    batch_picks = "_batch_picks",
    batch_ways = "_batch_ways",
    blind_until = "_blind_until",
    body_ready = "_body_ready",
    calm_mode = "_calm_mode",
    climb = "_climb",
    counter = "_counter",
    due,
    eye,
    fetch_ready = "_fetch_ready",
    goal_next = "_next",
    heard_seq = "_heard_seq",
    hooked = "_hooked",
    job_rides = "_job_rides",
    last_seen_vel = "_last_seen_vel",
    lod_sync = "_lod_sync",
    me_id = "_me_id",
    mem_dirty = "_mem_dirty",
    memory_push = "_memory_push",
    mind = "_mind",
    now = "_now",
    pick_hooked = "_pick_hooked",
    picks_knowledge = "_picks_knowledge",
    picks_mind = "_picks_mind",
    picks_world = "_picks_world",
    rng = "_rng",
    row_kept = "_row_kept",
    row_seat_own = "_row_seat",
    rules_sync = "_rules_sync",
    scan_waits = "_scan_waits",
    sense_can = "_sense_can",
    unstick = "_unstick",
    visible = "_visible",
    walk_ready = "_walk_ready",
    was_alive = "_was_alive",
    waypoint = "_waypoint",
});

thread_local! {
    static NAMES: Names = Names::default();
}

type Obj = Gd<Object>;

fn num(of: &Obj, name: &StringName) -> f64 {
    of.get(name).try_to_relaxed::<f64>().unwrap_or(0.0)
}

fn truth(v: Variant) -> bool {
    v.try_to::<bool>().unwrap_or(false)
}

fn yes(of: &mut Obj, method: &StringName, args: &[Variant]) -> bool {
    truth(of.call(method, args))
}

/// The row of a think of `brain` for the body `me`, with everything the mind reads handed over. `None` when the
/// think needs script first (dead, respawned, a goal to plan, a policy): `GSBotBrain.think` does the same steps
/// again, so nothing is lost. `per_world` is the driver's: sense flags, sight stamp, 1 when sounds are packed.
pub(crate) fn write_row(
    brain: &mut Obj,
    me: &mut Obj,
    world: &mut Obj,
    now: f64,
    per_world: &Variant,
) -> Option<PackedFloat64Array> {
    NAMES.with(|k| write_with(k, brain, me, world, now, per_world))
}

fn write_with(
    k: &Names,
    brain: &mut Obj,
    me: &mut Obj,
    world: &mut Obj,
    now: f64,
    per_world: &Variant,
) -> Option<PackedFloat64Array> {
    crate::gs_bot::plain::settle(brain);
    if !read::<bool>(me, &k.alive) || !read::<bool>(brain, &k.was_alive) {
        return None;
    }
    if read::<i64>(brain, &k.hooked) < 0 {
        write(brain, &k.hooked, i64::from(HOOKS.own(brain) != 0));
    }
    let w = world.to_variant();
    let body = me.to_variant();
    let at_now = now.to_variant();
    if read::<i64>(brain, &k.hooked) == 1 || !yes(brain, &k.sense_can, std::slice::from_ref(&w)) {
        return None;
    }
    let mut goal: Obj = held(brain, &k.goal)?;
    let objective = held::<Object>(world, &k.objective).is_some();
    if objective
        && yes(&mut goal, &k.due, std::slice::from_ref(&at_now))
        && !yes(brain, &k.job_rides, std::slice::from_ref(per_world))
    {
        return None;
    }
    let told = per_world.try_to::<PackedInt64Array>().unwrap_or_default();
    let told = |i: usize| told.get(i).unwrap_or(0);
    let heard = world.call(&k.last_sound, &[]).try_to::<i64>().unwrap_or(0);
    if heard != read::<i64>(brain, &k.heard_seq) && told(2) == 0 {
        return None;
    }
    let settings: Obj = held(brain, &k.settings)?;
    let p: Obj = held(&settings, &k.profile)?;
    let profile = p.to_variant();
    let mut aim: Obj = held(brain, &k.aim)?;
    aim.call(&k.view_from, &[me.get(&k.view_yaw), me.get(&k.view_pitch)]);
    let mut style: Obj = held(brain, &k.style)?;
    style.call(&k.refresh, &[body.clone(), settings.to_variant()]);
    brain.call(&k.aim_styled, &[]);
    brain.call(&k.lod_sync, std::slice::from_ref(&w));
    brain.call(&k.rules_sync, &[body.clone(), profile.clone()]);
    if read::<bool>(brain, &k.mem_dirty) {
        brain.call(&k.memory_push, &[]);
    }
    // The body stands for a target: whether there is one is the call's to find, so the fight is handed over too.
    if !yes(
        brain,
        &k.body_ready,
        &[body.clone(), body.clone(), w.clone(), profile.clone()],
    ) {
        return None;
    }
    let was = num(brain, &k.now);
    let dt = if was.is_nan() {
        0.0
    } else {
        (now - was).clamp(0.0, MAX_STEP)
    };
    write(brain, &k.batch_dt, dt);
    let blind = now < num(brain, &k.blind_until);
    write(brain, &k.batch_blind, blind);
    let looks = yes(
        brain,
        &k.fetch_ready,
        &[body.clone(), w.clone(), profile.clone()],
    );
    write(brain, &k.batch_looks, looks);
    if objective && !looks && yes(&mut goal, &k.due, std::slice::from_ref(&at_now)) {
        return None;
    }
    let team = me.get(&k.team);
    let ways = yes(brain, &k.walk_ready, &[w.clone(), team]);
    write(brain, &k.batch_ways, ways);
    let picks =
        ways && read::<Vector3>(&goal, &k.dest) == Vector3::INF && picks_ready(k, brain, world, &p);
    write(brain, &k.batch_picks, picks);
    let skip = !blind && yes(brain, &k.scan_waits, std::slice::from_ref(&w));
    if !blind && !skip {
        // A sight query the call makes asks for this body.
        brain.set(&k.me_id, &me.get(&k.id));
    }
    let through = i64::from(num(&p, &k.through_walls) >= 0.5) * 2;
    let flags = through | told(0);
    let eye = me.call(&k.eye, &[]).try_to::<Vector3>().unwrap_or_default();
    let here: Vector3 = read(me, &k.position);
    let speed: Vector3 = read(me, &k.velocity);
    let dest: Vector3 = read(&goal, &k.dest);
    let visible = read::<bool>(brain, &k.visible);
    let waypoint: Vector3 = read(brain, &k.waypoint);
    let face: Vector3 = read(&goal, &k.face);
    let seen: Vector3 = read(brain, &k.last_seen_vel);
    let rng: Obj = held(brain, &k.rng)?;
    let style_rng: Obj = held(&style, &k.rng)?;
    let options = row_options(k, brain, me, &mut goal, &style, here)?;
    let mut to = if dest == Vector3::INF { waypoint } else { dest };
    if picks && to == Vector3::INF {
        to = here; // the mind picks one
    }
    let calm = brain.call(
        &k.calm_mode,
        &[to.to_variant(), profile, at_now, looks.to_variant()],
    );
    let v = |a: Vector3| [f64::from(a.x), f64::from(a.y), f64::from(a.z)];
    let mut row = [0.0f64; ROW];
    row[0] = num(me, &k.id);
    row[1] = num(me, &k.team);
    row[2..5].copy_from_slice(&v(eye));
    row[5] = num(&aim, &k.yaw);
    row[6] = num(&aim, &k.pitch);
    row[7] = num(&p, &k.fov) * 0.5;
    row[8] = num(&p, &k.sight);
    row[9] = num(brain, &k.target_id);
    row[10] = (flags | i64::from(visible)) as f64;
    row[11] = now;
    row[12] = told(1) as f64;
    row[13] = (flags | if skip { F_SKIP_SCAN } else { 0 }) as f64;
    row[14] = dt;
    row[15] = num(&rng, &k.counter);
    row[16] = num(&style_rng, &k.counter);
    row[17] = num(me, &k.magazine);
    row[18] = 0.0; // the call asks the world for the shot speed itself
    row[19..22].copy_from_slice(&v(dest));
    row[22..25].copy_from_slice(&v(face));
    row[25..28].copy_from_slice(&v(waypoint));
    row[28..31].copy_from_slice(&v(seen));
    row[31] = options as f64;
    row[32] = calm.try_to_relaxed::<f64>().unwrap_or(0.0);
    row[33] = num(me, &k.health);
    row[34..37].copy_from_slice(&v(here));
    row[37..40].copy_from_slice(&v(speed));
    Some(PackedFloat64Array::from(row.as_slice()))
}

/// The row's O_* bits.
fn row_options(
    k: &Names,
    brain: &Obj,
    me: &Obj,
    goal: &mut Obj,
    style: &Obj,
    here: Vector3,
) -> Option<i64> {
    let presses = yes(goal, &k.presses_on, &[]);
    let urgent = read::<bool>(goal, &k.urgent);
    let tethered = urgent || presses || yes(goal, &k.strays, &[here.to_variant()]);
    let bit = |on: bool, value: i64| if on { value } else { 0 };
    Some(
        bit(urgent, option::URGENT)
            | bit(presses, option::PRESSES)
            | bit(tethered, option::TETHERED)
            | bit(read(style, &k.active), option::STYLE)
            | bit(read(brain, &k.batch_looks), option::FETCH)
            | bit(read(brain, &k.batch_ways), option::WAYS)
            | bit(read(brain, &k.batch_picks), option::PICKS)
            | bit(brain.get(&k.climb).object_id().is_some(), option::RIDING)
            | bit(read(me, &k.grounded), option::GROUNDED)
            | bit(read(me, &k.wall_running), option::WALL_RUNNING)
            | bit(read(me, &k.air_jump_ready), option::AIR_JUMP)
            | bit(read(brain, &k.batch_blind), option::BLIND),
    )
}

/// Whether the mind picks this bot's next waypoint; hands it the world's places where they changed.
fn picks_ready(k: &Names, brain: &mut Obj, world: &Obj, p: &Obj) -> bool {
    if read::<i64>(brain, &k.pick_hooked) < 0 {
        write(brain, &k.pick_hooked, i64::from(PICK.own(brain) != 0));
    }
    if read::<i64>(brain, &k.pick_hooked) == 1 {
        return false;
    }
    let mind = brain.get(&k.mind);
    let at = world.instance_id().to_i64();
    let knowledge = num(p, &k.map_knowledge);
    if mind != brain.get(&k.picks_mind)
        || at != read::<i64>(brain, &k.picks_world)
        || knowledge != num(brain, &k.picks_knowledge)
    {
        let Some(mut own) = held::<Object>(brain, &k.mind) else {
            return false;
        };
        let places = Callable::from_object_method(world, &k.waypoints);
        own.call(
            &k.set_places,
            &[places.to_variant(), knowledge.to_variant()],
        );
        brain.set(&k.picks_mind, &mind);
        write(brain, &k.picks_world, at);
        write(brain, &k.picks_knowledge, knowledge);
    }
    true
}

/// Seats `brain` at `at` in `seats` after its row was readied: while nothing the row was made from is written
/// again, its next thinks do not ask script. `vouched` false asks every time.
pub(crate) fn sit(
    seats: &mut Gd<GSSimBotSeats>,
    at: i64,
    brain: &mut Obj,
    me: &mut Obj,
    vouched: bool,
) {
    NAMES.with(|k| {
        let mut own = brain.get(&k.row_seat_own);
        let seat = match own.try_to::<Gd<GSSimBotSeat>>() {
            Ok(seat) => seat,
            Err(_) => {
                let seat = GSSimBotSeat::new_gd();
                own = seat.to_variant();
                brain.set(&k.row_seat_own, &own);
                seat
            }
        };
        if let Some(mut other) = held::<Object>(me, &k.row_seat)
            && other.instance_id() != seat.instance_id()
        {
            other.call(&k.row_touch, &[]); // a body changing brains
        }
        me.set(&k.row_seat, &own);
        for part in [&k.aim, &k.tricks, &k.pickup, &k.unstick, &k.style, &k.goal] {
            if let Some(mut part) = held::<Object>(brain, part) {
                part.set(&k.row_seat, &own);
            }
        }
        let Some(mind) = held::<GSSimBotMind>(brain, &k.mind) else {
            return;
        };
        let Some(goal) = held::<Object>(brain, &k.goal) else {
            return;
        };
        let sure = read::<bool>(brain, &k.row_kept) && vouched;
        let (id, team) = (read(me, &k.id), read(me, &k.team));
        let due = num(&goal, &k.goal_next);
        let looks = read(brain, &k.batch_looks);
        seats
            .bind_mut()
            .row_seat(at, seat, mind, id, team, sure, due, looks);
    });
}
