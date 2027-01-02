//! `GSSimZzHorde`: the tables Zombie Zone's horde (`zz_horde.gd`) refills every tick and what is asked of them. The
//! survivors as the brains and the senses see them, the living zombies in the crowd grid, and the searches over both.

use std::collections::HashMap;

use godot::builtin::AnyArray;
use godot::prelude::*;
use gs_sim_math::Vec3;

use super::hazards::table;
use crate::crowd::GSSimCrowdGrid;
use crate::gs_npc_ai::npc;
use crate::sight::{GSSimSightRay, SightQuery};
use crate::stock::Stock;
use crate::threat::GSSimBotThreat;
use crate::zz_survivor::{is_alive, is_pinned, is_up, motor_state, object, read, stand};

/// `ZzPlayer.Life.DOWN`.
const DOWN: i64 = 1;
/// The faction a survivor is sensed as.
const FACTION: &str = "survivor";
/// Below this speed (m/s) a survivor makes no noise.
const QUIET: f64 = 0.5;
/// How far a walker and a sprinter are heard, the sprinter's speed, and the share of it left when crouched.
const HEARD: (f64, f64) = (3.0, 14.0);
const LOUDEST_AT: f64 = 7.0;
const CROUCHED: f64 = 0.3;
/// Cached survivors kept beyond the roster before the leavers are dropped.
const SPARE: usize = 8;
/// A survivor this close (m) to a zombie is a fight, not a snag.
const FIGHT: f32 = 3.0;

/// What is kept of one survivor from tick to tick, refilled in place.
struct Kept {
    facts: VarDictionary,
    candidate: Option<Gd<Object>>,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzHorde {
    kept: HashMap<StringName, Kept>,
    /// Who was last reported to the director. It looks its slots up again only for a new Array.
    told: VarArray,
    /// The zombie of each row of the crowd grid.
    rows: Vec<Gd<Object>>,
    near: Vec<i32>,
    query: SightQuery,
}

fn v3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

fn grid_of(horde: &Gd<Object>) -> Option<Gd<GSSimCrowdGrid>> {
    horde.get("crowd").try_to().ok()
}

fn zombies(horde: &Gd<Object>) -> Vec<Gd<Object>> {
    object(horde.get("spawner")).map_or_else(Vec::new, |spawner| npc::living(&spawner))
}

/// How many living zombies of `horde` are not sleepers still sitting.
pub(crate) fn left(horde: &Gd<Object>) -> i64 {
    let up = zombies(horde).into_iter().filter(|zombie| !sits(zombie));
    up.count() as i64
}

/// A sleeper that has not been woken.
fn sits(zombie: &Gd<Object>) -> bool {
    is_sleeper(zombie) && is_sitting(zombie)
}

fn is_sleeper(zombie: &Gd<Object>) -> bool {
    object(zombie.get("def")).is_some_and(|def| def.get("id").to_string() == "sleeper")
}

fn is_sitting(zombie: &Gd<Object>) -> bool {
    object(zombie.get("brain")).is_some_and(|brain| brain.get("state").to_string() == "sitting")
}

fn flag(facts: &VarDictionary, name: &str) -> bool {
    facts.get(name).is_some_and(|on| on.booleanize())
}

fn place(facts: &VarDictionary, name: &str) -> Vector3 {
    facts
        .get(name)
        .and_then(|at| at.try_to().ok())
        .unwrap_or(Vector3::INF)
}

/// [rows still to come, rows due at `now`], by the time `at` reads off a row.
fn split(rows: &VarArray, now: f64, at: impl Fn(&Variant) -> Option<f64>) -> VarArray {
    let mut kept = VarArray::new();
    let mut due = VarArray::new();
    for row in rows.iter_shared() {
        if at(&row).is_some_and(|at| at > now) {
            kept.push(&row);
        } else {
            due.push(&row);
        }
    }
    varray![&kept.to_variant(), &due.to_variant()]
}

/// The survivors of `ZzHorde._survivors` with what is known of each.
fn known(survivors: &VarDictionary) -> impl Iterator<Item = (Variant, VarDictionary)> + '_ {
    survivors
        .iter_shared()
        .filter_map(|(id, facts)| Some((id, facts.try_to().ok()?)))
}

