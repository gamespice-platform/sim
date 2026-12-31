//! The arena pack's authored report and barrel tables, shared by the carry and shot paths.
use super::rig_hooks::GSSimRigHooks;
use godot::classes::{Object, Script};
use godot::prelude::*;
use godot::tools::try_load;

const PACK: &str = "res://addons/fc_weapons/aw_weapon_pack.gd";
const MODERN: &str = "res://addons/fc_weapons/modern/aw_modern.gd";
const BALLISTICS: &str = "res://addons/fc_weapons/content/aw_ballistics.gd";
const BARREL: &str = "res://addons/fc_weapons/content/aw_barrel_heat.gd";
const GUNS: &str = "res://addons/fc_weapons/content/aw_pack_guns.gd";
const CUES: &str = "res://addons/fc_weapons/view/aw_modern_cues.gd";
pub(super) const SOUND: &str = "res://addons/fc_weapons/view/aw_weapon_sound.gd";

pub(super) fn table(script: &Gd<Script>, key: &str) -> VarDictionary {
    script
        .get_script_constant_map()
        .get(key)
        .map_or_else(VarDictionary::new, |v| crate::any_dict::element(&v))
}

pub(super) fn modern(id: &StringName) -> StringName {
    let Ok(script) = try_load::<Script>(MODERN) else {
        return id.clone();
    };
    let mut rows = crate::any_dict::element(&script.get("_rows"));
    if rows.is_empty() {
        rows = VarDictionary::new();
        let files = script
            .get_script_constant_map()
            .get("FILES")
            .map_or_else(VarArray::new, |v| crate::any_dict::array(v.to()));
        for file in files.iter_shared() {
            let Ok(file) = file.try_to::<Gd<Script>>() else {
                continue;
            };
            let guns = table(&file, "GUNS");
            rows.extend_dictionary(&guns, true);
        }
    }
    let lookup = |name: &StringName| {
        crate::any_dict::element(&rows.get(name)?)
            .get("stand")?
            .try_to()
            .ok()
    };
    if let Some(stand) = lookup(id) {
        return stand;
    }
    let text = id.to_string();
    text.match_indices('_')
        .find_map(|(at, _)| lookup(&StringName::from(&text[at + 1..])))
        .unwrap_or_else(|| id.clone())
}

fn named(id: &StringName, table: &VarDictionary) -> Option<StringName> {
    let text = id.to_string();
    table
        .keys_array()
        .iter_shared()
        .filter_map(|key| key.try_to::<StringName>().ok())
        .filter(|key| text.ends_with(&format!("_{key}")))
        .max_by_key(|key| key.to_string().len())
}

pub(crate) fn gun(id: &StringName) -> (StringName, bool, bool) {
    let pack = try_load::<Script>(PACK).map_or_else(
        |_| VarDictionary::new(),
        |pack| table(&pack, "SOUND_CLASSES"),
    );
    let cues =
        try_load::<Script>(CUES).map_or_else(|_| VarDictionary::new(), |cues| table(&cues, "CUES"));
    let dirs = try_load::<Script>(GUNS).map_or_else(
        |_| VarDictionary::new(),
        |guns| crate::any_dict::element(&guns.get("dirs")),
    );
    let name = if pack.contains_key(id) || dirs.contains_key(id) || cues.contains_key(id) {
        id.clone()
    } else if let Some(name) = named(id, &cues) {
        name
    } else {
        let stand = modern(id);
        if pack.contains_key(&stand) {
            stand
        } else {
            named(&stand, &pack).unwrap_or_default()
        }
    };
    let late = dirs.contains_key(&name) || cues.contains_key(&name);
    let own = !name.is_empty() && {
        let dir = dirs.get(&name).map_or_else(
            || format!("res://addons/fc_weapons/assets/sounds/{name}/"),
            |dir| dir.stringify().to_string(),
        );
        godot::classes::ResourceLoader::singleton().exists(&format!("{dir}attack_0.ogg"))
    };
    (name, late, own)
}

pub(crate) fn class(sound: &Gd<Script>, id: &StringName, kind: &str) -> StringName {
    if matches!(kind, "swing" | "throw" | "beam") {
        return kind.into();
    }
    if let Some(name) = sound.get("_classes").to::<VarDictionary>().get(id) {
        return name.to();
    }
    table(sound, "WEAPONS").get(&modern(id)).map_or_else(
        || {
            if kind == "spawn" {
                "launcher".into()
            } else {
                "rifle".into()
            }
        },
        |v| v.to(),
    )
}

