//! `GSSimFcRetier`: which tick rate a solo server should run for what its ticks cost (`game/fc_tick_retier.gd`, which
//! holds the cvars and applies a change).

use std::cell::RefCell;

use godot::prelude::*;

use crate::fc_tick::{float, int, object};

/// Ticks kept for the cost percentile (about 15 s at 66 Hz, 46 s at 22 Hz).
const RING: usize = 1024;
/// A tick cost at or under this share of the one that forced a step down lifts its hold early, once per player count.
const RELIEF: f64 = 0.65;
/// A player count this share (and at least this many) away from the one the ring was filled at makes its ticks stale.
const STALE_SHARE: f64 = 0.25;
const STALE_PLAYERS: i64 = 4;
const LONG_AGO: f64 = 1.0e9;

/// The server's `sv_retier*` cvars, read once a decision.
struct Knobs {
    enabled: bool,
    min_sec: f64,
    over_sec: f64,
    headroom: f64,
    up_sec: f64,
    retry_sec: f64,
    cap: i64,
    rungs: Vec<i64>,
}

impl Knobs {
    fn of(retier: &Gd<Object>, rungs: Vec<i64>) -> Self {
        Knobs {
            enabled: retier.get("enabled").booleanize(),
            min_sec: float(&retier.get("min_sec")),
            over_sec: float(&retier.get("over_sec")),
            headroom: float(&retier.get("headroom")),
            up_sec: float(&retier.get("up_sec")),
            retry_sec: float(&retier.get("retry_sec")),
            cap: int(&retier.get("cap")),
            rungs,
        }
    }

    fn fits(&self, cost: f64, rate: i64) -> bool {
        cost <= self.headroom / rate.max(1) as f64
    }
}

/// What a decision is asked about.
struct Asked {
    players: i64,
    current: i64,
    over: bool,
    dt: f64,
    cost: f64,
}

struct Retier {
    ring: Vec<i32>,
    at: usize,
    since: f64,
    over_for: f64,
    up_for: f64,
    ceiling: i64,
    ceiling_age: f64,
    players: i64,
    /// The player count the ring's ticks were measured at.
    ring_players: i64,
    down_cost: f64,
    eased: bool,
    downs: i64,
    map: i64,
    /// Whether the first step up on this map is still to come.
    fresh: bool,
}

impl Default for Retier {
    fn default() -> Self {
        Retier {
            ring: Vec::with_capacity(RING),
            at: 0,
            since: LONG_AGO,
            over_for: 0.0,
            up_for: 0.0,
            ceiling: 0,
            ceiling_age: 0.0,
            players: -1,
            ring_players: -1,
            down_cost: 0.0,
            eased: false,
            downs: 0,
            map: 0,
            fresh: false,
        }
    }
}

/// What the ladder said: a rate (0 to stay), or that the tier table decides.
enum Said {
    Rate(i64),
    Table,
}

impl Retier {
    fn note(&mut self, usec: i32) {
        if self.ring.len() < RING {
            self.ring.push(usec);
        } else {
            self.ring[self.at] = usec;
        }
        self.at = (self.at + 1) % RING;
    }

    fn forget_ticks(&mut self) {
        self.ring.clear();
        self.at = 0;
    }

    fn cost(&self, current: i64, quantile: f64) -> f64 {
        let n = self.ring.len();
        if (n as i64) < 4 * current.max(1) || n < 16 {
            return -1.0;
        }
        let mut sorted = self.ring.clone();
        let at = ((n as f64 * quantile) as usize).min(n - 1);
        let (_, held, _) = sorted.select_nth_unstable(at);
        f64::from(*held) * 0.000_001
    }

    fn on_map(&mut self, map: i64) {
        if map == self.map {
            return;
        }
        self.fresh = self.map != 0;
        self.map = map;
        if !self.fresh {
            return;
        }
        self.since = LONG_AGO;
        self.over_for = 0.0;
        self.up_for = 0.0;
        self.ceiling = 0;
        self.downs = 0;
        self.eased = false;
        self.forget_ticks();
    }

    /// A changed player count drops the hold; one far from the ring's makes its ticks stale. False when it did.
    fn count_kept(&mut self, players: i64) -> bool {
        if players == self.players {
            return true;
        }
        self.players = players;
        self.ceiling = 0;
        self.downs = 0;
        self.eased = false;
        self.over_for = 0.0;
        self.up_for = 0.0;
        if self.ring_players < 0 {
            self.ring_players = players;
            return true;
        }
        let far = STALE_PLAYERS.max((self.ring_players as f64 * STALE_SHARE) as i64);
        if (players - self.ring_players).abs() < far {
            return true;
        }
        self.fresh = self.fresh || players < self.ring_players;
        self.ring_players = players;
        self.forget_ticks();
        false
    }

