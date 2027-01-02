//! Stock map inputs which send events to the host or change a bound model.
use godot::builtin::AnyArray;
use godot::classes::{GeometryInstance3D, Joint3D, StaticBody3D};
use godot::prelude::*;

use crate::map_entities::{enable, event, key, origin, output, report};
use crate::map_movers::{flag, number, whole};
use crate::map_shots::effect;
use crate::stock::Stock;

type Obj = Gd<Object>;
static MEASURE: Stock = Stock::new(
    "gs_map_measure_movement.gd",
    &["_input", "pairing", "_enabled_changed", "_announce"],
);
static SPAWN: Stock = Stock::new("gs_map_team_spawn.gd", &["side", "_enabled_changed"]);
static PROP: Stock = Stock::new("gs_map_prop_dynamic.gd", &["_input"]);
static NPC: Stock = Stock::new("gs_map_npc_stub.gd", &["_input"]);
static VIEW: Stock = Stock::new(
    "gs_map_view_control.gd",
    &["_input", "has_spawnflag", "key_float"],
);
static IO: Stock = Stock::new("gs_map_io.gd", &["schedule_self"]);
static TEXT: Stock = Stock::new(
    "gs_map_game_text.gd",
    &["_input", "key_float", "has_spawnflag"],
);
static HINT: Stock = Stock::new("gs_map_hud_hint.gd", &["_input", "has_spawnflag"]);
static SCORE: Stock = Stock::new(
    "gs_map_game_score.gd",
    &["_input", "key_float", "has_spawnflag"],
);
static RULES: Stock = Stock::new("gs_map_game_rules.gd", &["_input", "_won"]);
static WIN: Stock = Stock::new("gs_map_win_lose.gd", &["_input"]);
static EQUIP: Stock = Stock::new(
    "gs_map_player_equip.gd",
    &["_input", "items", "has_spawnflag"],
);
static STRIP: Stock = Stock::new("gs_map_weapon_strip.gd", &["_input"]);
static UI: Stock = Stock::new("gs_map_game_ui.gd", &["_input", "release", "has_spawnflag"]);
static TESLA: Stock = Stock::new("gs_map_tesla.gd", &["_input", "key_float"]);
static TONE: Stock = Stock::new("gs_map_tonemap.gd", &["_input"]);
static EFFECT: Stock = Stock::new(
    "gs_map_effect.gd",
    &[
        "_input",
        "_explode",
        "_data",
        "_enabled_changed",
        "has_spawnflag",
        "key_float",
    ],
);
static SOUND: Stock = Stock::new("gs_map_sound.gd", &["_input", "_play"]);
static PATH: Stock = Stock::new("gs_map_path_track.gd", &["_input"]);
static COLLISION: Stock = Stock::new("gs_map_collision_pair.gd", &["_input", "_tell"]);
static JOINT: Stock = Stock::new("gs_map_constraint.gd", &["_input", "_release", "_apply"]);
static BRUSH: Stock = Stock::new(
    "gs_map_toggle_brush.gd",
    &["_input", "_view_changed", "is_solid"],
);
static BARRIER: Stock = Stock::new(
    "gs_map_team_barrier.gd",
    &["_input", "aim", "_view_changed"],
);
static ROOM: Stock = Stock::new("gs_map_spawn_room.gd", &["_input"]);
static FILTER: Stock = Stock::new("gs_map_filter.gd", &["_input", "passes"]);

fn stock(kind: &Stock, node: &Obj) -> bool {
    kind.extends(node) && kind.own(node) == 0
}

fn value(node: &Obj, name: &str, default: f64) -> f64 {
    let v = key(node, name);
    if v.is_empty() { default } else { v.to_float() }
}

fn text(node: &Obj, name: &str, default: &str) -> GString {
    node.get("keys")
        .to::<VarDictionary>()
        .get(name)
        .map_or_else(|| default.into(), |v| v.stringify())
}

fn named(node: &Obj) -> VarDictionary {
    vdict! {"entity"=>&node.get("index"),"name"=>&node.get("targetname")}
}

