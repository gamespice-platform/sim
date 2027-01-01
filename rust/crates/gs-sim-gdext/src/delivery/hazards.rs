//! Which stage hazards a truck has just come up to. The sites of a road are told once; a tick only counts the rests
//! down and compares distances.

use std::collections::HashMap;

use godot::builtin::{AnyDictionary, VarArray};
use godot::prelude::*;

use crate::game_frame::{float, obj};
use crate::names::{held, names, read, read_array, read_dict};
use crate::stock::Stock;
use godot::builtin::AnyArray;

type Obj = Gd<Object>;
static OWNER: Stock = Stock::new(
    "dd_disasters.gd",
    &["_setup_sites", "kinds_for", "_warn", "_strike", "wind_at"],
);
static MANAGER: Stock = Stock::new("gs_disaster_manager.gd", &["active", "get_kind"]);
static STORM: Stock = Stock::new("gs_disaster_kind.gd", &["wind_at"]);
static ROAD: Stock = Stock::new("dd_route_base.gd", &["transform_at", "index_at_distance"]);

pub(super) fn active(owner: &Obj) -> bool {
    let Some(mut manager) = obj(owner, "manager") else {
        return false;
    };
    if MANAGER.extends(&manager) && MANAGER.own(&manager) & 1 == 0 {
        return manager
            .get("_events")
            .try_to::<AnyArray>()
            .is_ok_and(|events| !events.is_empty());
    }
    manager
        .call("active", &[])
        .try_to::<AnyArray>()
        .is_ok_and(|events| !events.is_empty())
}

pub(super) fn wind(owner: &mut Obj, at: Vector3) -> Vector3 {
    if !OWNER.extends(owner) || OWNER.own(owner) & 16 != 0 {
        return owner.call("wind_at", vslice![at]).to();
    }
    let Some(mut manager) = obj(owner, "manager") else {
        return Vector3::ZERO;
    };
    let events = if MANAGER.extends(&manager) && MANAGER.own(&manager) & 1 == 0 {
        manager.get("_events")
    } else {
        manager.call("active", &[])
    };
    let Ok(events) = events.try_to::<AnyArray>() else {
        return Vector3::ZERO;
    };
    let mut out = Vector3::ZERO;
    for event in events.iter_shared().filter_map(|v| v.try_to::<Obj>().ok()) {
        if event.get("kind").stringify() != "thunderstorm" {
            continue;
        }
        let kind = if MANAGER.extends(&manager) && MANAGER.own(&manager) & 2 == 0 {
            super::game::dict(&manager, "_kinds")
                .get("thunderstorm")
                .unwrap_or_default()
        } else {
            manager.call("get_kind", vslice![StringName::from("thunderstorm")])
        };
        if let Ok(mut kind) = kind.try_to::<Obj>()
            && (!STORM.extends(&kind) || STORM.own(&kind) != 0)
        {
            out += kind.call("wind_at", vslice![event, at]).to::<Vector3>();
        }
    }
    out
}

fn sites(
    seed: i64,
    route: &StringName,
    kind: &StringName,
    length: f64,
    cfg: &AnyDictionary,
) -> PackedFloat32Array {
    let from = setting(cfg, "start_margin_m", 150.);
    let span = length - from - setting(cfg, "finish_margin_m", 120.);
    if span <= 0. {
        return PackedFloat32Array::new();
    }
    let count = ((span / setting(cfg, "site_spacing_m", 900.).max(100.)) as usize).max(1);
    (0..count)
        .map(|i| {
            let u = super::weather::unit(&format!("{seed}|{route}|{kind}|{i}"));
            (from + span * (i as f64 + 0.15 + 0.7 * u) / count as f64) as f32
        })
        .collect()
}

fn kinds(owner: &mut Obj, route: &StringName, cfg: &AnyDictionary) -> Array<StringName> {
    if !OWNER.extends(owner) || OWNER.own(owner) & 2 != 0 {
        return owner.call("kinds_for", vslice![*route]).to();
    }
    let mut out = Array::new();
    if cfg.get("enabled").is_some_and(|v| !v.booleanize())
        || !obj(owner, "_game")
            .and_then(|g| obj(&g, "config"))
            .is_some_and(|c| c.get("stage_hazards").booleanize())
    {
        return out;
    }
    let Some(rows) = cfg
        .get("stages")
        .and_then(|v| v.try_to::<AnyDictionary>().ok())
        .and_then(|stages| stages.get(route))
        .and_then(|v| v.try_to::<AnyArray>().ok())
    else {
        return out;
    };
    for item in rows.iter_shared() {
        let name = item.stringify().to_string();
        if !matches!(name.as_str(), "tornado" | "quake" | "wind") {
            continue;
        }
        let kind = StringName::from(&name);
        if !out.contains(&kind) {
            out.push(&kind);
        }
    }
    out
}

