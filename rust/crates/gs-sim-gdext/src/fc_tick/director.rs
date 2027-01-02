//! Fatal Contact's normal spawn director. The match selector supplies a fallback;
//! this director owns the per-player stream, occupancy, recent picks and protection.
use super::{global, who};
use crate::game_frame::{num, obj};
use crate::net_glue::{flag, whole};
use crate::spawn::GSSimSpawnPick;
use crate::spawn_sight::GSSimSpawnSight;
use crate::stock::Stock;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::RandomNumberGenerator;
use godot::prelude::*;

type Obj = Gd<Object>;
type Rng = Gd<RandomNumberGenerator>;
static STACK: Stock = Stock::new(
    "fc_player_stack.gd",
    &["choose_spawn", "_ensure_sites_current"],
);
static CALLS: Stock = Stock::new(
    "fc_player_stack_calls.gd",
    &[
        "_enemy_positions",
        "_friend_positions",
        "_push_spawn_occupancy",
        "_native_sight",
        "_draw_clear",
        "_site_seen_by_any",
        "_can_see_site",
    ],
);
static DIRECTOR: Stock = Stock::new(
    "gs_spawn_director.gd",
    &[
        "choose",
        "choose_from",
        "_screen",
        "_veto_reason",
        "_commit_choice",
        "_pick",
        "_rng",
        "_remember_pick",
    ],
);
static FC: Stock = Stock::new(
    "fc_spawn_director.gd",
    &["_context", "_pick_by_strategy", "_rested"],
);
static SITE: Stock = Stock::new("gs_spawn_site.gd", &["admits", "sample", "is_area"]);

fn stock(rule: &Stock, of: &Obj) -> bool {
    rule.extends(of) && rule.own(of) == 0
}

fn inherited(stack: &mut Obj, id: i64) -> Option<Transform3D> {
    let result = stack
        .call("choose_spawn", vslice![id])
        .try_to::<Obj>()
        .ok()?;
    if !flag(&result, "ok") {
        return None;
    }
    obj(&result, "value").map(|choice| choice.get("transform").to())
}

fn membership(roster: &Obj, field: &str, key: &GString) -> StringName {
    roster
        .get(field)
        .to::<VarDictionary>()
        .get(key)
        .map_or_else(StringName::default, |v| v.to())
}

fn roster(
    game: &Obj,
    teams: &Obj,
    team: &StringName,
    id: i64,
) -> (PackedVector3Array, PackedVector3Array) {
    let sided =
        *team != StringName::default() && obj(game, "mode").is_some_and(|m| who::team_mode(&m));
    let mut foes = PackedVector3Array::new();
    let mut friends = PackedVector3Array::new();
    for (_, p) in game.get("_players").to::<AnyDictionary>().iter_shared() {
        let Ok(p) = p.try_to::<Obj>() else {
            continue;
        };
        let other = whole(&p, "player_id");
        if other == id || !obj(&p, "health").is_some_and(|h| flag(&h, "alive")) {
            continue;
        }
        let Some(state) = obj(&p, "controller").and_then(|c| obj(&c, "state")) else {
            continue;
        };
        let pos = state.get("position").to::<Vector3>();
        if sided && membership(teams, "_team_of", &GString::from(&other.to_string())) == *team {
            friends.push(pos);
        } else {
            foes.push(pos);
        }
    }
    (foes, friends)
}

fn admits(site: &Obj, team: &StringName, class: &StringName) -> bool {
    let side = site.get("team").to::<StringName>();
    let classes = site.get("classes").to::<Array<StringName>>();
    flag(site, "enabled")
        && (side == StringName::default() || *team == StringName::default() || side == *team)
        && (classes.is_empty() || *class == StringName::default() || classes.contains(class))
}

