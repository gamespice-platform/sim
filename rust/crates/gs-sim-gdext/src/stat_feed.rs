//! `GSSimStatFeed`: gs-stats' `GSStatsEventFeed` between a hit and the tally. A shot or a hit is read off its object,
//! its players and cells are looked up, and every reading goes into `GSSimStatTally` here. The feed's script is asked
//! who somebody is once per player, and the tracker's takes the first reading of a player and breakdown after their
//! totals were written out.

mod kill;

use std::collections::HashMap;

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::Time;
use godot::prelude::*;
use gs_sim_rank::stat_tally::Offer;

use crate::any_dict::element;
use crate::assists::{GSSimAssists, Who};
use crate::names::names;
use crate::stat_tally::GSSimStatTally;
use crate::stock::Stock;

names!(K {
    attacker,
    victim,
    weapon_id,
    damages,
    penetrations,
    hit_anyone,
    health_lost,
    hit_group,
    lethal,
    context,
    unknown,
    generic,
    wall,
    body,
    ricochet,
    shots,
    hits,
    hitzone_hits,
    hitzone_damage,
    hitzone_kills,
    hitzone_side_hits,
    penetration_hits,
    penetration_damage,
    penetration_kills,
    penetration_passes,
    penetration_cost,
    tracker,
    is_bot,
    _key,
    _open,
    refused,
    record_later,
    log_events,
    _tally,
    sim,
});

thread_local! {
    static K: K = K::default();
}

fn k<R>(f: impl FnOnce(&K) -> R) -> R {
    K.with(f)
}

/// `StringName(str(v))`.
pub(crate) fn name_of(v: &Variant) -> StringName {
    if v.is_nil() {
        return StringName::default();
    }
    v.try_to::<StringName>()
        .unwrap_or_else(|_| StringName::from(&v.stringify()))
}

fn number(v: &Variant) -> f64 {
    v.try_to::<f64>()
        .or_else(|_| v.try_to::<i64>().map(|n| n as f64))
        .unwrap_or(0.0)
}

fn object(v: &Variant) -> Option<Gd<Object>> {
    v.try_to::<Gd<Object>>().ok()
}

/// Seconds on the engine's clock.
pub(crate) fn now() -> f64 {
    Time::singleton().get_ticks_msec() as f64 / 1000.0
}

/// A breakdown: its sort (`h`it, `p`enetration, `w`all, `s`hot, `t`otal) and its words.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Cell {
    sort: char,
    weapon: StringName,
    part: StringName,
    side: StringName,
}

impl Cell {
    /// The name the tracker keeps this breakdown's cells under.
    fn tag(&self) -> String {
        let Self {
            sort,
            weapon,
            part,
            side,
        } = self;
        match self.sort {
            't' => String::new(),
            's' => format!("{sort}\n{weapon}"),
            'h' if *side != StringName::default() => {
                format!("{sort}\n{weapon}\n{part}\n{side}")
            }
            _ => format!("{sort}\n{weapon}\n{part}"),
        }
    }

    /// The axes the tracker breaks the reading down by. The joint ones are what lets the site show one weapon's
    /// zones: separate cells cannot be crossed.
    fn dims(&self) -> VarDictionary {
        let mut out = VarDictionary::new();
        let mut put = |axis: &str, word: String| out.set(axis, word.as_str());
        let (weapon, part) = (self.weapon.to_string(), self.part.to_string());
        match self.sort {
            's' => put("weapon", weapon),
            'w' => {
                put("weapon_material", format!("{weapon}.{part}"));
                put("material", part);
            }
            'p' => {
                put("weapon", weapon);
                put("kind", part);
            }
            'h' => {
                put("weapon_zone", format!("{weapon}.{part}"));
                if self.side != StringName::default() {
                    put("weapon_side", format!("{weapon}.{}", self.side));
                    put("side", self.side.to_string());
                }
                put("weapon", weapon);
                put("zone", part);
            }
            _ => {}
        }
        out
    }
}

/// A player as the feed's script names them. `slot` is their place in the tally, -1 before it gave one.
#[derive(Clone)]
struct Person {
    key: StringName,
    bot: bool,
    slot: i64,
}