pub(crate) fn input(
    io: &mut Obj,
    node: &mut Obj,
    name: &str,
    param: &GString,
    actor: &Variant,
) -> Option<bool> {
    let index = node.get("index");
    if stock(&TEXT, node) || stock(&HINT, node) {
        let flags = value(node, "spawnflags", 0.0) as i64;
        let hint = HINT.extends(node);
        if name == if hint { "sethudhint" } else { "settext" } {
            node.get("keys").to::<VarDictionary>().set("message", param);
        } else if hint && matches!(name, "showhudhint" | "hidehudhint") {
            event(
                io,
                "hud_hint",
                vdict! {"entity"=>&index,"message"=>&key(node,"message"),"show"=>name=="showhudhint","all_players"=>flags&1!=0,"activator"=>actor},
            );
        } else if !hint && name == "display" {
            event(
                io,
                "game_text",
                vdict! {"entity"=>&index,"name"=>&node.get("targetname"),"message"=>&key(node,"message"),
                "channel"=>value(node,"channel",0.0) as i64,"x"=>value(node,"x",-1.0),"y"=>value(node,"y",-1.0),
                "effect"=>value(node,"effect",0.0) as i64,"color"=>&text(node,"color","100 100 100"),
                "color2"=>&text(node,"color2","240 110 0"),"fadein"=>value(node,"fadein",1.5),
                "fadeout"=>value(node,"fadeout",0.5),"holdtime"=>value(node,"holdtime",1.2),
                "all_players"=>flags&1!=0,"activator"=>actor},
            );
        } else {
            return Some(false);
        }
    } else if stock(&SCORE, node) {
        let flags = value(node, "spawnflags", 0.0) as i64;
        let team = match name {
            "applyscore" => 0i64,
            "addscorect" => 3,
            "addscoreterrorist" => 2,
            _ => return Some(false),
        };
        if flag(node, "enabled") {
            event(
                io,
                "score",
                vdict! {"entity"=>&index,"points"=>value(node,"points",1.0) as i64,"to_team"=>flags&2!=0,
                "team"=>team,"allow_negative"=>flags&1!=0,"activator"=>actor},
            );
        }
    } else if stock(&RULES, node) {
        let mut data = named(node);
        let team = param.to_int();
        match name {
            "roundwin" => {
                output(io, node, "OnRoundWin", actor.clone(), GString::new());
                data.set("team", &node.get("team"));
                event(io, "round_win", data);
            }
            "setteam" => node.set("team", &team.to_variant()),
            "setwinner" | "setwinnerandforcecaps" | "setowner" => {
                data.set("team", team);
                event(
                    io,
                    if name == "setowner" {
                        "point_owner"
                    } else {
                        "round_win"
                    },
                    data,
                );
            }
            "setlocked" => {
                data.set("locked", team != 0);
                event(io, "point_locked", data);
            }
            _ => return Some(false),
        }
    } else if stock(&WIN, node) {
        let won = match name {
            "win" | "humanswin" => true,
            "lose" | "zombieswin" | "humanslose" => false,
            _ => return Some(false),
        };
        event(
            io,
            "round_decide",
            vdict! {"entity"=>&index,"won"=>won,"why"=>"the map ended it"},
        );
    } else if stock(&EQUIP, node) {
        let flags = value(node, "spawnflags", 0.0) as i64;
        let target = match name {
            "equipactivator" | "use" => "activator",
            "equipallplayers" => "all",
            _ => return Some(false),
        };
        if flag(node, "enabled") {
            event(
                io,
                "equip",
                vdict! {"entity"=>&index,"to"=>target,"items"=>&items(node),"strip_first"=>flags&2!=0,
                "use_only"=>flags&1!=0,"activator"=>actor},
            );
        }
    } else if stock(&STRIP, node) {
        let only = match name {
            "strip" | "stripweaponsandsuit" => GString::new(),
            "stripactiveweapon" => "active".into(),
            "stripweaponbyclassname" => param.clone(),
            _ => return Some(false),
        };
        if flag(node, "enabled") {
            event(
                io,
                "strip",
                vdict! {"entity"=>&index,"activator"=>actor,"suit"=>name=="stripweaponsandsuit","only"=>&only},
            );
        }
    } else if stock(&UI, node) {
        let flags = value(node, "spawnflags", 0.0) as i64;
        match name {
            "activate" if flag(node, "enabled") && !flag(node, "active") => {
                node.set("active", &true.to_variant());
                node.set("player", actor);
                node.set("_held", &VarDictionary::new().to_variant());
                node.set("_axes", &Vector2::ZERO.to_variant());
                event(
                    io,
                    "ui_active",
                    vdict! {"entity"=>&index,"on"=>true,"player"=>actor,"freeze"=>flags&32!=0,"hide_weapon"=>flags&64!=0},
                );
                output(io, node, "PlayerOn", node.get("player"), GString::new());
            }
            "activate" => (),
            "deactivate" => release(io, node),
            _ => return Some(false),
        }
    } else if stock(&TESLA, node) {
        if name != "dospark" {
            return Some(false);
        }
        if flag(node, "enabled") {
            let at = origin(node, io);
            event(
                io,
                "tesla_spark",
                vdict! {"entity"=>&index,"name"=>&node.get("targetname"),"origin"=>at,
                "radius"=>value(node,"m_flradius",200.0)*number(io,"unit_scale"),
                "beams_min"=>value(node,"beamcount_min",4.0) as i64,"beams_max"=>value(node,"beamcount_max",6.0) as i64,
                "lifetime_min"=>value(node,"lifetime_min",0.3),"lifetime_max"=>value(node,"lifetime_max",0.3),
                "color"=>&text(node,"m_color","255 255 255"),"keys"=>&node.get("keys")},
            );
        }
    } else if stock(&TONE, node) {
        let setting = match name {
            "setautoexposuremin" => "auto_exposure_min",
            "setautoexposuremax" => "auto_exposure_max",
            "setbloomscale" => "bloom_scale",
            _ => return Some(false),
        };
        let v = param.to_float();
        node.get("values").to::<VarDictionary>().set(setting, v);
        event(
            io,
            "tonemap",
            vdict! {"entity"=>&index,"name"=>&node.get("targetname"),"setting"=>setting,"value"=>v},
        );
    } else if stock(&EFFECT, node) {
        return Some(fx(io, node, name, actor));
    } else if stock(&SOUND, node) {
        return Some(sound(io, node, name, param));
    } else if stock(&PATH, node) {
        let on = match name {
            "enablepath" => true,
            "disablepath" => false,
            "togglepath" => !flag(node, "enabled"),
            _ => return Some(false),
        };
        enable(io, node, on);
    } else if stock(&COLLISION, node) {
        let collide = match name {
            "enablecollisions" => true,
            "disablecollisions" => false,
            _ => return Some(false),
        };
        node.set("collide", &collide.to_variant());
        event(
            io,
            "collision_pair",
            vdict! {"entity"=>&index,"a"=>&key(node,"attach1"),"b"=>&key(node,"attach2"),"collide"=>collide},
        );
    } else if stock(&JOINT, node) {
        if name != "break" {
            return Some(false);
        }
        if !flag(node, "broken") {
            node.set("broken", &true.to_variant());
            release_joint(node);
            event(
                io,
                "constraint_break",
                vdict! {"entity"=>&index,"name"=>&node.get("targetname"),"classname"=>&node.get("classname")},
            );
            output(io, node, "OnBreak", actor.clone(), GString::new());
            report(io, node, "broken", true.to_variant());
        }
    } else if stock(&BRUSH, node) {
        let (field, data) = match name {
            "alpha" => (
                "alpha",
                (param.to_float() as i64).clamp(0, 255).to_variant(),
            ),
            "setsolid" => (
                "solidity",
                (if param.to_string().trim() == "0" {
                    "never"
                } else {
                    "always"
                })
                .to_variant(),
            ),
            _ => return Some(false),
        };
        node.set(field, &data);
        report(io, node, field, data);
    } else if stock(&BARRIER, node) {
        if name != "setteam"
            || node
                .get("classname")
                .to_string()
                .eq_ignore_ascii_case("func_respawnroomvisualizer")
        {
            return Some(false);
        }
        aim(io, node, param.to_int());
    } else if stock(&ROOM, node) {
        if name != "setteam" {
            return Some(false);
        }
        let team = match param.to_int() {
            2 => 3,
            3 => 2,
            _ => 0,
        };
        for v in node.get("barriers").to::<AnyArray>().iter_shared() {
            if let Ok(mut barrier) = v.try_to::<Obj>() {
                if stock(&BARRIER, &barrier) {
                    aim(io, &mut barrier, team);
                } else {
                    barrier.call("aim", vslice![*io, team]);
                }
            }
        }
    } else if stock(&MEASURE, node) {
        if !matches!(
            name,
            "setmeasurereference" | "setmeasuretarget" | "settargetreference" | "settargetscale"
        ) {
            return Some(false);
        }
        node.get("keys")
            .to::<VarDictionary>()
            .set(&name[3..], param.to_string().trim());
        if flag(node, "enabled") {
            measure(io, node, true);
        }
    } else if stock(&PROP, node) {
        let mut data = named(node);
        match name {
            "setanimation" | "setdefaultanimation" => {
                data.set("animation", param.to_string().trim());
                data.set("default", name == "setdefaultanimation");
                event(io, "prop_animation", data);
            }
            "skin" => {
                data.set("skin", param.to_int());
                event(io, "prop_skin", data);
            }
            "enablecollision" | "disablecollision" => {
                if let Ok(model) = node.get("node").try_to::<Gd<Node>>() {
                    crate::map_entities::solid(model, name == "enablecollision");
                }
            }
            "break" => {
                output(io, node, "OnBreak", actor.clone(), GString::new());
                crate::map_entities::kill(io, node);
            }
            _ => return Some(false),
        }
    } else if stock(&NPC, node) {
        if name != "sethealth" {
            return Some(false);
        }
        let health = param.to_float().to_variant();
        node.set("health", &health);
        let mut data = named(node);
        data.set("classname", &node.get("classname"));
        data.set("health", &health);
        event(io, "npc_health", data);
        report(io, node, "health", node.get("health"));
    } else if stock(&VIEW, node) {
        match name {
            "enable" => {
                node.set("_active", &true.to_variant());
                let at = origin(node, io);
                let flags = value(node, "spawnflags", 0.0) as i64;
                event(
                    io,
                    "view_control",
                    vdict! {"entity"=>&index,"enabled"=>true,"at"=>at,"target"=>&key(node,"target"),
                    "moveto"=>&key(node,"moveto"),"fov"=>value(node,"fov",90.0),"freeze"=>flags&4!=0,"activator"=>actor},
                );
                let hold = value(node, "wait", 10.0);
                if value(node, "spawnflags", 0.0) as i64 & 8 == 0 && hold > 0.0 {
                    if IO.own(io) != 0 {
                        io.call("schedule_self", vslice![*node, "_endview", "", hold]);
                    } else {
                        crate::map_queue::schedule(
                            io,
                            node.clone(),
                            "_endview".into(),
                            GString::new(),
                            hold,
                        );
                    }
                }
            }
            "disable" | "_endview" => {
                if flag(node, "_active") {
                    node.set("_active", &false.to_variant());
                    event(
                        io,
                        "view_control",
                        vdict! {"entity"=>&index,"enabled"=>false,"activator"=>actor},
                    );
                    output(io, node, "OnEndFollow", actor.clone(), GString::new());
                }
            }
            _ => return Some(false),
        }
    } else if stock(&FILTER, node) {
        if name != "testactivator" {
            return Some(false);
        }
        #[cfg(feature = "volumes")]
        {
            let info = actor
                .try_to::<godot::builtin::AnyDictionary>()
                .unwrap_or_else(|_| {
                    let label = if actor.is_nil() {
                        GString::new()
                    } else {
                        actor.stringify()
                    };
                    vdict! {"name"=>&label}.to_variant().to()
                });
            let passed = crate::map_touch::stock_passes(node, io, &info, 0);
            output(
                io,
                node,
                if passed { "OnPass" } else { "OnFail" },
                actor.clone(),
                GString::new(),
            );
        }
        #[cfg(not(feature = "volumes"))]
        output(io, node, "OnPass", actor.clone(), GString::new());
    } else {
        return None;
    }
    Some(true)
}

