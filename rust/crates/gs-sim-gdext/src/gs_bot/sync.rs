//! Whether a bot's mind still has what its brain's parts would hand it. Each question is answered here from the
//! same fields the script keeps; the script's own method is called only where something changed (a setting, a
//! weapon, a mind, a map) or where a game's class replaces it.

use crate::names::{held, names, read, write};
use crate::stock::Stock;
use godot::builtin::AnyDictionary;
use godot::classes::ProjectSettings;
use godot::global::is_same;
use godot::prelude::*;

type Obj = Gd<Object>;

static BRAIN: Stock = Stock::new(
    "gs_bot_brain.gd",
    &[
        "_aim_styled",
        "_lod_sync",
        "_rules_sync",
        "_body_ready",
        "_calm_ready",
        "_fight_sync",
        "_think_sync",
        "_road_sync",
        "_fetch_ready",
        "_floor_sync",
        "_walk_ready",
        "_calm_mode",
        "_marks_ok",
        "_job_rides",
        "_goal_stock",
        "_body_in",
        "_glance_hand_to",
        "_hooks_look",
        "_near_hand",
    ],
);
const AIM_STYLED: u32 = 1;
const LOD: u32 = 1 << 1;
const RULES: u32 = 1 << 2;
/// Every method a body in sync answers for.
const BODY: u32 = 0b1111 << 3 | 1 << 7 | 1 << 15 | 1 << 16;
const FETCH: u32 = 0b11 << 8;
const FLOOR: u32 = 1 << 9;
const WALK: u32 = 1 << 10 | 1 << 7;
const CALM_MODE: u32 = 1 << 11;
const MARKS: u32 = 1 << 12 | 1 << 17 | 1 << 18;
const JOB: u32 = 1 << 13 | 1 << 14;
static GOAL: Stock = Stock::new("gs_bot_goal.gd", &["due", "presses_on", "strays"]);
static WORLD: Stock = Stock::new("gs_bot_world.gd", &["last_sound", "drop_table"]);
static CONTACT: Stock = Stock::new("gs_bot_contact.gd", &["eye"]);
static OBJECTIVE: Stock = Stock::new("gs_bot_objective.gd", &["role_of"]);
static SETTINGS: Stock = Stock::new("gs_bot_settings.gd", &["style_stamp"]);
static AIM: Stock = Stock::new("gs_bot_aim.gd", &["view_from", "_solver_ready"]);
static STYLE: Stock = Stock::new("gs_bot_style.gd", &["refresh", "home_to"]);
static POLICY: Stock = Stock::new("gs_bot_policy.gd", &["active"]);
/// `GSBotBrain`'s G_* modes.
const G_WAYPOINT: i64 = 0;
const G_POST: i64 = 1;
const G_URGENT: i64 = 2;
/// `GSLog.Level.TRACE`, and the bots' channel.
const TRACE: i64 = 0;
pub(crate) const CHANNEL: &str = "gs.bot";