fn setup(
    native: &mut Gd<GSSimDeliveryHazards>,
    owner: &mut Obj,
    game: &Obj,
    routes: &AnyDictionary,
    cfg: &AnyDictionary,
) {
    if !OWNER.extends(owner) || OWNER.own(owner) & 1 != 0 {
        owner.call("_setup_sites", &[]);
        return;
    }
    native.bind_mut().clear_sites();
    let seed = super::game::int(game, "seed_value");
    for (id, road) in routes.iter_shared() {
        let (Ok(route), Ok(mut road)) = (
            id.try_to_relaxed::<StringName>(),
            road.try_to::<Obj>(),
        ) else {
            continue;
        };
        let length = super::trip::length(&mut road);
        for kind in kinds(owner, &route, cfg).iter_shared() {
            let positions = sites(seed, &route, &kind, length, cfg);
            native.bind_mut().tell(route.clone(), kind, positions);
        }
    }
}

fn warn(owner: &mut Obj, game: &Obj, row: &VarArray, road: Variant, cfg: &AnyDictionary) {
    if !OWNER.extends(owner) || OWNER.own(owner) & 4 != 0 {
        owner.call("_warn", &[row.at(0), road, row.at(1), row.at(3), row.at(2)]);
        return;
    }
    let Ok(mut road) = road.try_to::<Obj>() else {
        return;
    };
    let route = row.at(0).to::<StringName>();
    let kind = row.at(1).to::<StringName>();
    let n = row.at(2).to::<i64>();
    let d = float(&row.at(3));
    let i = super::trip::index(&mut road, d);
    let yaw = road.get("yaws").to::<PackedFloat32Array>().as_slice()[i];
    let offset = if !ROAD.extends(&road) || ROAD.own(&road) & 1 != 0 {
        road.call("transform_at", vslice![d])
            .to::<Transform3D>()
            .origin
    } else {
        road.get("points").to::<PackedVector3Array>().as_slice()[i] + Vector3::UP
    };
    let at = road.get("position").to::<Vector3>() + offset;
    let seed = super::game::int(game, "seed_value");
    let flip = if super::weather::unit(&format!("{seed}|{route}|{kind}|{n}|side")) < 0.5 {
        -1.
    } else {
        1.
    };
    let (sin, cos) = f64::from(yaw).sin_cos();
    let heading = (f64::from(cos as f32) * flip).atan2(f64::from(-sin as f32) * flip);
    let seconds = setting(cfg, "warning_seconds", 6.);
    owner
        .get("_pending")
        .to::<Array<VarDictionary>>()
        .push(&vdict! {"at"=>at,"left"=>seconds,"kind"=>&kind,"route"=>&route,"heading"=>heading});
    let send = owner.get("send_fn").to::<Callable>();
    if send.is_valid() {
        let msg = vdict! {"v"=>1_i64,"t"=>"dd_warn","k"=>kind.to_string(),"o"=>&varray![at.x,at.y,at.z],"s"=>seconds};
        send.call(vslice![msg]);
    }
    owner.emit_signal("warned", vslice![kind, at, seconds]);
}

fn strike(owner: &mut Obj, row: &VarDictionary) {
    if !OWNER.extends(owner) || OWNER.own(owner) & 8 != 0 {
        owner.call("_strike", vslice![*row]);
        return;
    }
    let Some(mut manager) = obj(owner, "manager") else {
        return;
    };
    let kind = row.at("kind").to::<StringName>();
    let cfg = super::game::dict(owner, "hazards")
        .get(&kind)
        .and_then(|v| v.try_to::<AnyDictionary>().ok())
        .unwrap_or_else(crate::any_dict::no_dict);
    let id = if kind == "quake" {
        StringName::from("earthquake")
    } else {
        kind
    };
    let params = vdict! {"origin"=>&row.at("at"),"heading"=>&row.at("heading"),"intensity"=>setting(&cfg,"intensity",0.2),"duration"=>setting(&cfg,"duration",20.),"radius"=>setting(&cfg,"radius",50.)};
    manager.call("start", vslice![id, params]);
}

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
                .and_then(|v| v.try_to_relaxed::<f64>().ok())
                .unwrap_or(0.0)
                - delta;
            row.set("left", left);
            if left <= 0.0 {
                pending.remove(i);
                strike(&mut owner, &row);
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
            setup(&mut this, &mut owner, &game, &routes, &hazards);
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
            warn(&mut owner, &game, &row, road, &hazards);
        }
    }

    #[func(gd_self)]
    fn setup_sites(this: Gd<Self>, mut owner: Obj) {
        let _entered = crate::stock::entered(&owner, "_setup_sites");
        let mut this = this;
        let Some(game) = obj(&owner, "_game") else {
            return;
        };
        let cfg = super::game::dict(&owner, "hazards");
        let routes = super::game::dict(&game, "routes");
        setup(&mut this, &mut owner, &game, &routes, &cfg);
    }

    #[func]
    fn site_distances(
        seed: i64,
        route: StringName,
        kind: StringName,
        length: f64,
        cfg: AnyDictionary,
    ) -> PackedFloat32Array {
        sites(seed, &route, &kind, length, &cfg)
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