/// The stats of a game that counts its shots and damage by player and nothing else.
struct Totals {
    fired: StringName,
    hit: StringName,
    dealt: StringName,
    taken: StringName,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimStatFeed {
    /// The script feed, which owns this object: by id, or neither would ever be freed.
    host: Option<InstanceId>,
    tally: Option<Gd<GSSimStatTally>>,
    people: HashMap<i64, Person>,
    kinds: HashMap<(Cell, StringName), i64>,
    batched: bool,
    /// The end-of-frame apply is on its way.
    owed: bool,
    shots: bool,
    only: Option<AnyDictionary>,
    totals: Option<Totals>,
    assists: Option<Gd<GSSimAssists>>,
}

/// One event's shooter while its readings are filed.
struct Filing {
    this: Gd<GSSimStatFeed>,
    host: Gd<Object>,
    tracker: Gd<Object>,
    id: Variant,
    who: Person,
}

impl Filing {
    /// None for the world and for whoever the script gives no key.
    fn of(this: &Gd<GSSimStatFeed>, id: &Variant) -> Option<Self> {
        let host = this.bind().host()?;
        let tracker = tracker_of(&host)?;
        let who = person(this, &host, id)?;
        (who.key != StringName::default()).then(|| Self {
            this: this.clone(),
            host,
            tracker,
            id: id.clone(),
            who,
        })
    }

    fn file(&mut self, cell: &Cell, stat: &StringName, value: f64) -> bool {
        let known = {
            let feed = self.this.bind();
            feed.kinds
                .get(&(cell.clone(), stat.clone()))
                .copied()
                .zip(feed.tally.clone())
        };
        match known {
            Some((kind, mut tally)) => {
                let why = tally.bind_mut().offer_now(self.who.slot, kind, value, now);
                match why {
                    Offer::Held => {
                        self.owe();
                        return true;
                    }
                    Offer::Ask => {}
                    refused => {
                        self.tracker.emit_signal(
                            &k(|k| k.refused.clone()),
                            &[
                                self.who.key.to_variant(),
                                stat.to_variant(),
                                refused.why().to_variant(),
                            ],
                        );
                        return false;
                    }
                }
            }
            None => {}
        }
        self.cold(cell, stat, value)
    }

    /// The tracker's script takes the reading and gives the totals their starts; what it keeps is kept here too.
    fn cold(&mut self, cell: &Cell, stat: &StringName, value: f64) -> bool {
        let key = self.who.key.to_variant();
        if !FEED.extends(&self.host)
            || FEED.own(&self.host) & 2 != 0
            || !self
                .tracker
                .get("_players")
                .to::<VarDictionary>()
                .contains_key(&key)
        {
            self.host
                .call(&k(|k| k._open.clone()), &[key.clone(), self.id.clone()]);
        }
        let tag = cell.tag().to_variant();
        let dims = cell.dims();
        let filed = crate::stat_tally::tracker::later(
            &mut self.tracker,
            &self.who.key,
            stat,
            value,
            &dims,
            &tag.stringify(),
        )
        .unwrap_or_else(|| {
            self.tracker
                .call(
                    &k(|k| k.record_later.clone()),
                    vslice![key, *stat, value, dims, tag],
                )
                .booleanize()
        });
        self.keep(cell, stat, tag);
        self.owe();
        filed
    }

    /// Remembers the tally's handles, unless the tracker holds nothing back (or not this counter).
    fn keep(&mut self, cell: &Cell, stat: &StringName, tag: Variant) {
        self.who.slot = -1;
        let (tally, logs) = k(|k| (k._tally.clone(), k.log_events.clone()));
        if self.tracker.get(&logs).booleanize() {
            return;
        }
        let Some(held) = object(&self.tracker.get(&tally)) else {
            return;
        };
        let sim = k(|k| k.sim.clone());
        let Ok(sums) = held.get(&sim).try_to::<Gd<GSSimStatTally>>() else {
            return;
        };
        let (slot, kind) =
            crate::stat_tally::tracker::handles(&held, &self.who.key, stat, &tag.stringify());
        self.who.slot = slot;
        let mut feed = self.this.bind_mut();
        feed.tally = Some(sums);
        if kind >= 0 {
            feed.kinds.insert((cell.clone(), stat.clone()), kind);
        }
        if let Ok(id) = self.id.try_to::<i64>() {
            feed.people.insert(id, self.who.clone());
        }
    }

    /// A game that does not apply per tick gets its `recorded` signals at the end of the frame.
    fn owe(&mut self) {
        {
            let mut feed = self.this.bind_mut();
            if feed.batched || feed.owed {
                return;
            }
            feed.owed = true;
        }
        self.this.call_deferred("apply", &[]);
    }