fn items(node: &Obj) -> VarDictionary {
    const SKIP: &[&str] = &[
        "origin",
        "angles",
        "targetname",
        "spawnflags",
        "classname",
        "parentname",
        "hammerid",
        "globalname",
        "startdisabled",
        "filtername",
        "renderfx",
        "rendercolor",
        "renderamt",
        "rendermode",
        "disableshadows",
        "disablereceiveshadows",
    ];
    let mut items = VarDictionary::new();
    for (k, v) in node.get("keys").to::<VarDictionary>().iter_shared() {
        let name = k.to_string();
        if !SKIP.contains(&name.as_str()) && !name.starts_with("on") {
            items.set(&k, v.stringify().to_int().max(1));
        }
    }
    items
}

pub(crate) fn release(io: &mut Obj, node: &mut Obj) {
    if !flag(node, "active") {
        return;
    }
    node.set("active", &false.to_variant());
    event(
        io,
        "ui_active",
        vdict! {"entity"=>&node.get("index"),"on"=>false,"player"=>&node.get("player"),"freeze"=>false,"hide_weapon"=>false},
    );
    output(io, node, "PlayerOff", node.get("player"), GString::new());
    node.set("player", &Variant::nil());
}

fn measure(io: &mut Obj, node: &Obj, on: bool) {
    let pairing = vdict! {"measure"=>&key(node,"measuretarget"),"measure_reference"=>&key(node,"measurereference"),
    "target"=>&key(node,"target"),"target_reference"=>&key(node,"targetreference"),
    "scale"=>value(node,"targetscale",1.0),"position"=>key(node,"shouldoutputposition").to_float()!=0.0};
    event(
        io,
        "measure_movement",
        vdict! {"entity"=>&node.get("index"),"on"=>on,"pairing"=>&pairing},
    );
}

