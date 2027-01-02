//! Deterministic reactions to a killing hit, shared by both shooters.
use crate::{
    game_frame::{num, obj},
    stock::Stock,
};
use godot::{builtin::AnyArray, classes::RandomNumberGenerator, prelude::*};
type Obj = Gd<Object>;

fn roll_seed(subject: i64, tick: i64) -> i64 {
    let h = subject
        .wrapping_mul(0x9e3779b1)
        .wrapping_add(tick.wrapping_mul(0x85ebca77))
        & 0x7fffffff;
    let h = (h ^ (h >> 15)).wrapping_mul(0x2c1b3c6d) & 0x7fffffff;
    h ^ (h >> 12)
}

fn choose(
    mut reactions: Obj,
    headshot: bool,
    power: f64,
    amount: f64,
    asked: StringName,
    seed: i64,
) -> StringName {
    static RULES: Stock = Stock::new("gs_player_death_reactions.gd", &["pick", "find"]);
    static REACTION: Stock = Stock::new("gs_player_death_reaction.gd", &["qualifies"]);
    if !RULES.extends(&reactions) || RULES.own(&reactions) != 0 {
        return reactions
            .call("pick", vslice![headshot, power, amount, asked, seed])
            .to();
    }
    let mut total = 0.;
    let mut candidates = Vec::new();
    for entry in reactions.get("_list").to::<AnyArray>().iter_shared() {
        let Some(mut entry) = entry.try_to::<Obj>().ok() else {
            continue;
        };
        let weight = num(&entry, "weight");
        if weight <= 0. {
            continue;
        }
        let id = entry.get("id").to::<StringName>();
        let named = !asked.is_empty() && asked == id;
        let allows = if !REACTION.extends(&entry) || REACTION.own(&entry) != 0 {
            entry
                .call("qualifies", vslice![headshot, power, amount, named])
                .booleanize()
        } else {
            (!entry.get("needs_headshot").booleanize() || headshot)
                && (named
                    || !entry.get("needs_power").booleanize()
                    || power >= num(&entry, "min_power"))
                && amount >= num(&entry, "min_damage")
        };
        if !allows {
            continue;
        }
        if named {
            return id;
        }
        total += weight;
        candidates.push((id, weight));
    }
    draw(seed, total, candidates)
}

fn draw(seed: i64, total: f64, candidates: Vec<(StringName, f64)>) -> StringName {
    let mut rng = RandomNumberGenerator::new_gd();
    rng.set_seed(seed as u64);
    let mut roll = f64::from(rng.randf()) * total;
    let mut choice = StringName::from("limp");
    for (id, weight) in candidates {
        choice = id;
        roll -= weight;
        if roll < 0. {
            break;
        }
    }
    choice
}

pub(crate) fn power(def: Option<&Obj>) -> f64 {
    def.and_then(|d| {
        d.get("params")
            .to::<VarDictionary>()
            .get(&StringName::from("death_power"))
    })
    .map_or(0.0, |value| crate::game_frame::float(&value))
    .clamp(0.0, 1.0)
}

#[allow(clippy::too_many_arguments)] // Takes the values its script callers hold.
pub(crate) fn decide(
    class: Option<Obj>,
    reactions: Option<Obj>,
    head: bool,
    amount: f64,
    direction: Vector3,
    subject: i64,
    tick: i64,
    def: Option<&Obj>,
) -> Option<Obj> {
    let mut death = class?.call("new", &[]).try_to::<Obj>().ok()?;
    let seed = roll_seed(subject, tick);
    let amount = if amount.is_finite() {
        amount.max(0.0)
    } else {
        0.0
    };
    let dir = if direction.is_finite() && direction.length_squared() > 0.0001 {
        direction.normalized()
    } else {
        Vector3::ZERO
    };
    death.set("roll_seed", &seed.to_variant());
    death.set("headshot", &head.to_variant());
    death.set("damage", &amount.to_variant());
    death.set("direction", &dir.to_variant());
    if let Some(reactions) = reactions {
        let named = def
            .and_then(|d| {
                d.get("params")
                    .to::<VarDictionary>()
                    .get(&StringName::from("death_reaction"))
            })
            .map_or_else(StringName::default, |v| {
                StringName::from(v.stringify().to_string().as_str())
            });
        let id = if RULES.extends(&reactions) {
            stock(&reactions, head, power(def), &named, seed)
        } else {
            choose(reactions, head, power(def), amount, named, seed)
        };
        death.set("reaction", &id.to_variant());
    }
    Some(death)
}

static RULES: Stock = Stock::new("gs_player_ragdoll_rules.gd", &["reactions"]);

pub(crate) fn reactions(game: &Obj) -> Option<Obj> {
    let mut rules = obj(game, "ragdoll_rules")?;
    if RULES.extends(&rules) && RULES.own(&rules) == 0 {
        Some(rules)
    } else {
        rules.call("reactions", &[]).try_to().ok()
    }
}

fn stock(rules: &Obj, head: bool, power: f64, named: &StringName, seed: i64) -> StringName {
    let mut weights = [
        ("limp", 4.0),
        ("headshot_launch", 6.0),
        ("power_launch", 8.0),
        ("face_plant", 1.5),
        ("crumple", 2.5),
    ];
    let text = rules.get("reaction_weights").stringify().to_string();
    for item in text.split(',') {
        let Some((key, value)) = item.split_once('=').or_else(|| item.split_once(':')) else {
            continue;
        };
        if let Some((_, weight)) = weights.iter_mut().find(|(id, _)| *id == key.trim())
            && let Ok(value) = value.trim().parse::<f64>()
            && value.is_finite()
        {
            *weight = value.clamp(0.0, 100.0);
        }
    }
    let launches = rules.get("exaggerate").booleanize();
    let mut candidates = Vec::new();
    let mut total = 0.0;
    for (name, weight) in weights {
        if weight <= 0.0
            || (name == "headshot_launch" && (!launches || !head))
            || (name == "power_launch" && (!launches || (power < 0.5 && *named != name)))
        {
            continue;
        }
        let id = StringName::from(name);
        if *named == id {
            return id;
        }
        total += weight;
        candidates.push((id, weight));
    }
    draw(seed, total, candidates)
}