fn screen(
    sites: &[Obj],
    team: &StringName,
    class: &StringName,
    strict: bool,
    kind: bool,
) -> (Vec<Obj>, GString) {
    let mut allowed = Vec::new();
    let mut why = GString::new();
    for site in sites {
        if !admits(site, team, class) {
            if why.is_empty() {
                why = GString::from("no site admits the requested team");
            }
        } else if strict
            && whole(site, "occupants") > 0
            && site.get("extents").to::<Vector3>() == Vector3::ZERO
        {
            why = GString::from("something is standing on it");
        } else if kind
            && site
                .get("meta")
                .to::<VarDictionary>()
                .get("pd_kind")
                .is_some_and(|v| v.stringify() == "flag")
        {
            why = GString::from("it is for the other kind of spawn");
        } else {
            allowed.push(site.clone());
        }
    }
    (allowed, why)
}

fn generator(rules: &Obj, key: &GString, tick: i64) -> Rng {
    use crate::random::{GAMMA, child, mix};
    let mut stream = child(whole(rules, "seed_value") as u64 ^ GAMMA, "spawn");
    if flag(rules, "per_key_stream") && !key.is_empty() {
        stream = child(stream, &key.to_string());
    }
    let mut rng = RandomNumberGenerator::new_gd();
    rng.set_seed(mix(stream ^ mix((tick as u64).wrapping_add(GAMMA))));
    rng
}

fn nearest(at: Vector3, points: &PackedVector3Array) -> f64 {
    points
        .as_slice()
        .iter()
        .map(|p| at.distance_to(*p) as f64)
        .fold(f64::INFINITY, f64::min)
}

fn bind_sight(stack: &Obj, game: &Obj, tick: i64) -> Option<Gd<GSSimSpawnSight>> {
    static FLAT: Stock = Stock::new("gs_trace_flat.gd", &["is_native", "prepare"]);
    static GLASS: Stock = Stock::new("fc_glass_trace.gd", &["spawn_sight", "_pushes"]);
    static PANE: Stock = Stock::new("gs_map_glass_sight.gd", &[]);
    let mut trace = obj(game, "combat").and_then(|c| obj(&c, "trace"))?;
    let eye = who::eye_height();
    if stock(&FLAT, &trace) {
        let bvh = crate::flat_trace::prepare(&mut trace)?;
        let mut sight = recorder(stack, "_flat_sight");
        sight
            .bind_mut()
            .begin_flat(tick, bvh, num(&trace, "floor_y"), eye);
        return Some(sight);
    }
    if !stock(&GLASS, &trace) || flag(&trace, "_sight_missing") {
        return None;
    }
    let glass = obj(&trace, "glass");
    if glass.as_ref().is_some_and(|g| !PANE.extends(g)) {
        return None;
    }
    let space = obj(&trace, "_world")?
        .get("direct_space_state")
        .try_to()
        .ok()?;
    let mut sight = recorder(&trace, "_sight");
    let observer = trace.get("ray_observer").to::<Callable>();
    let watched = observer.is_valid()
        && (observer != trace.get("drops_observer").to::<Callable>()
            || obj(&trace, "drops")
                .is_some_and(|mut d| crate::weapon_ticks::drops::count(&mut d) > 0));
    let mut rays = sight.bind_mut();
    rays.begin(
        tick,
        space,
        whole(&trace, "collision_mask") as u32,
        trace.get("exclude_rids").to(),
        eye,
        watched,
    );
    if let Some(glass) = glass {
        rays.cell(
            whole(&glass, "glass_mask") as u32,
            whole(&glass, "world_mask") as u32,
            glass.get("centre").to(),
            num(&glass, "radius"),
            flag(&glass, "block_shots"),
        );
    }
    drop(rays);
    Some(sight)
}

fn recorder(of: &Obj, field: &str) -> Gd<GSSimSpawnSight> {
    if let Ok(sight) = of.get(field).try_to() {
        return sight;
    }
    let sight = GSSimSpawnSight::new_gd();
    of.clone().set(field, &sight.to_variant());
    sight
}

struct Sight {
    native: Option<Gd<GSSimSpawnSight>>,
    trace: Option<Obj>,
    stack: Obj,
}