names!(Names {
    active,
    aim,
    aim_error,
    aim_solver,
    anchor,
    contacts_version,
    dest,
    drop_table,
    due,
    engaged_at,
    eye,
    eye_height,
    glance,
    goal,
    hold_time,
    id,
    kind,
    leash,
    memory,
    net,
    packed,
    pickup,
    pickup_weapons,
    pitch,
    plain,
    policy,
    position,
    prediction,
    presses_on,
    profile,
    refresh,
    replan_every,
    rev,
    revision,
    role_of,
    settings,
    sight_far,
    sight_far_reuse,
    slide_speed,
    strays,
    style,
    style_stamp,
    team,
    tricks,
    turn_rate,
    turn_smooth,
    urgent,
    version,
    view_from,
    walkable_fn,
    weapon_class,
    yaw,
    aim_style = "_aim_style",
    aim_styled = "_aim_styled",
    base = "_base",
    body_mind = "_body_mind",
    body_ready = "_body_ready",
    calm_glance = "_calm_glance",
    calm_memory = "_calm_memory",
    calm_mind = "_calm_mind",
    calm_mode = "_calm_mode",
    calm_prediction = "_calm_prediction",
    calm_rate = "_calm_rate",
    calm_smooth = "_calm_smooth",
    channel_levels = "_channel_levels",
    drop_ready = "_drop_ready",
    drop_table_kept = "_drop_table",
    errand_hold = "_errand_hold",
    errand_mind = "_errand_mind",
    errand_pickup = "_errand_pickup",
    errand_rev = "_errand_rev",
    errand_settings = "_errand_settings",
    fetch_goal = "_goal",
    fetch_ready = "_fetch_ready",
    fight_engaged = "_fight_engaged",
    fight_mind = "_fight_mind",
    fight_rev = "_fight_rev",
    fight_settings = "_fight_settings",
    fight_style = "_fight_style",
    floor_mind = "_floor_mind",
    floor_packed = "_floor_packed",
    floor_sync = "_floor_sync",
    floor_table = "_floor_table",
    floor_version = "_floor_version",
    glance_held = "_glance_held",
    goal_seen = "_goal_seen",
    goal_stock = "_goal_stock",
    goal_stock_is = "_goal_stock_is",
    hand_to = "_hand_to",
    held_by = "_held",
    held_name = "_held_name",
    home = "_home",
    home_rev = "_home_rev",
    hooks_does = "_hooks_does",
    hooks_style = "_hooks_style",
    hooks_tricks = "_hooks_tricks",
    hooks_unstick = "_hooks_unstick",
    job_rides = "_job_rides",
    level = "_level",
    lod_far = "_lod_far",
    lod_reuse = "_lod_reuse",
    lod_sync = "_lod_sync",
    look_next = "_look_next",
    me = "_me",
    mem_dirty = "_mem_dirty",
    mind = "_mind",
    n = "_n",
    near_can = "_near_can",
    near_mind = "_near_mind",
    near_script = "_near_script",
    near_world = "_near_world",
    next = "_next",
    plain_is = "_plain",
    pickup_idle = "idle",
    road_dirty = "_road_dirty",
    road_goal = "_road_goal",
    road_mind = "_road_mind",
    roles = "_roles",
    route_goal = "_route_goal",
    rules_error = "_rules_error",
    rules_id = "_rules_id",
    rules_rev = "_rules_rev",
    rules_settings = "_rules_settings",
    rules_style = "_rules_style",
    rules_sync = "_rules_sync",
    rules_team = "_rules_team",
    settings_rev = "_settings_rev",
    solver_had = "_solver_had",
    stamp = "_style_stamp",
    table_stamp = "_table_stamp",
    think_mind = "_think_mind",
    think_rev = "_think_rev",
    think_settings = "_think_settings",
    think_slide = "_think_slide",
    unstick = "_unstick",
    walk_ready = "_walk_ready",
    ways_mind = "_ways_mind",
    ways_team = "_ways_team",
    ways_world = "_ways_world",
    world_ref = "_world",
});

struct Known {
    names: Names,
    grab: StringName,
    roam: StringName,
    log: std::cell::OnceCell<Option<Obj>>,
}

impl Default for Known {
    fn default() -> Self {
        Self {
            names: Names::default(),
            grab: StringName::from("grab"),
            roam: StringName::from("roam"),
            log: std::cell::OnceCell::new(),
        }
    }
}

thread_local! {
    static KNOWN: Known = Known::default();
}

fn with<R>(run: impl FnOnce(&Names) -> R) -> R {
    KNOWN.with(|known| run(&known.names))
}

fn num(of: &Obj, name: &StringName) -> f64 {
    of.get(name).try_to_relaxed::<f64>().unwrap_or(0.0)
}

fn yes(of: &mut Obj, method: &StringName, args: &[Variant]) -> bool {
    of.call(method, args).try_to::<bool>().unwrap_or(false)
}

/// Script's `a.x == b.y`, for each pair.
fn same(a: &Obj, b: &Obj, pairs: &[(&StringName, &StringName)]) -> bool {
    pairs.iter().all(|(x, y)| a.get(*x) == b.get(*y))
}

/// `GSBotGoal.due`.
pub(crate) fn due(goal: &mut Obj, now: f64) -> bool {
    with(|k| {
        if GOAL.own(goal) & 1 != 0 {
            return yes(goal, &k.due, &[now.to_variant()]);
        }
        now >= num(goal, &k.next)
    })
}

/// `GSBotGoal.presses_on`.
pub(crate) fn presses_on(goal: &mut Obj) -> bool {
    KNOWN.with(|w| {
        let k = &w.names;
        if GOAL.own(goal) & 2 != 0 {
            return yes(goal, &k.presses_on, &[]);
        }
        read::<StringName>(goal, &k.kind) == w.grab
            && read::<Vector3>(goal, &k.dest) != Vector3::INF
    })
}

/// `GSBotGoal.strays`.
pub(crate) fn strays(goal: &mut Obj, at: Vector3) -> bool {
    with(|k| {
        if GOAL.own(goal) & 4 != 0 {
            return yes(goal, &k.strays, &[at.to_variant()]);
        }
        let anchor: Vector3 = read(goal, &k.anchor);
        anchor != Vector3::INF && f64::from(at.distance_to(anchor)) > num(goal, &k.leash)
    })
}