fn standing(survivors: &VarDictionary) -> impl Iterator<Item = (Variant, VarDictionary)> + '_ {
    known(survivors).filter(|(_, facts)| flag(facts, "alive"))
}

/// `ZzGame.can_be_harmed`: not shielded, and not behind the loading cover the game's gate knows of.
pub(crate) fn can_be_harmed(player: &Gd<Object>, id: &Variant, now: f64, gate: &Callable) -> bool {
    now >= read::<f64>(player, "shield_until") && crate::zz_asks::allowed(gate, id)
}

fn health_share(player: &Gd<Object>) -> f64 {
    object(player.get("health")).map_or(0.0, |health| {
        let most = read::<f64>(&health, "max_health").max(1.0);
        (read::<f64>(&health, "health") / most).clamp(0.0, 1.0)
    })
}

/// How far (m) a survivor with this motor state is heard.
fn loudness(state: &Gd<Object>) -> f64 {
    let moving: Vector3 = crate::fps_state::value(state, "velocity");
    let speed = f64::from(Vector2::new(moving.x, moving.z).length());
    if speed < QUIET {
        return 0.0;
    }
    let heard = HEARD.0 + (HEARD.1 - HEARD.0) * (speed / LOUDEST_AT).clamp(0.0, 1.0);
    let crouched = crate::fps_state::value::<f64>(state, "crouch_fraction") > 0.001;
    if crouched { heard * CROUCHED } else { heard }
}

fn at_lure(brain: &mut Gd<Object>, at: Vector3) -> bool {
    static COMMON: Stock = Stock::new("zz_common_brain.gd", &["at_lure", "flat_distance"]);
    if !COMMON.extends(brain) || COMMON.own(brain) != 0 {
        return brain.has_method("at_lure") && brain.call("at_lure", &[]).booleanize();
    }
    let lure: Vector3 = read(brain, "lure");
    lure != Vector3::INF && super::brains::flat_gap(at, lure) <= read::<f64>(brain, "ring")
}

fn occupied(brain: &mut Gd<Object>) -> bool {
    static ZOMBIE: Stock = Stock::new("zz_zombie_brain.gd", &["staggered", "swinging", "now"]);
    if ZOMBIE.extends(brain) && ZOMBIE.own(brain) == 0 {
        return super::brains::with(brain, false, |z| z.staggered() || z.swinging());
    }
    ["staggered", "swinging"]
        .into_iter()
        .any(|method| brain.has_method(method) && brain.call(method, &[]).booleanize())
}

fn underway(path: &mut Gd<Object>) -> bool {
    if path.get("partial").booleanize() {
        return false;
    }
    static PATH: Stock = Stock::new("gs_npc_path.gd", &["current", "is_finished"]);
    if PATH.extends(path) && PATH.own(path) == 0 {
        let index = read::<i64>(path, "index") as usize;
        let points: PackedVector3Array = read(path, "points");
        return points
            .as_slice()
            .get(index)
            .is_some_and(|goal| *goal != Vector3::INF);
    }
    path.call("current", &[Vector3::INF.to_variant()])
        .try_to::<Vector3>()
        .is_ok_and(|goal| goal != Vector3::INF)
}