impl Sight {
    fn new(stack: &Obj, game: &Obj, tick: i64) -> Self {
        let native = bind_sight(stack, game, tick);
        let trace = obj(game, "combat").and_then(|c| obj(&c, "trace"));
        Self {
            native,
            trace,
            stack: stack.clone(),
        }
    }
    fn tell(&mut self) {
        let (Some(sight), Some(trace)) = (self.native.as_mut(), self.trace.as_ref()) else {
            return;
        };
        static GLASS: Stock = Stock::new("fc_glass_trace.gd", &["tell_sight_rays"]);
        if !GLASS.extends(trace) {
            return;
        }
        if GLASS.own(trace) != 0 {
            trace.clone().call("tell_sight_rays", &[]);
            return;
        }
        let observer = trace.get("ray_observer").to::<Callable>();
        if observer.is_valid() {
            sight.bind_mut().tell_sight_rays(
                observer,
                trace.get("drops_observer").to(),
                obj(trace, "drops"),
            );
        }
    }

    fn visible(&mut self, at: Vector3, enemies: &PackedVector3Array) -> bool {
        if enemies.is_empty() {
            return false;
        }
        if let Some(sight) = self.native.as_mut() {
            let seen = enemies
                .as_slice()
                .iter()
                .any(|p| sight.bind_mut().sees(*p, at));
            self.tell();
            return seen;
        }
        enemies.as_slice().iter().any(|p| {
            self.stack
                .call("_can_see_site", vslice![*p, at])
                .booleanize()
        })
    }
}

#[allow(clippy::too_many_arguments)] // Takes the values its script callers hold.
fn scatter(
    pool: &[Obj],
    rules: &Obj,
    recent: &Array<Vector3>,
    enemies: &PackedVector3Array,
    friends: &PackedVector3Array,
    tick: i64,
    rate: i64,
    rng: &mut Rng,
    sight: &mut Sight,
) -> Option<(Obj, bool)> {
    let gap = num(rules, "scatter_min_gap");
    let mut clear: Vec<&Obj> = pool.iter().collect();
    if !friends.is_empty() && gap > 0.1 {
        let sites: Vec<_> = pool
            .iter()
            .map(|p| {
                let v = p.get("position").to::<Vector3>();
                [v.x, v.y, v.z]
            })
            .collect();
        let own: Vec<_> = pool.iter().map(|p| num(p, "weight")).collect();
        let mates: Vec<_> = friends.as_slice().iter().map(|v| [v.x, v.y, v.z]).collect();
        let kept = gs_sim_spawn::clear_of(&sites, &own, &mates, gap);
        if !kept.is_empty() {
            clear = kept.into_iter().map(|i| &pool[i]).collect();
        }
    }
    let mut positions = PackedVector3Array::new();
    let mut weights = PackedFloat64Array::new();
    let mut used = PackedInt64Array::new();
    for p in &clear {
        positions.push(p.get("position").to::<Vector3>());
        weights.push(num(p, "weight"));
        used.push(whole(p, "last_used_tick"));
    }
    let settings = PackedFloat64Array::from([
        gap,
        num(rules, "scatter_radius"),
        num(rules, "scatter_enemy_radius"),
        num(rules, "scatter_rest_sec"),
        num(rules, "scatter_rest_floor"),
    ]);
    let mut field = GSSimSpawnPick {}.scatter_field(
        positions.clone(),
        weights,
        used,
        recent.iter_shared().collect(),
        enemies.clone(),
        settings,
        tick,
        rate,
    );
    let total = field[clear.len()];
    if total <= 0.0 {
        return None;
    }
    field.resize(clear.len());
    let mut relief = num(rules, "scatter_seen_factor");
    if num(rules, "protection_sec") > 0.0 {
        relief += (1.0 - relief) * num(rules, "scatter_protection_relief");
    }
    if enemies.is_empty() || f64::from(rng.randf()) < relief {
        let index =
            gs_sim_spawn::draw_site(field.as_slice(), f64::from(rng.randf()) * total) as usize;
        return clear.get(index).map(|p| ((*p).clone(), false));
    }
    let budget = whole(rules, "scatter_draws");
    if let Some(native) = sight.native.as_mut() {
        let result = native.bind_mut().draw_clear(
            field,
            total,
            positions,
            enemies.clone(),
            budget,
            rng.clone(),
        );
        sight.tell();
        return clear
            .get(result[0] as i64 as usize)
            .map(|p| ((*p).clone(), result[2] != 0.0));
    }
    let result = gs_sim_spawn::draw_clear(
        field.as_mut_slice(),
        total,
        budget,
        || f64::from(rng.randf()),
        |i| sight.visible(positions[i], enemies),
        |i| nearest(positions[i], enemies),
    );
    result.site.map(|i| ((*clear[i]).clone(), result.all_seen))
}

