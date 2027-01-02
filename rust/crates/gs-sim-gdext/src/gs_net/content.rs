//! Profile discovery keeps tier precedence independent of directory enumeration order.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use crate::stock::Stock;
use godot::classes::{DirAccess, FileAccess, Os, RefCounted, Script};
use godot::prelude::*;
type Obj = Gd<Object>;
pub(crate) mod platform;
static SET: Stock = Stock::new(
    "gs_profile_set.gd",
    &[
        "_tier_dirs",
        "_roots",
        "_id_ok",
        "_legacy_ok",
        "_files_for",
        "is_removed",
    ],
);
thread_local! {
 static CONFIG:Option<Gd<Script>>=try_load::<Script>("res://addons/gs_core/core/gs_addon_config.gd").ok();
 static LEGACY:Option<Gd<Script>>=try_load::<Script>("res://addons/gs_core/core/gs_cfg_legacy.gd").ok();
}
fn valid(id: &GString) -> bool {
    let id = id.to_string();
    !id.trim().is_empty() && !id.contains(['/', '\\', ':']) && !id.contains("..")
}
fn defaults() -> PackedStringArray {
    let mut paths = PackedStringArray::new();
    paths.push("res://cfg");
    let os = Os::singleton();
    let exe = os.get_executable_path().get_base_dir();
    if !exe.is_empty() {
        paths.push(&exe.path_join("cfg"))
    }
    paths.push("user://cfg");
    let mut args = os
        .get_cmdline_user_args()
        .as_slice()
        .iter()
        .chain(os.get_cmdline_args().as_slice())
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .into_iter();
    let mut given = None;
    while let Some(arg) = args.next() {
        if arg == "--config"
            && let Some(value) = args.next()
        {
            given = Some(value);
            break;
        }
        if let Some(value) = arg.strip_prefix("--config=") {
            given = Some(value.to_string());
            break;
        }
    }
    let given = given.unwrap_or_else(|| {
        CONFIG.with(|cfg| {
            cfg.as_ref().map_or_else(String::new, |cfg| {
                cfg.get("config_root").stringify().to_string()
            })
        })
    });
    if !given.is_empty() {
        paths.push(&GString::from(&given))
    }
    paths
}
fn roots(set: &Obj) -> PackedStringArray {
    let list = set.get("roots").to::<PackedStringArray>();
    if list.is_empty() { defaults() } else { list }
}
fn arrays(set: &mut Obj, rel: GString) -> VarDictionary {
    if SET.own(set) & 1 != 0 {
        return set.call("_tier_dirs", vslice![rel]).to();
    }
    dirs(set, rel)
}
fn dirs(set: &mut Obj, rel: GString) -> VarDictionary {
    let rel = if rel.is_empty() {
        set.get("rel_path").stringify()
    } else {
        rel
    };
    let mut out = VarDictionary::new();
    for tier in ["addon", "game", "user", "server"] {
        out.set(tier, &VarArray::new())
    }
    if CONFIG.with(|cfg| {
        cfg.as_ref()
            .is_some_and(|cfg| cfg.get("user_tier_enabled").booleanize())
    }) {
        let user = set
            .get("user_root")
            .stringify()
            .path_join("user")
            .path_join(&rel);
        if DirAccess::dir_exists_absolute(&user) {
            out.at("user").to::<VarArray>().push(&user.to_variant())
        }
    }
    let check = |set: &mut Obj, name: &str| -> GString {
        let value = set.get(name).stringify();
        if value.is_empty() {
            return value;
        }
        let ok = if SET.own(set) & 4 != 0 {
            set.call("_id_ok", vslice![value]).booleanize()
        } else {
            valid(&value)
        };
        if !ok {
            godot_error!("GSProfileSet: bad {name} name '{value}'");
            return GString::new();
        }
        value
    };
    let addon = check(set, "addon_name");
    let game = check(set, "game");
    let mut names = PackedStringArray::new();
    if !game.is_empty() {
        if let Some(cfg) = CONFIG.with(|cfg| cfg.clone()) {
            let former = cfg.get("former_games").to::<VarDictionary>();
            if let Some(old) = former
                .get(&game)
                .and_then(|v| v.try_to::<PackedStringArray>().ok())
            {
                names = old
            }
        }
        names.push(&game);
    }
    let roots = if SET.own(set) & 2 != 0 {
        set.call("_roots", &[]).to()
    } else {
        roots(set)
    };
    let mut legacy = set.get("_legacy_new").to::<VarDictionary>();
    let mut add = |tier: &str, base: &str, name: &GString, replacement: &str| {
        for root in roots.as_slice() {
            let mut path = root.path_join(base);
            if !name.is_empty() {
                path = path.path_join(name)
            }
            path = path.path_join(&rel);
            if !DirAccess::dir_exists_absolute(&path) {
                continue;
            }
            out.at(tier).to::<VarArray>().push(&path.to_variant());
            let mirror = if replacement == "server-kind" {
                if !game.is_empty() {
                    root.path_join("server/game")
                        .path_join(&game)
                        .path_join(&rel)
                } else if !addon.is_empty() {
                    root.path_join("server/addon")
                        .path_join(&addon)
                        .path_join(&rel)
                } else {
                    GString::new()
                }
            } else if !replacement.is_empty() {
                root.path_join(replacement).path_join(name).path_join(&rel)
            } else {
                GString::new()
            };
            if !mirror.is_empty() {
                legacy.set(&path, &mirror)
            }
        }
    };
    if !addon.is_empty() {
        add("addon", "addons", &addon, "addon");
        add("addon", "addon", &addon, "")
    }
    for (base, modern) in [("games", "game"), ("game", "")] {
        for name in names.as_slice() {
            add("game", base, name, modern)
        }
    }
    add("server", "server", &GString::new(), "server-kind");
    if !addon.is_empty() {
        add("server", "server/addons", &addon, "server/addon");
        add("server", "server/addon", &addon, "")
    }
    for (base, modern) in [("server/games", "server/game"), ("server/game", "")] {
        for name in names.as_slice() {
            add("server", base, name, modern)
        }
    }
    out
}
fn legacy(set: &Obj, dir: &GString, path: &GString) -> bool {
    let Some(new) = set
        .get("_legacy_new")
        .to::<VarDictionary>()
        .get(dir)
        .map(|v| v.stringify())
        .filter(|s| !s.is_empty())
    else {
        return true;
    };
    let full = path.to_string();
    let prefix = format!("{dir}/");
    let next = new.path_join(full.strip_prefix(&prefix).unwrap_or(&full));
    LEGACY.with(|shim| {
        shim.as_ref().is_some_and(|script| {
            script
                .clone()
                .call("find", vslice![*path, next])
                .stringify()
                == *path
        })
    })
}
fn paths(dir: &GString, id: &GString) -> [GString; 3] {
    let file = GString::from(&format!("{id}.yml"));
    let nested = dir.path_join(id);
    [
        dir.path_join(&file),
        nested.path_join(&file),
        nested.path_join("profile.yml"),
    ]
}
fn files(set: &mut Obj, id: &GString) -> VarArray {
    let mut out = VarArray::new();
    let tiers = arrays(set, GString::new());
    for tier in ["addon", "game", "user", "server"] {
        for value in tiers.at(tier).to::<VarArray>().iter_shared() {
            let dir = value.stringify();
            for path in paths(&dir, id) {
                if !FileAccess::file_exists(&path) {
                    continue;
                }
                let use_it = if SET.own(set) & 8 != 0 {
                    set.call("_legacy_ok", vslice![dir, path]).booleanize()
                } else {
                    legacy(set, &dir, &path)
                };
                if use_it {
                    out.push(&vdict! {"path"=>&path,"tier"=>tier}.to_variant())
                }
            }
        }
    }
    out
}
fn removed(set: &mut Obj, id: &GString) -> bool {
    if SET.own(set) & 32 != 0 {
        return set.call("is_removed", vslice![*id]).booleanize();
    }
    if set
        .get("removed_ids")
        .to::<PackedStringArray>()
        .as_slice()
        .contains(id)
    {
        return true;
    }
    let tomb = GString::from(&format!("{id}.deleted"));
    arrays(set, GString::new())
        .at("server")
        .to::<VarArray>()
        .iter_shared()
        .any(|dir| FileAccess::file_exists(&dir.stringify().path_join(&tomb)))
}
fn listing(set: &mut Obj) -> PackedStringArray {
    let mut found = std::collections::BTreeSet::new();
    let dirs = arrays(set, GString::new());
    for tier in dirs.values_array().iter_shared() {
        for dir in tier.to::<VarArray>().iter_shared() {
            let dir = dir.stringify();
            for file in DirAccess::get_files_at(&dir).as_slice() {
                if file.get_extension().to_string().eq_ignore_ascii_case("yml") {
                    found.insert(file.get_basename().to_string());
                }
            }
            for child in DirAccess::get_directories_at(&dir).as_slice() {
                if paths(&dir, child)[1..].iter().any(FileAccess::file_exists) {
                    found.insert(child.to_string());
                }
            }
        }
    }
    for key in ["implicit_ids", "added_ids"] {
        for id in set.get(key).to::<PackedStringArray>().as_slice() {
            found.insert(id.to_string());
        }
    }
    let mut out = PackedStringArray::new();
    for id in found {
        let id = GString::from(&id);
        if !removed(set, &id) {
            out.push(&id)
        }
    }
    out
}
#[derive(GodotClass)]
#[class(base=RefCounted,init,tool)]
pub struct GSSimProfileSet {
    base: Base<RefCounted>,
}
#[godot_api]
impl GSSimProfileSet {
    #[func]
    fn default_roots() -> PackedStringArray {
        defaults()
    }
    #[func(gd_self, rename = stock_list_ids)]
    fn list_ids(this: Gd<Self>) -> PackedStringArray {
        listing(&mut this.upcast())
    }
    #[func(gd_self, rename = stock_has_id)]
    fn has_id(this: Gd<Self>, id: GString) -> bool {
        let mut set = this.upcast::<Object>();
        let ok = if SET.own(&set) & 4 != 0 {
            set.call("_id_ok", vslice![id]).booleanize()
        } else {
            valid(&id)
        };
        if !ok || removed(&mut set, &id) {
            return false;
        }
        if ["implicit_ids", "added_ids"].iter().any(|key| {
            set.get(*key)
                .to::<PackedStringArray>()
                .as_slice()
                .contains(&id)
        }) {
            return true;
        }
        if SET.own(&set) & 16 != 0 {
            return set.call("_files_for", vslice![id]).booleanize();
        }
        !files(&mut set, &id).is_empty()
    }
    #[func(gd_self)]
    fn is_removed(this: Gd<Self>, id: GString) -> bool {
        let _entered = crate::stock::entered(&this, "is_removed");
        removed(&mut this.upcast(), &id)
    }
    #[func(gd_self, rename = stock_clear_cache)]
    fn clear_cache(this: Gd<Self>) {
        this.upcast::<Object>()
            .get("_cache")
            .to::<VarDictionary>()
            .clear()
    }
    #[func]
    fn _id_ok(&self, id: GString) -> bool {
        valid(&id)
    }
    #[func(gd_self)]
    fn _roots(this: Gd<Self>) -> PackedStringArray {
        roots(&this.upcast())
    }
    #[func(gd_self)]
    fn _tier_dirs(this: Gd<Self>, #[opt(default=&GString::new())] rel: GString) -> VarDictionary {
        dirs(&mut this.upcast(), rel)
    }
    #[func(gd_self)]
    fn _legacy_ok(this: Gd<Self>, dir: GString, p: GString) -> bool {
        legacy(&this.upcast(), &dir, &p)
    }
    #[func(gd_self)]
    fn _files_for(this: Gd<Self>, id: GString) -> VarArray {
        files(&mut this.upcast(), &id)
    }
}