/// Whether a zombie chases, investigates or lures on a path it has not finished. Idle, at the boards, swinging,
/// staggered, held up behind a shut gate or within [`FIGHT`] of a survivor it does not.
fn walks(horde: &mut Gd<Object>, zombie: &Gd<Object>, here: &[Vector3]) -> bool {
    let Some(mut brain) = object(zombie.get("brain")) else {
        return false;
    };
    let state = brain.get("state").to_string();
    // A special's brain names its walking states approach and retreat, never chase.
    if !["chase", "investigate", "lure", "approach", "retreat"].contains(&state.as_str()) {
        return false;
    }
    // At its place round a lure it stands by design.
    let at = npc::position(zombie);
    if state == "lure" && at_lure(&mut brain, at) {
        return false;
    }
    if here.iter().any(|spot| spot.distance_to(at) < FIGHT) {
        return false;
    }
    // With no way to go (a shut gate between it and who it chases) it waits, which is the rule's doing and not a snag:
    // only a mover with a path it does not follow is stuck.
    let Some(mut path) = object(brain.get("path")) else {
        return false;
    };
    if !underway(&mut path) || brain.get("bashing").booleanize() || occupied(&mut brain) {
        return false;
    }
    // At the boards, even between two blows or in the hop the body takes there.
    let boarded = horde
        .get("barricades")
        .try_to::<VarDictionary>()
        .is_ok_and(|all| !all.is_empty());
    let Some(body) = object(zombie.get("node")).filter(|_| boarded) else {
        return true;
    };
    let wish = body.get("wish");
    !super::boards::blocked(horde, at, wish.to())
}

#[godot_api]
impl GSSimZzHorde {
    /// The [param points] whose byte in [param flags] is 1.
    #[func]
    pub(crate) fn reached(
        &self,
        points: PackedVector3Array,
        flags: PackedByteArray,
    ) -> PackedVector3Array {
        crate::calls::hit("GSSimZzHorde.reached");
        points
            .as_slice()
            .iter()
            .zip(flags.as_slice())
            .filter_map(|(point, &flag)| (flag == 1).then_some(*point))
            .collect()
    }

    /// `ZzHorde._alerts` (rows of [instance id, due at, ...]) as [those still to come, those due at [param now]].
    #[func]
    pub(crate) fn split_alerts(&self, alerts: VarArray, now: f64) -> VarArray {
        crate::calls::hit("GSSimZzHorde.split_alerts");
        split(&alerts, now, |row| {
            row.try_to::<VarArray>().ok()?.get(1)?.try_to().ok()
        })
    }

    /// `ZzHorde._lures` (each with an `until`) as [those still on, those over at [param now]].
    #[func]
    pub(crate) fn split_lures(&self, lures: VarArray, now: f64) -> VarArray {
        crate::calls::hit("GSSimZzHorde.split_lures");
        split(&lures, now, |lure| {
            lure.try_to::<VarDictionary>()
                .ok()?
                .get("until")?
                .try_to()
                .ok()
        })
    }

    /// Drops from `ZzHorde._bile` (id to the time it wears off) what has worn off at [param now].
    #[func]
    pub(crate) fn expire_bile(&self, mut bile: VarDictionary, now: f64) {
        crate::calls::hit("GSSimZzHorde.expire_bile");
        let over: Vec<Variant> = bile
            .iter_shared()
            .filter(|(_, until)| {
                until
                    .try_to_relaxed::<f64>()
                    .is_ok_and(|until| until <= now)
            })
            .map(|(id, _)| id)
            .collect();
        for id in over {
            bile.remove(&id);
        }
    }