/// `GSBotBrain._job_rides`: whether the mind plans this bot's part of the objective.
pub(crate) fn stock_goal(brain: &mut Obj, goal: &Obj) -> bool {
    static PLAN: Stock = Stock::new(
        "gs_bot_goal.gd",
        &["plan", "due", "strays", "presses_on", "arrived"],
    );
    with(|k| {
        if BRAIN.own(brain) & (1 << 14) != 0 {
            return yes(brain, &k.goal_stock, &[]);
        }
        if brain.get(&k.goal_seen) != goal.to_variant() {
            let stock = PLAN.extends(goal) && PLAN.own(goal) == 0;
            brain.set(&k.goal_seen, &goal.to_variant());
            write(brain, &k.goal_stock_is, stock);
        }
        read(brain, &k.goal_stock_is)
    })
}

pub(crate) fn job_rides(brain: &mut Obj, per_world: &Variant) -> bool {
    with(|k| {
        let own = BRAIN.own(brain) & JOB;
        if own & (1 << 13) != 0 {
            return yes(brain, &k.job_rides, std::slice::from_ref(per_world));
        }
        let told = per_world.try_to::<PackedInt64Array>().unwrap_or_default();
        if told.get(5).unwrap_or(-1) < 0 {
            return false;
        }
        if own == 0 && brain.get(&k.goal) == brain.get(&k.goal_seen) {
            return read(brain, &k.goal_stock_is);
        }
        held::<Object>(brain, &k.goal).is_some_and(|goal| stock_goal(brain, &goal))
    })
}

/// `GSBotWorld.last_sound`.
pub(crate) fn last_sound(world: &mut Obj) -> i64 {
    super::world::last_sound(world)
}

/// `GSBotContact.eye`.
pub(crate) fn eye(me: &mut Obj) -> Vector3 {
    with(|k| {
        if CONTACT.own(me) != 0 {
            return me.call(&k.eye, &[]).try_to().unwrap_or_default();
        }
        let up = num(me, &k.eye_height) as f32;
        read::<Vector3>(me, &k.position) + Vector3::UP * up
    })
}

/// `GSBotObjective.role_of`.
pub(crate) fn role_of(objective: &mut Obj, id: &Variant) -> StringName {
    KNOWN.with(|w| {
        let k = &w.names;
        if OBJECTIVE.own(objective) != 0 {
            return objective
                .call(&k.role_of, std::slice::from_ref(id))
                .try_to()
                .unwrap_or_default();
        }
        crate::names::read_dict(objective, &k.roles)
            .get(id)
            .and_then(|role| role.try_to_relaxed::<StringName>().ok())
            .unwrap_or_else(|| w.roam.clone())
    })
}

/// `GSBotSettings.style_stamp`: that of the settings these are a copy of.
pub(crate) fn style_stamp(settings: &Obj) -> Variant {
    with(|k| {
        let mut at = settings.clone();
        loop {
            if SETTINGS.own(&at) != 0 {
                return at.call(&k.style_stamp, &[]);
            }
            match held::<Object>(&at, &k.base) {
                Some(base) => at = base,
                None => return at.get(&k.stamp),
            }
        }
    })
}

/// `GSBotAim.view_from`: the body's own view, where the game gives one.
pub(crate) fn view_from(aim: &mut Obj, yaw: Variant, pitch: Variant) {
    with(|k| {
        if AIM.own(aim) & 1 != 0 {
            aim.call(&k.view_from, &[yaw, pitch]);
            return;
        }
        if yaw.try_to_relaxed::<f64>().is_ok_and(|yaw| !yaw.is_nan()) {
            aim.set(&k.yaw, &yaw);
            let pitch = pitch.try_to_relaxed::<f64>().unwrap_or(f64::NAN);
            write(aim, &k.pitch, if pitch.is_nan() { 0.0 } else { pitch });
        }
    });
}

/// The style of the weapon in hand, its factors in the aim, the world's sight levels, the rules and the memory:
/// what a think reads before the body, each handed over where it changed.
pub(crate) fn rules(brain: &mut Obj, me: &Obj, world: &Obj, p: &Obj, settings: &Obj) -> Option<()> {
    with(|k| {
        let own = BRAIN.own(brain);
        let mut style: Obj = held(brain, &k.style)?;
        if STYLE.own(&style) & 1 != 0
            || !same(me, &style, &[(&k.weapon_class, &k.held_name)])
            || !same(settings, &style, &[(&k.revision, &k.settings_rev)])
            || style_stamp(settings) != style.get(&k.table_stamp)
        {
            if STYLE.own(&style) & 1 != 0 {
                style.call(&k.refresh, &[me.to_variant(), settings.to_variant()]);
            } else {
                super::style::refresh(&mut style, me, settings);
            }
        }
        if own & AIM_STYLED != 0 || !same(&style, brain, &[(&k.rev, &k.aim_style)]) {
            if own & AIM_STYLED != 0 {
                brain.call(&k.aim_styled, &[]);
            } else {
                super::receive::aim(brain, &style);
            }
        }
        let lod = [
            (&k.sight_far, &k.lod_far),
            (&k.sight_far_reuse, &k.lod_reuse),
        ];
        if own & LOD != 0 || !same(world, brain, &lod) {
            if own & LOD != 0 {
                brain.call(&k.lod_sync, &[world.to_variant()]);
            } else {
                super::receive::lod(brain, world);
            }
        }
        if own & RULES != 0
            || settings.to_variant() != brain.get(&k.rules_settings)
            || !same(settings, brain, &[(&k.revision, &k.rules_rev)])
            || !same(&style, brain, &[(&k.rev, &k.rules_style)])
            || !same(me, brain, &[(&k.id, &k.rules_id), (&k.team, &k.rules_team)])
            || !same(p, brain, &[(&k.aim_error, &k.rules_error)])
        {
            if own & RULES != 0 {
                brain.call(&k.rules_sync, &[me.to_variant(), p.to_variant()]);
            } else {
                super::receive::rules(brain, me, p, &style, settings);
            }
        }
        Some(())
    })
}

