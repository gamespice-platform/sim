//! `GSSimZzHordeTick`: Zombie Zone's horde tick, whole in one call. The order is `zz_horde.gd`'s; the state stays the
//! script's fields, and a script method runs only where something fell due or a mod has a say.

use godot::builtin::AnyArray;
use godot::prelude::*;

use crate::game_frame::{float, num, obj};
use crate::gs_npc::ticks;
use crate::stock::Stock;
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

fn alive(npc: &mut Obj) -> bool {
    npc.call("is_alive", &[]).booleanize()
}

/// Calls `method` on the horde's own tables.
fn asked(horde: &Obj, method: &str, with: &[Variant]) -> Variant {
    obj(horde, "tables").map_or_else(Variant::nil, |mut tables| tables.call(method, with))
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
        horde.call("_poll_nav", &[]);
    }
    laps.lap("poll_nav");
    if flag(horde, "_map_nav_pending") {
        return;
    }
    let delta = step * ticks as f64;
    let seconds = [delta.to_variant()];
    let now = num(horde, "_time") + delta;
    horde.set("_time", &now.to_variant());
    plan(horde, &seconds[0], &mut laps);
    horde.call("_rebuild_candidates", &[]);
    keep_reaching(horde, now);
    grid(horde);
    feed(horde);
    if let Ok(list) = horde.get("_candidates").try_to::<AnyArray>() {
        ticks::set_list(&spawner, &list);
    }
    land_alerts(horde);
    lures(horde);
    let bile = horde.get("_bile");
    if !is_empty(&bile) {
        asked(horde, "expire_bile", &[bile, now.to_variant()]);
    }
    if let Some(mut monsters) = obj(horde, "monster_host") {
        monsters.call("tick", &[]);
    }
    ticks::tick(&spawner, delta);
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
fn plan(horde: &mut Obj, delta: &Variant, laps: &mut Laps) {
    if flag(horde, "_plan_due") {
        horde.set("_plan_due", &false.to_variant());
        horde.call("_plan_notes", &[]);
        laps.lap("plan_notes");
    }
    let Some(mut notes) = obj(horde, "notes") else {
        return;
    };
    // A worker's plan lands; a graph changed meanwhile plans again.
    if notes.call("tick", &[]).booleanize() || float(&notes.call("land_plan", &[])) < 0.0 {
        horde.set("_plan_due", &true.to_variant());
    }
    laps.lap("notes_tick");
    notes.call("update", &[delta.clone(), horde.to_variant()]);
}

/// The director spawns only where a zombie can walk to a survivor; the ground as a whole when none reaches anybody.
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
        let here = asked(horde, "alive_places", &[horde.get("_survivors")]);
        let nodes = data.call("nearest_points", &[here, 3.0.to_variant()]);
        if !is_empty(&nodes) {
            let reaches = nav.call("reaching", &[horde.get("_spawn_ground_nodes"), nodes]);
            kept = asked(horde, "reached", &[ground.clone(), reaches]);
        }
    }
    if let Some(mut director) = obj(horde, "director") {
        let none = kept.is_nil() || is_empty(&kept);
        director.set("spawn_points", if none { &ground } else { &kept });
    }
}

/// The crowd's grid; the script makes the tables it misses.
fn grid(horde: &mut Obj) {
    let threat = obj(horde, "threat_native").is_some();
    if obj(horde, "brains_native").is_none() || threat != flag(horde, "crowd_native") {
        horde.call("_pick_crowd", &[]);
    }
    let floor = horde
        .get("_doc")
        .call("get", &[name("kill_y"), KILL_Y.to_variant()]);
    let with = [horde.to_variant(), float(&floor).to_variant()];
    asked(horde, "read_crowd", &with);
}

