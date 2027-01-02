//! Timed and wave releases share the available kinds and placement rules.
//! Survival keeps a separate random stream and does not prefer fresh kinds.
use super::{GSSimZzHordeTick, Obj, dict, flag, ground, int, num, obj, rows, zz_asks};
use crate::stock::Stock;
use crate::zz_tick::as_obj;
use godot::classes::{Node, RandomNumberGenerator};
use godot::prelude::*;

type Rng = Gd<RandomNumberGenerator>;
static HORDE: Stock = Stock::new(
    "zz_horde.gd",
    &[
        "specials_alive",
        "_allowed_specials",
        "_build_pool",
        "_send_special",
        "spawn_special",
        "_boss_alive",
        "_send_brute",
        "spawn_pack_boss",
        "spawn_brute",
        "_set_health",
        "_rescale_health",
        "_survivor_count",
    ],
);
static SPAWNER: Stock = Stock::new("gs_npc_spawner.gd", &["count_of"]);

pub(crate) fn packs(horde: &Obj) -> Option<Obj> {
    let mut script = horde.get_script();
    while let Some(s) = script {
        if let Some(packs) = s
            .get_script_constant_map()
            .get("ZzPackList")
            .and_then(|v| as_obj(&v))
        {
            return Some(packs);
        }
        script = s.get_base_script();
    }
    None
}

pub(crate) fn pack_kind(horde: &Obj, id: &Variant) -> bool {
    packs(horde).is_some_and(|packs| {
        rows(&packs.get("monsters"))
            .iter()
            .filter_map(as_obj)
            .any(|m| m.get("id") == *id)
    })
}

pub(crate) fn builtins(packs: &Obj) -> Vec<StringName> {
    rows(&packs.get("cores"))
        .into_iter()
        .filter_map(|row| {
            let core = row.try_to::<VarDictionary>().ok()?;
            if core.get("role")?.stringify() != "special" {
                return None;
            }
            core.get("id")?.try_to().ok()
        })
        .collect()
}

fn options(packs: &Obj) -> VarDictionary {
    dict(packs, "config")
        .get(&"monsters".to_variant())
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default()
}

fn monsters(packs: &Obj, wave: i64, boss: bool) -> Vec<Obj> {
    let limits = options(packs)
        .get("min_wave")
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .unwrap_or_default();
    rows(&packs.get("monsters"))
        .iter()
        .filter_map(as_obj)
        .filter(|m| {
            flag(m, "boss") == boss
                && (wave <= 0
                    || wave
                        >= limits
                            .get(&m.get("id").stringify())
                            .map_or(0, |v| v.to::<i64>()))
        })
        .collect()
}

fn count(spawner: &mut Obj, id: &StringName) -> i64 {
    if !SPAWNER.extends(spawner) || SPAWNER.own(spawner) != 0 {
        return spawner.call("count_of", vslice![*id]).to();
    }
    dict(spawner, "_by_kind")
        .get(&id.to_variant())
        .map_or(0, |v| v.to::<i64>())
}

pub(crate) fn alive(horde: &mut Obj, boss: bool) -> i64 {
    if HORDE.own(horde) & (if boss { 32 } else { 1 }) != 0 {
        return horde
            .call(
                if boss {
                    "_boss_alive"
                } else {
                    "specials_alive"
                },
                &[],
            )
            .to();
    }
    let Some(mut spawner) = obj(horde, "spawner") else {
        return 0;
    };
    let mut total = if boss {
        count(&mut spawner, &StringName::from("brute"))
    } else {
        0
    };
    let Some(packs) = packs(horde) else {
        return total;
    };
    if !boss {
        for id in builtins(&packs) {
            total += count(&mut spawner, &id);
        }
    }
    for m in monsters(&packs, 0, boss) {
        total += count(&mut spawner, &m.get("id").to());
    }
    total
}

