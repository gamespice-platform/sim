//! `GSSimZzHordeTick`: Zombie Zone's horde tick, whole in one call. The order is `zz_horde.gd`'s; the state stays the
//! script's fields, and a script method runs only where something fell due or a mod has a say.

#[cfg(all(
    feature = "zombie",
    feature = "figure",
    feature = "present",
    feature = "survivors",
    feature = "threat",
    feature = "brain",
    feature = "crowd",
    feature = "npc_director",
    feature = "senses"
))]
pub(crate) mod alerts;
#[cfg(all(
    feature = "zombie",
    feature = "figure",
    feature = "present",
    feature = "survivors",
    feature = "threat",
    feature = "brain",
    feature = "crowd",
    feature = "npc_director",
    feature = "npc_ai_think",
    feature = "volumes"
))]
pub(crate) mod birth;
mod chokes;
#[cfg(all(
    feature = "zombie",
    feature = "figure",
    feature = "present",
    feature = "survivors",
    feature = "volumes"
))]
mod events;
#[cfg(all(
    feature = "zombie",
    feature = "figure",
    feature = "present",
    feature = "survivors",
    feature = "threat",
    feature = "brain",
    feature = "crowd",
    feature = "npc_director",
    feature = "senses"
))]
pub(crate) mod ground;
#[cfg(all(feature = "zombie", feature = "npc_limbs"))]
mod limbs;
mod links;
#[cfg(all(
    feature = "zombie",
    feature = "figure",
    feature = "present",
    feature = "survivors"
))]
mod monster;
mod navigation;
mod notes;
#[cfg(all(
    feature = "zombie",
    feature = "figure",
    feature = "present",
    feature = "survivors",
    feature = "threat",
    feature = "brain",
    feature = "crowd",
    feature = "npc_director",
    feature = "npc_ai_think",
    feature = "volumes",
    feature = "motor"
))]
mod rescue;
#[cfg(all(
    feature = "zombie",
    feature = "figure",
    feature = "present",
    feature = "survivors",
    feature = "volumes"
))]
mod script_calls;
#[cfg(all(
    feature = "zombie",
    feature = "figure",
    feature = "present",
    feature = "survivors",
    feature = "threat",
    feature = "brain",
    feature = "crowd",
    feature = "npc_director",
    feature = "npc_ai_think"
))]
pub(crate) mod spawns;
#[cfg(all(
    feature = "zombie",
    feature = "figure",
    feature = "present",
    feature = "survivors",
    feature = "threat",
    feature = "brain",
    feature = "crowd",
    feature = "npc_director",
    feature = "npc_ai_think",
    feature = "volumes",
    feature = "spawn"
))]
pub(crate) mod watch;
#[cfg(all(
    feature = "zombie",
    feature = "figure",
    feature = "present",
    feature = "survivors",
    feature = "threat",
    feature = "brain",
    feature = "crowd",
    feature = "npc_director",
    feature = "npc_ai_think",
    feature = "volumes",
    feature = "spawn"
))]
pub(crate) mod waves;
use crate::any_dict::AnySet as _;
use godot::builtin::AnyArray;
use godot::prelude::*;

use crate::game_frame::{float, num, obj};
use crate::gs_npc::ticks;
use crate::gs_npc_ai::npc;
use crate::stock::Stock;
use crate::zz_asks::{self, dict, list};
use crate::zz_tick::{Obj, as_obj, flag, int, name, rows, usec};

/// Seconds between two passes over the ground a zombie can reach a survivor from.
const REACH_REFRESH: f64 = 1.0;
/// Metres past a lure's radius its crowd is let go from.
const LURE_SLACK: f64 = 10.0;
/// The floor of a map whose document names none.
const KILL_Y: f64 = -30.0;
/// `next`'s answer: a body the scripts tick, and one the stuck watch wants something done about.
const BODY_TICK: i64 = 1;
const BODY_LOOK: i64 = 2;
/// `ZzNavNotes.State`: waiting for the graph, annotating it, done, and writing it to a file.
const NOTES_READY: i64 = 3;
const NOTES_WORK: [i64; 3] = [1, 2, 5];

static WATCH: Stock = Stock::new("gs_spawn_watch.gd", &["report", "forget", "advance"]);

/// The cold start's section timers (`zz_laps.gd`): milliseconds by name in the horde's `sections`.
struct Laps {
    into: Variant,
    since: i64,
}

impl Laps {
    fn lap(&mut self, section: &str) {
        let now = usec();
        let spent = (now - self.since) as f64 / 1000.0;
        self.since = now;
        // Under half a step the sum would round back to what it was.
        if spent < 0.05 {
            return;
        }
        let before = float(&self.into.call("get", &[name(section), 0.0.to_variant()]));
        let sum = ((before + spent) / 0.1).round() * 0.1;
        self.into.call("set", &[name(section), sum.to_variant()]);
    }
}

fn is_empty(held: &Variant) -> bool {
    held.call("is_empty", &[]).booleanize()
}

fn is_text(value: &Variant, text: &str) -> bool {
    value.stringify() == text
}

#[cfg(all(
    feature = "zombie",
    feature = "figure",
    feature = "present",
    feature = "survivors",
    feature = "threat",
    feature = "brain"
))]
fn tables(horde: &Obj) -> Option<Gd<crate::zz::horde::GSSimZzHorde>> {
    horde.get("tables").try_to().ok()
}
fn places(horde: &Obj) -> PackedVector3Array {
    #[cfg(all(
        feature = "zombie",
        feature = "figure",
        feature = "present",
        feature = "survivors",
        feature = "threat",
        feature = "brain"
    ))]
    if let Some(tables) = tables(horde) {
        return tables
            .bind()
            .alive_places(horde.get("_survivors").try_to().unwrap_or_default());
    }
    PackedVector3Array::new()
}