/// What the brains think over: the survivors, the chase rules, the ladders, and the barricades when their reach changed.
fn feed(horde: &mut Obj) {
    let (Some(mut brains), Some(config)) = (obj(horde, "brains_native"), obj(horde, "config"))
    else {
        return;
    };
    let stacks = float(&horde.call("hard_stacks", &[])).max(0.0);
    let runners = float(&horde.call("runner_fraction", &[]));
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
    brains.call("feed_survivors", &[horde.get("_survivors")]);
    brains.call(
        "set_rules",
        &[
            walk.to_variant(),
            run.to_variant(),
            (runners > 0.0).to_variant(),
            runners.to_variant(),
            down_attack.to_variant(),
        ],
    );
    let speed = float(&horde.call("ladder_speed", &[]));
    let ladders = [horde.call("ladders", &[]), speed.to_variant()];
    brains.call("set_ladders", &ladders);
    if num(horde, "_barricades_reach") != num(&config, "bash_reach") {
        horde.call("_push_barricades", &[]);
    }
}

fn land_alerts(horde: &mut Obj) {
    let alerts = horde.get("_alerts");
    if is_empty(&alerts) {
        return;
    }
    let split = rows(&asked(horde, "split_alerts", &[alerts, horde.get("_time")]));
    let ([left, due], Some(mut spawner)) = (split.as_slice(), obj(horde, "spawner")) else {
        return;
    };
    horde.set("_alerts", left);
    for alert in rows(due) {
        let alert = rows(&alert);
        let [id, _, at, who, ..] = alert.as_slice() else {
            continue;
        };
        let id = float(id) as i64;
        let Some(mut npc) = as_obj(&spawner.call("get_npc", &[id.to_variant()])) else {
            continue;
        };
        if !alive(&mut npc) {
            continue;
        }
        if let Some(mut brain) = obj(&npc, "brain").filter(|b| b.has_method("wake")) {
            brain.call("wake", &[at.clone(), who.clone(), 0.0.to_variant()]);
        }
    }
}

/// Lets go the crowd of a lure that ran out.
fn lures(horde: &mut Obj) {
    let lures = horde.get("_lures");
    if is_empty(&lures) {
        return;
    }
    let split = rows(&asked(horde, "split_lures", &[lures, horde.get("_time")]));
    let ([left, over], Some(mut spawner)) = (split.as_slice(), obj(horde, "spawner")) else {
        return;
    };
    horde.set("_lures", left);
    for lure in rows(over) {
        let radius = float(&lure.call("get", &[name("radius")])) + LURE_SLACK;
        let near = [lure.call("get", &[name("at")]), radius.to_variant()];
        for npc in rows(&spawner.call("npcs_near", &near)) {
            let brain = as_obj(&npc).and_then(|npc| obj(&npc, "brain"));
            if let Some(mut brain) = brain.filter(|b| b.has_method("lure_to")) {
                brain.call("lure_to", &[Vector3::splat(f32::INFINITY).to_variant()]);
            }
        }
    }
}