fn allowed(horde: &mut Obj, packs: &Obj) -> Vec<StringName> {
    if HORDE.own(horde) & 2 != 0 {
        return rows(&horde.call("_allowed_specials", &[]))
            .iter()
            .map(Variant::to)
            .collect();
    }
    let Some(config) = obj(horde, "config") else {
        return Vec::new();
    };
    let Ok(mut rng) = horde.get("_rng").try_to::<Rng>() else {
        return Vec::new();
    };
    let kinds = config.get("special_kinds").to::<PackedStringArray>();
    let wave = int(horde, "wave_index");
    builtins(packs)
        .into_iter()
        .filter(|kind| {
            let id = kind.to_string();
            if !kinds.is_empty() && !kinds.as_slice().iter().any(|s| s.to_string() == id) {
                return false;
            }
            let (first, chance) = match id.as_str() {
                "mutant" => ("mutant_min_wave", "mutant_chance"),
                "oil_monster" => ("oil_monster_min_wave", "oil_monster_chance"),
                _ => return true,
            };
            wave >= int(&config, first) && f64::from(rng.randf()) < num(&config, chance)
        })
        .collect()
}

fn pick(pool: &[Obj], mut roll: f64) -> Option<StringName> {
    for m in pool {
        let weight = num(m, "weight");
        if roll < weight {
            return Some(m.get("id").to());
        }
        roll -= weight;
    }
    pool.last().map(|m| m.get("id").to())
}

fn total(pool: &[Obj]) -> f64 {
    pool.iter().map(|m| num(m, "weight")).sum()
}

fn special_id(horde: &mut Obj, source: &Obj, wave: bool) -> Option<StringName> {
    let packs = packs(horde)?;
    let mut kinds = allowed(horde, &packs);
    let packed = monsters(&packs, int(horde, "wave_index"), false);
    if !wave && !kinds.is_empty() {
        if HORDE.own(horde) & 4 != 0 {
            let list = kinds.iter().cloned().collect::<Array<StringName>>();
            kinds = rows(&horde.call("_build_pool", vslice![list]))
                .iter()
                .map(Variant::to)
                .collect();
        } else {
            let mut spawner = obj(horde, "spawner")?;
            let fresh = kinds
                .iter()
                .filter(|kind| count(&mut spawner, kind) == 0)
                .cloned()
                .collect::<Vec<_>>();
            if !fresh.is_empty() {
                kinds = fresh;
            }
        }
    }
    let mut rng = source.get("_rng").try_to::<Rng>().ok()?;
    if !packed.is_empty() {
        let base = kinds.len() as f64;
        let roll = f64::from(rng.randf()) * (base + total(&packed));
        if roll >= base {
            return pick(&packed, roll - base);
        }
    }
    if kinds.is_empty() {
        return None;
    }
    Some(kinds[rng.randi_range(0, kinds.len() as i32 - 1) as usize].clone())
}

fn health(npc: &Obj) -> Option<Gd<Node>> {
    obj(npc, "node")?
        .try_cast::<Node>()
        .ok()?
        .get_node_or_null("Health")
}

fn set_health(horde: &mut Obj, npc: &Obj, amount: f64) {
    if HORDE.own(horde) & 512 != 0 {
        horde.call("_set_health", vslice![*npc, amount]);
    } else if let Some(mut health) = health(npc) {
        health.set("max_health", &amount.to_variant());
        health.set("health", &amount.to_variant());
        npc.clone().set("health", &amount.to_variant());
    }
}

pub(super) fn rescale(horde: &mut Obj, npc: &Obj, scale: f64) {
    if HORDE.own(horde) & 1024 != 0 {
        horde.call("_rescale_health", vslice![*npc, scale]);
    } else if let Some(health) = health(npc) {
        set_health(
            horde,
            npc,
            num(&health.clone().upcast(), "max_health") * scale,
        );
    }
}

