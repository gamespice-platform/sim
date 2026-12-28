//! `GSSimEffects` and `GSSimHazardPool`: the ticks of GameSpice Effects' `GSEffectManager` and `GSHazardPool`. Each call
//! walks everybody, writes the numbers that move every tick, and returns what happened for the script to announce.

use std::collections::HashSet;

use godot::builtin::{AnyArray, AnyDictionary, VarArray};
use godot::prelude::*;
use gs_sim_players::hazard::Profile;

use crate::any_dict;
use crate::names::{held, names, read, write};

names!(Keys {
    // GSEffectState, GSEffectInstance, GSEffectDef
    instances,
    def,
    expires_at,
    next_periodic,
    damage_per_tick,
    heal_per_tick,
    tick_interval,
    // GSDowned
    state,
    health,
    reviver,
    helpers,
    progress,
    // GSEffectRules
    downed_revive_radius,
    downed_revive_scales,
    downed_revive_ticks,
    downed_bleed_per_tick,
    temp_decay_per_tick,
    temp_grace_ticks,
    // GSHazardProfile
    kind,
    dps_start,
    ramp_seconds,
    slow_factor,
    grow_seconds,
    start_fraction,
    amount_mult,
    reach,
});

const NEVER: i64 = i64::MAX;

const DOWN: i64 = 1;
const REVIVING: i64 = 2;

const LEAVE: i64 = 0;
const MOVED: i64 = 1;
const INTERRUPTED: i64 = 2;
const REVIVED: i64 = 3;
const DEAD: i64 = 4;

/// Who may still reach whom this tick; a position is asked for once an entity.
struct Reach {
    radius: f64,
    position_fn: Callable,
    at: std::collections::HashMap<i64, Vector3>,
}

impl Reach {
    fn place(&mut self, entity: i64) -> Vector3 {
        if let Some(at) = self.at.get(&entity) {
            return *at;
        }
        let at = self
            .position_fn
            .call(&[entity.to_variant()])
            .try_to()
            .unwrap_or(Vector3::ZERO);
        self.at.insert(entity, at);
        at
    }