#[allow(clippy::too_many_arguments)] // Takes the values its script callers hold.
fn pick(
    pool: &[Obj],
    rules: &Obj,
    director: &mut Obj,
    enemies: &PackedVector3Array,
    friends: &PackedVector3Array,
    tick: i64,
    rng: &mut Rng,
    sight: &mut Sight,
) -> Option<Obj> {
    let mode = whole(rules, "mode");
    if pool.is_empty() {
        return None;
    }
    match mode {
        0 => return Some(pool[rng.randi_range(0, pool.len() as i32 - 1) as usize].clone()),
        3 => {
            let next = whole(director, "_round_robin");
            director.set("_round_robin", &(next + 1).to_variant());
            return Some(pool[next as usize % pool.len()].clone());
        }
        5 => return Some(pool[0].clone()),
        _ => {}
    }
    let mut best: Option<Obj> = None;
    let mut score = f64::NEG_INFINITY;
    for site in pool {
        let at = site.get("position").to::<Vector3>();
        let enemy = nearest(at, enemies);
        let friend = nearest(at, friends);
        let priority = whole(site, "priority");
        let value = match mode {
            2 => enemy,
            4 => {
                if friend.is_finite() {
                    -friend
                } else {
                    0.0
                }
            }
            _ => {
                let mut value = priority as f64 * num(rules, "priority_weight");
                if enemy.is_finite() {
                    value += enemy * num(rules, "enemy_distance_weight");
                }
                if friend.is_finite() {
                    value += friend * num(rules, "friend_distance_weight");
                }
                let mut cooldown = whole(site, "cooldown_ticks");
                if cooldown < 0 {
                    cooldown = whole(rules, "cooldown_ticks");
                }
                if cooldown > 0 && tick - whole(site, "last_used_tick") < cooldown {
                    value -= num(rules, "cooldown_penalty");
                }
                value -= num(rules, "occupancy_penalty") * num(site, "occupants");
                if sight.visible(at, enemies) {
                    value -= num(rules, "visible_penalty");
                }
                value
            }
        };
        if best.is_none() || value > score {
            best = Some(site.clone());
            score = value;
        } else if (value == score || (value - score).abs() < (value.abs() * 0.00001).max(0.00001))
            && best.as_ref().is_some_and(|b| {
                let prev = whole(b, "priority");
                priority > prev
                    || priority == prev
                        && site.get("id").stringify().to_string()
                            < b.get("id").stringify().to_string()
            })
        {
            best = Some(site.clone());
        }
    }
    best
}

fn sample(site: &Obj, rng: &mut Rng) -> Transform3D {
    let mut at = site.get("position").to::<Vector3>();
    let ext = site.get("extents").to::<Vector3>();
    if ext != Vector3::ZERO {
        at += Vector3::new(
            rng.randf_range(-ext.x, ext.x),
            rng.randf_range(-ext.y, ext.y),
            rng.randf_range(-ext.z, ext.z),
        );
    }
    Transform3D::new(
        Basis::from_axis_angle(Vector3::UP, num(site, "yaw") as f32),
        at,
    )
}