    /// Refills [param horde]'s `_survivors` (id to facts) and `_candidates` (what the senses look for) from its game's
    /// roster; [param candidate] is the script class a new candidate is made of.
    #[func]
    pub(crate) fn read_survivors(&mut self, horde: Gd<Object>, mut candidate: Gd<Object>) {
        crate::calls::hit("GSSimZzHorde.read_survivors");
        let (Ok(mut found), Ok(mut survivors)) = (
            horde.get("_candidates").try_to::<VarArray>(),
            horde.get("_survivors").try_to::<VarDictionary>(),
        ) else {
            return;
        };
        found.clear();
        survivors.clear();
        let Some(game) = object(horde.get("game")) else {
            return;
        };
        let grace = object(game.get("grace")).is_some_and(|grace| read::<bool>(&grace, "_active"));
        let gate: Callable = game
            .get("harm_gate")
            .try_to()
            .unwrap_or_else(|_| Callable::invalid());
        let now = crate::zz_asks::now(&game);
        let biled = table(&horde, "_bile");
        for player in crate::zz_asks::survivors(&game) {
            let name: StringName = read(&player, "player_id");
            let id = name.to_variant();
            let Some(state) = object(player.get("controller")).and_then(|c| motor_state(&c)) else {
                continue;
            };
            let Some((feet, eye)) = stand(&player) else {
                continue;
            };
            // A seat behind its loading cover is not a target: not chased, not spawned at and not counted in the
            // crowd's size. It is still alive for the round.
            let alive = !grace
                && is_alive(&player)
                && !read::<bool>(&player, "watching")
                && can_be_harmed(&player, &id, now, &gate);
            let kept = self.kept.entry(name).or_insert_with(|| Kept {
                facts: VarDictionary::new(),
                candidate: None,
            });
            let facts = &mut kept.facts;
            facts.set("position", feet);
            facts.set("eye", eye);
            facts.set("alive", alive);
            facts.set("up", is_up(&player));
            facts.set("down", read::<i64>(&player, "life") == DOWN);
            facts.set("pinned", is_pinned(&player));
            facts.set("biled", biled.contains_key(&id));
            facts.set("health", if alive { health_share(&player) } else { 0.0 });
            facts.set("entity", &player.get("entity_id"));
            survivors.set(&id, &*facts);
            if !alive {
                continue;
            }

            if kept.candidate.is_none() {
                let with = [
                    id.clone(),
                    Vector3::ZERO.to_variant(),
                    StringName::from(FACTION).to_variant(),
                ];
                kept.candidate = object(candidate.call("new", &with));
            }
            if let Some(candidate) = &mut kept.candidate {
                candidate.set("position", &(feet + Vector3::UP).to_variant());
                candidate.set("loudness", &loudness(&state).to_variant());
                found.push(&*candidate);
            }
        }

        if self.kept.len() > survivors.len() + SPARE {
            self.kept.retain(|id, _| survivors.contains_key(id));
        }
    }

    /// Reports every living survivor of [param horde] to its director, as one set of rows.
    #[func]
    pub(crate) fn report_survivors(&mut self, horde: Gd<Object>) {
        crate::calls::hit("GSSimZzHorde.report_survivors");
        let Some(mut director) = object(horde.get("director")) else {
            return;
        };
        let survivors = table(&horde, "_survivors");
        let mut names: Vec<Variant> = Vec::new();
        let mut places = PackedVector3Array::new();
        let mut health = PackedFloat64Array::new();
        for (id, facts) in survivors.iter_shared() {
            let Ok(facts) = facts.try_to::<VarDictionary>() else {
                continue;
            };
            if !flag(&facts, "alive") {
                continue;
            }
            names.push(id);
            places.push(
                facts
                    .get("position")
                    .and_then(|at| at.try_to::<Vector3>().ok())
                    .unwrap_or_default(),
            );
            health.push(
                facts
                    .get("health")
                    .and_then(|share| share.try_to_relaxed::<f64>().ok())
                    .unwrap_or(0.0),
            );
        }
        if !self.told.iter_shared().eq(names.iter().cloned()) {
            self.told = names.into_iter().collect();
        }
        #[cfg(all(feature = "npc_director", feature = "npc_ai_senses", feature = "crowd"))]
        {
            static DIRECTOR: crate::stock::Stock =
                crate::stock::Stock::new("gs_npc_director.gd", &["report_rows"]);
            if DIRECTOR.extends(&director) && DIRECTOR.own(&director) == 0 {
                crate::director_tick::report_rows(
                    &director,
                    &self.told.clone().upcast_any_array(),
                    &places,
                    health,
                );
                return;
            }
        }
        director.call(
            "report_rows",
            &[
                self.told.to_variant(),
                places.to_variant(),
                health.to_variant(),
            ],
        );
    }

