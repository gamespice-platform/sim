//! `GSSpawnDirector`'s strategies and modes: which site of the pool a request gets.
use godot::classes::RandomNumberGenerator;
use godot::prelude::*;

use super::conditions::{Rule, nearest};
use super::scatter;
use super::scene::{Scene, point, points};
use crate::game_frame::{num, obj};
use crate::net_glue::{flag, whole};
use crate::stock::Stock;

type Obj = Gd<Object>;

const RANDOM: i64 = 0;
const FURTHEST: i64 = 2;
const ROUND_ROBIN: i64 = 3;
const NEAREST_FRIEND: i64 = 4;
const FIRST: i64 = 5;
/// Distances this close are a tie.
const TIE: f64 = 0.0001;

static PICK: Stock = Stock::new("gs_spawn_director.gd", &["_pick"]);

/// One request's walk through the strategies.
pub(super) struct Walk<'a> {
    pub(super) director: Obj,
    pub(super) rules: Obj,
    pub(super) scene: &'a Scene,
    pub(super) rng: Gd<RandomNumberGenerator>,
    /// The pool as the script typed it, the mould for the array an overridden `_pick` is handed.
    pub(super) mould: Variant,
}

pub(super) fn objects(list: &Variant) -> Vec<Obj> {
    list.try_to::<godot::builtin::AnyArray>()
        .map(|list| {
            list.iter_shared()
                .filter_map(|v| v.try_to::<Option<Obj>>().ok().flatten())
                .collect()
        })
        .unwrap_or_default()
}

fn id(site: &Obj) -> String {
    site.get("id").stringify().to_string()
}

fn place(site: &Obj) -> Vector3 {
    site.get("position").to()
}

/// Whether `site` goes before `other` at the same score: priority, then id, never scene order.
fn before(site: &Obj, other: &Obj) -> bool {
    let (mine, theirs) = (whole(site, "priority"), whole(other, "priority"));
    mine > theirs || mine == theirs && id(site) < id(other)
}

/// Godot's `is_equal_approx`.
fn close(a: f64, b: f64) -> bool {
    a == b || (a - b).abs() < (a.abs() * 0.00001).max(0.00001)
}

fn best(pool: &[Obj], score: impl Fn(&Obj) -> f64) -> Option<Obj> {
    let mut found: Option<(&Obj, f64)> = None;
    for site in pool {
        let s = score(site);
        found = match found {
            Some((_, top)) if s > top => Some((site, s)),
            Some((held, top)) if close(s, top) && before(site, held) => Some((site, top)),
            None => Some((site, s)),
            kept => kept,
        };
    }
    found.map(|(site, _)| site.clone())
}

/// The rules' weights, read once for all of a pool.
pub(super) struct Scorer {
    priority: f64,
    enemy: f64,
    friend: f64,
    cooldown: i64,
    cooldown_penalty: f64,
    occupancy: f64,
    visible: f64,
    conditions: Vec<Rule>,
}

impl Scorer {
    pub(super) fn new(rules: &Obj, conditions: &Variant) -> Self {
        Self {
            priority: num(rules, "priority_weight"),
            enemy: num(rules, "enemy_distance_weight"),
            friend: num(rules, "friend_distance_weight"),
            cooldown: whole(rules, "cooldown_ticks"),
            cooldown_penalty: num(rules, "cooldown_penalty"),
            occupancy: num(rules, "occupancy_penalty"),
            visible: num(rules, "visible_penalty"),
            conditions: Rule::all(conditions),
        }
    }

    pub(super) fn score(&self, site: &Obj, scene: &Scene) -> f64 {
        let at = place(site);
        let mut score = whole(site, "priority") as f64 * self.priority;
        // No enemies or friends alive is no information, not a distance.
        for (who, weight) in [(&scene.enemies, self.enemy), (&scene.friends, self.friend)] {
            let d = nearest(at, who);
            if d.is_finite() {
                score += d * weight;
            }
        }
        let own = whole(site, "cooldown_ticks");
        let cooldown = if own >= 0 { own } else { self.cooldown };
        if cooldown > 0 && scene.tick - whole(site, "last_used_tick") < cooldown {
            score -= self.cooldown_penalty;
        }
        score -= self.occupancy * whole(site, "occupants") as f64;
        if scene.sighted() && scene.seen(at) {
            score -= self.visible;
        }
        for rule in &self.conditions {
            score += rule.bonus(site, scene);
        }
        score
    }
}