    fn step(&mut self, mut asked: Asked, knobs: &Knobs) -> Said {
        self.since += asked.dt;
        self.ceiling_age += asked.dt;
        if !self.count_kept(asked.players) {
            asked.cost = -1.0;
        }
        if !knobs.rungs.is_empty() && asked.cost >= 0.0 {
            asked.over = !knobs.fits(asked.cost, asked.current);
        }
        if knobs.over_sec > 0.0 && asked.over {
            self.over_for += asked.dt;
        } else {
            self.over_for = 0.0;
        }
        if !knobs.enabled || (knobs.min_sec > 0.0 && self.since < knobs.min_sec) {
            return Said::Rate(0);
        }
        if knobs.rungs.is_empty() {
            return Said::Table;
        }
        // The table is not consulted: a rate chosen without a measured cost is a guess.
        if asked.cost < 0.0 {
            return Said::Rate(0);
        }
        if knobs.over_sec > 0.0 && self.over_for >= knobs.over_sec {
            return Said::Rate(self.down(&asked, knobs));
        }
        self.lift_hold(asked.cost, knobs);
        Said::Rate(self.up(&asked, knobs))
    }

    /// The highest rung under the current rate that fits, else the lowest there is.
    fn down(&mut self, asked: &Asked, knobs: &Knobs) -> i64 {
        self.over_for = 0.0;
        let mut target = 0;
        for &rate in knobs.rungs.iter().filter(|&&rate| rate < asked.current) {
            target = rate;
            if knobs.fits(asked.cost, rate) {
                break;
            }
        }
        if target > 0 {
            self.fresh = false;
            self.ceiling = target;
            self.ceiling_age = 0.0;
            self.down_cost = asked.cost;
            self.downs += 1;
        }
        target
    }

    fn lift_hold(&mut self, cost: f64, knobs: &Knobs) {
        let doubled = 2.0f64.powf((self.downs - 1).max(0) as f64);
        if self.ceiling > 0
            && knobs.retry_sec > 0.0
            && self.ceiling_age >= knobs.retry_sec * doubled
        {
            self.ceiling = 0;
        }
        if self.ceiling > 0 && !self.eased && cost <= self.down_cost * RELIEF {
            self.eased = true;
            self.ceiling = 0;
        }
    }

    fn up(&mut self, asked: &Asked, knobs: &Knobs) -> i64 {
        let held = |rate: i64| self.ceiling != 0 && knobs.retry_sec > 0.0 && rate > self.ceiling;
        let best = knobs.rungs.iter().copied().find(|&rate| {
            rate > asked.current
                && (knobs.cap <= 0 || rate <= knobs.cap)
                && knobs.fits(asked.cost, rate)
                && !held(rate)
        });
        let Some(best) = best.filter(|_| knobs.up_sec > 0.0 && !asked.over) else {
            self.up_for = 0.0;
            return 0;
        };
        self.up_for += asked.dt;
        let wait = if self.fresh && knobs.over_sec > 0.0 {
            knobs.up_sec.min(knobs.over_sec)
        } else {
            knobs.up_sec
        };
        if self.up_for < wait {
            return 0;
        }
        self.up_for = 0.0;
        self.fresh = false;
        best
    }

    /// The table-only step: the rate the table names, one tier down while ticks stay over their length.
    fn table(
        &mut self,
        want: i64,
        lower: impl FnOnce() -> i64,
        current: i64,
        knobs: &Knobs,
    ) -> i64 {
        if knobs.over_sec > 0.0 && self.over_for >= knobs.over_sec {
            let lower = lower();
            if lower < current {
                self.ceiling = lower;
            }
            self.over_for = 0.0;
        }
        let mut want = want;
        if self.ceiling > 0 {
            want = want.min(self.ceiling);
        }
        if knobs.cap > 0 {
            want = want.min(knobs.cap);
        }
        want
    }
}

/// The lowest and highest rate the game runs (`FcGame`'s constants).
fn limits(retier: &Gd<Object>) -> (i64, i64) {
    let rate = |name| object(retier, "FcGame").map_or(0, |game| int(&game.get(name)));
    (rate("MIN_TICK_RATE"), rate("MAX_TICK_RATE"))
}

