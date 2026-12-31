//! `GSRateLimiter.allow`: one token bucket per key, on the script's own fields and buckets, which the native callers in
//! combat and the network share.

use godot::builtin::AnyDictionary;
use godot::classes::Time;
use godot::prelude::*;

use crate::any_dict;
use crate::game_frame::{float, num};

/// A bucket's tokens after the refill since it was last touched, and when that was.
fn refilled(entry: &Variant, now: i64, rate: f64, burst: f64) -> Option<(f64, i64)> {
    let entry = entry.try_to::<VarArray>().ok()?;
    let at = entry.get(1)?.try_to::<i64>().ok()?;
    let tokens = float(&entry.get(0)?) + (now - at) as f64 / 1000.0 * rate;
    Some((tokens.min(burst), at))
}

#[derive(GodotClass)]
#[class(no_init, base = RefCounted)]
pub struct GSSimRateLimit {}

#[godot_api]
impl GSSimRateLimit {
    /// Consumes `cost` tokens of `key` in `limiter` (a `GSRateLimiter`); false means refuse. Buckets idle for long
    /// enough are dropped on the way, at most once per sweep interval.
    #[func]
    fn allow(mut limiter: Gd<Object>, key: Variant, cost: f64) -> bool {
        crate::calls::hit("GSSimRateLimit.allow");
        let now = Time::singleton().get_ticks_msec() as i64;
        let (rate, burst) = (num(&limiter, "rate"), num(&limiter, "burst"));
        let Ok(buckets) = limiter.get("_buckets").try_to::<AnyDictionary>() else {
            return false;
        };
        let sweeps =
            (now - num(&limiter, "_last_sweep_ms") as i64) >= num(&limiter, "sweep_interval_ms") as i64;
        if sweeps {
            limiter.set("_last_sweep_ms", &now.to_variant());
        }
        let cutoff = now - (num(&limiter, "idle_eviction_sec") * 1000.0) as i64;
        any_dict::edit(buckets, |buckets| {
            if sweeps {
                // Only a refilled bucket goes, judged by elapsed time: a bucket is stored as last touched, so one left
                // at 0 tokens would never read as full, and early eviction hands out a burst.
                let idle: Vec<Variant> = buckets
                    .iter_shared()
                    .filter(|(_, entry)| {
                        refilled(entry, now, rate, burst)
                            .is_some_and(|(tokens, at)| at < cutoff && tokens >= burst - 0.001)
                    })
                    .map(|(key, _)| key)
                    .collect();
                for key in idle {
                    buckets.remove(&key);
                }
            }
            let tokens = buckets
                .get(&key)
                .and_then(|entry| refilled(&entry, now, rate, burst))
                .map_or(burst, |(tokens, _)| tokens);
            let allowed = tokens >= cost;
            let left = if allowed { tokens - cost } else { tokens };
            buckets.set(&key, &varray![left, now]);
            allowed
        })
    }
}