    fn total(&mut self, stat: &StringName, value: f64) {
        if self.who.bot {
            return;
        }
        let cell = Cell {
            sort: 't',
            weapon: StringName::default(),
            part: StringName::default(),
            side: StringName::default(),
        };
        self.file(&cell, stat, value);
    }

    /// One event, `amount` of it when there is any, and one more when it killed.
    fn event(&mut self, cell: &Cell, stats: [&StringName; 3], amount: f64, killed: bool) -> bool {
        let mut ok = self.file(cell, stats[0], 1.0);
        if amount > 0.0 {
            ok = self.file(cell, stats[1], amount) && ok;
        }
        if killed {
            ok = self.file(cell, stats[2], 1.0) && ok;
        }
        ok
    }
}

static FEED: Stock = Stock::new("gs_stats_event_feed.gd", &["_key", "_open", "actor"]);

/// The tracker the feed's script files with, while there is one.
fn tracker_of(host: &Gd<Object>) -> Option<Gd<Object>> {
    object(&host.get(&k(|k| k.tracker.clone()))).filter(|t| t.is_instance_valid())
}

fn person(this: &Gd<GSSimStatFeed>, host: &Gd<Object>, id: &Variant) -> Option<Person> {
    if id.is_nil() {
        return None;
    }
    let number = id.try_to::<i64>().ok();
    if let Some(known) = number.and_then(|n| this.bind().people.get(&n).cloned()) {
        return Some(known);
    }
    let said = if FEED.extends(host) && FEED.own(host) & 1 == 0 {
        let callback = host.get("key_of").to::<Callable>();
        if callback.is_valid() {
            callback.call(std::slice::from_ref(id))
        } else {
            id.stringify().to_variant()
        }
    } else {
        host.clone()
            .call(&k(|k| k._key.clone()), std::slice::from_ref(id))
    };
    let asked = host.get(&k(|k| k.is_bot.clone())).try_to::<Callable>();
    let who = Person {
        key: name_of(&said),
        bot: asked.is_ok_and(|f| f.is_valid() && f.call(std::slice::from_ref(id)).booleanize()),
        slot: -1,
    };
    if let Some(n) = number {
        this.clone().bind_mut().people.insert(n, who.clone());
    }
    Some(who)
}

fn weapon(name: &StringName) -> StringName {
    if *name == StringName::default() {
        k(|k| k.unknown.clone())
    } else {
        name.clone()
    }
}

/// Whether the shot did damage to anybody: `GSShot.hit_anyone`, asked of an object that keeps no damages.
fn hit_anyone(shot: &mut Gd<Object>) -> bool {
    match shot.get(&k(|k| k.damages.clone())).try_to::<AnyArray>() {
        Ok(damages) => {
            let lost = k(|k| k.health_lost.clone());
            damages
                .iter_shared()
                .filter_map(|d| object(&d))
                .any(|d| number(&d.get(&lost)) > 0.0)
        }
        Err(_) => {
            let name = k(|k| k.hit_anyone.clone());
            shot.has_method(&name) && shot.call(&name, &[]).booleanize()
        }
    }
}

/// What a hit is filed by.
struct Hit {
    attacker: Variant,
    victim: Variant,
    weapon: StringName,
    lost: f64,
    lethal: bool,
    context: VarDictionary,
}

impl Hit {
    fn read(damage: &Gd<Object>) -> Self {
        k(|k| Self {
            attacker: damage.get(&k.attacker),
            victim: damage.get(&k.victim),
            weapon: name_of(&damage.get(&k.weapon_id)),
            lost: number(&damage.get(&k.health_lost)),
            lethal: damage.get(&k.lethal).booleanize(),
            context: element(&damage.get(&k.context)),
        })
    }

    fn told(&self, key: &str) -> Variant {
        self.context.get(key).unwrap_or_default()
    }
}

impl GSSimStatFeed {
    fn host(&self) -> Option<Gd<Object>> {
        Gd::<Object>::try_from_instance_id(self.host?).ok()
    }

    fn follows(&self, id: &Variant) -> bool {
        self.only.as_ref().is_none_or(|only| only.contains_key(id))
    }