    fn holds(&mut self, by: i64, entity: i64) -> bool {
        if self.radius <= 0.0 || !self.position_fn.is_valid() {
            return true;
        }
        let (a, b) = (self.place(by), self.place(entity));
        f64::from(a.distance_to(b)) <= self.radius
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimEffects {
    keys: Keys,
}

#[godot_api]
impl GSSimEffects {
    #[constant]
    const LEAVE: i64 = LEAVE;
    #[constant]
    const MOVED: i64 = MOVED;
    #[constant]
    const INTERRUPTED: i64 = INTERRUPTED;
    #[constant]
    const REVIVED: i64 = REVIVED;
    #[constant]
    const DEAD: i64 = DEAD;

    /// Every effect with something to do on [param tick]: `[next due tick, entity, state, instance, expired, ...]`, in
    /// the order to apply it. A pulse's next tick is written here; the instance is left on its state either way.
    #[func]
    fn due(&self, states: AnyDictionary, tick: i64) -> VarArray {
        crate::calls::hit("GSSimEffects.due");
        let k = &self.keys;
        let mut next = NEVER;
        let mut out = VarArray::new();
        out.push(&NEVER.to_variant());
        for (entity, state) in states.iter_shared() {
            let Ok(of) = state.try_to::<Gd<Object>>() else {
                continue;
            };
            let Ok(instances) = of.get(&k.instances).try_to::<AnyArray>() else {
                continue;
            };
            for i in (0..instances.len()).rev() {
                let item = instances.at(i);
                let Ok(mut inst) = item.try_to::<Gd<Object>>() else {
                    continue;
                };
                let expires: i64 = read(&inst, &k.expires_at);
                if expires >= 0 && tick >= expires {
                    for v in [&entity, &state, &item, &true.to_variant()] {
                        out.push(v);
                    }
                    continue;
                }
                if expires >= 0 {
                    next = next.min(expires);
                }
                let Some(def) = held::<Object>(&inst, &k.def) else {
                    continue;
                };
                let periodic = read::<f64>(&def, &k.damage_per_tick) > 0.0
                    || read::<f64>(&def, &k.heal_per_tick) > 0.0;
                if !periodic {
                    continue;
                }
                let mut pulse: i64 = read(&inst, &k.next_periodic);
                if tick >= pulse {
                    pulse = tick + read::<i64>(&def, &k.tick_interval).max(1);
                    write(&mut inst, &k.next_periodic, pulse);
                    for v in [&entity, &state, &item, &false.to_variant()] {
                        out.push(v);
                    }
                }
                next = next.min(pulse);
            }
        }
        out.set(0, &next.to_variant());
        out
    }

    /// One tick of everybody who is down: progress and bleeding are written here; the answer is `entity, event, by`
    /// for each thing the script must do, in order.
    #[func]
    fn downed(
        &self,
        downed: AnyDictionary,
        rules: Gd<Object>,
        position_fn: Callable,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimEffects.downed");
        let k = &self.keys;
        let mut out = PackedInt64Array::new();
        let mut rows: Vec<(i64, Gd<Object>, i64)> = Vec::new();
        for (entity, d) in downed.iter_shared() {
            if let (Ok(entity), Ok(d)) = (entity.try_to::<i64>(), d.try_to::<Gd<Object>>()) {
                let state: i64 = read(&d, &k.state);
                if state == DOWN || state == REVIVING {
                    rows.push((entity, d, state));
                }
            }
        }
        if rows.is_empty() {
            return out;
        }
        let mut down: HashSet<i64> = rows.iter().map(|r| r.0).collect();
        let mut reach = Reach {
            radius: read(&rules, &k.downed_revive_radius),
            position_fn,
            at: Default::default(),
        };
        let scales: bool = read(&rules, &k.downed_revive_scales);
        let needed: i64 = read(&rules, &k.downed_revive_ticks);
        let bleed: f64 = read(&rules, &k.downed_bleed_per_tick);
        let mut say = |entity: i64, event: i64, by: i64| {
            for v in [entity, event, by] {
                out.push(v);
            }
        };
        for (entity, mut d, state) in rows {
            if state == REVIVING {
                // Tested every tick, not trusted: a reviver who died, walked away or went down must stop, and a game
                // that only cancels from its death handler has one path to get wrong.
                let reviver: i64 = read(&d, &k.reviver);
                let helpers: Vec<i64> = d
                    .get(&k.helpers)
                    .try_to::<AnyArray>()
                    .map(|a| a.iter_shared().filter_map(|h| h.try_to().ok()).collect())
                    .unwrap_or_default();
                let mut left = 0_i64;
                for &helper in helpers.iter().rev() {
                    if down.contains(&helper) || !reach.holds(helper, entity) {
                        say(entity, LEAVE, helper);
                    } else {
                        left += 1;
                    }
                }
                let reviver_down = down.contains(&reviver);
                let mut gone = reviver_down || !reach.holds(reviver, entity);
                if gone && left > 0 {
                    // The reviver went, somebody else is still holding: they carry on.
                    say(entity, LEAVE, reviver);
                    left -= 1;
                    gone = false;
                }
                if gone {
                    say(
                        entity,
                        if reviver_down { INTERRUPTED } else { MOVED },
                        reviver,
                    );
                } else {
                    let progress =
                        read::<f64>(&d, &k.progress) + if scales { (1 + left) as f64 } else { 1.0 };
                    write(&mut d, &k.progress, progress);
                    if progress >= needed as f64 {
                        say(entity, REVIVED, 0);
                        down.remove(&entity);
                        continue;
                    }
                }
            }
            // Intended: the pool drains while a revive is under way too. A revive is a 5 s hold against a 90 s pool, so
            // the drain costs a rescuer almost nothing, but it makes starting one in the last seconds a gamble, and
            // since a cancelled revive throws its progress away, pausing the pool would let anyone start, stop and
            // retry for free. A revive that completes never bleeds on the tick it finishes.
            let health = read::<f64>(&d, &k.health) - bleed;
            write(&mut d, &k.health, health);
            if health <= 0.0 {
                say(entity, DEAD, 0);
                down.remove(&entity);
            }
        }
        out
    }

    /// One tick of temporary health: [param temp] is written here; the answer is who lost how much, entity to amount.
    #[func]
    fn temp(
        &self,
        temp: AnyDictionary,
        at: AnyDictionary,
        tick: i64,
        rules: Gd<Object>,
    ) -> VarDictionary {
        crate::calls::hit("GSSimEffects.temp");
        let decay: f64 = read(&rules, &self.keys.temp_decay_per_tick);
        let grace: i64 = read(&rules, &self.keys.temp_grace_ticks);
        let mut took = VarDictionary::new();
        if decay <= 0.0 {
            return took;
        }
        let since = any_dict::read(at);
        any_dict::edit(temp, |temp| {
            let have: Vec<(Variant, f64)> = temp
                .iter_shared()
                .filter_map(|(k, v)| v.try_to_relaxed::<f64>().ok().map(|v| (k, v)))
                .filter(|(_, v)| *v > 0.0)
                .collect();
            for (entity, have) in have {
                let given: i64 = since
                    .get(&entity)
                    .and_then(|v| v.try_to_relaxed().ok())
                    .unwrap_or(0);
                if tick - given < grace {
                    continue;
                }
                let take = decay.min(have);
                temp.set(&entity, &(have - take).to_variant());
                took.set(&entity, &take.to_variant());
            }
        });
        took
    }
}

names!(AreaKeys {
    at,
    radius,
    until,
    since,
    amount,
    owner,
    profile,
    paid_by,
});

struct Area {
    id: Variant,
    row: VarDictionary,
    profile: Gd<Object>,
}

/// The pool's hooks, asked once an area (`occupants`) and once a victim (`victim_key`, when the game sets one).
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimHazardPool {
    keys: Keys,
    area: AreaKeys,
}

#[godot_api]
impl GSSimHazardPool {
    /// One tick of every puddle. Expired ones leave [param areas]; [param held] is `[stood, slow]`, rewritten for who
    /// stands in one now. Answers `id, victim, amount, owner, kind` a payment, with an amount of -1 for a puddle ended.
    #[func]
    fn tick(
        &self,
        areas: VarDictionary,
        held: VarArray,
        now: f64,
        delta: f64,
        occupants: Callable,
        victim_key: Callable,
    ) -> VarArray {
        crate::calls::hit("GSSimHazardPool.tick");
        let (mut areas, mut out) = (areas, VarArray::new());
        let (mut stood, mut slow) = (
            any_dict::element(&held.at(0)),
            any_dict::element(&held.at(1)),
        );
        let mut live: Vec<Area> = Vec::new();
        let mut ended: Vec<Variant> = Vec::new();
        for (id, row) in areas.iter_shared() {
            let row = any_dict::element(&row);
            if number(&row, &self.area.until) <= now {
                ended.push(id);
            } else if let Some(Ok(profile)) = row.get(&self.area.profile).map(|p| p.try_to()) {
                live.push(Area { id, row, profile });
            }
        }
        for id in ended {
            areas.remove(&id);
            push(
                &mut out,
                [
                    id,
                    Variant::nil(),
                    (-1.0_f64).to_variant(),
                    0_i64.to_variant(),
                    StringName::default().to_variant(),
                ],
            );
        }
        let before = stood.duplicate_shallow();
        stood.clear();
        slow.clear();
        if !occupants.is_valid() {
            return out;
        }
        for mut area in live {
            self.soak(
                &mut area,
                [now, delta],
                [&occupants, &victim_key],
                &before,
                [&mut stood, &mut slow],
                &mut out,
            );
        }
        out
    }
}

impl GSSimHazardPool {
    /// Everybody in one puddle: how long they have stood, how slow they go and what it pays them.
    fn soak(
        &self,
        area: &mut Area,
        [now, delta]: [f64; 2],
        [occupants, victim_key]: [&Callable; 2],
        before: &VarDictionary,
        [stood, slow]: [&mut VarDictionary; 2],
        out: &mut VarArray,
    ) {
        let (k, a) = (&self.keys, &self.area);
        let p = Profile {
            dps_start: read(&area.profile, &k.dps_start),
            ramp_seconds: read(&area.profile, &k.ramp_seconds),
            tick_interval: read(&area.profile, &k.tick_interval),
            slow_factor: read(&area.profile, &k.slow_factor),
            grow_seconds: read(&area.profile, &k.grow_seconds),
            start_fraction: read(&area.profile, &k.start_fraction),
        };
        let radius = p.radius(
            number(&area.row, &a.radius),
            now - number(&area.row, &a.since),
        );
        let at = area.row.get(&a.at).unwrap_or_default();
        let reach: f64 = read(&area.profile, &k.reach);
        let Ok(inside) = occupants
            .call(&[at, radius.to_variant(), reach.to_variant()])
            .try_to::<AnyArray>()
        else {
            return;
        };
        if inside.is_empty() {
            return;
        }
        let full = number(&area.row, &a.amount) * read::<f64>(&area.profile, &k.amount_mult);
        let owner = area.row.get(&a.owner).unwrap_or_default();
        let kind = area.profile.get(&k.kind);
        let mut paid = area.row.get(&a.paid_by).map(|v| any_dict::element(&v));
        for victim in inside.iter_shared() {
            let key = if victim_key.is_valid() {
                victim_key.call(std::slice::from_ref(&victim))
            } else {
                victim.clone()
            };
            let time = keyed(before, &key, 0.0) + delta;
            stood.set(&key, &time.to_variant());
            slow.set(
                &key,
                &keyed(slow, &key, 1.0).min(p.slow_factor).to_variant(),
            );
            let owed = paid.as_ref().map_or(0.0, |d| keyed(d, &key, 0.0));
            let (due, owed) = p.pay(p.rate(full, time), owed, delta);
            if p.tick_interval > 0.0 {
                // Payments are per puddle and victim: the clock is the puddle's.
                let book = paid.get_or_insert_with(|| {
                    let book = VarDictionary::new();
                    area.row.set(&a.paid_by, &book.to_variant());
                    book
                });
                book.set(&key, &owed.to_variant());
            }
            if let Some(due) = due {
                push(
                    out,
                    [
                        area.id.clone(),
                        victim,
                        due.to_variant(),
                        owner.clone(),
                        kind.clone(),
                    ],
                );
            }
        }
    }
}

fn number(row: &VarDictionary, name: &StringName) -> f64 {
    row.get(name)
        .and_then(|v| v.try_to_relaxed().ok())
        .unwrap_or(0.0)
}

fn keyed(d: &VarDictionary, key: &Variant, or: f64) -> f64 {
    d.get(key)
        .and_then(|v| v.try_to_relaxed().ok())
        .unwrap_or(or)
}

fn push(out: &mut VarArray, row: [Variant; 5]) {
    for v in &row {
        out.push(v);
    }
}