/// `GSNpcSenses.Candidate`, the script class a new candidate is made of.
fn candidate() -> Option<Variant> {
    thread_local! {
        static KEPT: std::cell::RefCell<Option<Variant>> = const { std::cell::RefCell::new(None) };
    }
    if let Some(known) = KEPT.with(|kept| kept.borrow().clone()) {
        return Some(known);
    }
    let script = crate::zz_tick::global("GSNpcSenses")?
        .try_cast::<godot::classes::Script>()
        .ok()?;
    let found = script.get_script_constant_map().get("Candidate")?;
    KEPT.with(|kept| kept.replace(Some(found.clone())));
    Some(found)
}

pub(crate) fn run(mut horde: Obj, delta: f64, ticks: i64) {
    static HORDE: Stock = Stock::new("zz_horde.gd", &["tick"]);
    if !HORDE.extends(&horde) || HORDE.own(&horde) != 0 {
        horde.call("tick", &[delta.to_variant(), ticks.to_variant()]);
        return;
    }
    tick(&mut horde, delta, ticks);
}

fn tick(horde: &mut Obj, step: f64, ticks: i64) {
    let Some(spawner) = obj(horde, "spawner") else {
        return;
    };
    let mut laps = Laps {
        into: horde.get("sections"),
        since: usec(),
    };
    if !horde.get("_warming").is_nil() || obj(horde, "_nav_job").is_some() {
        navigation::poll(horde);
    }
    laps.lap("poll_nav");
    if flag(horde, "_map_nav_pending") {
        return;
    }
    let delta = step * ticks as f64;
    let seconds = [delta.to_variant()];
    let now = num(horde, "_time") + delta;
    horde.set("_time", &now.to_variant());
    plan(horde, delta, &mut laps);
    #[cfg(all(
        feature = "zombie",
        feature = "figure",
        feature = "present",
        feature = "survivors",
        feature = "threat",
        feature = "brain"
    ))]
    if let (Some(mut tables), Some(candidate)) =
        (tables(horde), candidate().and_then(|c| as_obj(&c)))
    {
        tables.bind_mut().read_survivors(horde.clone(), candidate);
    }
    keep_reaching(horde, now);
    grid(horde);
    feed(horde);
    if let Ok(list) = horde.get("_candidates").try_to::<AnyArray>() {
        ticks::set_list(&spawner, &list);
    }
    land_alerts(horde);
    lures(horde);
    let bile = horde.get("_bile");
    #[cfg(all(
        feature = "zombie",
        feature = "figure",
        feature = "present",
        feature = "survivors",
        feature = "threat",
        feature = "brain"
    ))]
    if !is_empty(&bile)
        && let (Some(tables), Ok(bile)) = (tables(horde), bile.try_to())
    {
        tables.bind().expire_bile(bile, now);
    }
    if let Some(mut monsters) = obj(horde, "monster_host")
        && !dict(&monsters, "_slowed").is_empty()
    {
        #[cfg(all(
            feature = "zombie",
            feature = "figure",
            feature = "present",
            feature = "survivors"
        ))]
        if Stock::new("zz_monster_host.gd", &["tick"]).own(&monsters) == 0 {
            monster::tick(&mut monsters);
        } else {
            monsters.call("tick", &[]);
        }
        #[cfg(not(all(
            feature = "zombie",
            feature = "figure",
            feature = "present",
            feature = "survivors"
        )))]
        monsters.call("tick", &[]);
    }
    ticks::tick(&spawner, delta);
    #[cfg(all(feature = "zombie", feature = "survivors", feature = "motor"))]
    bodies(horde, step, ticks);
    if let Some(mut watch) = obj(horde, "wcull") {
        cull(horde, &mut watch, &seconds[0]);
    }
    if let Some(squads) = obj(horde, "squads") {
        crate::gs_npc_ai::squad::prune_squads(&squads);
    }
    release_pending(horde);
    if flag(horde, "pacing") {
        pace(horde, &seconds);
    }
}

/// The routes and chokes run the tick after the annotations arrive, not in it: together they were one 1.1 s tick.
fn advance_notes(notes: &mut Obj) -> bool {
    static NOTES: Stock = Stock::new("zz_nav_notes.gd", &["tick"]);
    if NOTES.own(notes) != 0 {
        return notes.call("tick", &[]).booleanize();
    }
    match int(notes, "state") {
        1 => {
            let frame = godot::classes::Engine::singleton().get_physics_frames() as i64;
            if frame < int(notes, "_frame") + 2
                || !obj(notes, "_root")
                    .and_then(|n| n.try_cast::<godot::classes::Node>().ok())
                    .is_some_and(|root| root.is_inside_tree())
            {
                return false;
            }
            notes.call("_bake", &[]).booleanize()
        }
        5 => notes::land_bake(notes),
        2 => {
            let Some(mut annotator) = obj(notes, "_annotator") else {
                return false;
            };
            let began = usec();
            #[cfg(feature = "npc_ai_think")]
            while crate::gs_npc_ai::annotate::step(&mut annotator) && usec() - began <= 1500 {}
            #[cfg(not(feature = "npc_ai_think"))]
            while annotator.call("step", &[]).booleanize() && usec() - began <= 1500 {}
            notes::settled(notes, &mut annotator)
        }
        _ => false,
    }
}

