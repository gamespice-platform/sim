//! Apply the server's authoritative map, rules, teams, objectives and projectile records.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::dispatch::{GSSimFcTransportNode, weapon_at};
use crate::game_frame::obj;
use crate::net_glue::{at, flag, int, len, prop, whole};
use crate::stock::Stock;
use godot::classes::{Json, Node};
use godot::prelude::*;
type Obj = Gd<Object>;
static GAME: Stock = Stock::new(
    "fc_game.gd",
    &["apply_teams_text", "apply_jail_state", "set_movement_rules"],
);
static OBJECTIVES: Stock = Stock::new("fc_objectives.gd", &["apply_ctf_text", "_apply_cp_text"]);
static MAP_IO: Stock = Stock::new("fc_map_io.gd", &["receive"]);
static HELD: Stock = Stock::new("fc_map_held.gd", &["take"]);
static BRIDGE: Stock = Stock::new("fc_net_bridge.gd", &["_mirror_launch"]);
static PROJECTILES: Stock = Stock::new("fc_projectiles.gd", &["launch"]);
fn teams_stock(game: &mut Obj, text: GString) {
    let mut teams = game.get("replicated_teams").to::<VarDictionary>();
    teams.clear();
    for item in text.to_string().split(';') {
        let Some((id, team)) = item.split_once(':') else {
            continue;
        };
        if let (Ok(id), Ok(team)) = (id.parse::<i64>(), team.parse::<i64>()) {
            teams.set(id, team);
        }
    }
    let players = game.get("_players").to::<VarDictionary>();
    for (id, player) in players.iter_shared() {
        if let Ok(mut player) = player.try_to::<Obj>() {
            let team = crate::fc_tick::who::side(game, int(&id));
            player.set("team", &team.to_variant());
        }
    }
}
pub(crate) fn teams(game: &mut Obj, text: GString) {
    if !GAME.extends(game) || GAME.own(game) & 1 != 0 {
        game.call("apply_teams_text", vslice![text]);
    } else {
        teams_stock(game, text);
    }
}
fn jail_stock(game: &Obj, row: VarDictionary) {
    let Some(mut jail) = obj(game, "map").and_then(|map| obj(&map, "jail")) else {
        return;
    };
    for field in ["enabled", "open_ticks", "cooldown_ticks", "opened_at"] {
        jail.set(field, &row.at(field));
    }
}
pub(crate) fn jail(game: &mut Obj, row: VarDictionary) {
    if !GAME.extends(game) || GAME.own(game) & 2 != 0 {
        game.call("apply_jail_state", vslice![row]);
    } else {
        jail_stock(game, row);
    }
}
fn rules_stock(game: &mut Obj, rules: VarDictionary) {
    let allowed = game.get("_rule_keys");
    let shown = game.get("_show_keys");
    let mut movement = game.get("movement_rules").to::<VarDictionary>();
    for (name, value) in rules.iter_shared() {
        let key = name.stringify().to_variant();
        if allowed.call("has", std::slice::from_ref(&key)).booleanize()
            || shown.call("has", std::slice::from_ref(&key)).booleanize()
        {
            movement.set(&key, crate::game_frame::float(&value));
        }
    }
    let surf = rules.contains_key("surf") || rules.contains_key("surf_air_accelerate");
    let players = game.get("_players").to::<VarDictionary>();
    for (_, player) in players.iter_shared() {
        let Ok(mut player) = player.try_to::<Obj>() else {
            continue;
        };
        crate::fc_tick::class_spawn::movement_rules(&mut player, &movement);
        if surf {
            let motion = game.call("map_movement", &[]);
            player.call("apply_map_movement", &[motion]);
        }
    }
    if flag(game, "is_authority") {
        if rules.contains_key("killcam") {
            game.call("apply_match_limits", &[]);
        }
    } else {
        if let Some(index) = rules.get("mode_index")
            && let Some(mut modes) = obj(game, "_rule_modes")
        {
            let all = modes.call("all", &[]);
            let index = crate::game_frame::float(&index) as i64;
            if index >= 0
                && index < len(&all)
                && let Ok(mut mode) = at(&all, index).try_to::<Obj>()
                && obj(game, "shown_mode").is_none_or(|old| old.get("id") != mode.get("id"))
            {
                game.set("shown_mode", &mode.to_variant());
                mode.call("set_gun_game_teams", &[game.get("gungame_teams")]);
                if obj(game, "map").is_some() {
                    game.call("_reconcile_client_objectives", &[]);
                }
                game.emit_signal("mode_shown", &[mode.to_variant()]);
            }
        }
        for key in ["fire_buffer", "max_unlag_ms"] {
            if let Some(value) = rules.get(key) {
                game.set(
                    if key == "fire_buffer" {
                        "fire_buffer_seconds"
                    } else {
                        key
                    },
                    &crate::game_frame::float(&value).to_variant(),
                );
            }
        }
    }
    game.emit_signal("movement_rules_changed", &[movement.to_variant()]);
}
pub(crate) fn rules(game: &mut Obj, rules: VarDictionary) {
    if !GAME.extends(game) || GAME.own(game) & 4 != 0 {
        game.call("set_movement_rules", vslice![rules]);
    } else {
        rules_stock(game, rules);
    }
}
#[derive(GodotClass)]
#[class(base=Node,init,tool)]
pub struct GSSimFcRulesNode {
    base: Base<Node>,
}
#[godot_api]
impl GSSimFcRulesNode {
    /// Whether the match is live, for the spectators' end-of-round rule.
    #[func(gd_self)]
    fn round_is_live(this: Gd<Self>) -> bool {
        static MATCH: Stock = Stock::new("gs_match.gd", &["is_live"]);
        let Some(mut played) = obj(&this.upcast(), "match_node") else {
            return false;
        };
        if MATCH.extends(&played) && MATCH.own(&played) == 0 {
            // `GSMatch.State.LIVE`.
            played.get("state").to::<i64>() == 3
        } else {
            played.call("is_live", &[]).booleanize()
        }
    }
    #[func(gd_self)]
    fn apply_teams_text(this: Gd<Self>, text: GString) {
        teams_stock(&mut this.upcast(), text);
    }
    #[func(gd_self)]
    fn apply_jail_state(this: Gd<Self>, told: VarDictionary) {
        jail_stock(&this.upcast(), told);
    }
    #[func(gd_self)]
    fn set_movement_rules(this: Gd<Self>, rules: VarDictionary) {
        rules_stock(&mut this.upcast(), rules);
    }
}
fn cp(objectives: &mut Obj, doc: VarDictionary) {
    let (Some(mut manager), Some(mut game), Some(mut points)) = (
        obj(objectives, "manager"),
        obj(objectives, "game"),
        obj(objectives, "_point_wire"),
    ) else {
        return;
    };
    if flag(&game, "is_authority") {
        return;
    }
    let Some(row) = doc
        .get("cp")
        .and_then(|data| data.try_to::<VarDictionary>().ok())
    else {
        return;
    };
    crate::gs_objective::wire::take_manager(&mut manager, &row);
    let old = objectives.get("_cp_owners").to::<VarDictionary>();
    let mut owners = VarDictionary::new();
    let line = points.call("line_of", &[manager.to_variant()]);
    for i in 0..len(&line) {
        let Ok(mut point) = at(&line, i).try_to::<Obj>() else {
            continue;
        };
        let id = point.call("id", &[]);
        let team = whole(&point, "owner_team");
        if team > 0 && old.get(&id).is_some_and(|v| int(&v) != team) {
            game.emit_signal("cp_seen", vslice![StringName::from("captured"), id, team]);
        }
        owners.set(&id, team);
    }
    objectives.set("_cp_owners", &owners.to_variant());
}
fn objective_stock(objectives: &mut Obj, text: GString) {
    let Ok(doc) = Json::parse_string(&text).try_to::<VarDictionary>() else {
        return;
    };
    if objectives.get("layout").stringify() == "cp" {
        if OBJECTIVES.own(objectives) & 2 != 0 {
            objectives.call("_apply_cp_text", vslice![text]);
        } else {
            cp(objectives, doc);
        }
        return;
    }
    let (Some(mut ctf), Some(game)) = (obj(objectives, "ctf"), obj(objectives, "game")) else {
        return;
    };
    if flag(&game, "is_authority") {
        return;
    }
    crate::gs_objective::wire::take_ctf(&mut ctf, &doc);
    if let Some(view) = doc
        .get("view")
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        && let Some(mut target) = obj(&game, "ctf_view")
    {
        for (key, name) in [("i", "indicator"), ("x", "see_through")] {
            target.set(
                name,
                &view.get(key).is_none_or(|v| int(&v) != 0).to_variant(),
            );
        }
    }
    if let Some(mut carry) = obj(objectives, "_carry_wire") {
        carry.call("read_wire", vslice![*objectives, doc]);
    }
}
pub(crate) fn objective(objectives: &mut Obj, text: GString) {
    if !OBJECTIVES.extends(objectives) || OBJECTIVES.own(objectives) & 1 != 0 {
        objectives.call("apply_ctf_text", vslice![text]);
    } else {
        objective_stock(objectives, text);
    }
}
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimFcObjectiveWire {
    base: Base<Node>,
}
#[godot_api]
impl GSSimFcObjectiveWire {
    #[func(gd_self)]
    fn apply_ctf_text(this: Gd<Self>, text: GString) {
        objective_stock(&mut this.upcast(), text);
    }
    #[func(gd_self)]
    fn _apply_cp_text(this: Gd<Self>, text: GString) {
        if let Ok(doc) = Json::parse_string(&text).try_to() {
            cp(&mut this.upcast(), doc);
        }
    }
}
fn fits(game: &Obj, row: &VarDictionary) -> bool {
    let Some(map) = obj(game, "map") else {
        return false;
    };
    obj(game, "map_io").is_some()
        && row
            .get("map")
            .is_none_or(|v| v.stringify() == map.get("id").stringify())
        && row
            .get("rate")
            .is_none_or(|v| int(&v) == whole(game, "tick_rate"))
}
fn route(held: &Obj, game: &Obj, row: VarDictionary) {
    if fits(game, &row)
        && let Some(mut io) = obj(game, "map_io")
    {
        if MAP_IO.own(&io) != 0 {
            io.call("receive", &[row.to_variant()]);
        } else {
            map_state(&io, row);
        }
    } else {
        held.get("_list").call("append", &[row.to_variant()]);
    }
}
/// One map state payload from the host, on a client: a snapshot, a change list or `GSMapStateTransport`'s batch of them.
fn map_state(io: &Obj, payload: VarDictionary) {
    if flag(io, "is_authority") {
        return;
    }
    let Some(mut world) = obj(io, "world") else {
        return;
    };
    let batch = payload
        .get("type")
        .is_some_and(|kind| kind.stringify() == "io_batch");
    let list = if batch { payload.get("messages") } else { None };
    let list = list.unwrap_or_else(|| varray![&payload].to_variant());
    for i in 0..len(&list) {
        let Ok(message) = at(&list, i).try_to::<VarDictionary>() else {
            continue;
        };
        // The host's tick is the clock, back as well as on: this mirror runs ahead of a host that ticks late, and the
        // world refuses a message older than its clock.
        if let Some(mut clock) = obj(&world, "io") {
            let tick = message.get("tick").map_or(0, |v| int(&v));
            clock.set("now", &tick.to_variant());
        }
        world.call("apply_state", &[message.to_variant()]);
    }
}
fn take(held: &Obj, game: &Obj, row: VarDictionary) {
    let list = held.get("_list");
    if row
        .get("type")
        .is_some_and(|kind| kind == held.get("_snapshot_type"))
        || len(&list) >= 2048
    {
        list.call("clear", &[]);
    }
    route(held, game, row);
}
pub(crate) fn map(held: &mut Obj, game: &Obj, row: VarDictionary) {
    if !HELD.extends(held) || HELD.own(held) != 0 {
        held.call("take", vslice![*game, row]);
    } else {
        take(held, game, row);
    }
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimFcMapHeld {}
#[godot_api]
impl GSSimFcMapHeld {
    #[func(gd_self)]
    fn take(this: Gd<Self>, game: Obj, payload: VarDictionary) {
        take(&this.upcast(), &game, payload);
    }
    #[func(gd_self)]
    fn release(this: Gd<Self>, game: Obj) {
        let held = this.upcast::<Object>();
        let list = held.get("_list");
        let rows = list.call("duplicate", &[]);
        list.call("clear", &[]);
        for i in 0..len(&rows) {
            route(&held, &game, at(&rows, i).to());
        }
    }
    #[func]
    fn _fits(game: Obj, payload: VarDictionary) -> bool {
        fits(&game, &payload)
    }
}
fn spawn(layer: &mut Obj, mut spawn: Obj) {
    let Some(mut factory) = obj(layer, "_flying_type") else {
        return;
    };
    let Ok(mut flying) = factory.call("new", &[]).try_to::<Obj>() else {
        return;
    };
    crate::fc_tick::launch::launch(layer, &mut spawn, &mut flying);
}
fn launch_stock(bridge: &Obj, row: VarDictionary) {
    let (Some(mut layer), Some(mut factory)) = (
        obj(bridge, "game").and_then(|game| obj(&game, "projectiles")),
        obj(bridge, "_wire_spawn"),
    ) else {
        return;
    };
    let Ok(mut launch) = factory.call("new", &[]).try_to::<Obj>() else {
        return;
    };
    let name = weapon_at(bridge, int(&row.at("weapon")));
    launch.set("id", &name.to_variant());
    for (field, key) in [
        ("origin", "origin"),
        ("velocity", "velocity"),
        ("owner_entity", "owner"),
        ("gravity_scale", "gravity"),
        ("fuse_ticks", "fuse"),
        ("life_ticks", "life"),
        ("tick", "tick"),
    ] {
        launch.set(field, &row.at(key));
    }
    if PROJECTILES.own(&layer) != 0 || !PROJECTILES.extends(&layer) {
        layer.call("launch", &[launch.to_variant()]);
    } else {
        spawn(&mut layer, launch);
    }
}
pub(crate) fn launch(bridge: &mut Obj, row: VarDictionary) {
    if BRIDGE.own(bridge) != 0 {
        bridge.call("_mirror_launch", vslice![row]);
    } else {
        launch_stock(bridge, row);
    }
}
pub(crate) fn lens(bridge: &Obj, mut player: Obj, degrees: f64) {
    if !(40.0..=160.0).contains(&degrees) {
        return;
    }
    let name = "kill_pov_marks";
    let marks = if player.has_meta(name) {
        player.get_meta(name).try_to::<Obj>().ok()
    } else {
        obj(bridge, "_wire_marks")
            .and_then(|mut factory| factory.call("new", &[]).try_to::<Obj>().ok())
    };
    let Some(mut marks) = marks else { return };
    player.set_meta(name, &marks.to_variant());
    let angle = 2.0
        * ((degrees.to_radians() * 0.5).tan() * 0.75)
            .atan()
            .to_degrees();
    marks.set("fov", &angle.to_variant());
    crate::net_glue::add(&mut marks, "rev", 1);
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimFcProjectileWire {}
#[godot_api]
impl GSSimFcProjectileWire {
    #[func(gd_self)]
    fn launch(this: Gd<Self>, spawned: Obj) {
        spawn(&mut this.upcast(), spawned);
    }
}
#[godot_api(secondary)]
impl GSSimFcTransportNode {
    #[func(gd_self)]
    fn _mirror_launch(this: Gd<Self>, launch: VarDictionary) {
        launch_stock(&this.upcast(), launch);
    }
}

pub(crate) fn attach(
    bridge: &Obj,
    player: Option<Obj>,
    mut reader: Gd<crate::net_bits::stream::GSSimNetReader>,
    whole_set: bool,
) {
    let Some(mut arsenal) = player.and_then(|p| obj(&p, "arsenal")) else {
        return;
    };
    let Some(mut fittings) = obj(bridge, "_wire_fittings") else {
        return;
    };
    if whole_set {
        let text = reader
            .bind_mut()
            .cursor(|r| PackedByteArray::from(r.read_bytes(1900)).get_string_from_utf8());
        if !reader.bind().exhausted {
            let picks = fittings.call("parse", &[text.to_variant()]);
            fittings.call("adopt", vslice![arsenal, picks]);
        }
        return;
    }
    let Some(mut request) = obj(bridge, "_wire_attach") else {
        return;
    };
    let fields = reader.bind_mut().cursor(|r| {
        let slot = r.read_bits(5);
        let mount = PackedByteArray::from(r.read_bytes(32)).get_string_from_utf8();
        let id = PackedByteArray::from(r.read_bytes(32)).get_string_from_utf8();
        varray![slot, &mount, &id]
    });
    if reader.bind().exhausted {
        return;
    }
    let parsed = request.call("from_wire", &[fields.to_variant()]);
    if !prop(&parsed, "ok").booleanize() {
        return;
    }
    let Ok(mut request) = prop(&parsed, "value").try_to::<Obj>() else {
        return;
    };
    arsenal.set_meta("fc_fittings_hold", &true.to_variant());
    let done = request.call("apply", &[arsenal.to_variant()]);
    arsenal.remove_meta("fc_fittings_hold");
    if prop(&done, "ok").booleanize() {
        fittings.call("remember", vslice![arsenal, request.get("slot")]);
    }
}
pub(crate) fn write_wait(victim: i64, seconds: f64) -> PackedByteArray {
    let mut w = gs_sim_snapshot::Writer::new();
    w.write_varint(2);
    w.write_varint(victim);
    w.write_varint((seconds * 1000.).round().max(0.) as i64);
    PackedByteArray::from(w.bytes)
}
fn read_wait(r: &mut gs_sim_snapshot::Reader) -> VarDictionary {
    let victim = r.read_varint();
    let seconds = r.read_varint() as f64 / 1000.;
    vdict! {"victim"=>victim,"sec"=>seconds,"ok"=>!r.exhausted}
}
pub(crate) fn wait(bridge: &Obj, mut reader: Gd<crate::net_bits::stream::GSSimNetReader>) {
    let row = reader.bind_mut().cursor(read_wait);
    if !row.at("ok").booleanize() {
        return;
    }
    let Some(mut delay) = obj(bridge, "game").and_then(|game| obj(&game, "respawn_delay")) else {
        return;
    };
    static DELAY: Stock = Stock::new("fc_respawn_delay.gd", &["note"]);
    if DELAY.own(&delay) != 0 {
        delay.call("note", &[row.at("victim"), row.at("sec")]);
    } else {
        let due = godot::classes::Time::singleton().get_ticks_msec() as i64
            + (row.at("sec").to::<f64>() * 1000.).round() as i64;
        delay
            .get("waits")
            .call("set", &[row.at("victim"), due.to_variant()]);
    }
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimFcRespawnWire {}
#[godot_api]
impl GSSimFcRespawnWire {
    #[func]
    fn write_wait(victim: i64, sec: f64) -> PackedByteArray {
        write_wait(victim, sec)
    }
    #[func]
    fn read_wait(mut reader: Gd<crate::net_bits::stream::GSSimNetReader>) -> VarDictionary {
        reader.bind_mut().cursor(read_wait)
    }
}
