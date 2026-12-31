//! Which stage hazards a truck has just come up to. The sites of a road are told once; a tick only counts the rests
//! down and compares distances.

use std::collections::HashMap;

use godot::builtin::{AnyDictionary, VarArray};
use godot::prelude::*;

use crate::names::{held, names, read, read_array, read_dict};

/// A trip's state while its truck is on the way.
const DRIVING: i64 = 1;
/// How long the stretch is on which a site sees a truck coming, in metres.
const WINDOW: f64 = 30.0;

names!(Keys {
    truck,
    trip,
    route_id,
    state,
    distance,
    manager,
    authority,
    _pending,
    _game,
    hazards,
    routes,
    drivers,
    seed_value,
    config,
    stage_hazards,
    _strike,
    _setup_sites,
    _warn,
});

/// A number of the hazards' settings.
fn setting(of: &AnyDictionary, key: &str, stock: f64) -> f64 {
    of.get(&key.to_variant())
        .and_then(|v| {
            v.try_to::<f64>()
                .or_else(|_| v.try_to::<i64>().map(|n| n as f64))
                .ok()
        })
        .unwrap_or(stock)
}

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
    /// What the sites were told from: the settings, the roads, the seed and whether hazards are on.
    told: Option<(u32, u32, i64, bool)>,
}

#[godot_api]
impl GSSimDeliveryHazards {
    /// One tick of the stage hazards, server side, for `owner` (`DdDisasters`): `_strike` for each warning that has run
    /// out, `_setup_sites` when the settings, the seed or a road changed, and `_warn` for each site a truck came up to.
    #[func(gd_self)]
    pub(crate) fn step(mut this: Gd<Self>, mut owner: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimDeliveryHazards.step");
        // No borrow is held across the calls: they tell the sites here.
        let k = Keys::default();
        let Some(manager) = held::<Object>(&owner, &k.manager) else {
            return;
        };
        let Some(game) = held::<Object>(&owner, &k._game) else {
            return;
        };
        if !read::<bool>(&manager, &k.authority) {
            return;
        }

        // Backwards, for the ones that leave. Empty but for a few seconds a stage.
        let mut pending = read_array(&owner, &k._pending);
        for i in (0..pending.len()).rev() {
            let Ok(mut row) = pending.at(i).try_to::<VarDictionary>() else {
                continue;
            };
            let left = row
                .get("left")
                .and_then(|v| v.try_to::<f64>().ok())
                .unwrap_or(0.0)
                - delta;
            row.set("left", left);
            if left <= 0.0 {
                pending.remove(i);
                owner.call(&k._strike, &[row.to_variant()]);
            }
        }

        let hazards = read_dict(&owner, &k.hazards);
        let routes = read_dict(&game, &k.routes);
        let on = held::<Object>(&game, &k.config)
            .is_some_and(|config| read::<bool>(&config, &k.stage_hazards));
        let told = Some((
            hazards.hash_u32(),
            routes.hash_u32(),
            read::<i64>(&game, &k.seed_value),
            on,
        ));
        if this.bind().told != told {
            this.bind_mut().told = told;
            owner.call(&k._setup_sites, &[]);
        }

        let due = this.bind_mut().due(
            read_dict(&game, &k.drivers),
            setting(&hazards, "lead_metres", 110.0),
            setting(&hazards, "cooldown_seconds", 120.0),
            delta,
        );
        for row in due.iter_shared() {
            let Ok(row) = row.try_to::<VarArray>() else {
                continue;
            };
            let road = routes.get(&row.at(0)).unwrap_or_default();
            owner.call(
                &k._warn,
                &[row.at(0), road, row.at(1), row.at(3), row.at(2)],
            );
        }
    }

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
