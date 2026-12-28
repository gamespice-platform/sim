//! `GSSimSuspicion`: `GSSuspicion`'s decaying score per player. The config is the script's `GSSuspicionConfig`, read as
//! it is now, except the weight table, which is read once. A [param now] below 0 is the engine's clock.

use std::collections::{HashMap, VecDeque};

use godot::builtin::Dictionary;
use godot::classes::Time;
use godot::prelude::*;

use crate::names::{names, read};

names!(Keys {
    default_weight,
    impossible_weight,
    decay_per_second,
    enabled,
    max_players,
    history_per_player,
    warn_at,
    kick_at,
    ban_at,
});

/// `GSSuspicion.Level`.
const NONE: i64 = 0;
const WARN: i64 = 1;
const KICK: i64 = 2;
const BAN: i64 = 3;

struct Event {
    kind: GString,
    impossible: bool,
    at: f64,
}

impl Event {
    fn to_dict(&self) -> VarDictionary {
        vdict! { "kind" => &self.kind, "impossible" => self.impossible, "at" => self.at }
    }
}

struct Player {
    /// The order players were first seen in, which decides between equal scores.
    order: u64,
    score: f64,
    at: f64,
    level: i64,
    events: i64,
    recent: VecDeque<Event>,
}

impl Player {
    fn recent(&self) -> VarArray {
        self.recent
            .iter()
            .map(|e| e.to_dict().to_variant())
            .collect()
    }
}

/// What the config says about time and levels.
struct Rules {
    decay: f64,
    warn: f64,
    kick: f64,
    ban: f64,
}

impl Rules {
    fn level(&self, score: f64) -> i64 {
        let past = |at: f64| at > 0.0 && score >= at;
        if past(self.ban) {
            BAN
        } else if past(self.kick) {
            KICK
        } else if past(self.warn) {
            WARN
        } else {
            NONE
        }
    }

    fn forgive(&self, p: &mut Player, now: f64) {
        if self.decay > 0.0 {
            p.score = (p.score - (now - p.at) * self.decay).max(0.0);
        }
        p.at = now;
    }

    /// The score and level at [param now].
    fn settle(&self, p: &mut Player, now: f64) {
        self.forgive(p, now);
        p.level = self.level(p.score);
    }
}

fn clock(now: f64) -> f64 {
    if now >= 0.0 {
        now
    } else {
        Time::singleton().get_ticks_msec() as f64 / 1000.0
    }
}

fn number(v: Option<Variant>) -> f64 {
    v.and_then(|v| v.try_to_relaxed::<f64>().ok())
        .unwrap_or_default()
}

fn whole(v: Option<Variant>) -> i64 {
    v.and_then(|v| v.try_to_relaxed::<i64>().ok())
        .unwrap_or_default()
}

