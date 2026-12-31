//! Stock surface aliases are ordered. Longer words take priority over the
//! material families that also occur in their names.
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::prelude::*;
const GROUPS: &[(&str, &str)] = &[
    ("water", "water slosh wade"),
    ("grate", "grate grating chainlink vent duct catwalk"),
    ("concrete", "sandstone"),
    ("snow", "snow ice"),
    (
        "carpet",
        "carpet rug fabric cloth foam rubber linoleum mattress mat",
    ),
    ("gravel", "gravel pebble"),
    ("sand", "sand"),
    ("mud", "mud muck slime"),
    ("dirt", "dirt earth soil"),
    ("grass", "grass lawn turf leaves foliage moss field"),
    (
        "wood",
        "wood plank floorboard parquet deck gym stage cardboard",
    ),
    ("metal", "metal steel iron tin computer"),
    ("tile", "tile ceramic porcelain glass marble"),
    (
        "concrete",
        "concrete stone rock asphalt road brick cement pavement sidewalk kerb curb roof plaster",
    ),
];
pub(crate) fn surface(name: &str) -> StringName {
    let low = name.to_lowercase();
    let words = GString::from(name)
        .to_variant()
        .call("to_snake_case", &[])
        .stringify()
        .to_string();
    for (kind, aliases) in GROUPS {
        for alias in aliases.split_ascii_whitespace() {
            if !low.contains(alias) {
                continue;
            }
            let words = words.split(|c: char| !c.is_ascii_lowercase());
            let matches = match alias {
                "mat" | "tin" | "rug" | "gym" | "water" | "wade" | "slosh" => {
                    words.clone().any(|word| word == alias)
                }
                "ice" | "vent" | "duct" | "mud" => {
                    words.clone().any(|word| word.starts_with(alias))
                }
                _ => true,
            };
            if matches {
                return StringName::from(*kind);
            }
        }
    }
    StringName::default()
}
pub(crate) fn slide(name: &StringName) -> StringName {
    let suffix = match surface(&name.to_string()).to_string().as_str() {
        "grate" | "metal" => "metal",
        "dirt" | "gravel" | "sand" | "mud" | "grass" => "grass",
        "concrete" | "tile" => "concrete",
        "carpet" => "carpet",
        "wood" => "wood",
        "snow" => "snow",
        _ => "generic",
    };
    StringName::from(&format!("slide_{suffix}"))
}
pub(crate) fn lookup(cat: &Gd<Object>, key: &Variant) -> Option<Gd<Object>> {
    static FIND: Stock = Stock::new("gs_audio_catalogue.gd", &["find", "_ensure_index"]);
    if !FIND.extends(cat) || FIND.own(cat) != 0 {
        return cat
            .clone()
            .call("find", std::slice::from_ref(key))
            .try_to()
            .ok();
    }
    let defs = cat.get("defs").to::<AnyArray>();
    let mut index = cat.get("_by_id").to::<VarDictionary>();
    if index.len() != defs.len() {
        index.clear();
        for row in defs.iter_shared() {
            if let Ok(def) = row.try_to::<Gd<Object>>() {
                index.set(&def.get("id"), &row);
            }
        }
    }
    index.get(key)?.try_to().ok()
}

pub(crate) fn steps(manager: &Gd<Object>, key: &StringName, gear: bool) -> Array<StringName> {
    if gear {
        return Array::from(&[
            StringName::from(&format!("gear_{key}")),
            StringName::from(&format!("gear_{key}_own")),
        ]);
    }
    let word = surface(&key.to_string()).to_string();
    let kind = if word.is_empty() {
        "concrete"
    } else {
        word.as_str()
    };
    let walk = StringName::from(&format!("footstep_{kind}"));
    let run = StringName::from(&format!("footstep_{kind}_run"));
    let land = if kind == "water" {
        run.clone()
    } else {
        StringName::from(&format!("land_{kind}"))
    };
    let catalogue = crate::game_frame::obj(manager, "catalogue");
    let select = |id: StringName| {
        if catalogue
            .as_ref()
            .is_some_and(|cat| lookup(cat, &id.to_variant()).is_none())
        {
            walk.clone()
        } else {
            id
        }
    };
    Array::from(&[walk.clone(), select(run), select(land)])
}