fn brute_health(horde: &mut Obj, def: &Obj) -> Option<f64> {
    let mut config = obj(horde, "config")?;
    let survivors = if HORDE.own(horde) & 2048 != 0 {
        horde.call("_survivor_count", &[]).to::<i64>()
    } else {
        zz_asks::known_survivors(horde)
    };
    let base = dict(def, "meta")
        .get(&"brute_health".to_variant())
        .map_or_else(
            || num(&config, "brute_health"),
            |value| crate::game_frame::float(&value),
        );
    static CONFIG: Stock = Stock::new("zz_config.gd", &["special_health_scale"]);
    let scale = if CONFIG.extends(&config) && CONFIG.own(&config) == 0 {
        [0.75, 1., 1.15, 1.3][int(&config, "difficulty").clamp(0, 3) as usize]
    } else {
        config.call("special_health_scale", &[]).to()
    };
    Some((base + num(&config, "brute_health_per_survivor") * (survivors - 1).max(0) as f64) * scale)
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Special,
    PackBoss,
    Brute,
}

/// A special at `at`: a horde's own `spawn_special` is asked first.
pub(crate) fn special_at(horde: &mut Obj, id: StringName, at: Vector3, owner: &str) {
    spawn(horde, Kind::Special, id, at, StringName::from(owner));
}

fn spawn(
    horde: &mut Obj,
    role: Kind,
    id: StringName,
    mut at: Vector3,
    owner: StringName,
) -> Option<Obj> {
    let hooks = HORDE.own(horde);
    if role == Kind::Special && hooks & 16 != 0 {
        return as_obj(&horde.call("spawn_special", vslice![id, at, owner]));
    }
    if role == Kind::PackBoss && hooks & 128 != 0 {
        return as_obj(&horde.call("spawn_pack_boss", vslice![id, at, owner]));
    }
    if role == Kind::Brute && hooks & 256 != 0 {
        return as_obj(&horde.call("spawn_brute", vslice![at, owner]));
    }
    let mut spawner = obj(horde, "spawner")?;
    let brute = if role == Kind::Brute {
        Some(crate::gs_npc::spawning::def_of(
            &mut obj(horde, "catalogue")?,
            &id,
        )?)
    } else {
        None
    };
    if at == Vector3::INF {
        let (near, far) = if role == Kind::Special {
            (
                14.,
                if matches!(id.to_string().as_str(), "leaper" | "strangler") {
                    40.
                } else {
                    32.
                },
            )
        } else {
            (20., 45.)
        };
        at = ground::point(horde, near, far, true, &StringName::default());
        if at == Vector3::INF && role == Kind::Brute && owner.to_string() == "wave" {
            at = ground::origin(horde);
        }
    }
    if at == Vector3::INF {
        return None;
    }
    let npc = crate::gs_npc::spawning::spawn(&mut spawner, id, at, owner, Basis::IDENTITY)?;
    let scale = num(horde, "special_health_scale");
    let combined = scale * num(horde, "wave_health_scale");
    match role {
        Kind::Special => {
            if combined != 1. {
                rescale(horde, &npc, combined);
            }
            horde.emit_signal("special_spawned", vslice![npc]);
        }
        Kind::PackBoss => {
            if let Some(def) = obj(&npc, "def") {
                set_health(horde, &npc, num(&def, "max_health") * combined);
            }
            horde.emit_signal("brute_spawned", vslice![npc]);
        }
        Kind::Brute => {
            if let Some(amount) = brute.and_then(|def| brute_health(horde, &def)) {
                set_health(horde, &npc, amount * scale);
            }
            horde.emit_signal("brute_spawned", vslice![npc]);
        }
    }
    Some(npc)
}

pub(crate) fn brute(horde: &mut Obj, owner: &str) -> Option<Obj> {
    spawn(
        horde,
        Kind::Brute,
        StringName::from("brute"),
        Vector3::INF,
        StringName::from(owner),
    )
}

