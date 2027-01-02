//! `GSSimDropShots`: what a combat trace's observers do to the weapons lying about. A traced ray shoves the first one it
//! crosses, a splash throws every one it reaches.

use godot::prelude::*;

use crate::spawn_sight::shove;

/// The impulse at a splash's centre.
const BLAST: f64 = 8.0;

/// Hears one trace for one drops layer. The trace keeps it; the drops are watched, not held.
#[derive(GodotClass)]
#[class(base = RefCounted, no_init)]
pub struct GSSimDropShots {
    drops: InstanceId,
}

#[godot_api]
impl GSSimDropShots {
    /// Lets the rays and splashes of `trace` push the weapons of `drops`. False when somebody hears its rays already.
    #[func]
    pub(crate) fn hook(mut trace: Gd<Object>, drops: Gd<Object>) -> bool {
        crate::calls::hit("GSSimDropShots.hook");
        let heard = trace.get("ray_observer").try_to::<Callable>();
        if heard.is_ok_and(|observer| observer.is_valid()) {
            return false;
        }
        let ears = Gd::from_object(Self {
            drops: drops.instance_id(),
        });
        trace.set("ray_observer", &ears.callable("ray").to_variant());
        trace.set("sphere_observer", &ears.callable("splash").to_variant());
        trace.set_meta("drop_shots", &ears.to_variant());
        true
    }

    #[func]
    pub(crate) fn ray(&self, from: Vector3, dir: Vector3, dist: f64) {
        crate::calls::hit("GSSimDropShots.ray");
        let Some(mut drops) = self.lying() else {
            return;
        };
        if let Ok(mut boxes) = drops.get("_rays").try_to::<Gd<Object>>() {
            shove(&mut drops, &mut boxes, from, dir, dist as real);
        }
    }

    #[func]
    pub(crate) fn splash(&self, centre: Vector3, radius: f64) {
        crate::calls::hit("GSSimDropShots.splash");
        if let Some(mut drops) = self.lying() {
            #[cfg(feature = "weapon")]
            crate::weapon_ticks::drops::blast(&mut drops, centre, radius, BLAST);
            #[cfg(not(feature = "weapon"))]
            drops.call("blast", vslice![centre, radius, BLAST]);
        }
    }
}

impl GSSimDropShots {
    /// The layer, while a weapon lies about.
    fn lying(&self) -> Option<Gd<Object>> {
        let mut drops = Gd::<Object>::try_from_instance_id(self.drops).ok()?;
        #[cfg(feature = "weapon")]
        let count = crate::weapon_ticks::drops::count(&mut drops);
        #[cfg(not(feature = "weapon"))]
        let count = drops
            .call("count", &[])
            .try_to_relaxed::<i64>()
            .unwrap_or(0);
        (count > 0).then_some(drops)
    }
}