fn land_plan(notes: &mut Obj) -> i64 {
    static NOTES: Stock = Stock::new("zz_nav_notes.gd", &["land_plan"]);
    if NOTES.own(notes) != 0 {
        return notes.call("land_plan", &[]).to();
    }
    let mut dropped = list(notes, "_dropped");
    for i in (0..dropped.len()).rev() {
        if let Some(mut job) = as_obj(&dropped.at(i))
            && navigation::plan_ready(&mut job)
        {
            navigation::release(&mut job);
            dropped.remove(i);
        }
    }
    let Some(mut job) = obj(notes, "_planning") else {
        return 0;
    };
    if !navigation::plan_ready(&mut job) {
        return 0;
    }
    notes.set("_planning", &Variant::nil());
    if !navigation::land(&mut job) {
        return -1;
    }
    notes.set("routes", &job.get("routes"));
    chokes::choose(notes, &job.get("graph"));
    1
}

fn plan(horde: &mut Obj, delta: f64, laps: &mut Laps) {
    if flag(horde, "_plan_due") {
        horde.set("_plan_due", &false.to_variant());
        navigation::plan(horde);
        laps.lap("plan_notes");
    }
    let Some(mut notes) = obj(horde, "notes") else {
        return;
    };
    // A worker's plan lands; a graph changed meanwhile plans again.
    let landed = NOTES_WORK.contains(&int(&notes, "state")) && advance_notes(&mut notes);
    let planned = obj(&notes, "_planning").is_some() || !list(&notes, "_dropped").is_empty();
    if landed || (planned && land_plan(&mut notes) < 0) {
        horde.set("_plan_due", &true.to_variant());
    }
    laps.lap("notes_tick");
    crate::zz_ticks::GSSimZzTicks::nav_notes_update(notes, delta, horde.clone(), NOTES_READY);
}

/// The director spawns only where a zombie can walk to a survivor; the ground as a whole when none reaches anybody.
fn near_points(data: &mut Obj, here: Variant) -> Variant {
    #[cfg(feature = "navbuild")]
    {
        use crate::navpoints::GSSimNavPoints;
        static DATA: Stock = Stock::new("gs_npc_nav_data.gd", &["nearest_points", "_ensure_index"]);
        if DATA.extends(data) && DATA.own(data) == 0 {
            crate::navpoints::ensure(data);
            if let Ok(native) = data.get("_native_points").try_to::<Gd<GSSimNavPoints>>() {
                return native.bind().nearest_each(here.to(), 3.0).to_variant();
            }
            return PackedInt32Array::new().to_variant();
        }
    }
    data.call("nearest_points", &[here, 3.0.to_variant()])
}

fn keep_reaching(horde: &mut Obj, now: f64) {
    if now < num(horde, "_reach_due") {
        return;
    }
    let Some(mut nav) = obj(horde, "spawner").and_then(|s| obj(&s, "nav")) else {
        return;
    };
    horde.set("_reach_due", &(now + REACH_REFRESH).to_variant());
    let ground = horde.get("spawn_ground");
    let mut kept = Variant::nil();
    if let Some(mut data) = obj(&nav, "data") {
        let here = places(horde).to_variant();
        let nodes = near_points(&mut data, here);
        if !is_empty(&nodes) {
            let reaches = if Stock::new("gs_npc_nav_graph.gd", &["reaching"]).own(&nav) == 0 {
                crate::gs_npc::reach::GSSimNavReach {}
                    .reaching(
                        nav.clone(),
                        horde.get("_spawn_ground_nodes").to(),
                        nodes.to(),
                    )
                    .to_variant()
            } else {
                nav.call("reaching", &[horde.get("_spawn_ground_nodes"), nodes])
            };
            #[cfg(all(
                feature = "zombie",
                feature = "figure",
                feature = "present",
                feature = "survivors",
                feature = "threat",
                feature = "brain"
            ))]
            if let (Some(tables), Ok(points), Ok(flags)) =
                (tables(horde), ground.try_to(), reaches.try_to())
            {
                kept = tables.bind().reached(points, flags).to_variant();
            }
        }
    }
    if let Some(mut director) = obj(horde, "director") {
        let none = kept.is_nil() || is_empty(&kept);
        director.set("spawn_points", if none { &ground } else { &kept });
    }
}

/// Attach the same native tables used by senses, the scheduler and the bots.
fn pick_crowd(horde: &mut Obj) {
    static HORDE: Stock = Stock::new("zz_horde_crowd.gd", &["_pick_crowd"]);
    if !HORDE.extends(horde) || HORDE.own(horde) != 0 {
        horde.call("_pick_crowd", &[]);
        return;
    }
    stock_crowd(horde);
}

