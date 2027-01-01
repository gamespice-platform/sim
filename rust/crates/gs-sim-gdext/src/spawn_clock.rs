//! gs-spawn's two clocks: `GSSpawnProtection.advance` (whose protection runs out) and `GSEntitySpawner.advance` (what is
//! due). Both cost a few reads on a tick where nothing ends and nothing is due; the script hears only of a
//! protection's end, and of spawns and losses through its signals.

use godot::builtin::{AnyArray, VariantType};
use godot::prelude::*;

use crate::names::{names, read, read_array, read_dict, write};
use crate::stock::Stock;

mod maker;

/// A game's own ledger may decide its expiry itself.
static PROTECTION: Stock = Stock::new("gs_spawn_protection.gd", &["advance"]);

/// `_first_end` when nobody is protected.
const NEVER: i64 = i64::MAX;

names! {
    Keys {
        advance, until = "_until", first_end = "_first_end", end = "_end", expired, clock = "_clock", enabled,
        server_only, is_authority, phases, phase = "_phase", alive = "_alive", respawn,
        triggers = "_triggers", max_alive, started = "_started", initial_delay,
        next_timer = "_next_timer", interval, count, due = "_due",
    }
}

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// One tick of a `GSSpawnProtection` for gs-sim's own game ticks.
pub(crate) fn protection_tick(ledger: &mut Gd<Object>, tick: i64) {
    if PROTECTION.own(ledger) != 0 {
        ledger.call("advance", &[tick.to_variant()]);
        return;
    }
    KEYS.with(|k| expire(k, ledger, tick));
}

fn expire(k: &Keys, ledger: &mut Gd<Object>, tick: i64) {
    if tick < read(ledger, &k.first_end) {
        return;
    }
    let until = read_dict(ledger, &k.until);
    if until.is_empty() {
        return;
    }
    let mut done = Vec::new();
    let mut next = NEVER;
    for (key, end) in until.iter_shared() {
        let end = end.try_to_relaxed::<i64>().unwrap_or(0);
        if tick >= end {
            done.push(key.stringify());
        } else {
            next = next.min(end);
        }
    }
    write(ledger, &k.first_end, next);
    for key in done {
        let args = [key.to_variant(), k.expired.to_variant(), tick.to_variant()];
        ledger.call(&k.end, &args);
    }
}

/// gs-spawn's protection ledger and entity spawner, one call a tick each.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimSpawnClock {}

#[godot_api]
impl GSSimSpawnClock {
    /// `GSSpawnProtection.advance`: ends everybody's protection in [param ledger] that runs out at [param tick].
    #[func]
    fn protection(&self, mut ledger: Gd<Object>, tick: i64) {
        crate::calls::hit("GSSimSpawnClock.protection");
        KEYS.with(|k| expire(k, &mut ledger, tick));
    }

    /// `GSEntitySpawner.advance`: moves [param spawner]'s clock on by [param delta] seconds and has it spawn what is
    /// due. The entities made.
    #[func]
    fn spawner(&self, mut spawner: Gd<Object>, delta: f64) -> VarArray {
        crate::calls::hit("GSSimSpawnClock.spawner");
        let made = VarArray::new();
        KEYS.with(|k| Due { k, made: &made }.turn(&mut spawner, delta));
        made
    }

    /// [param base] seconds, give or take [param spawner]'s jitter.
    #[func]
    fn delay(&self, spawner: Gd<Object>, base: f64) -> f64 {
        crate::calls::hit("GSSimSpawnClock.delay");
        maker::delay(&spawner, base)
    }
}

struct Due<'a> {
    k: &'a Keys,
    made: &'a VarArray,
}

impl Due<'_> {
    fn turn(&self, s: &mut Gd<Object>, delta: f64) {
        let k = self.k;
        let clock = read::<f64>(s, &k.clock) + delta.max(0.0);
        write(s, &k.clock, clock);
        if !active(k, s) {
            return;
        }
        let alive = read_array(s, &k.alive);
        sweep(s, &alive);
        let most: i64 = read(s, &k.max_alive);
        let room = || (alive.len() as i64) < most;
        let respawn = s.get(&k.respawn).stringify().to_string();
        if respawn == "on_trigger" {
            loop {
                let asked: i64 = read(s, &k.triggers);
                if asked <= 0 || !room() {
                    return;
                }
                write(s, &k.triggers, asked - 1);
                self.spawn(s);
            }
        }
        if !read::<bool>(s, &k.started) {
            if clock < read(s, &k.initial_delay) {
                return;
            }
            write(s, &k.started, true);
            self.next_timer(s, clock);
            for _ in 0..read::<i64>(s, &k.count).min(most) {
                self.spawn(s);
            }
        }
        if respawn == "on_pickup" {
            self.replace(s, clock, room);
        } else if clock >= read(s, &k.next_timer) {
            if room() {
                self.spawn(s);
            }
            self.next_timer(s, clock);
        }
    }

    /// The replacements whose delay is over, the earliest first.
    fn replace(&self, s: &mut Gd<Object>, clock: f64, room: impl Fn() -> bool) {
        let Ok(mut due) = s.get(&self.k.due).try_to::<Array<f64>>() else {
            return;
        };
        while room() {
            let first = due
                .iter_shared()
                .enumerate()
                .min_by(|a, b| a.1.total_cmp(&b.1));
            let Some((at, _)) = first.filter(|&(_, time)| time <= clock) else {
                return;
            };
            due.remove(at);
            self.spawn(s);
        }
    }

    fn next_timer(&self, s: &mut Gd<Object>, clock: f64) {
        let delay = maker::delay(s, read(s, &self.k.interval));
        write(s, &self.k.next_timer, clock + delay);
    }

    fn spawn(&self, s: &mut Gd<Object>) {
        maker::spawn(s, self.made);
    }
}

fn active(k: &Keys, s: &Gd<Object>) -> bool {
    if !read::<bool>(s, &k.enabled)
        || (read::<bool>(s, &k.server_only) && !read::<bool>(s, &k.is_authority))
    {
        return false;
    }
    let phases: PackedStringArray = read(s, &k.phases);
    phases.is_empty() || phases.contains(&read::<GString>(s, &k.phase))
}

/// Takes each entity that was freed behind the spawner's back off its books.
fn sweep(s: &mut Gd<Object>, alive: &AnyArray) {
    let mut at = 0;
    // A handler may drop others, so the list is walked as it is now, and never for longer than it was.
    for _ in 0..alive.len() {
        let Some(entity) = alive.get(at) else {
            return;
        };
        if freed(&entity) {
            maker::freed(s, at);
        } else {
            at += 1;
        }
    }
}

fn freed(entity: &Variant) -> bool {
    entity.get_type() == VariantType::OBJECT
        && !matches!(entity.try_to::<Option<Gd<Object>>>(), Ok(Some(o)) if o.is_instance_valid())
}