/// The ladder's rates, highest first, only those the game can run.
fn parse(spec: &str, low: i64, high: i64) -> Vec<i64> {
    let mut out: Vec<i64> = spec
        .split(',')
        .filter_map(|part| part.trim().parse().ok())
        .filter(|rate| (low..=high).contains(rate))
        .collect();
    out.sort_unstable_by(|a, b| b.cmp(a));
    out.dedup();
    out
}

/// `solo_tick_tiers` as gs-server's `GSTickTiers` reads it: `players<=32:66,<=64:33,else:22`, first match wins.
/// Anything that does not parse makes the whole table empty, which is "off".
#[derive(Default)]
struct Tiers {
    rows: Vec<(i64, i64)>,
    fallback: i64,
}

impl Tiers {
    /// The slowest rate a table may name (`GSTickTiers.MIN_RATE`).
    const MIN_RATE: i64 = 15;

    fn of(spec: &str) -> Self {
        Self::read(spec).unwrap_or_default()
    }

    fn read(spec: &str) -> Option<Self> {
        let mut out = Tiers::default();
        let mut last = -1;
        for raw in spec.split(',').filter(|part| !part.is_empty()) {
            let part = raw.trim().to_lowercase();
            let part = part.strip_prefix("players").unwrap_or(&part).trim();
            let (head, rate) = part
                .split_once(':')
                .map_or(("else", part), |(head, rate)| (head.trim(), rate.trim()));
            let rate: i64 = rate.parse().ok()?;
            if rate < Self::MIN_RATE {
                return None;
            }
            if head == "else" || head == "*" {
                if out.fallback != 0 {
                    return None;
                }
                out.fallback = rate;
                continue;
            }
            let limit: i64 = head.strip_prefix("<=")?.trim().parse().ok()?;
            if limit <= last || out.fallback != 0 {
                return None;
            }
            last = limit;
            out.rows.push((limit, rate));
        }
        Some(out)
    }

    /// The rate for `players`; `stock` when the table is off, has no row for them or names a rate outside `runs`.
    fn rate(&self, players: i64, stock: i64, runs: (i64, i64)) -> i64 {
        let row = self.rows.iter().find(|(limit, _)| players <= *limit);
        let rate = row.map_or(self.fallback, |(_, rate)| *rate);
        if rate > 0 && (runs.0..=runs.1).contains(&rate) {
            rate
        } else {
            stock
        }
    }

