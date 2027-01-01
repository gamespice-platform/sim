//! `GSNpcDirector`'s tick: stress, skill, pacing, the specials budget, spawning toward the target and reclaiming what the
//! party passed. The state is the script's fields; script runs for a changed phase, a spawn, a removal and an overridden
//! scoring or route hook.

use godot::builtin::AnyArray;
use godot::classes::World3D;
use godot::prelude::*;

use crate::director_stress::{GSSimDirectorStress, nearest_of};
use crate::names::{alive, names, read, read_array, read_dict, write};
use crate::npc_director::{
    FLOW, GSSimNpcDirector, Gate, SCORING, choose_from, resting, route_flow, route_furthest, seen,
    site_row, world_of,
};
use crate::stock::Stock;
use gs_sim_npcai::director::{SITE_WEIGHT_METRES, Sight, Site};

names! {
    Keys {
        spawner, enabled, grace, active = "_active", rules, flow, points, population, now = "_now", phase = "_phase",
        phase_started = "_phase_started", last_spawn = "_last_spawn_at", last_reclaim = "_last_reclaim_at",
        behind = "_behind_spawns", total = "_total_spawns", spawn_count, wave_count, refused = "refused_placements",
        last_site, sites = "_sites", spawn_points, threats = "_threats", players = "_players", table = "_table",
        row_names = "_row_names", row_slots = "_row_slots",
        specials = "_specials", budget, denied, spawned, npcs = "_npcs", by_kind = "_by_kind", two_dimensional,
        spawn_score = "_spawn_score", nearest = "_distance_to_nearest_player", visible = "_is_visible_to_any_player",
        spawn_min_distance, spawn_out_of_sight,
        tick, go_to = "_go_to", spawn, spawn_2d, remove, wave_spawned, director, reclaimed,
        flow_of, has_route,
        spawn_interval, reclaim_interval, stress_threat_radius, stress_per_damage, stress_per_threat, stress_decay,
        stress_from_worst_player, skill_enabled, specials_enabled, special_cooldown_seconds, special_budget_cap,
        special_max_alive, special_kinds, peak_stress, sustain_seconds, fade_seconds, relax_seconds, relax_distance,
        relax_break_stress, build_up_per_player, peak_per_player, relax_per_player, absolute_cap, spawn_burst,
        behind_fraction, spawn_ahead, spawn_max_distance
    }
}

thread_local! {
    static KEYS: Keys = Keys::default();
}

static DIRECTOR: Stock = Stock::new("gs_npc_director.gd", &["tick", "_go_to"]);

/// `GSNpcDirector.Phase`, in its order.
const BUILD_UP: i64 = 0;
const SUSTAIN: i64 = 1;
const FADE: i64 = 2;
const RELAX: i64 = 3;

/// A float a script may hold as an int.
fn num(of: &Gd<Object>, name: &StringName) -> f64 {
    let value = of.get(name);
    value
        .try_to::<f64>()
        .or_else(|_| value.try_to::<i64>().map(|n| n as f64))
        .unwrap_or(0.0)
}

/// Runs `director`'s tick, its own when its class has another.
pub(crate) fn tick(director: &Gd<Object>, delta: f64) {
    if DIRECTOR.own(director) & 1 != 0 {
        let name = KEYS.with(|k| k.tick.clone());
        director.clone().call(&name, &[delta.to_variant()]);
    } else {
        KEYS.with(|k| advance(k, director, delta));
    }
}

/// `GSNpcDirector.report_rows`: where everybody is and their health. The slots are looked up again only for another array.
pub(crate) fn report_rows(
    director: &Gd<Object>,
    names: &AnyArray,
    positions: &PackedVector3Array,
    health: PackedFloat64Array,
) {
    if positions.len() != names.len() || health.len() != names.len() {
        godot_error!("GSNpcDirector.report_rows: the columns differ in length");
        return;
    }
    KEYS.with(|k| {
        let Some(mut table) = alive::<GSSimDirectorStress>(director, &k.table) else {
            return;
        };
        let mut slots: PackedInt32Array = read(director, &k.row_slots);
        if slots.len() != names.len()
            || !godot::global::is_same(&director.get(&k.row_names), &names.to_variant())
        {
            let Ok(players) = director.get(&k.players).try_to() else {
                return;
            };
            slots = table.bind_mut().join_rows(players, names.clone());
            let mut director = director.clone();
            write(&mut director, &k.row_names, names.to_variant());
            write(&mut director, &k.row_slots, slots.clone());
        }
        table.bind_mut().report(slots, positions.clone(), health);
    });
}

