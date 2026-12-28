//! `GSSimRoster`: GameSpice Player's walk over every seat, once a tick.

use godot::builtin::AnyDictionary;
use godot::prelude::*;

use crate::names::{names, read};

names!(Keys { disconnected_tick });

thread_local! {
    static KEYS: Keys = Keys::default();
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimRoster {}

#[godot_api]
impl GSSimRoster {
    /// `GSPlayerRoster.advance`: the keys, sorted, of the held seats whose `window` ticks are over at `tick`.
    #[func]
    fn expired(&self, records: AnyDictionary, tick: i64, window: i64) -> PackedStringArray {
        crate::calls::hit("GSSimRoster.expired");
        let mut keys: Vec<String> = KEYS.with(|names| {
            records
                .iter_shared()
                .filter_map(|(key, record)| {
                    let record = record.try_to::<Gd<Object>>().ok()?;
                    let left: i64 = read(&record, &names.disconnected_tick);
                    (left >= 0 && tick - left >= window).then(|| key.stringify().to_string())
                })
                .collect()
        });
        keys.sort_unstable();
        keys.iter().map(GString::from).collect()
    }
}
