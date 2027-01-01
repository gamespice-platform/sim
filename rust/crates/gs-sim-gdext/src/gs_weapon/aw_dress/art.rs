//! Registered attachment sources. The shipped packs read their own art rows directly.
use godot::classes::{ResourceLoader, Script};
use godot::prelude::*;
use godot::tools::try_load;

const ARENA: &str = "res://addons/fc_weapons/content/aw_attachment_pack.gd";
const ZEE: &str = "res://addons/zee_weapons/art/zee_weapon_art_table_paths.gd";
const MODERN: &str = "res://addons/zz_modern_weapons/zz_weapon_zee_art.gd";
const MODERN_ART: &str = "res://addons/zz_modern_weapons/zz_weapon_art.gd";

pub(super) fn arena(class: &Gd<Script>, id: &StringName) -> VarDictionary {
    let constants = class.get_script_constant_map();
    let Some(row) = constants
        .get("ROWS")
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .and_then(|rows| rows.get(id))
        .and_then(|v| v.try_to::<VarDictionary>().ok())
    else {
        return VarDictionary::new();
    };
    if row
        .get("mount")
        .is_some_and(|v| v.stringify().to_string() == "ammo")
        || row.get("art").is_some_and(|v| !v.booleanize())
    {
        return VarDictionary::new();
    }
    let dir = constants
        .get("MODEL_DIR")
        .map_or_else(GString::new, |v| v.stringify());
    let mut path = format!("{dir}{id}.tscn");
    if let Some(other) = row.get("stand_in")
        && !ResourceLoader::singleton().exists(path.as_str())
    {
        path = format!("{dir}{}.tscn", other.stringify());
    }
    let mut art = VarDictionary::new();
    art.set("path", &GString::from(path.as_str()));
    art.set(
        "hides",
        &row.get("hides")
            .unwrap_or_else(|| VarArray::new().to_variant()),
    );
    art.set(
        "aim",
        &row.get("aim")
            .unwrap_or_else(|| StringName::default().to_variant()),
    );
    art.set(
        "zoom",
        row.get("zoom")
            .and_then(|v| v.try_to_relaxed::<f64>().ok())
            .unwrap_or_default(),
    );
    for key in ["beam", "zooms", "true_size", "overlap", "whole_barrel"] {
        if let Some(value) = row.get(key) {
            art.set(key, &value);
        }
    }
    art
}

pub(super) fn modern(id: &StringName) -> VarDictionary {
    let mut row = VarDictionary::new();
    let name = id.to_string();
    if !matches!(
        name.as_str(),
        "zz_red_dot" | "zz_scope_4x" | "zz_suppressor" | "zz_extended_mag" | "zz_grip" | "zz_laser"
    ) {
        return row;
    }
    let Ok(class) = try_load::<Script>(MODERN_ART) else {
        return row;
    };
    let mut root = class.get("_asset_dir").stringify();
    if root.is_empty() {
        root = class
            .get_script_constant_map()
            .get("DEFAULT_ASSET_DIR")
            .map_or_else(GString::new, |v| v.stringify());
    }
    let dir = root.to_string();
    row.set(
        "path",
        &GString::from(format!("{}/attachments/{name}.tscn", dir.trim_end_matches('/')).as_str()),
    );
    row.set("hides", &VarArray::new());
    if name == "zz_red_dot" {
        row.set("aim", &StringName::from("glass"));
    }
    if name == "zz_scope_4x" {
        row.set("aim", &StringName::from("scoped"));
        row.set("zoom", 0.25);
    }
    row
}

pub(in crate::gs_weapon) fn zee(id: &StringName) -> VarDictionary {
    let mut row = VarDictionary::new();
    let key = match id.to_string().as_str() {
        "zee_red_dot" => "SCOPE_SMALL",
        "zee_scope" => "SCOPE_LARGE",
        "zee_suppressor" => "SILENCER_SMALL",
        _ => return row,
    };
    let Some(path) = try_load::<Script>(ZEE)
        .ok()
        .and_then(|s| s.get_script_constant_map().get(key))
    else {
        return row;
    };
    row.set("path", &path);
    row.set("hides", &VarArray::new());
    if key == "SCOPE_SMALL" {
        row.set("aim", &StringName::from("glass"));
    }
    if key == "SCOPE_LARGE" {
        row.set("aim", &StringName::from("scoped"));
        row.set("zoom", 0.4);
    }
    row
}

pub(in crate::gs_weapon) fn registered(source: &Callable, id: &StringName) -> VarDictionary {
    if source.get_bound_arguments_count() == 0
        && let Some(class) = source
            .object()
            .and_then(|object| object.try_cast::<Script>().ok())
    {
        let path = class.get_path().to_string();
        let method = source.method_name();
        if path == ARENA && method == Some("art_of".into()) {
            return arena(&class, id);
        }
        if path == MODERN && method == Some("attachment_art".into()) {
            return modern(id);
        }
    }
    crate::any_dict::element(&source.call(vslice![*id]))
}
