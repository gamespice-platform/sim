//! `GSSimZzMirrors`: which of a Zombie Zone client's zombies the server has stopped telling about, and hiding the far ones
//! (`zz_net_bridge.gd`). One call for the whole horde.

use crate::interp::GSSimInterpolator;
use crate::names::{held, names, read, write};
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::Node3D;
use godot::prelude::*;

names!(Keys {
    body,
    kind,
    seen_tick,
    state_msec,
    native = "_native",
    toy,
    on,
    count,
    net_position,
    net_rotation,
    net_on,
    net_count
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
    fn hide_unheard(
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
                let tick = samples.newest(net_id.try_to().unwrap_or(0));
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

    /// Where each of `nets` (`ZzToyNet`) finds its toy (`GSPropToy.state_transform`), whether it is on and how often it
    /// was used, into the net's own fields. A toy out of the tree keeps what it last said.
    #[func]
    fn pull_toys(&self, nets: AnyArray) {
        crate::calls::hit("GSSimZzMirrors.pull_toys");
        let k = &self.k;
        for mut net in nets
            .iter_shared()
            .filter_map(|net| net.try_to::<Gd<Object>>().ok())
        {
            let Some(toy) = held::<Node3D>(&net, &k.toy).filter(|toy| toy.is_inside_tree()) else {
                continue;
            };
            let part = held::<Node3D>(&toy, &k.body).unwrap_or_else(|| toy.clone());
            let at = part.get_global_transform();
            write(&mut net, &k.net_position, at.origin);
            write(&mut net, &k.net_rotation, at.basis.get_quaternion());
            write(&mut net, &k.net_on, read::<bool>(&toy, &k.on));
            write(&mut net, &k.net_count, read::<i64>(&toy, &k.count));
        }
    }
}