/// `GSBotBrain._body_ready` for a body that may find a target.
pub(crate) fn body_ready(brain: &mut Obj, me: &Obj, world: &Obj, p: &Obj) -> bool {
    with(|k| {
        if BRAIN.own(brain) & BODY == 0 && body_in_sync(k, brain, me, p) == Some(true) {
            return true;
        }
        if BRAIN.own(brain) & BODY == 0
            && held::<Object>(brain, &k.aim).is_some_and(|aim| AIM.own(&aim) & 2 == 0)
            && let Some(ready) = super::receive::body(brain, p)
        {
            return ready;
        }
        let me = me.to_variant();
        let args = [me.clone(), me, world.to_variant(), p.to_variant()];
        yes(brain, &k.body_ready, &args)
    })
}

/// Whether a learned policy may have a say over what `brain` does.
pub(crate) fn learned(brain: &Obj, p: &Obj) -> bool {
    with(|k| {
        let Some(policy) = held::<Object>(brain, &k.policy) else {
            return false;
        };
        // Off by its own switches: no draw to make.
        let off = held::<Object>(&policy, &k.net).is_none() || num(p, &k.policy) <= 0.0;
        POLICY.own(&policy) != 0 || !off
    })
}

/// Whether the mind has the body and all it acts with. The caller has asked `_sense_can`.
fn body_in_sync(k: &Names, brain: &Obj, me: &Obj, p: &Obj) -> Option<bool> {
    let mind = brain.get(&k.mind);
    mind.object_id()?;
    let aim: Obj = held(brain, &k.aim)?;
    let style: Obj = held(brain, &k.style)?;
    let tricks: Obj = held(brain, &k.tricks)?;
    let unstick: Obj = held(brain, &k.unstick)?;
    let settings = brain.get(&k.settings);
    let rules: Obj = held(brain, &k.settings)?;
    let turn: Obj = held(&held::<Object>(&aim, &k.settings)?, &k.profile)?;
    let homed = !read::<bool>(&style, &k.active)
        || (STYLE.own(&style) & 2 == 0
            && style.get(&k.home) == mind
            && style.get(&k.home_rev) == style.get(&k.rev));
    let held_by_mind = aim.get(&k.n) == mind
        && tricks.get(&k.held_by) == mind
        && unstick.get(&k.held_by) == mind
        && [
            &k.body_mind,
            &k.calm_mind,
            &k.fight_mind,
            &k.glance_held,
            &k.think_mind,
        ]
        .iter()
        .all(|part| brain.get(*part) == mind);
    let calm = same(me, brain, &[(&k.id, &k.id), (&k.id, &k.rules_id)])
        && !read::<bool>(brain, &k.mem_dirty)
        && road_in_sync(k, brain, &mind)
        && same(
            p,
            brain,
            &[(&k.memory, &k.calm_memory), (&k.glance, &k.calm_glance)],
        )
        && same(
            &turn,
            brain,
            &[
                (&k.prediction, &k.calm_prediction),
                (&k.turn_smooth, &k.calm_smooth),
                (&k.turn_rate, &k.calm_rate),
            ],
        );
    let fight = AIM.own(&aim) & 2 == 0
        && aim.get(&k.aim_solver) == aim.get(&k.solver_had)
        && settings == brain.get(&k.fight_settings)
        && same(&rules, brain, &[(&k.revision, &k.fight_rev)])
        && same(&style, brain, &[(&k.rev, &k.fight_style)])
        && same(&aim, brain, &[(&k.engaged_at, &k.fight_engaged)]);
    let think = settings == brain.get(&k.think_settings)
        && same(&rules, brain, &[(&k.revision, &k.think_rev)])
        && same(&tricks, brain, &[(&k.slide_speed, &k.think_slide)]);
    Some(homed && held_by_mind && calm && fight && think)
}

/// Whether the mind has the route the brain walks.
fn road_in_sync(k: &Names, brain: &Obj, mind: &Variant) -> bool {
    !read::<bool>(brain, &k.road_dirty)
        && *mind == brain.get(&k.road_mind)
        && brain.get(&k.route_goal) == brain.get(&k.road_goal)
}

