//! `GSSpawnConditions`: the stock conditions' rules. A game's own `GSSpawnCondition` is asked in script.
use std::cell::RefCell;
use std::collections::HashMap;

use godot::builtin::VariantType;
use godot::classes::Script;
use godot::prelude::*;

use super::scene::{Scene, point};
use crate::any_dict;
use crate::game_frame::num;
use crate::net_glue::{flag, whole};

type Obj = Gd<Object>;

/// The constant each stock condition names itself with.
const NATIVE: &str = "NATIVE";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    EnemyDistance,
    OutOfSight,
    NotOccupied,
    MetaEquals,
    MetaMatches,
    MaxAlive,
    Phase,
    SpawnKind,
    DistanceBand,
    Sight,
    Weight,
}

fn named(name: &str) -> Option<Kind> {
    Some(match name {
        "minimum_enemy_distance" => Kind::EnemyDistance,
        "out_of_sight" => Kind::OutOfSight,
        "not_occupied" => Kind::NotOccupied,
        "meta_equals" => Kind::MetaEquals,
        "meta_matches_request" => Kind::MetaMatches,
        "max_alive" => Kind::MaxAlive,
        "phase_is" => Kind::Phase,
        "kind_is" => Kind::SpawnKind,
        "distance_band" => Kind::DistanceBand,
        "sight_rule" => Kind::Sight,
        "weight_bonus" => Kind::Weight,
        _ => return None,
    })
}

thread_local! {
    /// Script instance id to its stock kind and whether the script is the stock class itself, not one extending it.
    static KINDS: RefCell<HashMap<i64, (Option<Kind>, bool)>> = RefCell::default();
}

fn kind_of(of: &Obj) -> (Option<Kind>, bool) {
    let Some(script) = of.get_script() else {
        return (None, false);
    };
    let id = script.instance_id().to_i64();
    if let Some(known) = KINDS.with_borrow(|k| k.get(&id).copied()) {
        return known;
    }
    let mut stock = true;
    let mut found = None;
    let mut at: Option<Gd<Script>> = Some(script);
    while let Some(s) = at {
        found = s
            .get_script_constant_map()
            .get(NATIVE)
            .and_then(|name| named(&name.stringify().to_string()));
        if found.is_some() {
            break;
        }
        stock = false;
        at = s.get_base_script();
    }
    let answer = (found, stock && found.is_some());
    KINDS.with_borrow_mut(|k| k.insert(id, answer));
    answer
}

/// One condition of a director, sorted once per request into a stock rule or a game's own script.
pub(super) struct Rule {
    of: Obj,
    stock: Option<Kind>,
}

impl Rule {
    pub(super) fn new(of: Obj) -> Self {
        let (kind, own) = kind_of(&of);
        Self {
            stock: kind.filter(|_| own),
            of,
        }
    }

    /// The enabled ones of `list` (`GSSpawnDirector.conditions`).
    pub(super) fn all(list: &Variant) -> Vec<Self> {
        let Ok(list) = list.try_to::<godot::builtin::AnyArray>() else {
            return Vec::new();
        };
        list.iter_shared()
            .filter_map(|v| v.try_to::<Option<Obj>>().ok().flatten())
            .filter(|c| flag(c, "enabled"))
            .map(Self::new)
            .collect()
    }

    pub(super) fn allows(&self, site: &Obj, scene: &Scene) -> bool {
        match self.stock {
            Some(kind) => allows(kind, &self.of, site, scene),
            None => self
                .of
                .clone()
                .call("allows", &[site.to_variant(), scene.context.to_variant()])
                .booleanize(),
        }
    }

    pub(super) fn bonus(&self, site: &Obj, scene: &Scene) -> f64 {
        match self.stock {
            Some(kind) => bonus(kind, &self.of, site, scene),
            None => self
                .of
                .clone()
                .call("bonus", &[site.to_variant(), scene.context.to_variant()])
                .try_to_relaxed()
                .unwrap_or(0.0),
        }
    }

    pub(super) fn reason(&self) -> GString {
        self.of.clone().call("reason", &[]).stringify()
    }
}

/// `allows` of a stock condition, or of the stock condition a game's class extends.
pub(super) fn allows_base(of: &Obj, site: &Obj, scene: &Scene) -> bool {
    kind_of(of).0.is_none_or(|k| allows(k, of, site, scene))
}

/// `bonus`, the same way.
pub(super) fn bonus_base(of: &Obj, site: &Obj, scene: &Scene) -> f64 {
    kind_of(of).0.map_or(0.0, |k| bonus(k, of, site, scene))
}

fn place(site: &Obj) -> Vector3 {
    site.get("position").to()
}

pub(super) fn is_area(site: &Obj) -> bool {
    site.get("extents").to::<Vector3>().length_squared() > 0.0
}

fn meta(site: &Obj, key: &str) -> Option<Variant> {
    any_dict::element(&site.get("meta")).get(key)
}

fn meta_num(site: &Obj, key: &str) -> f64 {
    meta(site, key).map_or(0.0, |v| number(&v))
}

/// GDScript's `float()`, which also reads text.
fn number(v: &Variant) -> f64 {
    v.try_to_relaxed::<f64>()
        .unwrap_or_else(|_| v.stringify().to_string().trim().parse().unwrap_or(0.0))
}

