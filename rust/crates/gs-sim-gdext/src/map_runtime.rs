//! Runtime creation, translated scripts and the command log of map I/O.
use godot::builtin::AnyArray;
use godot::prelude::*;

use crate::map_entities::{accept, event, key, output};
use crate::map_movers::{flag, whole};
use crate::map_queue::resolve;
use crate::stock::Stock;

type Obj = Gd<Object>;
static ENTITY: Stock = Stock::new("gs_map_entity.gd", &["load_record"]);
static TEMPLATE: Stock = Stock::new(
    "gs_map_template.gd",
    &["_input", "_names", "_spawn", "_fix_names", "has_spawnflag"],
);
static MAKER: Stock = Stock::new("gs_map_entity_maker.gd", &["_input", "_spawn"]);
static SCRIPT: Stock = Stock::new("gs_map_script.gd", &["_input", "valid_op"]);
static CLIENT: Stock = Stock::new("gs_map_client_command.gd", &["_input"]);
static SERVER: Stock = Stock::new("gs_map_server_command.gd", &["_input"]);
static IO: Stock = Stock::new(
    "gs_map_io.gd",
    &[
        "find",
        "spawn_record",
        "_next_index",
        "_make",
        "_index_name",
        "record_command",
        "record_client_command",
        "run_script",
    ],
);

fn stock(kind: &Stock, node: &Obj) -> bool {
    kind.extends(node) && kind.own(node) == 0
}

fn find(io: &mut Obj, name: GString) -> VarArray {
    if IO.own(io) & 1 != 0 {
        return io.call("find", &[name.to_variant()]).to();
    }
    resolve(io, name, Variant::nil(), Variant::nil())
}

pub(crate) fn input(
    io: &mut Obj,
    node: &mut Obj,
    name: &str,
    param: &GString,
    actor: &Variant,
    caller: &Variant,
) -> Option<bool> {
    if stock(&MAKER, node) {
        if !matches!(
            name,
            "forcespawn"
                | "forcespawnatentityorigin"
                | "forcespawnatentitycenter"
                | "forcespawnatposition"
        ) {
            return Some(false);
        }
        if flag(node, "enabled") {
            if name != "forcespawn" {
                event(
                    io,
                    "maker_at",
                    vdict! {"entity"=>&node.get("index"),"input"=>name,"at"=>param},
                );
            }
            let mut spawned = false;
            for item in find(io, key(node, "entitytemplate")).iter_shared() {
                if let Ok(mut template) = item.try_to::<Obj>()
                    && TEMPLATE.extends(&template)
                {
                    spawned |= accept(
                        io,
                        &mut template,
                        &"ForceSpawn".to_variant(),
                        &GString::new().to_variant(),
                        actor,
                        &node.to_variant(),
                    );
                }
            }
            output(
                io,
                node,
                if spawned {
                    "OnEntitySpawned"
                } else {
                    "OnEntityFailedSpawn"
                },
                actor.clone(),
                GString::new(),
            );
        }
    } else if stock(&TEMPLATE, node) {
        if !matches!(name, "forcespawn" | "forcespawnrandomtemplate") {
            return Some(false);
        }
        let mut names = (1..=16)
            .map(|n| key(node, &format!("template{n:02}")))
            .filter(|v| !v.is_empty())
            .collect::<Vec<_>>();
        if name == "forcespawnrandomtemplate" {
            if names.is_empty() {
                return Some(true);
            }
            let mut stream = crate::map_timers::stream(io, node);
            let n = crate::map_logic::draw(&mut stream, names.len());
            names = vec![names[n].clone()];
        }
        let maker = caller
            .try_to::<Obj>()
            .ok()
            .filter(|obj| ENTITY.extends(obj))
            .map_or(-1, |obj| whole(&obj, "index"));
        spawn(io, node, names, actor, maker);
    } else if stock(&SCRIPT, node) {
        if name != "runcode" {
            return Some(false);
        }
        if IO.own(io) & 128 != 0 {
            io.call("run_script", &[node.to_variant()]);
        } else {
            run_script(io, node);
        }
    } else if stock(&CLIENT, node) || stock(&SERVER, node) {
        if name != "command" {
            return Some(false);
        }
        let client = CLIENT.extends(node);
        if IO.own(io) & (if client { 64 } else { 32 }) != 0 {
            io.call(
                if client {
                    "record_client_command"
                } else {
                    "record_command"
                },
                vslice![*node, *param],
            );
        } else {
            commands(io, node, param, client);
        }
    } else {
        return None;
    }
    Some(true)
}

