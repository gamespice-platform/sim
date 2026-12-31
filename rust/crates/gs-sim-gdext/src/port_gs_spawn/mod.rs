//! `GSSpawnDirector`'s choice of a site: the screening, the strategies and the respawns that are due. Script keeps what a
//! game may override; a class that does is asked, everything else is worked out here in one call per request.
mod conditions;
mod pick;
mod scatter;
mod scene;

use godot::classes::RandomNumberGenerator;
use godot::prelude::*;

use crate::any_dict;
use crate::game_frame::num;
use crate::net_glue::{flag, whole};
use crate::stock::Stock;
use conditions::Rule;
use pick::{Scorer, Walk, objects};
use scene::{Scene, point, points};

type Obj = Gd<Object>;

static VETO: Stock = Stock::new("gs_spawn_director.gd", &["_veto_reason"]);
static ADMITS: Stock = Stock::new("gs_spawn_site.gd", &["admits"]);

/// The spawn director's native half. Holds nothing: the director owns its state.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimSpawnChoice {}

#[godot_api]
impl GSSimSpawnChoice {
    /// Sorts `from` into `allowed` and `rejected`; the last reason for a rejection.
    #[func]
    fn screen(
        &self,
        mut director: Obj,
        from: Variant,
        request: Obj,
        context: Variant,
        allowed: Variant,
        rejected: Variant,
    ) -> GString {
        crate::calls::hit("GSSimSpawnChoice.screen");
        let asked = VETO.own(&director) != 0;
        let scene = Scene::new(&context);
        let rules = if asked { Vec::new() } else { vetoes(&director) };
        let (team, class) = (request.get("team"), request.get("player_class"));
        let mut why = GString::new();
        // The rule behind the last veto: its text is asked for once, at the end.
        let mut last: Option<&Rule> = None;
        for mut site in objects(&from) {
            let open = if ADMITS.own(&site) == 0 {
                admits(&site, &team, &class)
            } else {
                site.call("admits", &[team.clone(), class.clone()])
                    .booleanize()
            };
            let row = site.to_variant();
            if !open {
                rejected.call("append", &[row]);
                if last.is_none() && why.is_empty() {
                    why = "no site admits the requested team".into();
                }
                continue;
            }
            let vetoed = if asked {
                let told = director
                    .call("_veto_reason", &[row.clone(), context.clone()])
                    .stringify();
                let vetoed = !told.is_empty();
                if vetoed {
                    why = told;
                }
                vetoed
            } else if let Some(rule) = rules.iter().find(|r| !r.allows(&site, &scene)) {
                last = Some(rule);
                true
            } else {
                false
            };
            let list = if vetoed { &rejected } else { &allowed };
            list.call("append", &[row]);
        }
        last.map_or(why, Rule::reason)
    }

    /// Why the strict occupancy rule or a condition vetoes `site`; empty when none does.
    #[func]
    fn veto(&self, director: Obj, site: Obj, context: Variant) -> GString {
        crate::calls::hit("GSSimSpawnChoice.veto");
        let scene = Scene::new(&context);
        vetoes(&director)
            .iter()
            .find(|r| !r.allows(&site, &scene))
            .map(Rule::reason)
            .unwrap_or_default()
    }

    /// The site the rules' strategies give this request, or null.
    #[func]
    fn pick(
        &self,
        director: Obj,
        pool: Variant,
        context: Variant,
        rng: Gd<RandomNumberGenerator>,
    ) -> Option<Obj> {
        crate::calls::hit("GSSimSpawnChoice.pick");
        let scene = Scene::new(&context);
        let sites = objects(&pool);
        walk(director, pool, &scene, rng)?.walk(&sites)
    }

    /// The site the rules' mode gives, or null.
    #[func]
    fn pick_mode(
        &self,
        director: Obj,
        pool: Variant,
        context: Variant,
        rng: Gd<RandomNumberGenerator>,
    ) -> Option<Obj> {
        crate::calls::hit("GSSimSpawnChoice.pick_mode");
        let scene = Scene::new(&context);
        let sites = objects(&pool);
        let mut walk = walk(director, pool, &scene, rng)?;
        let mode = whole(&walk.rules, "mode");
        walk.by_mode(&sites, mode)
    }

    /// `GSSpawnScoring.pick_scatter`.
    #[func]
    fn scatter(
        &self,
        rules: Obj,
        recent: Variant,
        pool: Variant,
        context: Variant,
        mut rng: Gd<RandomNumberGenerator>,
    ) -> Option<Obj> {
        crate::calls::hit("GSSimSpawnChoice.scatter");
        let scene = Scene::new(&context);
        scatter::pick(&rules, &points(&recent), &objects(&pool), &scene, &mut rng)
    }

    #[func]
    fn score(&self, rules: Obj, conditions: Variant, site: Obj, context: Variant) -> f64 {
        crate::calls::hit("GSSimSpawnChoice.score");
        Scorer::new(&rules, &conditions).score(&site, &Scene::new(&context))
    }

    /// One generator per request, from the seed, the tick and the key: never how many spawns came before it.
    #[func]
    fn generator(&self, rules: Obj, key: GString, tick: i64) -> Gd<RandomNumberGenerator> {
        use crate::random::{GAMMA, child, mix};
        crate::calls::hit("GSSimSpawnChoice.generator");
        let mut stream = child(whole(&rules, "seed_value") as u64 ^ GAMMA, "spawn");
        if flag(&rules, "per_key_stream") && !key.is_empty() {
            stream = child(stream, &key.to_string());
        }
        let mut rng = RandomNumberGenerator::new_gd();
        rng.set_seed(mix(stream ^ mix((tick as u64).wrapping_add(GAMMA))));
        rng
    }