/// `GSNpcDirector._go_to`. The relax starts its travel count here, or it would end on distance covered in the fight.
fn enter(k: &Keys, director: &mut Gd<Object>, to: i64) {
    let from = read::<i64>(director, &k.phase);
    write(director, &k.phase, to);
    let time = num(director, &k.now);
    write(director, &k.phase_started, time);
    if to == RELAX
        && let Some(mut table) = alive::<GSSimDirectorStress>(director, &k.table)
    {
        table.bind_mut().reset_travel();
    }
    director.emit_signal("phase_changed", vslice![from, to]);
}

fn advance(k: &Keys, director: &Gd<Object>, delta: f64) {
    let (Some(spawner), Some(rules)) = (
        alive::<Object>(director, &k.spawner),
        alive::<Object>(director, &k.rules),
    ) else {
        return;
    };
    if !read::<bool>(director, &k.enabled)
        || alive::<Object>(director, &k.grace).is_some_and(|grace| read::<bool>(&grace, &k.active))
    {
        return;
    }
    let mut director = director.clone();
    let now = num(&director, &k.now) + delta;
    write(&mut director, &k.now, now);
    let mut run = Run {
        k,
        director,
        spawner,
        rules,
        now,
    };
    if run.players() > 0
        && let Some(mut table) = run.table()
    {
        run.count_threats();
        let threats: PackedInt32Array = read(&run.director, &k.threats);
        let of = |name| num(&run.rules, name);
        let (damage, threat, decay) = (
            of(&k.stress_per_damage),
            of(&k.stress_per_threat),
            of(&k.stress_decay),
        );
        table
            .bind_mut()
            .advance(delta, damage, threat, decay, threats);
        if read::<bool>(&run.rules, &k.skill_enabled) {
            table
                .bind_mut()
                .advance_skill(delta, run.rules.to_variant());
        }
    }
    run.pace();
    if read::<bool>(&run.rules, &k.specials_enabled)
        && let Some(mut specials) = alive::<Object>(&run.director, &k.specials)
    {
        let earned =
            num(&specials, &k.budget) + delta / num(&run.rules, &k.special_cooldown_seconds);
        let most = num(&run.rules, &k.special_budget_cap);
        write(&mut specials, &k.budget, earned.min(most));
    }
    // An interval of 0 is every tick, for both.
    if now - num(&run.director, &k.last_spawn) >= num(&run.rules, &k.spawn_interval) {
        write(&mut run.director, &k.last_spawn, now);
        run.spawn();
    }
    if now - num(&run.director, &k.last_reclaim) >= num(&run.rules, &k.reclaim_interval) {
        write(&mut run.director, &k.last_reclaim, now);
        run.reclaim();
    }
}

/// One director with what it reads.
struct Run<'a> {
    k: &'a Keys,
    director: Gd<Object>,
    spawner: Gd<Object>,
    rules: Gd<Object>,
    now: f64,
}