pub(crate) fn enabled(io: &mut Obj, node: &Obj, on: bool) -> bool {
    if stock(&MEASURE, node) {
        measure(io, node, on);
        return true;
    }
    if stock(&SPAWN, node) {
        let team = if flag(node, "alive") && flag(node, "enabled") {
            whole(node, "team")
        } else {
            0
        };
        event(
            io,
            "team_spawn",
            vdict! {"entity"=>&node.get("index"),"team"=>team},
        );
        return true;
    }
    if !stock(&EFFECT, node) {
        return false;
    }
    effect(io, &node.get("effect_kind").to_string(), node, on);
    true
}

fn fx(io: &mut Obj, node: &mut Obj, name: &str, actor: &Variant) -> bool {
    let single = matches!(
        node.get("classname").to_string().to_lowercase().as_str(),
        "env_explosion" | "env_shake" | "env_fade" | "env_spark" | "env_screenoverlay"
    );
    let on = match name {
        "showsprite" | "start" | "startfire" | "startspark" | "turnon" | "enable"
        | "startsteam" | "startbeam" | "lighton"
            if !single =>
        {
            true
        }
        "hidesprite" | "stop" | "extinguish" | "stopspark" | "turnoff" | "disable"
        | "stopsteam" | "stopbeam" | "lightoff"
            if !single =>
        {
            false
        }
        "togglesprite" | "togglespark" => !flag(node, "enabled"),
        "explode" | "startshake" | "fade" | "sparkonce" | "startoverlays" | "stopshake" => {
            let mut data = named(node);
            data.set("origin", origin(node, io));
            data.set("keys", &node.get("keys"));
            if name == "explode" {
                let magnitude = value(node, "imagnitude", 100.0);
                data.set("magnitude", magnitude);
                event(io, "explosion", data);
                effect(io, "explosion", node, true);
                if value(node, "spawnflags", 0.0) as i64 & 1 == 0 && magnitude > 0.0 {
                    let override_radius = value(node, "iradiusoverride", 0.0);
                    let radius = if override_radius > 0.0 {
                        override_radius
                    } else {
                        magnitude * 2.5
                    };
                    let damage = vdict! {"origin"=>origin(node,io),"radius"=>radius*number(io,"unit_scale"),"amount"=>magnitude,
                    "kind"=>"blast","source"=>&*node,"activator"=>actor};
                    io.get("area_damage").call("append", &[damage.to_variant()]);
                }
            } else {
                let kind = match name {
                    "startshake" => "shake".to_owned(),
                    "stopshake" => "shake_stop".to_owned(),
                    _ => node.get("effect_kind").to_string(),
                };
                event(io, &kind, data);
            }
            return true;
        }
        _ => return false,
    };
    enable(io, node, on);
    true
}