/// `GSBotBrain._walk_ready`.
pub(crate) fn walk_ready(brain: &mut Obj, world: &Obj, team: Variant) -> bool {
    with(|k| {
        let mind = brain.get(&k.mind);
        if BRAIN.own(brain) & WALK != 0 {
            return yes(brain, &k.walk_ready, &[world.to_variant(), team]);
        }
        let Some(mut native) = held::<crate::brain::GSSimBotMind>(brain, &k.mind) else {
            return false;
        };
        let id = world.instance_id().to_i64();
        if mind != brain.get(&k.ways_mind)
            || id != read::<i64>(brain, &k.ways_world)
            || team != brain.get(&k.ways_team)
        {
            native
                .bind_mut()
                .set_world(world, team.try_to().unwrap_or_default());
            brain.set(&k.ways_mind, &mind);
            write(brain, &k.ways_world, id);
            brain.set(&k.ways_team, &team);
        }
        if !road_in_sync(k, brain, &mind) {
            let goal = brain.get(&k.route_goal);
            native.bind_mut().road_load(
                goal.try_to().unwrap_or(Vector3::INF),
                brain.get("_route").try_to().unwrap_or_default(),
                brain.get("_route_rides").try_to().unwrap_or_default(),
            );
            brain.set(&k.road_mind, &mind);
            brain.set(&k.road_goal, &goal);
            write(brain, &k.road_dirty, false);
        }
        true
    })
}

/// `GSBotPickup.plain`.
fn pickup_plain(k: &Names, pickup: &mut Obj) -> bool {
    static STOCK: Stock = Stock::new("gs_bot_pickup.gd", &["plain"]);
    let known = read::<i64>(pickup, &k.plain_is);
    if known >= 0 {
        return known == 1;
    }
    if !STOCK.extends(pickup) || STOCK.own(pickup) != 0 {
        return yes(pickup, &k.plain, &[]);
    }
    let plain = pickup
        .get_script()
        .is_some_and(|script| script.get_base_script().is_none());
    write(pickup, &k.plain_is, i64::from(plain));
    plain
}
/// `GSBotBrain._fetch_ready`: whether the mind may look the floor over in this think.
pub(crate) fn fetch_ready(brain: &mut Obj, me: &Obj, world: &mut Obj, p: &Obj) -> bool {
    with(|k| {
        if BRAIN.own(brain) & FETCH == 0 {
            let goal = held::<Object>(brain, &k.goal);
            let pickup = held::<Object>(brain, &k.pickup);
            let (Some(goal), Some(mut pickup)) = (goal, pickup) else {
                return false;
            };
            if read::<bool>(&goal, &k.urgent) || !pickup_plain(k, &mut pickup) {
                return false;
            }
            let version = read::<i64>(world, &k.contacts_version);
            let table = if WORLD.own(world) & 2 == 0
                && version >= 0
                && version == read::<i64>(world, &k.drop_ready)
            {
                world.get(&k.drop_table_kept)
            } else if WORLD.own(world) & 2 == 0 {
                super::drop_table::table(world).to_variant()
            } else {
                world.call(&k.drop_table, &[])
            };
            let Ok(Some(table)) = table.try_to::<Option<Obj>>() else {
                return false;
            };
            if !errand_in_sync(k, brain, &pickup) {
                let Some(mut mind) = held::<crate::brain::GSSimBotMind>(brain, &k.mind) else {
                    return false;
                };
                let Some(settings) = held::<Object>(brain, &k.settings) else {
                    return false;
                };
                let get = |field: &str| crate::game_frame::num(p, field);
                let hold = crate::game_frame::num(&pickup, "hold_time");
                let ask = Callable::from_object_method(&pickup, "_asked");
                mind.bind_mut().set_fetch(
                    get("pickup_weapons") >= 0.5,
                    get("through_walls") >= 0.5,
                    get("replan_every"),
                    get("pickup_range"),
                    get("reaction"),
                    hold,
                    ask,
                );
                brain.set(&k.errand_mind, &mind.to_variant());
                brain.set(&k.errand_pickup, &pickup.to_variant());
                brain.set(&k.errand_settings, &settings.to_variant());
                brain.set(&k.errand_rev, &settings.get(&k.revision));
                write(brain, &k.errand_hold, hold);
            }
            return errand(brain, me, world, &table.to_variant());
        }
        let args = [me.to_variant(), world.to_variant(), p.to_variant()];
        yes(brain, &k.fetch_ready, &args)
    })
}