impl Run<'_> {
    fn players(&self) -> usize {
        read_dict(&self.director, &self.k.players).len()
    }

    fn table(&self) -> Option<Gd<GSSimDirectorStress>> {
        alive(&self.director, &self.k.table)
    }

    fn stress(&self) -> f64 {
        if self.players() == 0 {
            return 0.0;
        }
        let worst = read(&self.rules, &self.k.stress_from_worst_player);
        self.table().map_or(0.0, |table| table.bind().stress(worst))
    }

    /// Everybody's position; none without players.
    fn positions(&self) -> PackedVector3Array {
        if self.players() == 0 {
            return PackedVector3Array::new();
        }
        self.table()
            .map_or_else(PackedVector3Array::new, |table| table.bind().positions())
    }

    /// The living NPCs near each player, in the table's order; none counted with the radius off.
    fn count_threats(&mut self) {
        let radius = num(&self.rules, &self.k.stress_threat_radius);
        let counts = if radius <= 0.0 || self.players() == 0 {
            PackedInt32Array::new()
        } else {
            let mut counts = Vec::new();
            crate::crowd::near(&self.spawner, &self.positions(), radius, &mut counts);
            PackedInt32Array::from(counts)
        };
        write(&mut self.director, &self.k.threats, counts);
    }

    fn pace(&mut self) {
        let k = self.k;
        let elapsed = self.now - num(&self.director, &k.phase_started);
        let rule = |name| num(&self.rules, name);
        let to = match read::<i64>(&self.director, &k.phase) {
            BUILD_UP => (self.stress() >= rule(&k.peak_stress)).then_some(SUSTAIN),
            SUSTAIN => (elapsed >= rule(&k.sustain_seconds)).then_some(FADE),
            FADE => (elapsed >= rule(&k.fade_seconds)).then_some(RELAX),
            _ => {
                // Both: time alone attacks a team that stopped to talk, distance alone one that sprints.
                let moved = || {
                    let travelled = match self.table() {
                        Some(table) if self.players() > 0 => table.bind().travel(),
                        _ => 0.0,
                    };
                    travelled >= rule(&k.relax_distance)
                };
                let alarm = rule(&k.relax_break_stress);
                if elapsed >= rule(&k.relax_seconds) && moved() {
                    Some(BUILD_UP)
                } else {
                    (alarm > 0.0 && self.stress() >= alarm).then_some(SUSTAIN)
                }
            }
        };
        if let Some(to) = to {
            if DIRECTOR.own(&self.director) & 2 != 0 {
                self.director.call(&k.go_to, &[to.to_variant()]);
            } else {
                enter(k, &mut self.director, to);
            }
        }
    }

    /// How many enemies the director wants alive.
    fn target(&self) -> i64 {
        let k = self.k;
        let rule = |name| num(&self.rules, name);
        let players = self.players();
        let phase = read::<i64>(&self.director, &k.phase);
        let (peak, relax) = (rule(&k.peak_per_player), rule(&k.relax_per_player));
        let fade = rule(&k.fade_seconds);
        let faded = if phase != FADE {
            0.0
        } else if fade > 0.0 {
            ((num(&self.director, &k.now) - num(&self.director, &k.phase_started)) / fade)
                .clamp(0.0, 1.0)
        } else {
            1.0
        };
        let each = match phase {
            BUILD_UP => rule(&k.build_up_per_player),
            SUSTAIN => peak,
            FADE => peak + (relax - peak) * faded,
            _ => relax,
        };
        let mut wanted = (each * (players as f64).max(1.0)).round() as i64;
        if (phase == SUSTAIN || phase == FADE)
            && players > 0
            && read::<bool>(&self.rules, &k.skill_enabled)
            && let Some(table) = self.table()
        {
            let total = table
                .bind()
                .skilled_total(self.rules.to_variant(), peak, relax, faded);
            wanted = total.round() as i64;
        }
        match read::<i64>(&self.rules, &k.absolute_cap) {
            cap if cap > 0 => wanted.min(cap),
            _ => wanted,
        }
    }

    fn spawn(&mut self) {
        let k = self.k;
        let kinds: Vec<Variant> = read_array(&self.director, &k.population)
            .iter_shared()
            .collect();
        if kinds.is_empty() || self.players() == 0 {
            return;
        }
        let wanted = self.target() - read_dict(&self.spawner, &k.npcs).len() as i64;
        if wanted <= 0 {
            return;
        }
        let burst = match read::<i64>(&self.rules, &k.spawn_burst) {
            most if most > 0 => wanted.min(most),
            _ => wanted,
        };
        let total = read::<i64>(&self.director, &k.total);
        let specials = alive::<Object>(&self.director, &k.specials)
            .filter(|_| read::<bool>(&self.rules, &k.specials_enabled));
        let special: Vec<Variant> = read_array(&self.rules, &k.special_kinds)
            .iter_shared()
            .collect();
        let flat = read::<bool>(&self.spawner, &k.two_dimensional);
        #[cfg(not(all(feature = "npc_ai_think", feature = "senses")))]
        let owner = k.director.to_variant();
        let mut placed = 0i64;
        let mut at = Vector3::ZERO;
        for i in 0..burst {
            let points: PackedVector3Array = read(&self.director, &k.spawn_points);
            let Some(spot) = usize::try_from(self.choice())
                .ok()
                .and_then(|found| points.get(found))
            else {
                let refused = read::<i64>(&self.director, &k.refused) + 1;
                write(&mut self.director, &k.refused, refused);
                break;
            };
            at = spot;
            // In turn, not at random: the weighting is exact.
            let turn = (total + i).rem_euclid(kinds.len() as i64) as usize;
            let mut kind = &kinds[turn];
            if let Some(specials) = &specials
                && special.contains(kind)
            {
                match self.within_budget(specials, &special, &kinds, turn) {
                    Some(other) => kind = other,
                    None => continue,
                }
            }
            #[cfg(all(feature = "npc_ai_think", feature = "senses"))]
            let made = if flat {
                crate::gs_npc::spawning::spawn_2d(
                    &mut self.spawner,
                    kind.to(),
                    Vector2::new(at.x, at.z),
                    k.director.clone(),
                    0.,
                )
                .is_some()
            } else {
                crate::gs_npc::spawning::spawn(
                    &mut self.spawner,
                    kind.to(),
                    at,
                    k.director.clone(),
                    Basis::IDENTITY,
                )
                .is_some()
            };
            #[cfg(not(all(feature = "npc_ai_think", feature = "senses")))]
            let made = if flat {
                let plane = Vector2::new(at.x, at.z).to_variant();
                !self
                    .spawner
                    .call(&k.spawn_2d, &[kind.clone(), plane, owner.clone()])
                    .is_nil()
            } else {
                !self
                    .spawner
                    .call(&k.spawn, &[kind.clone(), at.to_variant(), owner.clone()])
                    .is_nil()
            };
            if !made {
                continue;
            }
            placed += 1;
            if let Some(mut specials) = specials.clone()
                && special.contains(kind)
            {
                let left = (num(&specials, &k.budget) - 1.0).max(0.0);
                write(&mut specials, &k.budget, left);
                let spawned = read::<i64>(&specials, &k.spawned) + 1;
                write(&mut specials, &k.spawned, spawned);
            }
        }
        if placed <= 0 {
            return;
        }
        for (name, more) in [
            (&k.total, placed),
            (&k.spawn_count, placed),
            (&k.wave_count, 1),
        ] {
            let sum = read::<i64>(&self.director, name) + more;
            write(&mut self.director, name, sum);
        }
        self.director
            .emit_signal(&k.wave_spawned, &[at.to_variant(), placed.to_variant()]);
    }

    /// The kind at `turn` if the budget allows one more special, else the next ordinary kind.
    fn within_budget<'v>(
        &self,
        specials: &Gd<Object>,
        special: &[Variant],
        kinds: &'v [Variant],
        turn: usize,
    ) -> Option<&'v Variant> {
        let k = self.k;
        let by_kind = read_dict(&self.spawner, &k.by_kind);
        let out = |kind: &Variant| {
            by_kind
                .get(kind)
                .and_then(|n| n.try_to_relaxed::<i64>().ok())
                .unwrap_or(0)
        };
        let most = read::<i64>(&self.rules, &k.special_max_alive);
        if num(specials, &k.budget) >= 1.0
            && (most <= 0 || special.iter().map(out).sum::<i64>() < most)
        {
            return Some(&kinds[turn]);
        }
        let denied = read::<i64>(specials, &k.denied) + 1;
        write(&mut specials.clone(), &k.denied, denied);
        (0..kinds.len())
            .map(|offset| &kinds[(turn + offset) % kinds.len()])
            .find(|kind| !special.contains(kind))
    }

    /// The map's route, `None` without one.
    fn route(&self) -> Option<Route> {
        let mut flow = alive::<Object>(&self.director, &self.k.flow)?;
        let own = FLOW.own(&flow) != 0;
        let points: PackedVector3Array = read(&flow, &self.k.points);
        let has = if own {
            flow.call(&self.k.has_route, &[]).booleanize()
        } else {
            points.len() >= 2
        };
        has.then_some(Route { flow, own, points })
    }

    /// The index of the point to spawn at, or -1; it counts a point behind the party and leaves its site in `last_site`.
    fn choice(&mut self) -> i64 {
        let k = self.k;
        let points: PackedVector3Array = read(&self.director, &k.spawn_points);
        if points.is_empty() {
            return -1;
        }
        let players = self.positions();
        let route = self.route();
        let party = match &route {
            Some(route) if !players.is_empty() => route.furthest(k, &players),
            _ => 0.0,
        };
        let ahead_of = party + num(&self.rules, &k.spawn_ahead);
        let share = num(&self.rules, &k.behind_fraction);
        let behind = read::<i64>(&self.director, &k.behind);
        let total = read::<i64>(&self.director, &k.total).max(1);
        let allow_behind = share > 0.0 && (behind as f64) < total as f64 * share;
        let sites = read_array(&self.director, &k.sites);
        let use_sites = !sites.is_empty() && sites.len() == points.len();
        let found = if GSSimNpcDirector::scripted(&self.director) {
            let scoring = Scoring::of(self, players, route.clone(), party);
            let own_score = scoring.hooks & 1 != 0;
            let mut best = (f64::NEG_INFINITY, -1);
            for (i, &point) in points.as_slice().iter().enumerate() {
                let site = if use_sites { sites.get(i) } else { None };
                let score = if own_score {
                    let args = [
                        point.to_variant(),
                        site.unwrap_or_default(),
                        use_sites.to_variant(),
                        allow_behind.to_variant(),
                        ahead_of.to_variant(),
                    ];
                    let score = self.director.call(&k.spawn_score, &args);
                    score.try_to().unwrap_or(f64::NEG_INFINITY)
                } else {
                    scoring.score(point, site.as_ref(), allow_behind, ahead_of)
                };
                if score > best.0 {
                    best = (score, i as i64);
                }
            }
            best.1
        } else {
            choose_from(
                &self.director,
                &players,
                party,
                use_sites,
                allow_behind,
                ahead_of,
            )
        };
        let Some(best) = usize::try_from(found).ok().and_then(|i| points.get(i)) else {
            return -1;
        };
        if route.is_some_and(|route| route.at(k, best) < party) {
            write(&mut self.director, &k.behind, behind + 1);
        }
        let site = if use_sites {
            sites.get(found as usize)
        } else {
            None
        };
        write(&mut self.director, &k.last_site, site.unwrap_or_default());
        found
    }

    /// Removes the director's own idle NPCs behind the party along the route: far away is not behind.
    fn reclaim(&mut self) {
        let k = self.k;
        let players = self.positions();
        let Some(route) = self.route().filter(|_| !players.is_empty()) else {
            return;
        };
        let behind_of = route.furthest(k, &players) - num(&self.rules, &k.spawn_max_distance);
        let (ids, places) = resting(&self.spawner);
        if ids.is_empty() {
            return;
        }
        let flows = route.all(k, &PackedVector3Array::from(places));
        for (id, _) in ids
            .iter()
            .zip(flows.as_slice())
            .filter(|&(_, &at)| at < behind_of)
        {
            #[cfg(all(feature = "npc_ai_think", feature = "senses"))]
            crate::gs_npc::events::remove(&mut self.spawner, *id, k.reclaimed.clone());
            #[cfg(not(all(feature = "npc_ai_think", feature = "senses")))]
            self.spawner
                .call(&k.remove, &[id.to_variant(), k.reclaimed.to_variant()]);
        }
    }
}