fn text(v: &Variant) -> Option<String> {
    matches!(
        v.get_type(),
        VariantType::STRING | VariantType::STRING_NAME
    )
    .then(|| v.stringify().to_string())
}

fn allows(kind: Kind, of: &Obj, site: &Obj, scene: &Scene) -> bool {
    match kind {
        Kind::EnemyDistance => {
            let metres = num(of, "metres");
            let at = place(site);
            metres <= 0.0
                || !scene.enemies.iter().any(|e| {
                    let away = at.distance_squared_to(Vector3::new(e[0], e[1], e[2]));
                    f64::from(away) < metres * metres
                })
        }
        Kind::OutOfSight => !flag(of, "hard") || !(scene.sighted() && scene.seen(place(site))),
        // An area is big enough to hold several, which is the reason areas exist.
        Kind::NotOccupied => {
            !flag(of, "hard") || whole(site, "occupants") <= 0 || is_area(site)
        }
        Kind::MetaEquals => {
            let key = of.get("key").stringify().to_string();
            key.is_empty() || meta(site, &key).is_some_and(|v| same(&v, &of.get("want")))
        }
        Kind::MetaMatches => {
            let key = of.get("key").stringify().to_string();
            if key.is_empty() {
                return true;
            }
            let asked = of.get("request_key").stringify().to_string();
            let asked = if asked.is_empty() { &key } else { &asked };
            let Some(want) = scene.extra.get(asked.as_str()) else {
                return true;
            };
            match meta(site, &key) {
                Some(have) => same(&have, &want),
                None => !flag(of, "require_site_meta"),
            }
        }
        Kind::MaxAlive => {
            let cap = meta_num(site, "pd_max_alive") as i64;
            if cap <= 0 {
                return true;
            }
            let alive = scene.extra.get("alive_by_site");
            let alive = alive.map(|v| any_dict::element(&v)).unwrap_or_default();
            let id = site.get("id");
            let n = alive.get(&id).or_else(|| alive.get(&id.stringify()));
            (n.map_or(0.0, |v| number(&v)) as i64) < cap
        }
        Kind::Phase => {
            let phases = meta(site, "pd_phases").map_or_else(Vec::new, |v| names(&v));
            let now = scene.extra.get("phase");
            phases.is_empty()
                || now.is_none_or(|now| phases.contains(&Some(now.stringify().to_string())))
        }
        Kind::SpawnKind => {
            let of = meta(site, "pd_kind").map_or_else(|| "both".into(), |v| v.stringify());
            let asked = scene.extra.get("kind").map(|v| v.stringify());
            match of.to_string().as_str() {
                "flag" => asked.is_some_and(|k| k == of),
                "both" => true,
                _ => asked.is_none_or(|k| k == of),
            }
        }
        Kind::DistanceBand => {
            let players: Vec<_> = scene.everyone().collect();
            let near = nearest(place(site), &players);
            if near.is_infinite() {
                return true;
            }
            let most = meta_num(site, "pd_max_player_distance");
            near >= meta_num(site, "pd_min_player_distance") && (most <= 0.0 || near <= most)
        }
        Kind::Sight => {
            let rule = meta(site, "pd_sight").map_or_else(|| "any".into(), |v| v.stringify());
            if rule == GString::from("any") || !scene.sighted() {
                return true;
            }
            let seen = scene.seen_by_players(place(site));
            seen != (rule == GString::from("hidden_from_players"))
        }
        Kind::Weight => num(site, "weight") > 0.0,
    }
}

fn bonus(kind: Kind, of: &Obj, site: &Obj, scene: &Scene) -> f64 {
    match kind {
        Kind::OutOfSight
            if !flag(of, "hard") && scene.sighted() && scene.seen(place(site)) =>
        {
            -num(of, "penalty")
        }
        Kind::NotOccupied if !flag(of, "hard") => -400.0 * whole(site, "occupants") as f64,
        Kind::Weight => (num(site, "weight") - 1.0) * num(of, "step"),
        _ => 0.0,
    }
}

/// Godot's `Vector3.distance_to` of the nearest, INF for none.
pub(super) fn nearest(at: Vector3, to: &[[f32; 3]]) -> f64 {
    gs_sim_spawn::nearest_to(&[point(at)], to)
        .first()
        .copied()
        .unwrap_or(f64::INFINITY)
}

/// A list's text elements; `None` for one that is no text and so equals no phase.
fn names(v: &Variant) -> Vec<Option<String>> {
    if let Ok(packed) = v.try_to::<PackedStringArray>() {
        return packed.as_slice().iter().map(|s| Some(s.to_string())).collect();
    }
    v.try_to::<godot::builtin::AnyArray>()
        .map(|list| list.iter_shared().map(|v| text(&v)).collect())
        .unwrap_or_default()
}

/// `GSValue.same`: one side comes from a level file and the other from game code, so their types may differ.
fn same(a: &Variant, b: &Variant) -> bool {
    if a.get_type() == b.get_type() {
        return a == b;
    }
    let scalar = |v: &Variant| match v.get_type() {
        VariantType::INT => Some(v.to::<i64>() as f64),
        VariantType::FLOAT => Some(v.to::<f64>()),
        VariantType::BOOL => Some(f64::from(u8::from(v.booleanize()))),
        _ => None,
    };
    if let (Some(a), Some(b)) = (scalar(a), scalar(b)) {
        return a == b;
    }
    matches!((text(a), text(b)), (Some(a), Some(b)) if a == b)
}