fn spawn(io: &mut Obj, node: &mut Obj, names: Vec<GString>, actor: &Variant, maker: i64) {
    let count = whole(node, "_copies") + 1;
    node.set("_copies", &count.to_variant());
    let preserve = key(node, "spawnflags").to_float() as i64 & 2 != 0;
    let mut sources = Vec::new();
    let mut renamed = VarDictionary::new();
    for name in names {
        for item in find(io, name).iter_shared() {
            let Ok(src) = item.try_to::<Obj>() else {
                continue;
            };
            let target = src.get("targetname").to_string();
            if !preserve && !target.is_empty() {
                renamed.set(target.to_lowercase(), format!("{target}&{count:04}"));
            }
            sources.push(src);
        }
    }
    let fix = |record: &mut VarDictionary, field: &str| {
        let name = record
            .get(field)
            .map_or_else(String::new, |v| v.to_string().to_lowercase());
        if let Some(next) = renamed.get(name.as_str()) {
            record.set(field, &next);
        }
    };
    for source in sources {
        let mut record = source.get("record").to::<VarDictionary>().duplicate_deep();
        if let Some(target) = renamed.get(source.get("targetname").to_string().to_lowercase()) {
            record.set("targetname", &target);
        }
        if !renamed.is_empty() {
            fix(&mut record, "parentname");
            if let Some(rows) = record
                .get("outputs")
                .and_then(|v| v.try_to::<AnyArray>().ok())
            {
                for row in rows.iter_shared() {
                    if let Ok(mut link) = row.try_to::<VarDictionary>() {
                        fix(&mut link, "target");
                    }
                }
            }
        }
        let copy = spawn_record(io, record);
        event(
            io,
            "template_spawn",
            vdict! {"template"=>&node.get("index"),"source"=>&source.get("index"),"entity"=>&copy.get("index"),"maker"=>maker},
        );
    }
    output(io, node, "OnEntitySpawned", actor.clone(), GString::new());
}

fn spawn_record(io: &mut Obj, record: VarDictionary) -> Obj {
    if IO.own(io) & 30 != 0 {
        return io.call("spawn_record", &[record.to_variant()]).to();
    }
    spawn_stock(io, record)
}

/// A template's copy: the next free index, its entity made and told that the map spawned it.
pub(crate) fn spawn_stock(io: &mut Obj, mut record: VarDictionary) -> Obj {
    let index = io
        .get("_by_index")
        .to::<VarDictionary>()
        .keys_array()
        .iter_shared()
        .filter_map(|v| v.try_to::<i64>().ok())
        .max()
        .unwrap_or(-1)
        + 1;
    record.set("index", index);
    let mut entity = make(io, &record);
    #[cfg(all(
        feature = "zombie",
        feature = "figure",
        feature = "present",
        feature = "survivors",
        feature = "volumes"
    ))]
    if crate::zz::maker::start(&mut entity, io) {
        return entity;
    }
    entity.call("on_map_spawn", &[io.to_variant()]);
    entity
}

/// The entity of one record, of its classname's script, listed on the runtime by index and by name.
pub(crate) fn make(io: &mut Obj, record: &VarDictionary) -> Obj {
    let class = record.at("classname").to_string().to_lowercase();
    let mut script = io
        .get("_classes")
        .to::<VarDictionary>()
        .get(class.as_str())
        .unwrap_or_else(|| io.get("_entity_type"))
        .to::<Obj>();
    let mut entity = script.call("new", &[]).to::<Obj>();
    // Construction and the class-specific configuration run once per new entity.
    entity.call("load_record", &[record.to_variant()]);
    io.get("entities").call("append", &[entity.to_variant()]);
    io.get("_by_index")
        .to::<VarDictionary>()
        .set(whole(&entity, "index"), &entity);
    let target = entity.get("targetname").to_string().to_lowercase();
    if !target.is_empty() {
        let mut by_name = io.get("_by_name").to::<VarDictionary>();
        let mut entries = by_name
            .get(target.as_str())
            .map(|v| v.to::<VarArray>())
            .unwrap_or_default();
        entries.push(&entity.to_variant());
        by_name.set(target.as_str(), &entries);
    }
    if flag(&entity, "animated") {
        io.get("_animated").call("append", &[entity.to_variant()]);
    }
    entity
}

fn operation(data: &VarDictionary, name: &str) -> bool {
    let range = |key: &str, lo: f64, hi: f64| {
        data.get(key).is_some_and(|v| {
            matches!(v.get_type(), VariantType::FLOAT | VariantType::INT)
                && v.try_to_relaxed::<f64>()
                    .is_ok_and(|f| (lo..=hi).contains(&f))
        })
    };
    match name {
        "kill_players" => data.len() == 1,
        "cleanup_map" => data.len() == 2 && range("delay", 0.0, 60.0),
        "set_player_speed" => {
            data.len() == 3
                && range("value", 1.0, 5000.0)
                && data.get("kind").is_some_and(|v| {
                    v.get_type() == VariantType::STRING
                        && matches!(v.to_string().as_str(), "run" | "walk")
                })
        }
        _ => false,
    }
}

