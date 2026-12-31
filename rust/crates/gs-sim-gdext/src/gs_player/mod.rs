//! `GSSimRoster`: GameSpice Player's walk over every seat, once a tick.

use godot::builtin::AnyDictionary;
use godot::prelude::*;
pub(crate) mod death;

use crate::names::{alive, names, read, read_dict};
use crate::stock::Stock;

/// A roster of a game's own may keep its seats itself.
static ROSTER: Stock = Stock::new("gs_player_roster.gd", &["advance"]);

names! {
    Keys {
        disconnected_tick, config, reconnect_window_sec, tick_rate, authoritative, records = "_records", remove,
        timed_out,
    }
}

thread_local! {
    static KEYS: Keys = Keys::default();
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimRoster {}

#[godot_api]
impl GSSimRoster {
    /// `GSPlayerRoster.advance`: removes every held seat of [param roster] whose window is over at [param tick]. Their
    /// keys, sorted.
    #[func]
    fn advance(&self, mut roster: Gd<Object>, tick: i64) -> PackedStringArray {
        crate::calls::hit("GSSimRoster.advance");
        KEYS.with(|k| time_out(k, &mut roster, tick))
    }

    /// `GSPlayerRoster.advance`: the keys, sorted, of the held seats whose `window` ticks are over at `tick`.
    #[func]
    fn expired(&self, records: AnyDictionary, tick: i64, window: i64) -> PackedStringArray {
        crate::calls::hit("GSSimRoster.expired");
        KEYS.with(|k| over(k, &records, tick, window))
    }
}

/// `GSPlayerRoster.advance` for gs-sim's own game ticks.
pub(crate) fn roster_tick(roster: &mut Gd<Object>, tick: i64) {
    if ROSTER.own(roster) != 0 {
        roster.call("advance", &[tick.to_variant()]);
        return;
    }
    KEYS.with(|k| time_out(k, roster, tick));
}

fn time_out(k: &Keys, roster: &mut Gd<Object>, tick: i64) -> PackedStringArray {
    let Some(config) = alive::<Object>(roster, &k.config) else {
        return PackedStringArray::new();
    };
    let rate = read::<i64>(&config, &k.tick_rate).max(1) as f64;
    let window = (read::<f64>(&config, &k.reconnect_window_sec) * rate).round() as i64;
    if window <= 0 || !read::<bool>(roster, &k.authoritative) {
        return PackedStringArray::new();
    }
    let dropped = over(k, &read_dict(roster, &k.records), tick, window);
    for key in dropped.as_slice() {
        roster.call(&k.remove, &[key.to_variant(), k.timed_out.to_variant()]);
    }
    dropped
}

/// The keys, sorted, of the held seats whose `window` ticks are over at `tick`.
fn over(k: &Keys, records: &AnyDictionary, tick: i64, window: i64) -> PackedStringArray {
    let mut keys: Vec<String> = records
        .iter_shared()
        .filter_map(|(key, record)| {
            let record = record.try_to::<Gd<Object>>().ok()?;
            let left: i64 = read(&record, &k.disconnected_tick);
            (left >= 0 && tick - left >= window).then(|| key.stringify().to_string())
        })
        .collect();
    keys.sort_unstable();
    keys.iter().map(GString::from).collect()
}