fn sound(io: &mut Obj, node: &mut Obj, name: &str, param: &GString) -> bool {
    match name {
        "playsound" | "stopsound" | "togglesound" => {
            let on = name == "playsound" || name == "togglesound" && !flag(node, "playing");
            node.set("playing", &on.to_variant());
            if node.get("stand_in").stringify().is_empty() {
                crate::map_entities::missing(io, "sound.silent");
                return true;
            }
            effect(io, "sound", node, on);
            let seconds = number(node, if on { "fade_in" } else { "fade_out" });
            if seconds > 0.0 {
                let mut data = named(node);
                data.set("in", on);
                data.set("seconds", seconds);
                data.set(
                    "from",
                    &node.get(if on { "volume_start" } else { "volume" }),
                );
                data.set(
                    "to",
                    &if on {
                        node.get("volume")
                    } else {
                        0.0f64.to_variant()
                    },
                );
                event(io, "sound_fade", data);
            }
            if on && number(node, "spin_up") > 0.0 {
                let mut data = named(node);
                data.set("seconds", &node.get("spin_up"));
                data.set("from", &node.get("pitch_start"));
                data.set("to", &node.get("pitch"));
                event(io, "sound_spin", data);
            }
            report(io, node, "playing", on.to_variant());
        }
        "volume" | "pitch" => {
            let v = if name == "volume" {
                (param.to_float() / 10.0).clamp(0.0, 1.0)
            } else {
                param.to_float().clamp(1.0, 255.0)
            };
            node.set(name, &v.to_variant());
            report(io, node, name, v.to_variant());
        }
        "fadein" | "fadeout" => {
            let mut data = named(node);
            data.set("in", name == "fadein");
            data.set("seconds", param.to_float());
            event(io, "sound_fade", data);
        }
        _ => return false,
    }
    true
}