fn run_script(io: &mut Obj, node: &Obj) {
    let mut log = io.get("scripts").to::<VarArray>();
    let ops = node
        .get("record")
        .to::<VarDictionary>()
        .get("script")
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .filter(|s| {
            s.get("status")
                .is_some_and(|v| v.to_string() == "translated")
        })
        .and_then(|s| s.get("ops"))
        .and_then(|v| v.try_to::<AnyArray>().ok());
    let Some(ops) = ops.filter(|rows| !rows.is_empty()) else {
        log.push(
            &vdict! {"tick"=>&io.get("now"),"entity"=>&node.get("index"),"op"=>"","allowed"=>false}
                .to_variant(),
        );
        return;
    };
    for row in ops.iter_shared() {
        let data = row.try_to::<VarDictionary>().unwrap_or_default();
        let op = data.get("op").map_or_else(String::new, |v| v.to_string());
        let allowed = operation(&data, &op);
        log.push(
            &vdict! {"tick"=>&io.get("now"),"entity"=>&node.get("index"),"op"=>op.as_str(),"allowed"=>allowed}
                .to_variant(),
        );
        if allowed {
            event(io, &format!("script.{op}"), data.duplicate_shallow());
        }
    }
}

const NEVER: &[&str] = &[
    "quit",
    "exit",
    "exec",
    "alias",
    "bind",
    "unbind",
    "connect",
    "disconnect",
    "map",
    "changelevel",
    "kick",
    "kickid",
    "ban",
    "banid",
    "addip",
    "rcon",
    "rcon_password",
    "sv_password",
    "script",
    "lua_run",
    "sm",
    "plugin_load",
    "writeid",
    "cfg",
    "echo",
    "wait",
    "toggle",
    "incrementvar",
    "cvarlist",
    "find",
    "changemap",
    "gamechange",
    "game",
    "sv_map",
    "restart",
    "shutdown",
    "sv_cheats",
    "writeconfig",
    "host_writeconfig",
    "load",
    "save",
    "sv_rcon",
    "setpause",
    "unpause",
    "_restart",
    "disconnect_all",
    "status",
    "mp_restartgame",
];

fn judge(
    text: &str,
    name: &str,
    args: &str,
    allow: &PackedStringArray,
) -> (&'static str, &'static str) {
    if text.chars().count() > 256 {
        return ("denied", "too long");
    }
    if name.is_empty()
        || !name
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'_' | b'.'))
    {
        return ("denied", "not a plain command name");
    }
    if matches!(name, "say" | "say_team") {
        if args.chars().count() > 200 || args.contains('\n') {
            return ("denied", "chat line too long");
        }
        if args.starts_with(['!', '/']) || args.starts_with("\"!") || args.starts_with("\"/") {
            return ("denied", "chat line would be read as a command");
        }
        return ("say", "");
    }
    if NEVER.contains(&name)
        || name.starts_with("rcon")
        || name.starts_with("sv_rcon")
        || name.starts_with("ds_")
    {
        return ("denied", "never allowed");
    }
    if !allow
        .as_slice()
        .iter()
        .any(|pattern| GString::from(name).matchn_glob(pattern))
    {
        return ("denied", "not on the allow-list");
    }
    if !args
        .bytes()
        .all(|c| c.is_ascii_alphanumeric() || b"_.,:+- ".contains(&c))
    {
        return ("denied", "value has characters a setting never needs");
    }
    ("cvar", "")
}

pub(crate) fn commands(io: &mut Obj, node: &Obj, param: &GString, client: bool) {
    let allow = io.get("command_allow").to::<PackedStringArray>();
    let mut log = io.get("commands").to::<VarArray>();
    for text in param
        .to_string()
        .split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let (word, args) = text.split_once(' ').unwrap_or((text, ""));
        let name = word.to_lowercase();
        let (kind, reason) = if client {
            ("clientcommand", "client commands are never run")
        } else {
            judge(text, &name, args.trim(), &allow)
        };
        let allowed = reason.is_empty();
        let rec = vdict! {"tick"=>&io.get("now"),"entity"=>&node.get("index"),"text"=>text,"name"=>name,"kind"=>kind,"allowed"=>allowed,"reason"=>reason};
        log.push(&rec.to_variant());
        if allowed {
            event(io, kind, rec);
        }
    }
}