    /// Refills [param horde]'s crowd grid with its living zombies and tells its threat table which sleepers sit. One
    /// below [param kill_y] is the watch's to remove and is left out meanwhile.
    #[func]
    pub(crate) fn read_crowd(&mut self, horde: Gd<Object>, kill_y: f64) {
        crate::calls::hit("GSSimZzHorde.read_crowd");
        self.rows.clear();
        let Some(mut grid) = grid_of(&horde) else {
            return;
        };
        let mut threat = horde
            .get("threat_native")
            .try_to::<Gd<GSSimBotThreat>>()
            .ok();
        let mut grid = grid.bind_mut();
        grid.grid.clear();
        for zombie in zombies(&horde) {
            let at = npc::position(&zombie);
            if f64::from(at.y) < kill_y || !at.is_finite() {
                continue;
            }
            let id: i64 = read(&zombie, "instance_id");
            if let Some(threat) = &mut threat
                && is_sleeper(&zombie)
            {
                threat.bind_mut().seat(id, is_sitting(&zombie));
            }
            grid.grid.add(id, v3(at));
            self.rows.push(zombie);
        }
    }

    /// How many living zombies are within [param radius] of each choke's `at`, noting who came by: `passed` is choke
    /// index -> the instance ids seen there, `visited` choke index -> how many of them.
    #[func]
    pub(crate) fn choke_counts(
        &mut self,
        grid: Gd<GSSimCrowdGrid>,
        chokes: AnyArray,
        radius: f64,
        mut passed: VarDictionary,
        mut visited: VarDictionary,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimZzHorde.choke_counts");
        let mut counts = PackedInt32Array::new();
        for (i, choke) in chokes.iter_shared().enumerate() {
            let at = choke
                .try_to::<VarDictionary>()
                .ok()
                .and_then(|choke| choke.get("at"))
                .and_then(|at| at.try_to::<Vector3>().ok());
            let Some(at) = at else {
                counts.push(0);
                continue;
            };
            self.look(&grid, at, radius);
            let here = self.seen().count();
            counts.push(here as i32);
            if here == 0 {
                continue;
            }
            let key = i as i64;
            let mut who = passed
                .get(key)
                .and_then(|who| who.try_to::<VarDictionary>().ok())
                .unwrap_or_default();
            for zombie in self.seen() {
                who.set(&zombie.get("instance_id"), true);
            }
            visited.set(key, who.len() as i64);
            passed.set(key, &who);
        }
        counts
    }

    /// The living zombies within [param radius] of [param point], from this tick's [param grid].
    #[func]
    pub(crate) fn zombies_near(
        &mut self,
        grid: Gd<GSSimCrowdGrid>,
        point: Vector3,
        radius: f64,
    ) -> VarArray {
        crate::calls::hit("GSSimZzHorde.zombies_near");
        self.look(&grid, point, radius);
        let mut out = VarArray::new();
        for zombie in self.seen() {
            out.push(zombie);
        }
        out
    }

    /// Whether a living zombie stands inside [param zone].
    #[func]
    fn any_in(&mut self, grid: Gd<GSSimCrowdGrid>, zone: Aabb) -> bool {
        crate::calls::hit("GSSimZzHorde.any_in");
        self.look(&grid, zone.center(), f64::from(zone.size.length()) * 0.5);
        self.seen()
            .any(|zombie| zone.contains_point(npc::position(zombie)))
    }