/// The stock `_pick_crowd`, which an override reaches through `super` and so must not dispatch back to it.
fn stock_crowd(horde: &mut Obj) {
    if let Some(mut senses) = obj(horde, "senses") {
        senses.set("native_enabled", &true.to_variant());
    }
    let spawner = obj(horde, "spawner");
    if let Some(mut spawner) = spawner.clone() {
        spawner.set("pacing", &true.to_variant());
    }
    #[cfg(feature = "zombie")]
    if obj(horde, "brains_native").is_none() {
        horde.set(
            "brains_native",
            &crate::zombie::GSSimZombieBrains::new_gd().to_variant(),
        );
    }
    #[cfg(feature = "threat")]
    {
        let threat = flag(horde, "crowd_native");
        if threat != obj(horde, "threat_native").is_some() {
            if threat {
                horde.set(
                    "threat_native",
                    &crate::threat::GSSimBotThreat::new_gd().to_variant(),
                );
                if let Some(spawner) = spawner {
                    for npc in npc::living(&spawner) {
                        #[cfg(all(
                            feature = "zombie",
                            feature = "figure",
                            feature = "present",
                            feature = "survivors",
                            feature = "brain",
                            feature = "crowd",
                            feature = "npc_director",
                            feature = "npc_ai_think",
                            feature = "volumes"
                        ))]
                        birth::threat(horde, &npc);
                        #[cfg(not(all(
                            feature = "zombie",
                            feature = "figure",
                            feature = "present",
                            feature = "survivors",
                            feature = "brain",
                            feature = "crowd",
                            feature = "npc_director",
                            feature = "npc_ai_think",
                            feature = "volumes"
                        )))]
                        horde.call("_register_threat", vslice![npc]);
                    }
                }
            } else {
                horde.set("threat_native", &Variant::nil());
            }
        }
    }
}

/// Refill the crowd grid from the current spawner.
fn grid(horde: &mut Obj) {
    let threat = obj(horde, "threat_native").is_some();
    if obj(horde, "brains_native").is_none() || threat != flag(horde, "crowd_native") {
        pick_crowd(horde);
    }
    let floor = dict(horde, "_doc")
        .get(&name("kill_y"))
        .unwrap_or_else(|| KILL_Y.to_variant());
    #[cfg(all(
        feature = "zombie",
        feature = "figure",
        feature = "present",
        feature = "survivors",
        feature = "threat",
        feature = "brain"
    ))]
    if let Some(mut tables) = tables(horde) {
        tables.bind_mut().read_crowd(horde.clone(), float(&floor));
    }
}

/// What the brains think over: the survivors, the chase rules, the ladders, and the barricades when their reach changed.
fn feed(horde: &mut Obj) {
    let (Some(brains), Some(config)) = (obj(horde, "brains_native"), obj(horde, "config")) else {
        return;
    };
    let stacks = zz_asks::hard_stacks(horde).max(0) as f64;
    let runners = zz_asks::runner_fraction(horde);
    let run = num(&config, "common_run_speed");
    let walk = if flag(&config, "common_speed_scaling") {
        let climbed = num(&config, "common_speed_per_hard_stack") * stacks;
        (num(&config, "common_speed_base") + climbed).min(num(&config, "common_speed_max"))
    } else {
        run
    };
    let down_attack = obj(horde, "game")
        .and_then(|game| obj(&game, "config"))
        .is_some_and(|c| flag(&c, "down_attack"));
    #[cfg(feature = "zombie")]
    if let Ok(mut brains) = brains.try_cast::<crate::zombie::GSSimZombieBrains>() {
        let mut brains = brains.bind_mut();
        if let Ok(survivors) = horde.get("_survivors").try_to() {
            brains.feed_survivors(survivors);
        }
        brains.set_rules(walk, run, runners > 0.0, runners, down_attack);
        if let Ok(ladders) = zz_asks::ladders(horde).try_to() {
            brains.set_ladders(ladders, num(&config, "zombie_ladder_speed"));
        }
        let reach = num(&config, "bash_reach");
        if num(horde, "_barricades_reach") != reach
            && let Ok(boards) = horde.get("barricades").try_to()
        {
            horde.set("_barricades_reach", &(-1.0f64).to_variant());
            if brains.feed_barricades(boards, 4.0, reach) {
                horde.set("_barricades_reach", &reach.to_variant());
            }
        }
    }
}

fn land_alerts(horde: &mut Obj) {
    let alerts = horde.get("_alerts");
    if is_empty(&alerts) {
        return;
    }
    #[cfg(all(
        feature = "zombie",
        feature = "figure",
        feature = "present",
        feature = "survivors",
        feature = "threat",
        feature = "brain"
    ))]
    let split = if let (Some(tables), Ok(held)) = (tables(horde), alerts.try_to()) {
        rows(
            &tables
                .bind()
                .split_alerts(held, num(horde, "_time"))
                .to_variant(),
        )
    } else {
        return;
    };
    #[cfg(not(all(
        feature = "zombie",
        feature = "figure",
        feature = "present",
        feature = "survivors",
        feature = "threat",
        feature = "brain"
    )))]
    let split: Vec<Variant> = Vec::new();
    let ([left, due], Some(spawner)) = (split.as_slice(), obj(horde, "spawner")) else {
        return;
    };
    horde.set("_alerts", left);
    for alert in rows(due) {
        let alert = rows(&alert);
        let [id, _, at, who, ..] = alert.as_slice() else {
            continue;
        };
        let id = float(id) as i64;
        let Some(npc) = npc::by_id(&spawner, id).filter(npc::is_alive) else {
            continue;
        };
        if let Some(mut brain) = obj(&npc, "brain") {
            #[cfg(all(
                feature = "zombie",
                feature = "figure",
                feature = "present",
                feature = "survivors",
                feature = "threat",
                feature = "brain",
                feature = "crowd"
            ))]
            if crate::zz::brains_common::wake(&brain, &at.to(), who.to()) {
                continue;
            }
            // Another brain that can be woken: a mod's, or one that is not a common's.
            if brain.has_method("wake") {
                brain.call("wake", &[at.clone(), who.clone(), 0.0.to_variant()]);
            }
        }
    }
}