/// Every body its pace and its tick; the script sees a body a mod has a say in and one that is stuck.
fn bodies(horde: &mut Obj, step: f64, ticks: i64) {
    let (Some(mut spawner), Some(mut table)) = (obj(horde, "spawner"), obj(horde, "bodies_native"))
    else {
        return;
    };
    let speed = (num(horde, "zombie_speed_scale") * num(horde, "wave_speed_scale")).to_variant();
    let all = spawner.call("all_npcs", &[]);
    let (step, ticks) = (step.to_variant(), ticks.to_variant());
    let with = [all.clone(), step.clone(), ticks.clone(), speed.clone()];
    horde.call("_begin_bodies", &with);
    loop {
        let at = float(&table.call("next", &[])) as i64;
        if at < 0 {
            return;
        }
        let row = all.call("get", &[(at >> 2).to_variant()]);
        let Some(mut npc) = as_obj(&row) else {
            continue;
        };
        if at & BODY_TICK != 0 && alive(&mut npc) {
            let with = [row.clone(), step.clone(), ticks.clone(), speed.clone()];
            horde.call("_tick_body", &with);
        }
        if at & BODY_LOOK != 0 && npc.is_instance_valid() && alive(&mut npc) {
            horde.call("_rescue_if_stuck", &[row, table.call("rescue_act", &[])]);
        }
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
    let here = asked(horde, "alive_places", &[horde.get("_survivors")]);
    watch.call("set_players", std::slice::from_ref(&here));
    let living = ids.call("living", &[horde.get("spawner")]);
    let verdicts = if WATCH.own(&watch) != 0 {
        let seen = asked(
            horde,
            "watched",
            &[horde.to_variant(), living.clone(), here],
        );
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
        let seen = rows(&asked(horde, "watched", &[horde.to_variant(), due, here]));
        let [at, goals, kinds] = seen.as_slice() else {
            return;
        };
        // The watch takes an array typed by the script.
        let typed = of.get("_kinds");
        typed.call("assign", std::slice::from_ref(kinds));
        watch.call("judge", &[at.clone(), goals.clone(), typed])
    };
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
    let waiting = float(&pending.call("size", &[])) as i64;
    for _ in 0..int(&config, "mob_burst").min(waiting) {
        let entry = rows(&pending.call("pop_front", &[]));
        release(horde, &entry);
    }
}

/// One waiting zombie: `[kind, at, target, flag, owner = "mob", maker = -1]`.
fn release(horde: &mut Obj, entry: &[Variant]) {
    let [kind, at, target, body_flag, rest @ ..] = entry else {
        return;
    };
    let (Some(mut spawner), Some(mut nav), Some(mut rng)) =
        (obj(horde, "spawner"), obj(horde, "nav"), obj(horde, "_rng"))
    else {
        return;
    };
    let owner = rest.first().cloned().unwrap_or_else(|| name("mob"));
    let maker = rest.get(1).map_or(-1, |maker| float(maker) as i64);
    let mut aside = || {
        let drawn = rng.call("randf_range", &[(-2.0).to_variant(), 2.0.to_variant()]);
        float(&drawn) as f32
    };
    let (x, z) = (aside(), aside());
    let at = at.try_to::<Vector3>().unwrap_or_default() + Vector3::new(x, 0.0, z);
    let spot = nav.call("snap", &[at.to_variant(), 2.5.to_variant()]);
    let made = spawner.call("spawn", &[kind.clone(), spot, owner.clone()]);
    let wave = is_text(&owner, "wave");
    let Some(npc) = as_obj(&made) else {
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
        let with = [npc.get("instance_id"), maker.to_variant()];
        horde.get("_maker_of").call("set", &with);
    }
    if let Some(mut body) = obj(&npc, "node") {
        let bit = float(body_flag) as i64;
        body.call("set_flag", &[bit.to_variant(), true.to_variant()]);
    }
    let scale = num(horde, "wave_health_scale");
    if wave && scale != 1.0 {
        horde.call("_rescale_health", &[made, scale.to_variant()]);
    }
    if let Some(mut brain) = obj(&npc, "brain").filter(|_| !is_text(target, "")) {
        brain.call("force_target", std::slice::from_ref(target));
    }
}

/// The director's tick and the rules' own mobs, specials, brute and panic; only the panic in a wave game.
fn pace(horde: &mut Obj, seconds: &[Variant]) {
    let Some(mut rules) = obj(horde, "_horde_rules") else {
        return;
    };
    let me = [horde.to_variant()];
    if !flag(horde, "waves_mode") {
        asked(horde, "report_survivors", &me);
        if let (Some(director), Some(mut config)) = (obj(horde, "director"), obj(horde, "config")) {
            let up = float(&asked(horde, "alive_count", &[horde.get("_survivors")])) as i64;
            let cap = config.call("commons_cap", &[up.max(1).to_variant()]);
            if let Some(mut limits) = obj(&director, "rules") {
                limits.set("absolute_cap", &cap);
            }
            crate::director_tick::tick(&director, float(&seconds[0]));
        }
        for due in ["mobs", "specials", "brute"] {
            rules.call(due, &me);
        }
    }
    rules.call("panic", &me);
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
        bodies(&mut horde, step, ticks);
    }

    /// The burst waiting to spawn alone, for a tool.
    #[func]
    fn release_pending(mut horde: Obj) {
        crate::calls::hit("GSSimZzHordeTick.release_pending");
        release_pending(&mut horde);
    }
}