pub(crate) fn send_brute(horde: &mut Obj) {
    if HORDE.own(horde) & 64 != 0 {
        horde.call("_send_brute", &[]);
        return;
    }
    if alive(horde, true) != 0 {
        return;
    }
    if let Some(packs) = packs(horde) {
        let pool = monsters(&packs, int(horde, "wave_index"), true);
        if !pool.is_empty()
            && let Ok(mut rng) = horde.get("_rng").try_to::<Rng>()
        {
            let chance = options(&packs)
                .get("boss_chance")
                .map_or(0.4, |v| crate::game_frame::float(&v));
            if f64::from(rng.randf()) < chance
                && let Some(id) = pick(&pool, f64::from(rng.randf()) * total(&pool))
            {
                spawn(
                    horde,
                    Kind::PackBoss,
                    id,
                    Vector3::INF,
                    StringName::from("brute"),
                );
                return;
            }
        }
    }
    brute(horde, "brute");
}

pub(crate) fn send_special(horde: &mut Obj) {
    if HORDE.own(horde) & 8 != 0 {
        horde.call("_send_special", &[]);
        return;
    }
    let source = horde.clone();
    if let Some(id) = special_id(horde, &source, false) {
        spawn(
            horde,
            Kind::Special,
            id,
            Vector3::INF,
            StringName::from("special"),
        );
    }
}

pub(crate) fn wave_special(survival: &mut Obj, horde: &mut Obj) {
    static SURVIVAL: Stock = Stock::new("zz_survival.gd", &["_send_special"]);
    if !SURVIVAL.extends(survival) || SURVIVAL.own(survival) != 0 {
        survival.call("_send_special", vslice![*horde]);
        return;
    }
    if let Some(id) = special_id(horde, survival, true)
        && spawn(
            horde,
            Kind::Special,
            id,
            Vector3::INF,
            StringName::from("wave"),
        )
        .is_some()
    {
        let specials_owed = (int(survival, "_specials_owed") - 1).to_variant();
        survival.set("_specials_owed", &specials_owed);
    }
}

#[godot_api(secondary)]
impl GSSimZzHordeTick {
    /// The built-in specials this wave may send, their chances rolled.
    #[func]
    fn allowed_specials(mut horde: Obj) -> Array<StringName> {
        packs(&horde)
            .map(|packs| allowed(&mut horde, &packs).into_iter().collect())
            .unwrap_or_default()
    }
    #[func]
    fn specials_alive(mut horde: Obj, boss: bool) -> i64 {
        let hook = if boss {
            "_boss_alive"
        } else {
            "specials_alive"
        };
        let _entered = crate::stock::entered(&horde, hook);
        alive(&mut horde, boss)
    }
    #[func]
    fn send_special(mut horde: Obj) {
        let _entered = crate::stock::entered(&horde, "_send_special");
        send_special(&mut horde)
    }
    #[func]
    fn send_brute(mut horde: Obj) {
        let _entered = crate::stock::entered(&horde, "_send_brute");
        send_brute(&mut horde)
    }
    #[func]
    fn wave_special(mut survival: Obj, mut horde: Obj) {
        let _entered = crate::stock::entered(&survival, "_send_special");
        wave_special(&mut survival, &mut horde)
    }
    #[func]
    fn spawn_special(
        mut horde: Obj,
        id: StringName,
        at: Vector3,
        owner: StringName,
        boss: bool,
    ) -> Option<Obj> {
        let hook = if boss {
            "spawn_pack_boss"
        } else {
            "spawn_special"
        };
        let _entered = crate::stock::entered(&horde, hook);
        spawn(
            &mut horde,
            if boss { Kind::PackBoss } else { Kind::Special },
            id,
            at,
            owner,
        )
    }
    #[func]
    fn spawn_brute(mut horde: Obj, at: Vector3, owner: StringName) -> Option<Obj> {
        let _entered = crate::stock::entered(&horde, "spawn_brute");
        spawn(
            &mut horde,
            Kind::Brute,
            StringName::from("brute"),
            at,
            owner,
        )
    }
}