/// Lets go the crowd of a lure that ran out.
fn lures(horde: &mut Obj) {
    let lures = horde.get("_lures");
    if is_empty(&lures) {
        return;
    }
    #[cfg(all(
        feature = "zombie",
        feature = "figure",
        feature = "present",
        feature = "survivors",
        feature = "threat",
        feature = "brain"
    ))]
    let split = if let (Some(tables), Ok(held)) = (tables(horde), lures.try_to()) {
        rows(
            &tables
                .bind()
                .split_lures(held, num(horde, "_time"))
                .to_variant(),
        )
    } else {
        return;
    };
    #[cfg(not(all(
        feature = "zombie",
        feature = "figure",
        feature = "present",
        feature = "survivors",
        feature = "threat",
        feature = "brain"
    )))]
    let split: Vec<Variant> = Vec::new();
    let ([left, over], Some(spawner)) = (split.as_slice(), obj(horde, "spawner")) else {
        return;
    };
    horde.set("_lures", left);
    for lure in rows(over) {
        let row = crate::any_dict::element(&lure);
        let radius = float(&row.at("radius")) + LURE_SLACK;
        let at = row.at("at").try_to::<Vector3>();
        let at = at.unwrap_or_default();
        for npc in npc::living(&spawner) {
            if f64::from(npc::position(&npc).distance_squared_to(at)) > radius * radius {
                continue;
            }
            let brain = obj(&npc, "brain");
            if let Some(mut brain) = brain.filter(|b| b.has_method("lure_to")) {
                #[cfg(all(
                    feature = "zombie",
                    feature = "figure",
                    feature = "present",
                    feature = "survivors",
                    feature = "threat",
                    feature = "brain",
                    feature = "crowd"
                ))]
                if crate::zz::brains_common::clear_lure(&mut brain) {
                    continue;
                }
                brain.call("lure_to", &[Vector3::INF.to_variant()]);
            }
        }
    }
}

/// Every body its pace and its tick; the script sees a body a mod has a say in and one that is stuck.
#[cfg(all(feature = "zombie", feature = "survivors", feature = "motor"))]
fn bodies(horde: &mut Obj, step: f64, ticks: i64) {
    use crate::horde_bodies::GSSimHordeBodies;
    let (Some(spawner), Ok(mut table)) = (
        obj(horde, "spawner"),
        horde.get("bodies_native").try_to::<Gd<GSSimHordeBodies>>(),
    ) else {
        return;
    };
    let speed = (num(horde, "zombie_speed_scale") * num(horde, "wave_speed_scale")).to_variant();
    let all = npc::living(&spawner);
    let (step, ticks) = (step.to_variant(), ticks.to_variant());
    let now: VarArray = all.iter().map(|npc| npc.to_variant()).collect();
    if !table.bind().holds(now.upcast_any_array()) {
        enrol(horde, &mut table, &all);
    }
    begin_bodies(horde, &mut table, [&step, &ticks, &speed]);
    loop {
        let at = table.bind_mut().next();
        if at < 0 {
            return;
        }
        let row = usize::try_from(at >> 2).ok().and_then(|i| all.get(i));
        let Some(npc) = row.filter(|npc| npc.is_instance_valid()) else {
            continue;
        };
        let row = npc.to_variant();
        if at & BODY_TICK != 0 && npc::is_alive(npc) {
            let with = [row.clone(), step.clone(), ticks.clone(), speed.clone()];
            horde.call("_tick_body", &with);
        }
        if at & BODY_LOOK != 0 && npc.is_instance_valid() && npc::is_alive(npc) {
            let act = table.bind().rescue_act();
            #[cfg(all(
                feature = "zombie",
                feature = "figure",
                feature = "present",
                feature = "survivors",
                feature = "threat",
                feature = "brain",
                feature = "crowd",
                feature = "npc_director",
                feature = "npc_ai_think",
                feature = "volumes",
                feature = "motor"
            ))]
            rescue::apply(horde, npc, act);
            #[cfg(not(all(
                feature = "zombie",
                feature = "figure",
                feature = "present",
                feature = "survivors",
                feature = "threat",
                feature = "brain",
                feature = "crowd",
                feature = "npc_director",
                feature = "npc_ai_think",
                feature = "volumes",
                feature = "motor"
            )))]
            horde.call("_rescue_if_stuck", &[row, act.to_variant()]);
        }
    }
}

#[cfg(all(feature = "zombie", feature = "survivors", feature = "motor"))]
fn enrol(horde: &mut Obj, table: &mut Gd<crate::horde_bodies::GSSimHordeBodies>, all: &[Obj]) {
    use godot::classes::CharacterBody3D;
    static HORDE: Stock = Stock::new(
        "zz_horde_bodies.gd",
        &["_enrol_bodies", "_box_pace", "is_runner", "_body_pace"],
    );
    static BODY: Stock = Stock::new(
        "zz_zombie_body.gd",
        &[
            "tick",
            "advance",
            "climbing",
            "leap",
            "_walk_native",
            "_sweep",
        ],
    );
    static GAME: Stock = Stock::new("zz_game.gd", &["water_pace_at"]);
    if HORDE.own(horde) & 1 != 0 {
        if let Some(mut spawner) = obj(horde, "spawner") {
            let typed = spawner.call("all_npcs", &[]);
            horde.call("_enrol_bodies", &[typed]);
        }
        return;
    }
    let scripted = HORDE.own(horde) != 0 || obj(horde, "game").is_some_and(|g| GAME.own(&g) != 0);
    horde.set("bodies_scripted", &scripted.to_variant());
    let mut bodies = Array::<Option<Gd<CharacterBody3D>>>::new();
    let mut flags = PackedByteArray::new();
    let mut rolls = PackedFloat64Array::new();
    for npc in all {
        let body = obj(npc, "node")
            .filter(|b| BODY.extends(b))
            .and_then(|b| b.try_cast::<CharacterBody3D>().ok());
        let plain = !scripted && body.as_ref().is_some_and(|b| BODY.own(b) == 0);
        let special = obj(npc, "def").is_some_and(|d| {
            let kind = d.get("id").stringify();
            !kind.is_empty() && kind != "common"
        });
        flags.push(u8::from(plain) | u8::from(special) << 1);
        bodies.push(body.as_ref());
        let roll = obj(npc, "brain")
            .and_then(|b| b.get("runner_roll").try_to_relaxed::<f64>().ok())
            .unwrap_or(f64::NAN);
        rolls.push(roll);
    }
    let npcs = all.iter().map(ToGodot::to_variant).collect::<VarArray>();
    table
        .bind_mut()
        .enrol(npcs.upcast_any_array(), bodies, flags, rolls, 0.45);
}