/// One spawn choice's scan for a director or a flow with a scoring hook of its own: only that hook is asked in script.
struct Scoring<'a> {
    k: &'a Keys,
    director: Gd<Object>,
    /// `SCORING`'s bits: `_spawn_score`, `_distance_to_nearest_player`, `_is_visible_to_any_player`.
    hooks: u32,
    gate: Gate,
    players: PackedVector3Array,
    route: Option<Route>,
    party: f64,
    band: (f64, f64),
    hidden: bool,
    world: Option<Gd<World3D>>,
}

impl<'a> Scoring<'a> {
    fn of(run: &Run<'a>, players: PackedVector3Array, route: Option<Route>, party: f64) -> Self {
        let k = run.k;
        Self {
            k,
            director: run.director.clone(),
            hooks: SCORING.own(&run.director),
            gate: Gate::of(&run.director),
            players,
            route,
            party,
            band: (
                num(&run.rules, &k.spawn_min_distance),
                num(&run.rules, &k.spawn_max_distance),
            ),
            hidden: read(&run.rules, &k.spawn_out_of_sight),
            world: world_of(&run.director.get(&k.spawner)),
        }
    }

    fn nearest(&self, point: Vector3) -> f64 {
        if self.hooks & 2 != 0 {
            let found = self
                .director
                .clone()
                .call(&self.k.nearest, &[point.to_variant()]);
            return found.try_to().unwrap_or(f64::INFINITY);
        }
        nearest_of(self.players.as_slice(), point)
    }