    fn file_outcome(this: &Gd<Self>, shooter: &Variant, by: &StringName, hit: bool) -> bool {
        if !this.bind().shots {
            let tracker = this.bind().host().as_ref().and_then(tracker_of);
            let declared = tracker.is_some_and(|tracker| {
                crate::stat_tally::tracker::declared(&tracker, &k(|k| k.shots.clone()))
            });
            if !declared {
                return false;
            }
            this.clone().bind_mut().shots = true;
        }
        let Some(mut filing) = Filing::of(this, shooter) else {
            return false;
        };
        let cell = Cell {
            sort: 's',
            weapon: weapon(by),
            part: StringName::default(),
            side: StringName::default(),
        };
        let (shots, hits) = k(|k| (k.shots.clone(), k.hits.clone()));
        let ok = filing.file(&cell, &shots, 1.0);
        if hit {
            return filing.file(&cell, &hits, 1.0) && ok;
        }
        ok
    }

    fn file_wall(
        this: &Gd<Self>,
        shooter: &Variant,
        by: &StringName,
        material: StringName,
        cost: f64,
    ) -> bool {
        if material == StringName::default() {
            return false;
        }
        let Some(mut filing) = Filing::of(this, shooter) else {
            return false;
        };
        let cell = Cell {
            sort: 'w',
            weapon: weapon(by),
            part: material,
            side: StringName::default(),
        };
        let (passes, costs) = k(|k| (k.penetration_passes.clone(), k.penetration_cost.clone()));
        filing.event(&cell, [&passes, &costs, &passes], cost, false)
    }

    /// The shooter of a hit on somebody else.
    fn against(this: &Gd<Self>, shooter: &Variant, victim: &Variant) -> Option<Filing> {
        if victim.is_nil() {
            return None;
        }
        let filing = Filing::of(this, shooter)?;
        let hurt = person(this, &filing.host, victim)?;
        (hurt.key != filing.who.key).then_some(filing)
    }

    fn file_penetration(this: &Gd<Self>, hit: &Hit, kind: StringName) -> bool {
        if kind == StringName::default() {
            return false;
        }
        let Some(mut filing) = Self::against(this, &hit.attacker, &hit.victim) else {
            return false;
        };
        let cell = Cell {
            sort: 'p',
            weapon: weapon(&hit.weapon),
            part: kind,
            side: StringName::default(),
        };
        let (hits, damage, kills) = k(|k| {
            (
                k.penetration_hits.clone(),
                k.penetration_damage.clone(),
                k.penetration_kills.clone(),
            )
        });
        filing.event(&cell, [&hits, &damage, &kills], hit.lost, hit.lethal)
    }

    fn file_zone(this: &Gd<Self>, hit: &Hit, zone: StringName, side: StringName) -> bool {
        if zone == StringName::default() {
            return false;
        }
        let Some(mut filing) = Self::against(this, &hit.attacker, &hit.victim) else {
            return false;
        };
        let mut cell = Cell {
            sort: 'h',
            weapon: weapon(&hit.weapon),
            part: zone,
            side: StringName::default(),
        };
        let (hits, damage, kills, sides) = k(|k| {
            (
                k.hitzone_hits.clone(),
                k.hitzone_damage.clone(),
                k.hitzone_kills.clone(),
                k.hitzone_side_hits.clone(),
            )
        });
        let ok = filing.event(&cell, [&hits, &damage, &kills], hit.lost, hit.lethal);
        if side == StringName::default() {
            return ok;
        }
        cell.side = side;
        filing.file(&cell, &sides, 1.0) && ok
    }

    /// A round that crossed a wall or a body first, or bounced.
    fn read_penetration(this: &Gd<Self>, hit: &Hit) -> bool {
        let bounced = number(&hit.told("ricochet")) as i64 > 0;
        if number(&hit.told("penetrated")) as i64 <= 0 && !bounced {
            return false;
        }
        let kind = k(|k| {
            if bounced {
                k.ricochet.clone()
            } else if hit.told("wallbang").booleanize() {
                k.wall.clone()
            } else {
                k.body.clone()
            }
        });
        Self::file_penetration(this, hit, kind)
    }

    /// A trace that met no hitbox has no zone.
    fn read_zone(this: &Gd<Self>, damage: &Gd<Object>, hit: &Hit) -> bool {
        let (zone, generic) = k(|k| (name_of(&damage.get(&k.hit_group)), k.generic.clone()));
        if zone == generic {
            return false;
        }
        Self::file_zone(this, hit, zone, name_of(&hit.told("hit_side")))
    }