/// Starts the bodies' tick of `[step, ticks, speed]`: the stuck watch, the pace boxes and the water, where they are on.
#[cfg(all(feature = "zombie", feature = "survivors", feature = "motor"))]
fn begin_bodies(
    horde: &mut Obj,
    table: &mut Gd<crate::horde_bodies::GSSimHordeBodies>,
    [step, ticks, speed]: [&Variant; 3],
) {
    let stuck = obj(horde, "stuck");
    let config = obj(horde, "config").filter(|config| flag(config, "stuck_rescue"));
    let watched = stuck.zip(config);
    let every = watched
        .as_ref()
        .map_or(-1.0, |(stuck, _)| num(stuck, "interval"));
    // A row whose rescue had nothing to measure is asked again after the interval, not on the next tick.
    table.bind_mut().begin(
        float(step),
        float(ticks) as i64,
        float(speed),
        num(horde, "_time"),
        every,
    );
    if let Some((mut stuck, config)) = watched {
        for (to, from) in [
            ("repath_after", "stuck_repath_seconds"),
            ("relocate_after", "stuck_relocate_seconds"),
            ("low_count", "stuck_low_count"),
            ("remove_after_relocations", "stuck_remove_after"),
        ] {
            stuck.set(to, &config.get(from));
        }
        let left = zz_asks::infected_left(horde);
        if let (Ok(stuck), Ok(survivors)) = (
            stuck.try_cast::<crate::zz_stuck::GSSimStuckRescue>(),
            horde.get("_survivors").try_to(),
        ) {
            table
                .bind_mut()
                .begin_rescue(stuck, survivors, left, "sleeper".into());
        }
    }
    let (sprint, mutant) = (
        num(horde, "box_sprint_speed"),
        num(horde, "box_mutant_speed"),
    );
    if sprint + mutant != 2.0 {
        table
            .bind_mut()
            .begin_boxes(sprint, mutant, zz_asks::runner_fraction(horde));
    }
    if !flag(horde, "bodies_scripted") {
        wade(horde, table);
    }
}

/// The water of this tick, on a map that has some; the lane loads the boxes of another map.
#[cfg(all(feature = "zombie", feature = "survivors", feature = "motor"))]
fn wade(horde: &Obj, table: &mut Gd<crate::horde_bodies::GSSimHordeBodies>) {
    let Some(game) = obj(horde, "game") else {
        return;
    };
    let (Some(map), Some(rules)) = (obj(&game, "map"), obj(&game, "water_rules")) else {
        return;
    };
    let held = map.get("water_boxes");
    let boxes = list(&map, "water_boxes");
    if boxes.is_empty() || num(&rules, "enabled") < 0.5 {
        return;
    }
    let Some(mut lane) = obj(&game, "survivors_lane") else {
        return;
    };
    let same = godot::global::is_same(&lane.get("_boxes"), &held);
    if !same || int(&lane, "_box_count") != boxes.len() as i64 {
        if let Ok(areas) = held.try_to::<Array<Aabb>>() {
            crate::zz_asks::body_rules::reload(&mut lane, areas);
        }
    }
    if let Ok(water) = lane.get("_water").try_to() {
        table.bind_mut().begin_water(
            water,
            num(&rules, "zombie_wade"),
            num(&rules, "zombie_deep"),
        );
    }
}