fn release_joint(node: &mut Obj) {
    if let Ok(mut joint) = node.get("node").try_to::<Gd<Joint3D>>() {
        if node.get("_ends").to::<AnyArray>().is_empty() {
            let ends: Array<NodePath> = array![&joint.get_node_a(), &joint.get_node_b()];
            node.set("_ends", &ends.to_variant());
        }
        joint.set_node_a(&NodePath::default());
        joint.set_node_b(&NodePath::default());
    }
}

fn aim(io: &mut Obj, node: &mut Obj, team: i64) {
    let next = if matches!(team, 2 | 3) { team } else { 0 };
    if whole(node, "stops") != next {
        node.set("stops", &next.to_variant());
        report(io, node, "stops", next.to_variant());
    }
}

pub(crate) fn view(node: &Obj, key: &str) -> bool {
    if stock(&BARRIER, node) {
        if let Ok(mut model) = node.get("node").try_to::<Gd<StaticBody3D>>() {
            let bits = if flag(node, "alive") && flag(node, "enabled") {
                node.get("layer_of")
                    .call("get", vslice![node.get("stops"), 0i64])
                    .try_to()
                    .unwrap_or_default()
            } else {
                0
            };
            model.set_collision_layer(bits);
        }
    } else if stock(&BRUSH, node) {
        if let Ok(mut model) = node.get("node").try_to::<Gd<Node3D>>() {
            match key {
                "enabled" | "solidity" | "alive" => {
                    let on = flag(node, "enabled") && flag(node, "alive");
                    model.set_visible(on);
                    let solid = match node.get("solidity").to_string().as_str() {
                        "never" => false,
                        "always" => flag(node, "alive"),
                        _ => on,
                    };
                    crate::map_entities::solid(model.upcast(), solid);
                }
                "alpha" => {
                    let transparency = 1.0 - number(node, "alpha") as f32 / 255.0;
                    for child in model
                        .find_children_ex("*")
                        .type_("GeometryInstance3D")
                        .owned(false)
                        .done()
                        .iter_shared()
                    {
                        if let Ok(mut geometry) = child.try_cast::<GeometryInstance3D>() {
                            geometry.set_transparency(transparency);
                        }
                    }
                }
                _ => (),
            }
        }
    } else {
        return false;
    }
    true
}