    fn visible(&self, point: Vector3) -> bool {
        if self.hooks & 4 != 0 {
            let found = self
                .director
                .clone()
                .call(&self.k.visible, &[point.to_variant()]);
            return found.booleanize();
        }
        seen(self.world.as_ref(), self.players.as_slice(), point)
    }

    /// How much `point` is wanted, higher is better; minus infinity where the rules or its site forbid it.
    fn score(
        &self,
        point: Vector3,
        site: Option<&Variant>,
        allow_behind: bool,
        ahead_of: f64,
    ) -> f64 {
        let site = site.map_or_else(Site::default, |site| site_row(&self.gate, site));
        if !site.allowed {
            return f64::NEG_INFINITY;
        }
        let band = |own: f64, rule: f64| if own > 0.0 { own } else { rule };
        let least = band(site.min_distance, self.band.0);
        let most = band(site.max_distance, self.band.1);
        let near = self.nearest(point);
        if near < least || near > most {
            return f64::NEG_INFINITY;
        }
        let blocked = match site.sight {
            Sight::Any => self.hidden && self.visible(point),
            Sight::Hidden => self.visible(point),
            Sight::Visible => !self.visible(point),
        };
        if blocked {
            return f64::NEG_INFINITY;
        }
        let score = if let Some(route) = &self.route {
            let at = route.at(self.k, point);
            if at < self.party && !allow_behind {
                return f64::NEG_INFINITY;
            }
            -(at - ahead_of).abs()
        } else {
            -(near - (least + most) * 0.5).abs()
        };
        score + (site.weight - 1.0) * SITE_WEIGHT_METRES
    }
}