    /// Everything due at or before `tick`, erased and emitted in key order, so server and client respawn alike.
    #[func]
    fn take_due(&self, mut director: Obj, tick: i64) -> PackedStringArray {
        crate::calls::hit("GSSimSpawnChoice.take_due");
        let waiting = director.get("_respawn_at");
        let mut due: Vec<(String, Variant)> = any_dict::element(&waiting)
            .iter_shared()
            .filter(|(_, at)| at.try_to_relaxed::<i64>().is_ok_and(|at| tick >= at))
            .map(|(key, _)| (key.stringify().to_string(), key))
            .collect();
        due.sort_by(|a, b| a.0.cmp(&b.0));
        let mut out = PackedStringArray::new();
        for (name, key) in due {
            let name = GString::from(name.as_str());
            waiting.call("erase", &[key]);
            director.emit_signal("respawn_due", &[name.to_variant(), tick.to_variant()]);
            out.push(&name);
        }
        out
    }

    /// `GSSpawnSite.admits`.
    #[func]
    fn admits(&self, site: Obj, team: StringName, class: StringName) -> bool {
        crate::calls::hit("GSSimSpawnChoice.admits");
        admits(&site, &team.to_variant(), &class.to_variant())
    }

    /// `GSSpawnSite.sample`: a place inside the site from the caller's stream.
    #[func]
    fn sample(&self, site: Obj, rng: Option<Gd<RandomNumberGenerator>>) -> Transform3D {
        crate::calls::hit("GSSimSpawnChoice.sample");
        let mut origin: Vector3 = site.get("position").to();
        if let Some(mut rng) = rng.filter(|_| conditions::is_area(&site)) {
            let half: Vector3 = site.get("extents").to();
            origin.x += rng.randf_range(-half.x, half.x);
            origin.y += rng.randf_range(-half.y, half.y);
            origin.z += rng.randf_range(-half.z, half.z);
        }
        let yaw = num(&site, "yaw") as f32;
        Transform3D::new(Basis::from_axis_angle(Vector3::UP, yaw), origin)
    }

    /// `allows` of a stock condition, also for a class that extends one and calls `super`.
    #[func]
    fn allows(&self, condition: Obj, site: Obj, context: Variant) -> bool {
        crate::calls::hit("GSSimSpawnChoice.allows");
        conditions::allows_base(&condition, &site, &Scene::new(&context))
    }

    #[func]
    fn bonus(&self, condition: Obj, site: Obj, context: Variant) -> f64 {
        crate::calls::hit("GSSimSpawnChoice.bonus");
        conditions::bonus_base(&condition, &site, &Scene::new(&context))
    }

    /// Each site's distance to the nearest of `to`, INF for none.
    #[func]
    fn nearest_distances(&self, pool: Variant, to: PackedVector3Array) -> PackedFloat64Array {
        crate::calls::hit("GSSimSpawnChoice.nearest_distances");
        let at: Vec<_> = objects(&pool)
            .iter()
            .map(|s| point(s.get("position").to()))
            .collect();
        let near = gs_sim_spawn::nearest_to(&at, &points(&to.to_variant()));
        PackedFloat64Array::from(near.as_slice())
    }

    #[func]
    fn nearest_to(&self, at: Vector3, to: Variant) -> f64 {
        crate::calls::hit("GSSimSpawnChoice.nearest_to");
        conditions::nearest(at, &points(&to))
    }
}

fn walk(
    director: Obj,
    mould: Variant,
    scene: &Scene,
    rng: Gd<RandomNumberGenerator>,
) -> Option<Walk<'_>> {
    Some(Walk {
        rules: pick::rules(&director)?,
        director,
        scene,
        rng,
        mould,
    })
}

/// What may veto a site, in order: the strict occupancy rule when the rules want it, then the director's conditions.
fn vetoes(director: &Obj) -> Vec<Rule> {
    let one_each = pick::rules(director).is_some_and(|r| flag(&r, "one_per_spawn"));
    let strict = crate::game_frame::obj(director, "_strict_occupancy").filter(|_| one_each);
    let mut out: Vec<Rule> = strict.map(Rule::new).into_iter().collect();
    out.extend(Rule::all(&director.get("conditions")));
    out
}

/// Whether the site is open to a team and class at all. A filter, not a score: the other side's site is no choice.
fn admits(site: &Obj, team: &Variant, class: &Variant) -> bool {
    if !flag(site, "enabled") {
        return false;
    }
    let (team, class) = (team.stringify(), class.stringify());
    let own = site.get("team").stringify();
    if !own.is_empty() && !team.is_empty() && own != team {
        return false;
    }
    let open = names(&site.get("classes"));
    open.is_empty() || class.is_empty() || open.contains(&class)
}

fn names(list: &Variant) -> Vec<GString> {
    if let Ok(packed) = list.try_to::<PackedStringArray>() {
        return packed.as_slice().to_vec();
    }
    list.try_to::<godot::builtin::AnyArray>()
        .map(|list| list.iter_shared().map(|v| v.stringify()).collect())
        .unwrap_or_default()
}