/// Whether the mind has the weapons on the floor that `table` lists.
fn floor_in_sync(k: &Names, brain: &Obj, table: &Obj) -> bool {
    let mind = brain.get(&k.mind);
    if mind.object_id().is_none() || mind != brain.get(&k.floor_mind) {
        return false;
    }
    let packed = table.get(&k.packed);
    if packed.is_nil() {
        table.to_variant() == brain.get(&k.floor_table)
            && same(table, brain, &[(&k.version, &k.floor_version)])
    } else {
        is_same(&packed, &brain.get(&k.floor_packed))
    }
}

/// Whether the mind has the rules of the errand.
fn errand_in_sync(k: &Names, brain: &Obj, pickup: &Obj) -> bool {
    let Some(settings) = held::<Object>(brain, &k.settings) else {
        return false;
    };
    brain.get(&k.mind) == brain.get(&k.errand_mind)
        && pickup.to_variant() == brain.get(&k.errand_pickup)
        && settings.to_variant() == brain.get(&k.errand_settings)
        && same(&settings, brain, &[(&k.revision, &k.errand_rev)])
        && same(pickup, brain, &[(&k.hold_time, &k.errand_hold)])
}

/// `GSBotPickup._hand_to` where the mind has the errand already: only the body and the world it asks about.
fn errand_held(k: &Names, brain: &Obj, pickup: &mut Obj, me: &Obj, world: &Obj) -> bool {
    let known = held::<godot::classes::WeakRef>(pickup, &k.world_ref);
    if pickup.get(&k.held_by) != brain.get(&k.mind)
        || known.is_none_or(|known| known.get_ref() != world.to_variant())
    {
        return false;
    }
    pickup.set(&k.me, &me.to_variant());
    true
}

/// A kept row's floor and errand: loaded where they changed, false where the mind would not take them.
pub(crate) fn errand(brain: &mut Obj, me: &Obj, world: &Obj, table: &Variant) -> bool {
    with(|k| {
        let Ok(Some(table)) = table.try_to::<Option<Obj>>() else {
            return false;
        };
        if BRAIN.own(brain) & FLOOR != 0 {
            if !yes(brain, &k.floor_sync, vslice![table]) {
                return false;
            }
        } else if !floor_in_sync(k, brain, &table) {
            let Some(mut mind) = held::<crate::brain::GSSimBotMind>(brain, &k.mind) else {
                return false;
            };
            brain.set(&k.floor_mind, &Variant::nil());
            if !mind.bind_mut().floor_load(
                table.get("ids").to(),
                table.get("at").to(),
                table.get("rows").to(),
            ) {
                return false;
            }
            brain.set(&k.floor_mind, &mind.to_variant());
            let packed = table.get(&k.packed);
            brain.set(&k.floor_packed, &packed);
            brain.set(
                &k.floor_table,
                &if packed.is_nil() {
                    table.to_variant()
                } else {
                    Variant::nil()
                },
            );
            brain.set(&k.floor_version, &table.get(&k.version));
        }
        let Some(mut pickup) = held::<Object>(brain, &k.pickup) else {
            return false;
        };
        if pickup_plain(k, &mut pickup) && errand_held(k, brain, &mut pickup, me, world) {
            return true;
        }
        static PICKUP: Stock = Stock::new("gs_bot_pickup.gd", &["_hand_to"]);
        if !PICKUP.extends(&pickup) || PICKUP.own(&pickup) != 0 {
            return yes(
                &mut pickup,
                &k.hand_to,
                vslice![brain.get(&k.mind), me, world],
            );
        }
        let Some(mut mind) = held::<crate::brain::GSSimBotMind>(brain, &k.mind) else {
            return false;
        };
        if pickup.get(&k.held_by) != mind.to_variant() {
            if !pickup.get(&k.held_by).is_nil() {
                if let Some(old) = held::<crate::brain::GSSimBotMind>(&pickup, &k.held_by) {
                    let old = old.bind();
                    pickup.set(&k.held_by, &Variant::nil());
                    pickup.set("_goal", &old.fetch_goal().to_variant());
                    let marks = old.fetch_marks();
                    for (i, field) in ["_noticed_at", "_pressed_at", "_last", "_look_next"]
                        .into_iter()
                        .enumerate()
                    {
                        pickup.set(field, &marks[i].to_variant());
                    }
                    let mut skip = pickup.get("_skip").to::<VarDictionary>();
                    skip.clear();
                    let ids = old.fetch_skips();
                    let until = old.fetch_skips_until();
                    for i in 0..ids.len() {
                        skip.set(ids[i], until[i]);
                    }
                } else {
                    pickup.call("_take", &[]);
                }
            }
            let marks = PackedFloat64Array::from(
                ["_noticed_at", "_pressed_at", "_last", "_look_next"]
                    .map(|name| crate::game_frame::num(&pickup, name)),
            );
            let mut ids = PackedInt64Array::new();
            let mut until = PackedFloat64Array::new();
            for (id, time) in pickup.get("_skip").to::<VarDictionary>().iter_shared() {
                ids.push(id.to());
                until.push(crate::game_frame::float(&time));
            }
            if !mind
                .bind_mut()
                .fetch_load(pickup.get("_goal").to(), marks, ids, until)
            {
                return false;
            }
            pickup.set(&k.held_by, &mind.to_variant());
        }
        pickup.set(&k.me, &me.to_variant());
        let known = held::<godot::classes::WeakRef>(&pickup, &k.world_ref);
        if known.is_none_or(|r| r.get_ref() != world.to_variant()) {
            let reference = godot::global::weakref(&world.to_variant());
            pickup.set(&k.world_ref, &reference.to_variant());
        }
        true
    })
}

