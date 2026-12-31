//! `GSSimRandom`: gs-core's `GSRandomStream.mix4` (the shot scatter's draw) as one call where the script makes a
//! call per mix and per shift. splitmix64's finaliser on the script's wrapping 64-bit ints, so bit-identical.

use godot::prelude::*;
pub(crate) mod stream;

pub(crate) const GAMMA: u64 = 0x9E37_79B9_7F4A_7C15;
const MIX_A: u64 = 0xBF58_476D_1CE4_E5B9;
const MIX_B: u64 = 0x94D0_49BB_1331_11EB;

pub(crate) fn mix(x: u64) -> u64 {
    let mut z = x.wrapping_add(GAMMA);
    z = (z ^ (z >> 30)).wrapping_mul(MIX_A);
    z = (z ^ (z >> 27)).wrapping_mul(MIX_B);
    z ^ (z >> 31)
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimRandom {}

#[godot_api]
impl GSSimRandom {
    /// `GSRandomStream.mix4(a, b, c, d)`. No state: safe from any thread.
    #[func]
    fn mix4(&self, a: i64, b: i64, c: i64, d: i64) -> i64 {
        crate::calls::hit("GSSimRandom.mix4");
        mix4(a, b, c, d)
    }
}

fn mix4(a: i64, b: i64, c: i64, d: i64) -> i64 {
    let mut x = mix(a as u64);
    for v in [b, c, d] {
        x = mix(x ^ (v as u64).wrapping_add(GAMMA));
    }
    x as i64
}

fn hash_name(name: &str) -> u64 {
    if name.is_empty() {
        return 0;
    }
    name.bytes().fold(0xcbf29ce484222325u64, |state, b| {
        (state ^ u64::from(b)).wrapping_mul(1099511628211)
    })
}

pub(crate) fn child(parent: u64, name: &str) -> u64 {
    mix(parent ^ hash_name(name) ^ GAMMA)
}

pub(crate) fn unit_at(key: u64, index: i64) -> f64 {
    let bits = mix(key ^ mix((index as u64).wrapping_add(GAMMA)));
    (bits >> 11) as f64 / 9_007_199_254_740_992.0
}

/// GSRandomStream.next_unit with its own key and counter, preserving the stream across callers.
pub(crate) fn next_unit(stream: &mut Gd<Object>) -> f64 {
    let key = stream.get("_key").to::<i64>() as u64;
    let index = stream.get("_counter").to::<i64>();
    stream.set("_counter", &index.wrapping_add(1).to_variant());
    unit_at(key, index)
}
