//! `GSFxBeacon.advance`.

use godot::classes::{AudioStreamPlayer3D, BaseMaterial3D, Node3D};
use godot::prelude::*;

use crate::names::{held, names, read, write};
use crate::stock::Stock;

names!(Keys {
    advance,
    build,
    built = "_built",
    period,
    phase = "_phase",
    pings,
    ring_material = "_ring_material",
    ripple = "_ripple",
    ripple_material = "_ripple_material",
    ripple_scale,
    voice = "_voice",
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

static BEACONS: Stock = Stock::new("gs_fx_beacon.gd", &["advance"]);

fn fade(material: Option<Gd<BaseMaterial3D>>, alpha: f64) {
    if let Some(mut m) = material {
        let mut colour = m.get_albedo();
        #[allow(clippy::cast_possible_truncation)] // a colour
        {
            colour.a = alpha as f32;
        }
        m.set_albedo(colour);
    }
}

/// Moves `marker` on by `delta`. Whether it pinged.
pub(crate) fn advance(marker: &mut Gd<Node3D>, delta: f64) -> bool {
    KEYS.with(|k| {
        if BEACONS.own(marker) != 0 {
            return marker.call(&k.advance, &[delta.to_variant()]).booleanize();
        }
        step(k, marker, delta)
    })
}

/// [`advance`] without asking for an override: what the script's own `advance` runs.
pub(crate) fn pulse(marker: &mut Gd<Node3D>, delta: f64) -> bool {
    KEYS.with(|k| step(k, marker, delta))
}

fn step(k: &Keys, marker: &mut Gd<Node3D>, delta: f64) -> bool {
    if !read::<bool>(marker, &k.built) {
        marker.call(&k.build, &[]);
    }
    let period: f64 = read(marker, &k.period);
    let mut phase = read::<f64>(marker, &k.phase) + delta.max(0.0);
    let pinged = phase >= period;
    if pinged {
        phase %= period;
        let pings: i64 = read(marker, &k.pings);
        write(marker, &k.pings, pings + 1);
        if let Some(mut voice) = held::<AudioStreamPlayer3D>(marker, &k.voice)
            && voice.is_inside_tree()
        {
            voice.play();
        }
    }
    write(marker, &k.phase, phase);
    let t = phase / period;
    if let Some(mut ripple) = held::<Node3D>(marker, &k.ripple) {
        let spread = 1.0 + (read::<f64>(marker, &k.ripple_scale) - 1.0) * t;
        #[allow(clippy::cast_possible_truncation)] // the engine's own vectors
        ripple.set_scale(Vector3::new(spread as f32, 0.25, spread as f32));
    }
    fade(
        held(marker, &k.ripple_material),
        0.8 * (1.0 - t) * (1.0 - t),
    );
    fade(held(marker, &k.ring_material), 0.95 + (0.55 - 0.95) * t);
    pinged
}