impl Walk<'_> {
    /// The rules' strategies in order; the first that yields a site wins.
    pub(super) fn walk(&mut self, pool: &[Obj]) -> Option<Obj> {
        let names = self.rules.call("strategies", &[]);
        let names = names.try_to::<PackedStringArray>().unwrap_or_default();
        if names.is_empty() {
            return self.pick(&placed(pool), None);
        }
        names
            .as_slice()
            .iter()
            .find_map(|name| match name.to_string().as_str() {
                "scatter" => {
                    let recent = points(&self.director.get("_recent"));
                    scatter::pick(&self.rules, &recent, pool, self.scene, &mut self.rng)
                }
                "spread" => {
                    let picks = points(&self.director.get("_batch_picks"));
                    self.spread(pool, picks)
                }
                "grouped" => self.grouped(pool),
                "near_team" => self.pick(&placed(pool), Some(NEAREST_FRIEND)),
                "far_from_enemies" => self.pick(&placed(pool), Some(FURTHEST)),
                _ => self.pick(&placed(pool), None),
            })
    }

    /// The rules' mode, or `mode` in its place. A game's own `_pick` answers when it has one.
    fn pick(&mut self, pool: &[Obj], mode: Option<i64>) -> Option<Obj> {
        if PICK.own(&self.director) == 0 {
            let mode = mode.unwrap_or_else(|| whole(&self.rules, "mode"));
            return self.by_mode(pool, mode);
        }
        let list = self.mould.call("duplicate", &[]);
        list.call("clear", &[]);
        for site in pool {
            list.call("append", &[site.to_variant()]);
        }
        let kept = self.rules.get("mode");
        if let Some(mode) = mode {
            self.rules.set("mode", &mode.to_variant());
        }
        let context = self.scene.context.to_variant();
        let picked = self
            .director
            .call("_pick", &[list, context, self.rng.to_variant()]);
        self.rules.set("mode", &kept);
        picked.try_to::<Option<Obj>>().ok().flatten()
    }

    pub(super) fn by_mode(&mut self, pool: &[Obj], mode: i64) -> Option<Obj> {
        if pool.is_empty() {
            return None;
        }
        let scene = self.scene;
        match mode {
            FIRST => pool.first().cloned(),
            ROUND_ROBIN => {
                let next = whole(&self.director, "_round_robin");
                self.director.set("_round_robin", &(next + 1).to_variant());
                pool.get(next as usize % pool.len()).cloned()
            }
            RANDOM => Some(self.any(pool)),
            FURTHEST => best(pool, |s| nearest(place(s), &scene.enemies)),
            // No friends alive is no information; as a maximum it would pick the most isolated site.
            NEAREST_FRIEND => best(pool, |s| {
                let d = nearest(place(s), &scene.friends);
                if d.is_finite() { -d } else { 0.0 }
            }),
            _ => {
                let scorer = Scorer::new(&self.rules, &self.director.get("conditions"));
                best(pool, |s| scorer.score(s, scene))
            }
        }
    }

    fn any(&mut self, pool: &[Obj]) -> Obj {
        pool[self.rng.randi_range(0, pool.len() as i32 - 1) as usize].clone()
    }

    /// Farthest-point pick: the site whose nearest earlier pick or living team-mate is farthest.
    fn spread(&mut self, pool: &[Obj], mut avoid: Vec<[f32; 3]>) -> Option<Obj> {
        if pool.is_empty() {
            return None;
        }
        avoid.extend(&self.scene.friends);
        // Nothing to keep away from yet: the first pick of a batch is the mode's, so it varies.
        if avoid.is_empty() {
            return self.pick(pool, None);
        }
        let at: Vec<_> = pool.iter().map(|s| point(place(s))).collect();
        let near = gs_sim_spawn::nearest_to(&at, &avoid);
        let mut top = 0;
        let mut top_d = near[0];
        for i in 1..pool.len() {
            if near[i] > top_d + TIE {
                (top, top_d) = (i, near[i]);
            } else if (near[i] - top_d).abs() <= TIE && before(&pool[i], &pool[top]) {
                (top, top_d) = (i, top_d.max(near[i]));
            }
        }
        // Halved while even the best site is nearer; the epsilon stops a zero minimum halving to nothing.
        let least = num(&self.rules, "spread_min");
        let mut floor = num(&self.rules, "spread_distance");
        while top_d < floor && floor > least && floor > 0.001 {
            floor = least.max(floor * 0.5);
        }
        if top_d < floor {
            let mut told = VarDictionary::new();
            told.set("nearest", top_d);
            told.set("floor", floor);
            self.note("spread below its floor", &told);
        }
        if flag(&self.rules, "spread_floor_steers") {
            let meeting: Vec<Obj> = (0..pool.len())
                .filter(|&i| near[i] >= floor)
                .map(|i| pool[i].clone())
                .collect();
            if !meeting.is_empty() {
                return self.pick(&meeting, None);
            }
        }
        Some(pool[top].clone())
    }

    /// The first request of a group anchors it, away from the other anchors; the rest take free sites within the radius.
    fn grouped(&mut self, pool: &[Obj]) -> Option<Obj> {
        if pool.is_empty() {
            return None;
        }
        let group = self.director.get("_current_group");
        let mut anchors = self.director.get("_group_anchors").to::<VarDictionary>();
        let mut taken = self.director.get("_group_taken").to::<VarDictionary>();
        if let Some(center) = anchors.get(&group).and_then(|v| v.try_to::<Vector3>().ok()) {
            let radius = num(&self.rules, "group_radius");
            let mut ids = taken
                .get(&group)
                .and_then(|v| v.try_to::<VarArray>().ok())
                .unwrap_or_default();
            let used: Vec<String> = ids
                .iter_shared()
                .map(|v| v.stringify().to_string())
                .collect();
            let mut inside: Vec<Obj> = Vec::new();
            let mut closest: Option<(&Obj, f64)> = None;
            for site in pool {
                let name = id(site);
                if used.contains(&name) {
                    continue;
                }
                let d = f64::from(place(site).distance_to(center));
                if d <= radius {
                    inside.push(site.clone());
                }
                let nearer = closest.is_none_or(|(held, top)| {
                    d < top - TIE || (d - top).abs() <= TIE && name < id(held)
                });
                if nearer {
                    closest = Some((site, d));
                }
            }
            if !inside.is_empty() || flag(&self.director, "_in_batch") {
                let picked = if !inside.is_empty() {
                    Some(self.any(&inside))
                } else if let Some((site, _)) = closest {
                    let mut told = VarDictionary::new();
                    told.set("group", &group);
                    told.set("radius", radius);
                    self.note("group radius holds no free site", &told);
                    Some(site.clone())
                } else {
                    self.pick(pool, None)
                };
                if let Some(site) = &picked {
                    ids.push(&site.get("id"));
                }
                return picked;
            }
            // Outside a batch nothing ends the group, so one whose anchor area is used up anchors anew.
            anchors.remove(&group);
            taken.remove(&group);
        }
        let others = anchors
            .iter_shared()
            .filter_map(|(_, v)| v.try_to::<Vector3>().ok())
            .map(point)
            .collect();
        let anchor = self.spread(pool, others)?;
        let mut ids = VarArray::new();
        ids.push(&anchor.get("id"));
        anchors.set(&group, &anchor.get("position"));
        taken.set(&group, &ids.to_variant());
        Some(anchor)
    }

    fn note(&self, what: &str, told: &VarDictionary) {
        if let Some(mut log) = crate::zz_tick::global("GSLog") {
            log.call(
                "debug",
                &["spawn".to_variant(), what.to_variant(), told.to_variant()],
            );
        }
    }
}

/// The pool without the sites a map generator made, which only `scatter`, `spread` and `grouped` use.
fn placed(pool: &[Obj]) -> Vec<Obj> {
    pool.iter()
        .filter(|s| s.get("source").stringify() != GString::from("generated"))
        .cloned()
        .collect()
}

/// The rules of a director; `None` before it has any.
pub(super) fn rules(director: &Obj) -> Option<Obj> {
    obj(director, "rules")
}