/// Tells the mover watch who lives and where they are, and applies what the cull decides. The watch says whose sample is
/// due; a mod's own watch is told of each.
fn cull(horde: &Obj, of: &mut Obj, delta: &Variant) {
    let (Some(mut watch), Some(mut cull), Some(mut ids)) =
        (obj(of, "watch"), obj(of, "cull"), obj(of, "_living_of"))
    else {
        return;
    };
    #[cfg(feature = "spawn")]
    if let (Ok(mut native), Ok(source), Some(spawner)) = (
        watch
            .get("_rows")
            .try_to::<Gd<crate::spawn_watch::GSSimSpawnWatch>>(),
        ids.clone()
            .try_cast::<crate::spawn_watch::GSSimSpawnWatch>(),
        obj(horde, "spawner"),
    ) {
        static WATCH_CALLS: Stock = Stock::new(
            "gs_spawn_watch.gd",
            &["set_players", "open", "gone", "judge"],
        );
        if WATCH.own(&watch) == 0 && WATCH_CALLS.own(&watch) == 0 {
            let here = places(horde).to_variant();
            watch.set("_players", &here);
            let living = source.bind().living(spawner);
            let due = native
                .bind_mut()
                .open_watch(watch.clone(), living.to(), float(delta));
            for &id in native.bind().gone().as_slice() {
                crate::spawn_watch::cull::forget(&mut cull, &id.to_variant());
            }
            if due.is_empty() {
                return;
            }
            let seen = rows(&watched(horde, &due.to_variant(), &here));
            let [at, goals, kinds] = seen.as_slice() else {
                return;
            };
            let kinds = kinds
                .to::<VarArray>()
                .iter_shared()
                .map(|v| v.to::<StringName>())
                .collect::<Array<StringName>>();
            let verdicts = native
                .bind_mut()
                .judge_watch(watch, at.to(), goals.to(), kinds);
            if !is_empty(&verdicts) {
                crate::spawn_watch::cull::run(&mut cull, verdicts);
            }
            return;
        }
    }
    let here = places(horde).to_variant();
    watch.call("set_players", std::slice::from_ref(&here));
    let living = ids.call("living", &[horde.get("spawner")]);
    let verdicts = if WATCH.own(&watch) != 0 {
        let seen = watched(horde, &living, &here);
        tell(&mut watch, &living, &rows(&seen));
        for id in packed(&of.get("_watched")) {
            if !living.call("has", &[id.to_variant()]).booleanize() {
                watch.call("forget", &[id.to_variant()]);
                cull.call("forget", &[id.to_variant()]);
            }
        }
        of.set("_watched", &living);
        watch.call("advance", std::slice::from_ref(delta))
    } else {
        let due = watch.call("open", &[living, delta.clone()]);
        for id in packed(&watch.call("gone", &[])) {
            cull.call("forget", &[id.to_variant()]);
        }
        let seen = rows(&watched(horde, &due, &here));
        let [at, goals, kinds] = seen.as_slice() else {
            return;
        };
        // The watch takes an array typed by the script.
        let typed = of.get("_kinds");
        typed.call("assign", std::slice::from_ref(kinds));
        watch.call("judge", &[at.clone(), goals.clone(), typed])
    };
    if is_empty(&verdicts) {
        return;
    }
    let decided = cull.call("process", &[verdicts]);
    cull.call("apply", &[decided]);
}

fn packed(ids: &Variant) -> Vec<i64> {
    ids.try_to::<PackedInt64Array>()
        .map(|ids| ids.to_vec())
        .unwrap_or_default()
}

/// A mod's own watch, told of every living zombie.
fn tell(watch: &mut Obj, living: &Variant, seen: &[Variant]) {
    let [at, goals, kinds] = seen else {
        return;
    };
    for (i, id) in packed(living).into_iter().enumerate() {
        let i = [(i as i64).to_variant()];
        let goal = float(&goals.call("get", &i)) == 1.0;
        let with = [
            id.to_variant(),
            at.call("get", &i),
            kinds.call("get", &i),
            goal.to_variant(),
        ];
        watch.call("report", &with);
    }
}

/// Lets a burst of the zombies waiting to spawn in.
fn release_pending(horde: &mut Obj) {
    let pending = horde.get("_pending");
    let now = num(horde, "_time");
    if is_empty(&pending) || now < num(horde, "_next_pending") {
        return;
    }
    let Some(config) = obj(horde, "config") else {
        return;
    };
    let next = now + num(&config, "mob_burst_seconds");
    horde.set("_next_pending", &next.to_variant());
    let mut pending = pending.to::<AnyArray>();
    let waiting = pending.len() as i64;
    for _ in 0..int(&config, "mob_burst").min(waiting) {
        let Some(row) = pending.pop_front() else {
            break;
        };
        let entry = rows(&row);
        release(horde, &entry);
    }
}

/// One waiting zombie: `[kind, at, target, flag, owner = "mob", maker = -1]`.
fn release(horde: &mut Obj, entry: &[Variant]) {
    let [kind, at, target, body_flag, rest @ ..] = entry else {
        return;
    };
    let (Some(mut spawner), Some(mut nav), Ok(mut rng)) = (
        obj(horde, "spawner"),
        obj(horde, "nav"),
        horde
            .get("_rng")
            .try_to::<Gd<godot::classes::RandomNumberGenerator>>(),
    ) else {
        return;
    };
    let owner = rest.first().cloned().unwrap_or_else(|| name("mob"));
    let maker = rest.get(1).map_or(-1, |maker| float(maker) as i64);
    let x = rng.randf_range(-2., 2.);
    let z = rng.randf_range(-2., 2.);
    let at = at.try_to::<Vector3>().unwrap_or_default() + Vector3::new(x, 0.0, z);
    static NAV: Stock = Stock::new("gs_npc_nav_data.gd", &["snap"]);
    let place = if !NAV.extends(&nav) || NAV.own(&nav) != 0 {
        nav.call("snap", vslice![at, 2.5]).to()
    } else {
        crate::gs_npc::spawning::nearest(&mut nav, at, 2.5).unwrap_or(at)
    };
    let made =
        crate::gs_npc::spawning::spawn(&mut spawner, kind.to(), place, owner.to(), Basis::IDENTITY);
    let wave = is_text(&owner, "wave");
    let Some(npc) = made else {
        if wave {
            let refused = int(horde, "refused_wave") + 1;
            horde.set("refused_wave", &refused.to_variant());
        }
        if maker >= 0 {
            horde.emit_signal("maker_child_gone", &[maker.to_variant()]);
        }
        return;
    };
    if maker >= 0 {
        dict(horde, "_maker_of").set(&npc.get("instance_id"), maker);
    }
    if let Some(mut body) = obj(&npc, "node") {
        let bit = float(body_flag) as i64;
        if crate::zz_own::says_again(&body, &["set_flag"]) {
            body.call("set_flag", vslice![bit, true]);
        } else {
            let flags_now = (int(&body, "flags") | bit).to_variant();
            body.set("flags", &flags_now);
        }
    }
    let scale = num(horde, "wave_health_scale");
    if wave && scale != 1.0 {
        #[cfg(all(
            feature = "zombie",
            feature = "figure",
            feature = "present",
            feature = "survivors",
            feature = "threat",
            feature = "brain",
            feature = "crowd",
            feature = "npc_director",
            feature = "npc_ai_think"
        ))]
        spawns::rescale(horde, &npc, scale);
        #[cfg(not(all(
            feature = "zombie",
            feature = "figure",
            feature = "present",
            feature = "survivors",
            feature = "threat",
            feature = "brain",
            feature = "crowd",
            feature = "npc_director",
            feature = "npc_ai_think"
        )))]
        if horde.has_method("_rescale_health") {
            horde.call("_rescale_health", vslice![npc, scale]);
        }
    }
    if let Some(mut brain) = obj(&npc, "brain").filter(|_| !is_text(target, "")) {
        #[cfg(all(
            feature = "zombie",
            feature = "figure",
            feature = "present",
            feature = "survivors",
            feature = "volumes"
        ))]
        if crate::zz::deaths::forced(&mut brain, &target.to()) {
            return;
        }
        brain.call("force_target", std::slice::from_ref(target));
    }
}