fn grant(
    director: &mut Obj,
    rules: &Obj,
    key: &GString,
    tick: i64,
    site: &Obj,
    at: Vector3,
) -> i64 {
    let mut ledger = match obj(director, "protection") {
        Some(p) => p,
        None => {
            let Some(mut class) = global("GSSpawnProtection") else {
                return 0;
            };
            let Ok(p) = class.call("new", vslice![*rules]).try_to::<Obj>() else {
                return 0;
            };
            director.set("protection", &p.to_variant());
            p
        }
    };
    let rate = whole(director, "tick_rate");
    let id = site.get("id");
    static LEDGER: Stock = Stock::new("gs_spawn_protection.gd", &["grant"]);
    if !stock(&LEDGER, &ledger) {
        return ledger.call("grant", vslice![*key, tick, rate, id, at]).to();
    }
    let ticks = (num(rules, "protection_sec") * rate.max(1) as f64).round() as i64;
    let mut waiting = ledger.get("_until").to::<VarDictionary>();
    let mut origin = ledger.get("_origin").to::<VarDictionary>();
    let mut anchors = ledger.get("_anchor").to::<VarDictionary>();
    if ticks <= 0 {
        waiting.remove(key);
        origin.remove(key);
        anchors.remove(key);
        return tick;
    }
    let until = tick + ticks;
    let first = if waiting.is_empty() {
        until
    } else {
        whole(&ledger, "_first_end").min(until)
    };
    ledger.set("_first_end", &first.to_variant());
    waiting.set(key, until);
    origin.set(key, &id);
    anchors.set(key, at);
    ledger.emit_signal("granted", vslice![*key, until]);
    until
}

#[allow(clippy::too_many_arguments)] // Takes the values its script callers hold.
fn commit(
    director: &mut Obj,
    rules: &Obj,
    key: &GString,
    tick: i64,
    mut site: Obj,
    at: Transform3D,
    counts: (usize, usize),
    reason: Option<GString>,
) -> Option<Transform3D> {
    let mut choice = global("GSSpawnChoice")?
        .call("new", &[])
        .try_to::<Obj>()
        .ok()?;
    choice.set("site", &site.to_variant());
    choice.set("transform", &at.to_variant());
    choice.set("tick", &tick.to_variant());
    choice.set("fell_back", &reason.is_some().to_variant());
    choice.set("reason", &reason.clone().unwrap_or_default().to_variant());
    choice.set("considered", &(counts.0 as i64).to_variant());
    choice.set("allowed", &(counts.1 as i64).to_variant());
    site.set("last_used_tick", &tick.to_variant());
    director.set("_last_choice", &choice.to_variant());
    let max = whole(rules, "scatter_recent");
    if max > 0 {
        let mut recent = director.get("_recent").to::<Array<Vector3>>();
        recent.push(at.origin);
        while recent.len() > max as usize {
            recent.remove(0);
        }
    }
    if let Some(why) = reason {
        director.emit_signal("fell_back", vslice![*key, why, tick]);
    }
    if num(rules, "protection_sec") > 0.0 {
        let until = grant(director, rules, key, tick, &site, at.origin);
        choice.set("protected_until", &until.to_variant());
    }
    director.emit_signal("chosen", vslice![*key, choice]);
    Some(at)
}

