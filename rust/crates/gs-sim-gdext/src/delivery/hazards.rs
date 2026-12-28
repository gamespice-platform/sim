//! Which stage hazards a truck has just come up to. The sites of a road are told once; a tick only counts the rests
//! down and compares distances.

use std::collections::HashMap;

use godot::builtin::{AnyDictionary, VarArray};
use godot::prelude::*;

use crate::names::{held, names, read};

/// A trip's state while its truck is on the way.
const DRIVING: i64 = 1;
/// How long the stretch is on which a site sees a truck coming, in metres.
const WINDOW: f64 = 30.0;

names!(Keys {
    truck,
    trip,
    route_id,
    state,
    distance
});

struct Site {
    kind: StringName,
    index: i64,
    d: f64,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimDeliveryHazards {
    n: Keys,
    sites: HashMap<StringName, Vec<Site>>,
    /// Seconds a site still rests, by route, kind and number. Kept while the sites are told again.
    resting: HashMap<(StringName, StringName, i64), f64>,
}

#[godot_api]
impl GSSimDeliveryHazards {
    /// Forgets the sites, for a changed config or road; the rests go on.
    #[func]
    fn clear_sites(&mut self) {
        self.sites.clear();
    }

    /// Every site may strike again.
    #[func]
    fn clear_rests(&mut self) {
        self.resting.clear();
    }

    /// Where `kind` strikes along `route`, in metres from its start.
    #[func]
    fn tell(&mut self, route: StringName, kind: StringName, sites: PackedFloat32Array) {
        let told = self.sites.entry(route).or_default();
        for (i, d) in sites.as_slice().iter().enumerate() {
            told.push(Site {
                kind: kind.clone(),
                index: i as i64,
                d: f64::from(*d),
            });
        }
    }

    /// The sites a driver came within `lead` metres of this tick, as rows of route, kind, number and distance. Each
    /// then rests for `rest` seconds.
    #[func]
    fn due(&mut self, drivers: AnyDictionary, lead: f64, rest: f64, delta: f64) -> VarArray {
        crate::calls::hit("GSSimDeliveryHazards.due");
        self.resting.retain(|_, left| {
            *left -= delta;
            *left > 0.0
        });
        let mut out = VarArray::new();
        if self.sites.is_empty() {
            return out;
        }
        for (_, v) in drivers.iter_shared() {
            let Ok(driver) = v.try_to::<Gd<Object>>() else {
                continue;
            };
            let Some(trip) = held::<Object>(&driver, &self.n.trip) else {
                continue;
            };
            if read::<i64>(&trip, &self.n.state) != DRIVING
                || held::<Object>(&driver, &self.n.truck).is_none()
            {
                continue;
            }
            let route: StringName = read(&trip, &self.n.route_id);
            let Some(sites) = self.sites.get(&route) else {
                continue;
            };
            let at: f64 = read(&trip, &self.n.distance);
            for site in sites {
                let ahead = site.d - at;
                if ahead > lead || ahead < lead - WINDOW {
                    continue;
                }
                let key = (route.clone(), site.kind.clone(), site.index);
                if self.resting.contains_key(&key) {
                    continue;
                }
                self.resting.insert(key, rest);
                let row: VarArray = varray![&route, &site.kind, site.index, site.d];
                out.push(&row.to_variant());
            }
        }
        out
    }
}