pub(super) fn carry_class(art: &Gd<Object>) -> Variant {
    let pose = art.get("pose").to::<StringName>().to_string();
    if matches!(pose.as_str(), "melee" | "thrown") {
        return Variant::nil();
    }
    let id = art.get("id").to::<StringName>();
    let mut sound = try_load::<Script>(PACK)
        .ok()
        .and_then(|p| table(&p, "SOUND_CLASSES").get(&id))
        .map_or_else(StringName::default, |v| v.to());
    if sound.is_empty()
        && let Ok(script) = try_load::<Script>(SOUND)
    {
        sound = class(&script, &id, "");
    }
    let sound = sound.to_string();
    let label = if pose == "pistol" && sound != "mpistol" {
        "pistol"
    } else if sound == "launcher" {
        "launcher"
    } else if pose == "heavy"
        && !matches!(sound.as_str(), "sniper" | "marksman" | "rail" | "grenade")
    {
        "heavy"
    } else {
        match sound.as_str() {
            "grenade" | "shotgun" | "autoshot" => "shotgun",
            "sniper" | "marksman" | "rail" => "sniper",
            "smg" | "mpistol" => "smg",
            "minigun" => "heavy",
            _ => "rifle",
        }
    };
    StringName::from(label).to_variant()
}

fn barrel(def: &Gd<Object>) -> Option<StringName> {
    let id = def.get("id").to::<StringName>().to_string();
    let id = StringName::from(id.strip_prefix("aw_").unwrap_or(&id));
    if id == "launcher" || id == "quad_launcher" {
        return Some("launcher".into());
    }
    if id == "grenade_launcher" {
        return Some(id);
    }
    let tuning = def.get("tuning").try_to::<Gd<Object>>().ok()?;
    if !tuning.get_script().is_some_and(|script| {
        script
            .get_path()
            .to_string()
            .ends_with("/gs_weapon_ballistics.gd")
    }) || def.get("behaviour_path").stringify().to_string()
        != "res://addons/gs_weapon/behaviour/gs_weapon_hitscan.gd"
    {
        return None;
    }
    let tags = def.get("tags").to::<Array<StringName>>();
    let tagged = |tag: &str| tags.contains(&StringName::from(tag));
    if tagged("energy")
        || tuning
            .get("damage_type")
            .try_to::<Gd<Object>>()
            .is_ok_and(|kind| kind.get("id").to::<StringName>() == "energy")
    {
        return None;
    }
    let script = try_load::<Script>(BALLISTICS).ok()?;
    if let Some(entry) = table(&script, "IDS").get(&id) {
        return Some(entry.to::<VarArray>().at(0).to());
    }
    let classes = table(&script, "CLASSES");
    if classes.contains_key(&id) {
        return Some(id);
    }
    for tag in tags.iter_shared() {
        if classes.contains_key(&tag) {
            return Some(tag);
        }
        if tag == "battle_rifle" {
            return Some("battle".into());
        }
    }
    Some(
        if tuning.get("pellets").to::<i64>() > 1 {
            "shotgun"
        } else if tagged("sidearm") {
            "pistol"
        } else if tagged("scoped") {
            "sniper"
        } else if tagged("heavy") {
            "lmg"
        } else {
            "rifle"
        }
        .into(),
    )
}

fn heat() -> VarDictionary {
    try_load::<Script>(BARREL).map_or_else(|_| VarDictionary::new(), |s| table(&s, "CLASSES"))
}

pub(crate) fn index(def: &Variant) -> i64 {
    let Some(name) = def.try_to::<Gd<Object>>().ok().and_then(|def| barrel(&def)) else {
        return -1;
    };
    heat()
        .keys_array()
        .iter_shared()
        .position(|v| v.to::<StringName>() == name)
        .map_or(-1, |pos| pos as i64)
}

pub(super) fn kick(def: Option<Gd<Object>>) -> [f64; 3] {
    let Some(def) = def else {
        return [1.0, 0.0, 0.18];
    };
    let Ok(tuning) = def.get("tuning").try_to::<Gd<Object>>() else {
        return [1.0, 0.0, 0.18];
    };
    if !tuning.get_script().is_some_and(|script| {
        script
            .get_path()
            .to_string()
            .ends_with("/gs_weapon_ballistics.gd")
    }) {
        return [1.0, 0.0, 0.18];
    }
    let recoil = tuning.get("recoil_pitch").to::<f64>().max(0.0);
    let weight = barrel(&def)
        .and_then(|kind| heat().get(&kind))
        .map_or(1.0, |row| row.to::<VarArray>().at(5).to());
    [
        (0.9 + 0.2 * recoil) * weight,
        0.4 + 0.7 * recoil,
        0.14 + 0.05 * recoil,
    ]
}

#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn aw_sound_class(id: StringName, kind: StringName) -> StringName {
        try_load::<Script>(SOUND).map_or_else(
            |_| "rifle".into(),
            |sound| class(&sound, &id, &kind.to_string()),
        )
    }
    #[func]
    fn aw_gun(id: StringName) -> StringName {
        gun(&id).0
    }
    #[func]
    fn aw_has_gun_sound(id: StringName) -> bool {
        gun(&id).2
    }
    #[func]
    fn aw_heat_index(def: Variant) -> i64 {
        index(&def)
    }
    #[func]
    fn aw_heat_class(def: Option<Gd<Object>>) -> StringName {
        def.and_then(|def| barrel(&def)).unwrap_or_default()
    }
    #[func]
    fn aw_shove(def: Option<Gd<Object>>) -> Array<f64> {
        Array::from(kick(def).to_vec())
    }
}