pub(super) fn choose(stack: &mut Obj, id: i64) -> Option<Transform3D> {
    let mut game = obj(stack, "game")?;
    let mut director = obj(stack, "spawns")?;
    let rules = obj(&director, "rules")?;
    let teams = obj(stack, "teams")?;
    let classes = obj(stack, "classes")?;
    let strategy = rules.get("strategy").stringify().to_string();
    static TEAM: Stock = Stock::new("gs_team_roster.gd", &["team_of"]);
    static CLASS: Stock = Stock::new("gs_player_class_manager.gd", &["class_of"]);
    static RULES: Stock = Stock::new("gs_spawn_rules.gd", &["strategies", "protection_ticks"]);
    if !stock(&STACK, stack)
        || !stock(&CALLS, stack)
        || !stock(&DIRECTOR, &director)
        || !stock(&FC, &director)
        || !stock(&TEAM, &teams)
        || !stock(&CLASS, &classes)
        || !stock(&RULES, &rules)
        || !matches!(strategy.as_str(), "map" | "scatter,map" | "scatter" | "")
        || flag(&director, "_in_batch")
    {
        return inherited(stack, id);
    }
    let mut kind = false;
    for condition in director.get("conditions").to::<AnyArray>().iter_shared() {
        let Ok(c) = condition.try_to::<Obj>() else {
            continue;
        };
        if !flag(&c, "enabled") {
            continue;
        }
        if c.get("id").stringify() != "kind_is"
            || !c
                .get_script()
                .is_some_and(|s| s.get_path().to_string().contains("gs_spawn_conditions.gd"))
        {
            return inherited(stack, id);
        }
        kind = true;
    }
    for (field, name) in [
        ("enemies_fn", "_enemy_positions"),
        ("friends_fn", "_friend_positions"),
        ("can_see_fn", "_can_see_site"),
        ("seen_any_fn", "_site_seen_by_any"),
        ("draw_clear_fn", "_draw_clear"),
    ] {
        let hook = director.get(field).to::<Callable>();
        if hook.object().as_ref() != Some(&*stack)
            || hook.method_name() != Some(StringName::from(name))
        {
            return inherited(stack, id);
        }
    }
    if stack.get("_sites_from") != game.get("map") || !flag(stack, "_pruned") {
        stack.call("_ensure_sites_current", &[]);
    }
    let sites = director.get("_sites").to::<AnyArray>();
    let all: Vec<Obj> = sites
        .iter_shared()
        .filter_map(|v| v.try_to().ok())
        .collect();
    if all.is_empty() {
        return None;
    }
    if all.iter().any(|s| !stock(&SITE, s)) {
        return inherited(stack, id);
    }
    let strict = flag(&rules, "one_per_spawn");
    if strict {
        GSSimSpawnPick {}.occupy(
            sites,
            game.get("_players").to(),
            id,
            num(stack, "SPAWN_OCCUPIED_RADIUS"),
        );
    }
    let key = GString::from(&id.to_string());
    let team = membership(&teams, "_team_of", &key);
    let class = membership(&classes, "_current", &key);
    let tick = who::tick(&mut game);
    let (mut pool, why) = screen(&all, &team, &class, strict, kind);
    let count = pool.len();
    let mut reason = None;
    if pool.is_empty() {
        if !flag(&rules, "fall_back_when_nothing_passes") {
            return None;
        }
        pool = all.clone();
        reason = Some(why);
    }
    director.set("_current_group", &GString::from(&team).to_variant());
    let mut rng = generator(&rules, &key, tick);
    let recent = director.get("_recent").to::<Array<Vector3>>();
    let (enemies, friends) = roster(&game, &teams, &team, id);
    let mut sight = Sight::new(stack, &game, tick);
    let scatter_mode = strategy.contains("scatter");
    let drawn = if scatter_mode {
        scatter(
            &pool,
            &rules,
            &recent,
            &enemies,
            &friends,
            tick,
            whole(&director, "tick_rate"),
            &mut rng,
            &mut sight,
        )
    } else {
        None
    };
    let site = if let Some((site, seen)) = drawn {
        if seen {
            reason = Some(GString::from("every candidate site is in an enemy's sight"));
        }
        site
    } else {
        if !scatter_mode {
            let fresh: Vec<Obj> = pool
                .iter()
                .filter(|s| !recent.contains(s.get("position").to::<Vector3>()))
                .cloned()
                .collect();
            if !fresh.is_empty() {
                pool = fresh;
            }
        }
        pool.retain(|p| p.get("source").stringify() != "generated");
        pick(
            &pool,
            &rules,
            &mut director,
            &enemies,
            &friends,
            tick,
            &mut rng,
            &mut sight,
        )?
    };
    let at = sample(&site, &mut rng);
    commit(
        &mut director,
        &rules,
        &key,
        tick,
        site,
        at,
        (all.len(), count),
        reason,
    )
}
