//! `GSSimZzMirrors`: which of a Zombie Zone client's zombies the server has stopped telling about, and hiding the far ones
//! (`zz_net_bridge.gd`). One call for the whole horde.

use crate::interp::GSSimInterpolator;
use crate::names::{held, names, read, write};
use godot::builtin::AnyDictionary;
use godot::classes::Node3D;
use godot::prelude::*;

names!(Keys {
    body,
    kind,
    seen_tick,
    state_msec,
    native = "_native",
});

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzMirrors {
    k: Keys,
}

#[godot_api]
impl GSSimZzMirrors {
    #[constant]
    const API: i64 = 1;

    /// Hides each of `mirrors` (net id -> `ZzNpcNet`) that nothing was heard of for `limits.x` milliseconds and that is
    /// over `limits.y` metres from `eye`; shows the others. `always` is the kind that is left alone. A new sample in
    /// `interpolator` (`GSNetInterpolator`) counts as heard from.
    #[func]
    pub(crate) fn hide_unheard(
        &self,
        mirrors: AnyDictionary,
        interpolator: Option<Gd<Object>>,
        eye: Vector3,
        now: i64,
        limits: Vector2,
        always: StringName,
    ) {
        crate::calls::hit("GSSimZzMirrors.hide_unheard");
        let k = &self.k;
        let samples: Option<Gd<GSSimInterpolator>> =
            interpolator.and_then(|script| held(&script, &k.native));
        let samples = samples.as_ref().map(|samples| samples.bind());
        for (net_id, mirror) in mirrors.iter_shared() {
            let Ok(mut mirror) = mirror.try_to::<Gd<Object>>() else {
                continue;
            };
            let Some(mut body) = held::<Node3D>(&mirror, &k.body) else {
                continue;
            };
            if read::<StringName>(&body, &k.kind) == always {
                continue;
            }
            let mut heard: i64 = read(&mirror, &k.state_msec);
            if let Some(samples) = &samples {
                let tick = samples.newest(net_id.try_to_relaxed().unwrap_or(0));
                if tick != read::<i64>(&mirror, &k.seen_tick) {
                    heard = now;
                    write(&mut mirror, &k.seen_tick, tick);
                    write(&mut mirror, &k.state_msec, now);
                }
            }
            let stale = (now - heard) as f64 > f64::from(limits.x);
            let far = body.get_global_position().distance_to(eye) > limits.y;
            body.set_visible(!(stale && far));
        }
    }
}