/// A stored player, or `None` when a field is missing.
fn stored(v: &Variant, order: u64) -> Option<Player> {
    let d = v.try_to::<AnyDictionary>().ok()?;
    let recent = d.get("recent")?.try_to::<AnyArray>().ok()?;
    let recent = recent.iter_shared().map(|e| {
        let e = crate::any_dict::element(&e);
        Event {
            kind: e
                .get("kind")
                .map(|kind| kind.stringify())
                .unwrap_or_default(),
            impossible: e.get("impossible").is_some_and(|v| v.booleanize()),
            at: number(e.get("at")),
        }
    });
    Some(Player {
        order,
        score: number(Some(d.get("score")?)),
        at: number(Some(d.get("at")?)),
        level: whole(Some(d.get("level")?)),
        events: whole(Some(d.get("events")?)),
        recent: recent.collect(),
    })
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimSuspicion {
    players: HashMap<GString, Player>,
    /// Points by detection name.
    weights: HashMap<GString, f64>,
    seen: u64,
    evicted: i64,
    k: Keys,
}

impl GSSimSuspicion {
    fn rules(&self, config: &Gd<Object>) -> Rules {
        Rules {
            decay: read(config, &self.k.decay_per_second),
            warn: read(config, &self.k.warn_at),
            kick: read(config, &self.k.kick_at),
            ban: read(config, &self.k.ban_at),
        }
    }

    /// The players, first seen first.
    fn in_order(&self) -> Vec<(&GString, &Player)> {
        let mut rows: Vec<_> = self.players.iter().collect();
        rows.sort_unstable_by_key(|(_, p)| p.order);
        rows
    }

    fn evict_lowest(&mut self, rules: &Rules, now: f64) {
        for p in self.players.values_mut() {
            rules.settle(p, now);
        }
        let lowest = self
            .players
            .iter()
            .min_by(|(_, a), (_, b)| a.score.total_cmp(&b.score).then(a.order.cmp(&b.order)))
            .map(|(id, _)| id.clone());
        if let Some(id) = lowest {
            self.players.remove(&id);
            self.evicted += 1;
        }
    }

    fn take_order(&mut self) -> u64 {
        self.seen += 1;
        self.seen
    }
}

/// What `observe` answers: `{score, level, changed}`, typed for the script that holds it.
fn seen(score: f64, level: i64, changed: bool) -> Dictionary<GString, Variant> {
    let mut out = Dictionary::<GString, Variant>::new();
    out.set(&GString::from("score"), &score.to_variant());
    out.set(&GString::from("level"), &level.to_variant());
    out.set(&GString::from("changed"), &changed.to_variant());
    out
}

#[godot_api]
impl GSSimSuspicion {
    /// `GSSuspicionConfig.weight_table()`: detection name to points.
    #[func]
    fn set_weights(&mut self, table: AnyDictionary) {
        crate::calls::hit("GSSimSuspicion.set_weights");
        self.weights = table
            .iter_shared()
            .map(|(kind, points)| (kind.stringify(), number(Some(points))))
            .collect();
    }

    /// Adds one detection: `{score, level, changed}`, or nothing for an empty id.
    #[func]
    fn observe(
        &mut self,
        config: Gd<Object>,
        player: Variant,
        kind: StringName,
        impossible: bool,
        now: f64,
    ) -> Dictionary<GString, Variant> {
        crate::calls::hit("GSSimSuspicion.observe");
        if !read::<bool>(&config, &self.k.enabled) {
            return seen(0.0, NONE, false);
        }
        let id = player.stringify();
        if id.is_empty() {
            return Dictionary::new();
        }
        let now = clock(now);
        let rules = self.rules(&config);
        let kind = GString::from(&kind);
        let points = self.weights.get(&kind).copied().unwrap_or_else(|| {
            read(
                &config,
                if impossible {
                    &self.k.impossible_weight
                } else {
                    &self.k.default_weight
                },
            )
        });
        let keep: i64 = read(&config, &self.k.history_per_player);
        if !self.players.contains_key(&id) {
            let most: i64 = read(&config, &self.k.max_players);
            if most > 0 && self.players.len() as i64 >= most {
                self.evict_lowest(&rules, now);
            }
        }
        let order = self.take_order();
        let p = self.players.entry(id).or_insert_with(|| Player {
            order,
            score: 0.0,
            at: now,
            level: NONE,
            events: 0,
            recent: VecDeque::new(),
        });
        let before = p.level;
        rules.forgive(p, now);
        p.score += points;
        p.level = rules.level(p.score);
        p.events += 1;
        p.recent.push_back(Event {
            kind,
            impossible,
            at: now,
        });
        if keep > 0 && p.recent.len() as i64 > keep {
            p.recent.pop_front();
        }
        seen(p.score, p.level, p.level != before)
    }

    /// The score at [param now]; 0 for a player never seen.
    #[func]
    fn score(&mut self, config: Gd<Object>, player: Variant, now: f64) -> f64 {
        crate::calls::hit("GSSimSuspicion.score");
        let rules = self.rules(&config);
        self.players.get_mut(&player.stringify()).map_or(0.0, |p| {
            rules.settle(p, clock(now));
            p.score
        })
    }

    /// The level at [param now].
    #[func]
    fn level(&mut self, config: Gd<Object>, player: Variant, now: f64) -> i64 {
        crate::calls::hit("GSSimSuspicion.level");
        let rules = self.rules(&config);
        self.players.get_mut(&player.stringify()).map_or(NONE, |p| {
            rules.settle(p, clock(now));
            p.level
        })
    }

    #[func]
    fn events(&self, player: Variant) -> i64 {
        crate::calls::hit("GSSimSuspicion.events");
        self.players
            .get(&player.stringify())
            .map_or(0, |p| p.events)
    }

    /// The newest detections, oldest first: `[{kind, impossible, at}]`.
    #[func]
    fn history(&self, player: Variant) -> VarArray {
        crate::calls::hit("GSSimSuspicion.history");
        self.players
            .get(&player.stringify())
            .map(Player::recent)
            .unwrap_or_default()
    }

    /// Clears the score and the detections, not their count.
    #[func]
    fn reset(&mut self, player: Variant) {
        crate::calls::hit("GSSimSuspicion.reset");
        if let Some(p) = self.players.get_mut(&player.stringify()) {
            p.score = 0.0;
            p.level = NONE;
            p.recent.clear();
        }
    }

    /// `{id: {score, at, level, events, recent}}`.
    #[func]
    fn to_dict(&self) -> VarDictionary {
        crate::calls::hit("GSSimSuspicion.to_dict");
        let mut out = VarDictionary::new();
        for (id, p) in self.in_order() {
            let row = vdict! {
                "score" => p.score,
                "at" => p.at,
                "level" => p.level,
                "events" => p.events,
                "recent" => &p.recent(),
            };
            out.set(id, &row);
        }
        out
    }

    /// Takes [method to_dict]'s answer in place of what is held; how many entries were no player.
    #[func]
    fn load_dict(&mut self, data: AnyDictionary) -> i64 {
        crate::calls::hit("GSSimSuspicion.load_dict");
        self.players.clear();
        let mut skipped = 0;
        for (id, entry) in data.iter_shared() {
            let order = self.take_order();
            match stored(&entry, order) {
                Some(p) => {
                    self.players.insert(id.stringify(), p);
                }
                None => skipped += 1,
            }
        }
        skipped
    }

    #[func]
    fn forget(&mut self, player: Variant) {
        crate::calls::hit("GSSimSuspicion.forget");
        self.players.remove(&player.stringify());
    }

    #[func]
    fn size(&self) -> i64 {
        crate::calls::hit("GSSimSuspicion.size");
        self.players.len() as i64
    }

    /// Players dropped to stay inside `max_players`.
    #[func]
    fn evicted(&self) -> i64 {
        crate::calls::hit("GSSimSuspicion.evicted");
        self.evicted
    }

    /// The [param n] highest scores (0: all) at [param now], worst first: `[{id, score, level}]`.
    #[func]
    fn top(&mut self, config: Gd<Object>, n: i64, now: f64) -> VarArray {
        crate::calls::hit("GSSimSuspicion.top");
        let (rules, now) = (self.rules(&config), clock(now));
        for p in self.players.values_mut() {
            rules.settle(p, now);
        }
        let mut rows = self.in_order();
        rows.sort_by(|(_, a), (_, b)| b.score.total_cmp(&a.score));
        if n > 0 {
            rows.truncate(n as usize);
        }
        rows.iter()
            .map(|(id, p)| {
                vdict! { "id" => *id, "score" => p.score, "level" => p.level }.to_variant()
            })
            .collect()
    }
}