    fn read_walls(this: &Gd<Self>, shot: &Gd<Object>) -> i64 {
        let (attacker, by, walls) = k(|k| {
            (
                shot.get(&k.attacker),
                name_of(&shot.get(&k.weapon_id)),
                shot.get(&k.penetrations),
            )
        });
        let Ok(walls) = walls.try_to::<AnyArray>() else {
            return 0;
        };
        let mut filed = 0;
        for wall in walls.iter_shared() {
            let wall = element(&wall);
            let told = |key: &str| wall.get(key).unwrap_or_default();
            let cost = number(&told("cost"));
            filed += i64::from(Self::file_wall(
                this,
                &attacker,
                &by,
                name_of(&told("material")),
                cost,
            ));
        }
        filed
    }
}

#[godot_api]
impl GSSimStatFeed {
    #[constant]
    const API: i64 = 2;

    /// The script feed this works for; it must own this object. It has a `tracker` and an `is_bot` and answers `_key`
    /// and `_open`.
    #[func]
    fn serve(&mut self, host: Gd<Object>) {
        crate::calls::hit("GSSimStatFeed.serve");
        self.host = Some(host.instance_id());
        self.forget();
    }

    /// With it the game applies the tracker's held readings every tick; without, the end of the frame does.
    #[func]
    fn set_batched(&mut self, on: bool) {
        crate::calls::hit("GSSimStatFeed.set_batched");
        self.batched = on;
    }

    /// Players or the tally changed: everything is asked again.
    #[func]
    fn forget(&mut self) {
        crate::calls::hit("GSSimStatFeed.forget");
        self.people.clear();
        self.kinds.clear();
        self.tally = None;
        self.shots = false;
    }

    /// For [method shot] and [method damage]: whom they count (the game's own table of players, read live) and the
    /// plain counters a shot, a hit, damage dealt and damage taken go into. Bots get no plain counters.
    #[func]
    fn follow(
        &mut self,
        players: AnyDictionary,
        fired: StringName,
        hit: StringName,
        dealt: StringName,
        taken: StringName,
    ) {
        crate::calls::hit("GSSimStatFeed.follow");
        self.only = Some(players);
        self.totals = Some(Totals {
            fired,
            hit,
            dealt,
            taken,
        });
    }

    /// The store [method damage] notes assists in.
    #[func]
    fn assist(&mut self, store: Option<Gd<GSSimAssists>>) {
        crate::calls::hit("GSSimStatFeed.assist");
        self.assists = store;
    }

    #[func(gd_self)]
    fn apply(this: Gd<Self>) {
        crate::calls::hit("GSSimStatFeed.apply");
        this.clone().bind_mut().owed = false;
        let host = this.bind().host();
        if let Some(mut tracker) = host.as_ref().and_then(tracker_of) {
            crate::stat_tally::tracker::announce(&mut tracker);
        }
    }

    /// Everything a resolved shot counts for: the target of a game's `shot_resolved`.
    #[func(gd_self)]
    fn shot(this: Gd<Self>, shot: Variant) {
        crate::calls::hit("GSSimStatFeed.shot");
        let Some(mut shot) = object(&shot) else {
            return;
        };
        let (attacker, by) = k(|k| (shot.get(&k.attacker), name_of(&shot.get(&k.weapon_id))));
        if !this.bind().follows(&attacker) {
            return;
        }
        let hit = hit_anyone(&mut shot);
        let totals = this
            .bind()
            .totals
            .as_ref()
            .map(|t| (t.fired.clone(), t.hit.clone()));
        if let Some((fired, landed)) = totals
            && let Some(mut filing) = Filing::of(&this, &attacker)
        {
            filing.total(&fired, 1.0);
            if hit {
                filing.total(&landed, 1.0);
            }
        }
        Self::file_outcome(&this, &attacker, &by, hit);
        Self::read_walls(&this, &shot);
    }