    /// Where the zombies within [param radius] of [param zombie] are, itself left out.
    #[func]
    fn neighbours(
        &mut self,
        grid: Gd<GSSimCrowdGrid>,
        zombie: Gd<Object>,
        radius: f64,
    ) -> VarArray {
        crate::calls::hit("GSSimZzHorde.neighbours");
        let own = grid.bind().grid.index_of(read(&zombie, "instance_id"));
        let here = if own >= 0 {
            let at = grid.bind().grid.position_of(own);
            Vector3::new(at.x, at.y, at.z)
        } else {
            npc::position(&zombie)
        };
        self.look(&grid, here, radius);
        let grid = grid.bind();
        let mut out = VarArray::new();
        for &row in &self.near {
            if row != own && self.rows.get(row as usize).is_some_and(npc::is_alive) {
                let at = grid.grid.position_of(row);
                out.push(&Vector3::new(at.x, at.y, at.z).to_variant());
            }
        }
        out
    }

    /// The living zombie nearest [param point] of [param horde], a sleeper still sitting left alone; null with none.
    #[func]
    pub(crate) fn nearest_zombie(&self, horde: Gd<Object>, point: Vector3) -> Option<Gd<Object>> {
        crate::calls::hit("GSSimZzHorde.nearest_zombie");
        let mut best = None;
        let mut gap = f32::INFINITY;
        for zombie in zombies(&horde) {
            if sits(&zombie) {
                continue;
            }
            let off = npc::position(&zombie).distance_to(point);
            if off < gap {
                gap = off;
                best = Some(zombie);
            }
        }
        best
    }

    /// How many living zombies of [param horde] are not sleepers still sitting.
    #[func]
    fn left(&self, horde: Gd<Object>) -> i64 {
        crate::calls::hit("GSSimZzHorde.left");
        left(&horde)
    }

    /// The ids of [param survivors] (`ZzHorde._survivors`) alive.
    #[func]
    pub(crate) fn alive_ids(&self, survivors: VarDictionary) -> VarArray {
        crate::calls::hit("GSSimZzHorde.alive_ids");
        standing(&survivors).map(|(id, _)| id).collect()
    }

    /// Where every living survivor of [param survivors] stands.
    #[func]
    pub(crate) fn alive_places(&self, survivors: VarDictionary) -> PackedVector3Array {
        crate::calls::hit("GSSimZzHorde.alive_places");
        standing(&survivors)
            .map(|(_, facts)| place(&facts, "position"))
            .collect()
    }

    /// What the mover watch asks of the zombies [param ids]: `[places, whether each walks (1 or 0), kinds]`, one entry
    /// an id. [param here] is where the living survivors stand.
    #[func]
    pub(crate) fn watched(
        &self,
        mut horde: Gd<Object>,
        ids: PackedInt64Array,
        here: PackedVector3Array,
    ) -> VarArray {
        crate::calls::hit("GSSimZzHorde.watched");
        let spawner = object(horde.get("spawner"));
        let mut places = PackedVector3Array::new();
        let mut goals = PackedByteArray::new();
        let mut kinds = VarArray::new();
        for &id in ids.as_slice() {
            let zombie = spawner.as_ref().and_then(|spawner| npc::by_id(spawner, id));
            let kind = zombie
                .as_ref()
                .and_then(|zombie| object(zombie.get("def")))
                .map(|def| def.get("id").to_string())
                .unwrap_or_default();
            let special = !kind.is_empty() && kind != "common";
            let kind = if special { "special" } else { "common" };
            kinds.push(&StringName::from(kind).to_variant());
            places.push(zombie.as_ref().map_or(Vector3::INF, npc::position));
            let walks = zombie.is_some_and(|zombie| walks(&mut horde, &zombie, here.as_slice()));
            goals.push(u8::from(walks));
        }
        varray![&places, &goals, &kinds]
    }

    /// Whether [param zombie] has somewhere to go and is going, with the living survivors standing at [param here].
    #[func]
    fn walks(&self, mut horde: Gd<Object>, zombie: Gd<Object>, here: PackedVector3Array) -> bool {
        crate::calls::hit("GSSimZzHorde.walks");
        walks(&mut horde, &zombie, here.as_slice())
    }