/// The director's tick and the rules' own mobs, specials, brute and panic; only the panic in a wave game.
fn pace(horde: &mut Obj, seconds: &[Variant]) {
    let Some(_rules) = obj(horde, "_horde_rules") else {
        return;
    };
    use crate::zz_rules_horde::GSSimZzHordeRules;
    if !flag(horde, "waves_mode") {
        #[cfg(all(
            feature = "zombie",
            feature = "figure",
            feature = "present",
            feature = "survivors",
            feature = "threat",
            feature = "brain"
        ))]
        if let Some(mut tables) = tables(horde) {
            tables.bind_mut().report_survivors(horde.clone());
        }
        if let (Some(director), Some(config)) = (obj(horde, "director"), obj(horde, "config")) {
            let up = zz_asks::dict(horde, "_survivors")
                .values_array()
                .iter_shared()
                .filter(|v| {
                    crate::any_dict::element(v)
                        .get("alive")
                        .is_some_and(|alive| alive.booleanize())
                })
                .count() as i64;
            let cap = zz_asks::commons_cap(&config, up.max(1)).to_variant();
            if let Some(mut limits) = obj(&director, "rules") {
                limits.set("absolute_cap", &cap);
            }
            crate::director_tick::tick(&director, float(&seconds[0]));
        }
        GSSimZzHordeRules::mobs(horde.clone());
        GSSimZzHordeRules::specials(horde.clone());
        GSSimZzHordeRules::brute(horde.clone());
    }
    GSSimZzHordeRules::panic(horde.clone());
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzHordeTick {}

#[godot_api]
impl GSSimZzHordeTick {
    /// `ZzHorde.tick`: one tick of `delta` seconds, or `ticks` of them at once. After the survivors moved and shot,
    /// before anything reads where a zombie is.
    #[func]
    fn horde(mut horde: Obj, delta: f64, ticks: i64) {
        crate::calls::hit("GSSimZzHordeTick.horde");
        tick(&mut horde, delta, ticks);
    }

    #[func]
    fn pick_crowd(mut horde: Obj) {
        crate::calls::hit("GSSimZzHordeTick.pick_crowd");
        stock_crowd(&mut horde);
    }

    /// The crowd's grid alone, for a tool.
    #[func]
    fn grid(mut horde: Obj) {
        crate::calls::hit("GSSimZzHordeTick.grid");
        grid(&mut horde);
    }

    /// What the brains think over alone, for a tool.
    #[func]
    fn feed(mut horde: Obj) {
        crate::calls::hit("GSSimZzHordeTick.feed");
        feed(&mut horde);
    }

    /// The alerts that fell due alone, for a tool.
    #[func]
    fn land_alerts(mut horde: Obj) {
        crate::calls::hit("GSSimZzHordeTick.land_alerts");
        land_alerts(&mut horde);
    }

    /// The lures that ran out alone, for a tool.
    #[func]
    fn lures(mut horde: Obj) {
        crate::calls::hit("GSSimZzHordeTick.lures");
        lures(&mut horde);
    }

    /// The bodies alone, for a tool.
    #[func]
    fn bodies(mut horde: Obj, step: f64, ticks: i64) {
        crate::calls::hit("GSSimZzHordeTick.bodies");
        #[cfg(all(feature = "zombie", feature = "survivors", feature = "motor"))]
        bodies(&mut horde, step, ticks);
    }

    /// The burst waiting to spawn alone, for a tool.
    #[func]
    fn release_pending(mut horde: Obj) {
        crate::calls::hit("GSSimZzHordeTick.release_pending");
        release_pending(&mut horde);
    }
}

fn watched(horde: &Obj, ids: &Variant, here: &Variant) -> Variant {
    #[cfg(all(
        feature = "zombie",
        feature = "figure",
        feature = "present",
        feature = "survivors",
        feature = "threat",
        feature = "brain"
    ))]
    if let (Some(tables), Ok(ids), Ok(here)) = (tables(horde), ids.try_to(), here.try_to()) {
        return tables.bind().watched(horde.clone(), ids, here).to_variant();
    }
    Variant::nil()
}