/// A `GSNpcDirectorFlow` with a route; asked in script when its class has its own.
#[derive(Clone)]
struct Route {
    flow: Gd<Object>,
    own: bool,
    points: PackedVector3Array,
}

impl Route {
    fn furthest(&self, k: &Keys, players: &PackedVector3Array) -> f64 {
        if self.own {
            let players = players.as_slice().iter();
            return players.map(|&p| self.at(k, p)).fold(0.0, f64::max);
        }
        route_furthest(&self.points, players)
    }

    fn at(&self, k: &Keys, point: Vector3) -> f64 {
        if self.own {
            let found = self.flow.clone().call(&k.flow_of, &[point.to_variant()]);
            return found.try_to_relaxed().unwrap_or(0.0);
        }
        route_flow(&self.points, &[point]).get(0).unwrap_or(0.0)
    }

    fn all(&self, k: &Keys, at: &PackedVector3Array) -> PackedFloat64Array {
        if self.own {
            return at.as_slice().iter().map(|&p| self.at(k, p)).collect();
        }
        route_flow(&self.points, at.as_slice())
    }
}

/// `flow` as a route, with or without points.
fn route_of(k: &Keys, flow: Gd<Object>) -> Route {
    Route {
        own: FLOW.own(&flow) != 0,
        points: read(&flow, &k.points),
        flow,
    }
}