    /// How many of [param survivors] are alive.
    #[func]
    pub(crate) fn alive_count(&self, survivors: VarDictionary) -> i64 {
        crate::calls::hit("GSSimZzHorde.alive_count");
        standing(&survivors).count() as i64
    }

    /// `[metres, id]` of the living survivor nearest [param at]; INF and an empty id with none.
    #[func]
    fn nearest_survivor(&self, survivors: VarDictionary, at: Vector3) -> VarArray {
        crate::calls::hit("GSSimZzHorde.nearest_survivor");
        let mut gap = f32::INFINITY;
        let mut nearest = StringName::default().to_variant();
        for (id, facts) in standing(&survivors) {
            let off = place(&facts, "position").distance_to(at);
            if off < gap {
                gap = off;
                nearest = id;
            }
        }
        varray![&f64::from(gap).to_variant(), &nearest]
    }

    /// Metres on the flat from [param at] to the nearest living survivor; INF with nobody.
    #[func]
    fn flat_gap(&self, survivors: VarDictionary, at: Vector3) -> f64 {
        crate::calls::hit("GSSimZzHorde.flat_gap");
        standing(&survivors)
            .map(|(_, facts)| {
                let p = place(&facts, "position");
                f64::from(Vector2::new(p.x - at.x, p.z - at.z).length())
            })
            .fold(f64::INFINITY, f64::min)
    }

    /// How many survivors on their feet, [param exclude] left out, are within [param radius] of [param at].
    #[func]
    pub(crate) fn up_near(
        &self,
        survivors: VarDictionary,
        at: Vector3,
        radius: f64,
        exclude: StringName,
    ) -> i64 {
        crate::calls::hit("GSSimZzHorde.up_near");
        let exclude = exclude.to_variant();
        known(&survivors)
            .filter(|(id, facts)| {
                *id != exclude
                    && flag(facts, "up")
                    && f64::from(place(facts, "position").distance_to(at)) <= radius
            })
            .count() as i64
    }

    /// Whether a living survivor sees [param point]: [param horde]'s `line_clear` rule, on the game's wall ray where it
    /// has one.
    #[func(gd_self)]
    pub(crate) fn seen_by(
        mut this: Gd<Self>,
        mut horde: Gd<Object>,
        survivors: VarDictionary,
        point: Vector3,
    ) -> bool {
        crate::calls::hit("GSSimZzHorde.seen_by");
        let ray = object(horde.get("game")).and_then(|mut game| {
            #[cfg(feature = "seek")]
            return super::bots::wall_ray(&game);
            #[cfg(not(feature = "seek"))]
            game.call("wall_ray", &[])
                .try_to::<Gd<GSSimSightRay>>()
                .ok()
        });
        let conf = ray.map(|ray| ray.bind().conf());
        let mut query = std::mem::take(&mut this.bind_mut().query);
        let seen = standing(&survivors).any(|(_, facts)| {
            let eye = place(&facts, "eye");
            match &conf {
                Some(conf) => conf.clear_to(&mut query, eye, point),
                None => {
                    static HORDE: Stock = Stock::new("zz_horde.gd", &["line_clear"]);
                    if HORDE.extends(&horde) && HORDE.own(&horde) == 0 {
                        return object(horde.get("game"))
                            .is_some_and(|mut game| crate::zz_asks::clear(&mut game, eye, point));
                    }
                    horde
                        .call("line_clear", &[eye.to_variant(), point.to_variant()])
                        .booleanize()
                }
            }
        });
        this.bind_mut().query = query;
        seen
    }
}

impl GSSimZzHorde {
    fn look(&mut self, grid: &Gd<GSSimCrowdGrid>, point: Vector3, radius: f64) {
        grid.bind().grid.near(v3(point), radius, &mut self.near);
    }

    /// The living zombies [method look] found.
    fn seen(&self) -> impl Iterator<Item = &Gd<Object>> {
        self.near
            .iter()
            .filter_map(|row| self.rows.get(*row as usize))
            .filter(|zombie| npc::is_alive(zombie))
    }
}