/// `GSBotBrain._calm_mode`: how the mind roams, -1 when script must.
pub(crate) fn calm_mode(brain: &mut Obj, to: Vector3, p: &Obj, now: f64, looks: bool) -> i64 {
    with(|k| {
        if BRAIN.own(brain) & CALM_MODE != 0 {
            let args = [
                to.to_variant(),
                p.to_variant(),
                now.to_variant(),
                looks.to_variant(),
            ];
            let mode = brain.call(&k.calm_mode, &args);
            return mode.try_to().unwrap_or(-1);
        }
        let Some(goal) = held::<Object>(brain, &k.goal) else {
            return -1;
        };
        let urgent = read::<bool>(&goal, &k.urgent);
        if to == Vector3::INF || !(looks || urgent || idle(k, brain, p, now)) {
            return -1;
        }
        if read::<Vector3>(&goal, &k.dest) == Vector3::INF {
            G_WAYPOINT
        } else if urgent {
            G_URGENT
        } else {
            G_POST
        }
    })
}

/// `GSBotPickup.idle`. One the mind holds the errand of is asked: it takes the errand back.
fn idle(k: &Names, brain: &Obj, p: &Obj, now: f64) -> bool {
    let Some(mut pickup) = held::<Object>(brain, &k.pickup) else {
        return false;
    };
    if pickup.get(&k.held_by).object_id().is_some() || !pickup_plain(k, &mut pickup) {
        return yes(
            &mut pickup,
            &k.pickup_idle,
            &[now.to_variant(), p.to_variant()],
        );
    }
    num(p, &k.pickup_weapons) < 0.5
        || (read::<i64>(&pickup, &k.fetch_goal) == -1
            && num(p, &k.replan_every) > 0.0
            && now < num(&pickup, &k.look_next))
}

fn hook_mask(k: &Names, brain: &mut Obj, marks: i64) -> i64 {
    static BRAIN_MARKS: Stock = Stock::new(
        "gs_bot_brain.gd",
        &[
            "_sense_apply",
            "_sense_seen",
            "_style_cover",
            "_style_hide",
            "_style_legs",
        ],
    );
    static BRAIN_FREE: Stock = Stock::new(
        "gs_bot_brain.gd",
        &["_free_if_stuck", "_stuck_act", "_side_floor"],
    );
    static STYLE: Stock = Stock::new("gs_bot_style.gd", &["engage", "on_kill", "told", "_hide"]);
    static UNSTICK: Stock = Stock::new("gs_bot_unstick.gd", &["step", "take", "_nudge"]);
    static TRICKS: Stock = Stock::new("gs_bot_tricks.gd", &["apply", "take", "_find_wall"]);
    let mut mask = 0i64;
    if BRAIN_MARKS.own(brain) == 0
        && held::<Object>(brain, &k.style).is_some_and(|p| STYLE.own(&p) == 0)
    {
        mask |= marks;
    }
    if BRAIN_FREE.own(brain) == 0
        && held::<Object>(brain, &k.unstick).is_some_and(|p| UNSTICK.own(&p) == 0)
        && held::<Object>(brain, &k.tricks).is_some_and(|p| TRICKS.own(&p) == 0)
    {
        mask |= 8192;
    }
    for (part, cache) in [
        (&k.style, &k.hooks_style),
        (&k.unstick, &k.hooks_unstick),
        (&k.tricks, &k.hooks_tricks),
    ] {
        brain.set(cache, &brain.get(part));
    }
    write(brain, &k.hooks_does, mask);
    mask
}

/// `GSBotBrain._marks_ok`: the row options the mind does by itself; `marks` is the bit of O_MARKS.
pub(crate) fn marks_ok(brain: &mut Obj, world: &Obj, world_id: i64, marks: i64) -> i64 {
    if BRAIN.own(brain) & MARKS != 0 {
        return brain
            .call("_marks_ok", vslice![world, world_id])
            .try_to()
            .unwrap_or(0);
    }
    stock_marks(brain, world, world_id, marks)
}