    /// The next lower rate the table names under `current`, no lower than `low`; `current` when there is none.
    fn lower(&self, current: i64, low: i64) -> i64 {
        let rates = self.rows.iter().map(|(_, rate)| *rate);
        rates
            .chain([self.fallback])
            .filter(|rate| *rate > 0 && *rate < current && *rate >= low)
            .max()
            .unwrap_or(current)
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcRetier {
    state: RefCell<Retier>,
}

impl GSSimFcRetier {
    /// The costs of `costs` from `from` on; returns their sum.
    pub(crate) fn note_costs(&self, costs: &[i32]) -> i64 {
        let mut state = self.state.borrow_mut();
        for &usec in costs {
            state.note(usec);
        }
        costs.iter().map(|&usec| i64::from(usec)).sum()
    }
}

#[godot_api]
impl GSSimFcRetier {
    /// One tick's cost in microseconds.
    #[func]
    fn note_usec(&self, usec: i32) {
        crate::calls::hit("GSSimFcRetier.note_usec");
        self.state.borrow_mut().note(usec);
    }

    /// The [param quantile] tick cost in seconds since the rate last changed, -1 until [param current] has had 4 s of ticks.
    #[func]
    pub(crate) fn cost_sec(&self, current: i64, quantile: f64) -> f64 {
        crate::calls::hit("GSSimFcRetier.cost_sec");
        self.state.borrow().cost(current, quantile)
    }

    /// The rates of [param spec] that [param retier]'s game can run, highest first.
    #[func]
    fn rungs(&self, retier: Gd<Object>, spec: GString) -> Array<i64> {
        crate::calls::hit("GSSimFcRetier.rungs");
        let (low, high) = limits(&retier);
        parse(&spec.to_string(), low, high).into_iter().collect()
    }

    /// Forgets what the last map cost when [param map] (its instance id) is a new one: a map too heavy for 66 Hz held
    /// every later map at 22 Hz.
    #[func]
    pub(crate) fn note_map(&self, map: i64) {
        crate::calls::hit("GSSimFcRetier.note_map");
        self.state.borrow_mut().on_map(map);
    }

    /// One decision for [param retier], the script with the cvars. [param asked] is players, the rate now, the default
    /// rate, whether ticks are over their length (1), the seconds passed, and the cost in seconds (-1 unknown). Returns
    /// the rate to move to, 0 to stay.
    #[func]
    pub(crate) fn step(
        &self,
        retier: Gd<Object>,
        spec: Variant,
        asked: PackedFloat64Array,
    ) -> i64 {
        crate::calls::hit("GSSimFcRetier.step");
        let &[players, current, default_rate, over, dt, cost] = asked.as_slice() else {
            return 0;
        };
        let current = current as i64;
        let (low, high) = limits(&retier);
        let knobs = Knobs::of(&retier, parse(&retier.get("ladder").to_string(), low, high));
        let asked = Asked {
            players: players as i64,
            current,
            over: over > 0.0,
            dt,
            cost,
        };
        let said = self.state.borrow_mut().step(asked, &knobs);
        if let Said::Rate(rate) = said {
            return rate;
        }
        let tiers = Tiers::of(&spec.to_string());
        let want = tiers.rate(players as i64, default_rate as i64, (low, high));
        let lower = || tiers.lower(current, low);
        let want = self.state.borrow_mut().table(want, lower, current, &knobs);
        if want == current || want < low {
            0
        } else {
            want
        }
    }

    /// For a suite: the rate `spec` names for [param players] ([param default_rate] when it is off or names one the game
    /// cannot run), and the next lower rate it names under [param current].
    #[func]
    fn tier_rates(
        &self,
        retier: Gd<Object>,
        spec: GString,
        players: i64,
        default_rate: i64,
        current: i64,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimFcRetier.tier_rates");
        let (low, high) = limits(&retier);
        let tiers = Tiers::of(&spec.to_string());
        PackedInt64Array::from([
            tiers.rate(players, default_rate, (low, high)),
            tiers.lower(current, low),
        ])
    }

    /// The rate just moved: the waits start over, and with [param forget] the old rate's ticks are dropped.
    #[func]
    fn moved(&self, forget: bool) {
        crate::calls::hit("GSSimFcRetier.moved");
        let mut state = self.state.borrow_mut();
        state.since = 0.0;
        if forget {
            state.over_for = 0.0;
            state.up_for = 0.0;
            state.forget_ticks();
        }
    }

    /// For a suite: how many ticks are held, the rate no step up passes (0 none), and the step downs at this count.
    #[func]
    fn held(&self) -> PackedInt64Array {
        crate::calls::hit("GSSimFcRetier.held");
        let state = self.state.borrow();
        PackedInt64Array::from([state.ring.len() as i64, state.ceiling, state.downs])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn knobs() -> Knobs {
        Knobs {
            enabled: true,
            min_sec: 0.0,
            over_sec: 10.0,
            headroom: 0.8,
            up_sec: 30.0,
            retry_sec: 120.0,
            cap: 0,
            rungs: parse("22,66,33,44,5,33", 10, 128),
        }
    }

    #[test]
    fn a_rung_fits_under_its_headroom() {
        assert_eq!(knobs().rungs, [66, 44, 33, 22]);
        assert!(knobs().fits(0.012, 66) && !knobs().fits(0.013, 66));
    }

    #[test]
    fn a_tier_table_is_read_whole_or_not_at_all() {
        let tiers = Tiers::of("players<=32:66,<=64:33,else:22");
        let rates = [4, 33, 65].map(|players| tiers.rate(players, 50, (10, 128)));
        assert_eq!(rates, [66, 33, 22]);
        assert_eq!([tiers.lower(66, 10), tiers.lower(22, 10)], [33, 22]);
        for broken in ["", "garbage", "<=8:66,<=4:33", "<=8:5", "else:33,else:22"] {
            assert_eq!(Tiers::of(broken).rate(65, 66, (10, 128)), 66);
        }
    }

    #[test]
    fn dear_ticks_step_to_the_highest_rung_that_fits() {
        let mut state = Retier::default();
        let mut got = 0;
        for _ in 0..12 {
            let asked = Asked {
                players: 64,
                current: 66,
                over: false,
                dt: 1.0,
                cost: 0.021,
            };
            if let Said::Rate(rate) = state.step(asked, &knobs()) {
                got = got.max(rate);
            }
        }
        assert_eq!((got, state.ceiling), (33, 33));
    }
}