/// `director` outside its tick, for the questions the script passes on. `None` without its rules.
fn asked<R>(director: &Gd<Object>, f: impl FnOnce(&mut Run) -> R) -> Option<R> {
    KEYS.with(|k| {
        let rules = alive::<Object>(director, &k.rules)?;
        let spawner = alive::<Object>(director, &k.spawner).unwrap_or_else(|| director.clone());
        let now = num(director, &k.now);
        Some(f(&mut Run {
            k,
            director: director.clone(),
            spawner,
            rules,
            now,
        }))
    })
}

#[godot_api(secondary)]
impl GSSimNpcDirector {
    /// `GSNpcDirector.tick`, whole.
    #[func]
    fn tick(director: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimNpcDirector.tick");
        KEYS.with(|k| advance(k, &director, delta));
    }

    /// `GSNpcDirectorFlow.flows_of`: how far along each of `at` is, by the flow's own `flow_of` when its class has one.
    #[func]
    fn flows_of(flow: Gd<Object>, at: PackedVector3Array) -> PackedFloat64Array {
        crate::calls::hit("GSSimNpcDirector.flows_of");
        KEYS.with(|k| route_of(k, flow).all(k, &at))
    }

    /// `GSNpcDirectorFlow.furthest_of`: the largest of `flows_of`, 0 with none.
    #[func]
    fn furthest_of(flow: Gd<Object>, at: PackedVector3Array) -> f64 {
        crate::calls::hit("GSSimNpcDirector.furthest_of");
        KEYS.with(|k| route_of(k, flow).furthest(k, &at))
    }

    /// `GSNpcDirector._go_to`, whole.
    #[func]
    fn go_to(mut director: Gd<Object>, to: i64) {
        crate::calls::hit("GSSimNpcDirector.go_to");
        KEYS.with(|k| enter(k, &mut director, to));
    }

    /// `GSNpcDirector.report_rows`, whole.
    #[func]
    fn report_rows(
        director: Gd<Object>,
        names: AnyArray,
        positions: PackedVector3Array,
        health: PackedFloat64Array,
    ) {
        crate::calls::hit("GSSimNpcDirector.report_rows");
        report_rows(&director, &names, &positions, health);
    }

    /// The index of the spawn point `director` would use now, or -1. It counts as used.
    #[func]
    fn choice(director: Gd<Object>) -> i64 {
        crate::calls::hit("GSSimNpcDirector.choice");
        asked(&director, |run| run.choice()).unwrap_or(-1)
    }

    /// `GSNpcDirector._spawn_score`, for an override that calls super: one point's score, minus infinity when refused.
    #[func]
    fn score(
        director: Gd<Object>,
        point: Vector3,
        site: Variant,
        use_sites: bool,
        allow_behind: bool,
        ahead_of: f64,
    ) -> f64 {
        crate::calls::hit("GSSimNpcDirector.score");
        asked(&director, |run| {
            let players = run.positions();
            let route = run.route();
            let party = match &route {
                Some(route) if !players.is_empty() => route.furthest(run.k, &players),
                _ => 0.0,
            };
            Scoring::of(run, players, route, party).score(
                point,
                use_sites.then_some(&site),
                allow_behind,
                ahead_of,
            )
        })
        .unwrap_or(f64::NEG_INFINITY)
    }

    /// How many enemies `director` wants alive now.
    #[func]
    fn target(director: Gd<Object>) -> i64 {
        crate::calls::hit("GSSimNpcDirector.target");
        asked(&director, |run| run.target()).unwrap_or(0)
    }

    /// Fills the director's `_threats`: the living NPCs within the threat radius of each player.
    #[func]
    fn count_threats(director: Gd<Object>) {
        crate::calls::hit("GSSimNpcDirector.count_threats");
        asked(&director, |run| run.count_threats());
    }
}