fn stock_marks(brain: &mut Obj, world: &Obj, world_id: i64, marks: i64) -> i64 {
    KNOWN.with(|w| {
        let k = &w.names;
        let does = read::<i64>(brain, &k.hooks_does);
        let asked = does >= 0
            && same(
                brain,
                brain,
                &[
                    (&k.style, &k.hooks_style),
                    (&k.unstick, &k.hooks_unstick),
                    (&k.tricks, &k.hooks_tricks),
                ],
            );
        let can = read::<bool>(brain, &k.near_can);
        let near = brain.get(&k.mind) == brain.get(&k.near_mind)
            && world_id == read::<i64>(brain, &k.near_world)
            && can
                == world
                    .get(&k.walkable_fn)
                    .try_to::<Callable>()
                    .is_ok_and(|f| f.is_valid());
        let does = if asked {
            does
        } else {
            hook_mask(k, brain, marks)
        };
        if does != 0 && !near {
            let Some(mut mind) = held::<crate::brain::GSSimBotMind>(brain, &k.mind) else {
                return 0;
            };
            let can = world
                .get(&k.walkable_fn)
                .try_to::<Callable>()
                .is_ok_and(|f| f.is_valid());
            static WALKABLE: Stock = Stock::new("gs_bot_world.gd", &["walkable_near"]);
            write(brain, &k.near_world, world_id);
            write(brain, &k.near_can, can);
            brain.set(&k.near_mind, &mind.to_variant());
            write(
                brain,
                &k.near_script,
                if !can && WALKABLE.own(world) != 0 {
                    8192i64
                } else {
                    0
                },
            );
            let mut mind = mind.bind_mut();
            mind.set_walkable(if can {
                Callable::from_object_method(world, "walkable_near")
            } else {
                Callable::invalid()
            });
            mind.set_wall(Callable::from_object_method(world, "wall_ahead"));
        }
        if does == 0 {
            return 0;
        }
        let does = does & !read::<i64>(brain, &k.near_script);
        let away = held::<Object>(brain, &k.style).is_some_and(|style| {
            read::<bool>(&style, &k.active) && style.get(&k.home) != brain.get(&k.mind)
        });
        if away || traced(w) {
            does & !marks
        } else {
            does
        }
    })
}

/// `GSLog` when the bots' traces are on.
pub(crate) fn trace_log() -> Option<Obj> {
    KNOWN.with(|w| {
        if !traced(w) {
            return None;
        }
        w.log.get()?.clone()
    })
}

/// `GSLog.enabled` for the bots' traces.
fn traced(w: &Known) -> bool {
    let Some(log) = w.log.get_or_init(log_script) else {
        return false;
    };
    let level = log
        .get(&w.names.channel_levels)
        .try_to::<AnyDictionary>()
        .ok()
        .and_then(|levels| levels.get(&CHANNEL.to_variant()))
        .unwrap_or_else(|| log.get(&w.names.level))
        .try_to::<i64>()
        .unwrap_or(i64::MAX);
    level <= TRACE
}

pub(crate) fn log_script() -> Option<Obj> {
    let classes = ProjectSettings::singleton().get_global_class_list();
    let entry = classes
        .iter_shared()
        .find(|c| c.get("class").is_some_and(|n| n.stringify() == "GSLog"))?;
    let path = entry.get("path")?.stringify();
    godot::classes::ResourceLoader::singleton()
        .load(&path)
        .map(|script| script.upcast::<Object>())
}

pub(crate) fn pickup_answer(ask: &Callable) -> VarArray {
    static PICKUP: Stock = Stock::new("gs_bot_pickup.gd", &["_asked"]);
    let Some(pickup) = ask
        .object()
        .filter(|p| PICKUP.extends(p) && PICKUP.own(p) == 0)
    else {
        return ask.call(&[]).try_to().unwrap_or_default();
    };
    let Some(me) = crate::game_frame::obj(&pickup, "_me") else {
        return VarArray::new();
    };
    let Ok(weak) = pickup.get("_world").try_to::<Gd<godot::classes::WeakRef>>() else {
        return VarArray::new();
    };
    let Ok(mut world) = weak.get_ref().try_to::<Obj>() else {
        return VarArray::new();
    };
    let mut mine = PackedFloat64Array::new();
    for (slot, row) in me.get("loadout").to::<AnyDictionary>().iter_shared() {
        if let (Ok(slot), Ok(held)) = (slot.try_to::<i64>(), row.try_to::<VarDictionary>()) {
            mine.push(slot as f64);
            mine.push(
                held.get("value")
                    .map_or(0., |v| crate::game_frame::float(&v)),
            );
            mine.push(
                held.get("ammo")
                    .map_or(1., |v| crate::game_frame::float(&v)),
            );
        }
    }
    varray![mine, super::world::sight(&mut world)]
}

#[godot_api(secondary)]
impl crate::brain::GSSimBotMind {
    #[func(gd_self)]
    fn stock_marks(_this: Gd<Self>, mut brain: Obj, world: Obj, world_id: i64) -> i64 {
        stock_marks(&mut brain, &world, world_id, 2048)
    }
}