    /// Everything a landed hit counts for: the target of a game's `damage_applied`.
    #[func(gd_self)]
    fn damage(this: Gd<Self>, damage: Variant) {
        crate::calls::hit("GSSimStatFeed.damage");
        let Some(damage) = object(&damage) else {
            return;
        };
        let hit = Hit::read(&damage);
        if hit.lost <= 0.0 {
            return;
        }
        let totals = this
            .bind()
            .totals
            .as_ref()
            .map(|t| (t.dealt.clone(), t.taken.clone()));
        let hurt_follows = this.bind().follows(&hit.victim);
        if let Some((_, taken)) = &totals
            && hurt_follows
            && let Some(mut filing) = Filing::of(&this, &hit.victim)
        {
            filing.total(taken, hit.lost);
        }
        // Damage to oneself is not damage dealt, or rocket jumping would top the board.
        if hit.attacker == hit.victim || !this.bind().follows(&hit.attacker) {
            return;
        }
        if let Some((dealt, _)) = &totals
            && let Some(mut filing) = Filing::of(&this, &hit.attacker)
        {
            filing.total(dealt, hit.lost);
        }
        Self::read_penetration(&this, &hit);
        Self::read_zone(&this, &damage, &hit);
        let store = this.bind().assists.clone();
        if let Some(mut store) = store {
            store.bind_mut().hurts.note(
                Who::of(&hit.attacker),
                Who::of(&hit.victim),
                hit.lost,
                now(),
            );
        }
    }

    /// A shot fired and whether it landed; how many counters were filed (0 to 2).
    #[func(gd_self)]
    pub(crate) fn outcome_of(this: Gd<Self>, shot: Variant) -> i64 {
        crate::calls::hit("GSSimStatFeed.outcome_of");
        let Some(mut shot) = object(&shot) else {
            return 0;
        };
        let (attacker, by) = k(|k| (shot.get(&k.attacker), name_of(&shot.get(&k.weapon_id))));
        let hit = hit_anyone(&mut shot);
        match (Self::file_outcome(&this, &attacker, &by, hit), hit) {
            (false, _) => 0,
            (true, false) => 1,
            (true, true) => 2,
        }
    }

    /// The walls a shot crossed; how many were filed.
    #[func(gd_self)]
    pub(crate) fn walls_of(this: Gd<Self>, shot: Variant) -> i64 {
        crate::calls::hit("GSSimStatFeed.walls_of");
        object(&shot).map_or(0, |shot| Self::read_walls(&this, &shot))
    }

    #[func(gd_self)]
    pub(crate) fn penetration_of(this: Gd<Self>, damage: Variant) -> bool {
        crate::calls::hit("GSSimStatFeed.penetration_of");
        object(&damage).is_some_and(|d| Self::read_penetration(&this, &Hit::read(&d)))
    }

    #[func(gd_self)]
    pub(crate) fn zone_of(this: Gd<Self>, damage: Variant) -> bool {
        crate::calls::hit("GSSimStatFeed.zone_of");
        object(&damage).is_some_and(|d| Self::read_zone(&this, &d, &Hit::read(&d)))
    }

    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn hit(
        this: Gd<Self>,
        shooter: Variant,
        victim: Variant,
        weapon: Variant,
        zone: Variant,
        amount: Variant,
        killed: bool,
        side: Variant,
    ) -> bool {
        crate::calls::hit("GSSimStatFeed.hit");
        let hit = Hit {
            attacker: shooter,
            victim,
            weapon: name_of(&weapon),
            lost: number(&amount),
            lethal: killed,
            context: VarDictionary::new(),
        };
        Self::file_zone(&this, &hit, name_of(&zone), name_of(&side))
    }

    #[func(gd_self)]
    fn penetration(
        this: Gd<Self>,
        shooter: Variant,
        victim: Variant,
        weapon: Variant,
        kind: Variant,
        amount: Variant,
        killed: bool,
    ) -> bool {
        crate::calls::hit("GSSimStatFeed.penetration");
        let hit = Hit {
            attacker: shooter,
            victim,
            weapon: name_of(&weapon),
            lost: number(&amount),
            lethal: killed,
            context: VarDictionary::new(),
        };
        Self::file_penetration(&this, &hit, name_of(&kind))
    }

    #[func(gd_self)]
    fn wall(
        this: Gd<Self>,
        shooter: Variant,
        weapon: Variant,
        material: Variant,
        cost: Variant,
    ) -> bool {
        crate::calls::hit("GSSimStatFeed.wall");
        Self::file_wall(
            &this,
            &shooter,
            &name_of(&weapon),
            name_of(&material),
            number(&cost),
        )
    }

    #[func(gd_self)]
    fn outcome(this: Gd<Self>, shooter: Variant, weapon: Variant, landed: bool) -> bool {
        crate::calls::hit("GSSimStatFeed.outcome");
        Self::file_outcome(&this, &shooter, &name_of(&weapon), landed)
    }
}
