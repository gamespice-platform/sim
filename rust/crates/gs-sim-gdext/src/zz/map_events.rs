//! The game's answers to the map's output signals. All callbacks bind the same
//! game, preserving the order in which the map emitted the events.
use crate::{
    game_frame::{num, obj},
    stock::Stock,
    zz_survivor,
    zz_tick::{GSSimZzTick, Obj, flag, int},
};
use godot::builtin::AnyDictionary;
use godot::classes::{MeshInstance3D, Node3D, RandomNumberGenerator};
use godot::prelude::*;

static GAME: Stock = Stock::new(
    "zz_game.gd",
    &[
        "survivors",
        "_map_score",
        "_map_ui",
        "_survivor_at",
        "_apply_map_setting",
        "apply_friendly_fire",
        "_decide",
        "_object_place",
    ],
);
static PLAYER: Stock = Stock::new("zz_player.gd", &["is_alive", "feet"]);
static HORDE: Stock = Stock::new(
    "zz_horde.gd",
    &[
        "spawn_common_at",
        "survivor_ids",
        "set_spawn_distance_scale",
    ],
);
static CFG: Stock = Stock::new("zz_config.gd", &["friendly_fire_scale"]);

fn field(row: &AnyDictionary, name: &str) -> Variant {
    row.get(name).unwrap_or_default()
}
fn number(row: &AnyDictionary, key: &str, or: i64) -> i64 {
    row.get(key)
        .and_then(|v| v.try_to_relaxed().ok())
        .unwrap_or(or)
}
fn value(row: &AnyDictionary, key: &str, or: f64) -> f64 {
    row.get(key).map_or(or, |v| crate::game_frame::float(&v))
}
fn text(row: &AnyDictionary, key: &str) -> GString {
    row.get(key).map(|v| v.stringify()).unwrap_or_default()
}

fn active(game: &Obj) -> Vec<Obj> {
    let players = if GAME.own(game) & 1 != 0 {
        game.clone()
            .call("survivors", &[])
            .to::<godot::builtin::AnyArray>()
            .iter_shared()
            .filter_map(|v| v.try_to().ok())
            .collect()
    } else {
        crate::zz_asks::survivors(game)
    };
    players
        .into_iter()
        .filter(|p| {
            !flag(p, "watching")
                && if PLAYER.own(p) & 1 != 0 {
                    p.clone().call("is_alive", &[]).booleanize()
                } else {
                    zz_survivor::is_alive(p)
                }
        })
        .collect()
}

fn nearest(game: &mut Obj, who: Variant) -> Option<Obj> {
    if GAME.own(game) & 8 != 0 {
        return game.call("_survivor_at", &[who]).try_to().ok();
    }
    let players = active(game);
    if let Ok(person) = who.try_to::<Obj>()
        && PLAYER.extends(&person)
    {
        return players.into_iter().find(|p| *p == person);
    }
    let Ok(at) = who.try_to::<Vector3>() else {
        return players.into_iter().next();
    };
    let mut best = 4.0;
    let mut chosen = None;
    for player in players {
        let feet = if PLAYER.own(&player) & 2 != 0 {
            player.clone().call("feet", &[]).to()
        } else {
            zz_survivor::feet(&player)
        };
        let distance = at.distance_to(feet + Vector3::UP * 0.9);
        if distance < best {
            best = distance;
            chosen = Some(player)
        }
    }
    chosen
}

fn score(game: &mut Obj, row: &AnyDictionary) {
    if !flag(game, "authoritative") {
        return;
    }
    let team = number(row, "team", 0);
    if team == 2 {
        return;
    }
    let winners = if field(row, "to_team").booleanize() || team == 3 {
        active(game)
    } else {
        nearest(game, field(row, "activator")).into_iter().collect()
    };
    for mut player in winners {
        let points = int(&player, "points") + number(row, "points", 0);
        let points = if field(row, "allow_negative").booleanize() {
            points
        } else {
            points.max(0)
        };
        player.set("points", &points.to_variant());
    }
}

fn ui(game: &mut Obj, row: &AnyDictionary) {
    let entity = number(row, "entity", -1);
    let mut holders = game.get("ui_holders").to::<AnyDictionary>();
    if !field(row, "on").booleanize() {
        holders.remove(entity);
    } else if let Some(player) = nearest(game, field(row, "player")) {
        holders
            .to_variant()
            .call("set", &[entity.to_variant(), player.get("player_id")]);
    }
}

fn setting(game: &mut Obj, row: &AnyDictionary, rule: bool) {
    let (key, raw) = if rule {
        (text(row, "key"), text(row, "value"))
    } else {
        let args = text(row, "text").to_string();
        (
            text(row, "name"),
            GString::from(args.split(' ').nth(1).unwrap_or_default()),
        )
    };
    let Ok(value) = raw.to_string().trim().parse::<f64>() else {
        return;
    };
    if !value.is_finite() {
        return;
    }
    let (key, value) = match key.to_string().to_ascii_lowercase().as_str() {
        "mp_friendlyfire" | "zz_friendly_fire" => ("zz_friendly_fire", value.clamp(0., 1.)),
        "zz_difficulty" => ("zz_difficulty", value.clamp(0., 3.)),
        "nestdistancemul" if rule => ("spawn_distance", value.clamp(0.25, 3.0)),
        _ => return,
    };
    let own = GAME.own(game);
    if own & 16 != 0 {
        game.call(
            "_apply_map_setting",
            vslice![vdict! {"key":key,"value":value}],
        );
        return;
    }
    if key == "spawn_distance" {
        if let Some(mut horde) = obj(game, "horde") {
            if HORDE.own(&horde) & 4 != 0 {
                horde.call("set_spawn_distance_scale", vslice![value]);
                return;
            }
            horde.set("spawn_distance_scale", &value.to_variant());
            if let Some(mut rules) = obj(&horde, "director").and_then(|d| obj(&d, "rules")) {
                for (field, scale) in [
                    ("spawn_min_distance", 22.),
                    ("spawn_max_distance", 60.),
                    ("spawn_ahead", 35.),
                ] {
                    rules.set(field, &(value * scale).to_variant());
                }
            }
        }
        return;
    }
    let Some(mut config) = obj(game, "config") else {
        return;
    };
    if key == "zz_friendly_fire" {
        config.set("friendly_fire", &value.to_variant());
    } else {
        config.set("difficulty", &(value as i64).to_variant());
    }
    if own & 32 != 0 {
        game.call("apply_friendly_fire", &[]);
        return;
    }
    let Some(mut rules) = obj(game, "combat").and_then(|combat| obj(&combat, "rules")) else {
        return;
    };
    let scale = if CFG.own(&config) != 0 {
        config.call("friendly_fire_scale", &[]).to::<f64>()
    } else if int(&config, "friendly_fire_mode") == 0 {
        0.
    } else {
        num(&config, "friendly_fire")
            * [0., 1., 3., 8.][int(&config, "difficulty").clamp(0, 3) as usize]
    };
    rules.set("friendly_fire", &(scale > 0.).to_variant());
    rules.set("friendly_scale", &scale.max(0.).to_variant());
    if let Ok(hook) = game.get("friendly_fire_changed").try_to::<Callable>()
        && hook.is_valid()
    {
        hook.call(vslice![scale > 0.]);
    }
}

fn spawn(game: &Obj, row: &AnyDictionary) {
    let Some(mut horde) = obj(game, "horde") else {
        return;
    };
    let Some(at) = row.get("at").and_then(|v| v.try_to::<Vector3>().ok()) else {
        return;
    };
    let maker = number(row, "maker", -1);
    let made = if HORDE.own(&horde) != 0 {
        horde
            .call("spawn_common_at", vslice![at, maker])
            .booleanize()
    } else {
        let survivors = horde.get("_survivors").to::<VarDictionary>();
        let ids: Vec<_> = survivors
            .iter_shared()
            .filter_map(|(id, v)| {
                let info = v.try_to::<VarDictionary>().ok()?;
                info.get("alive")
                    .is_some_and(|v| v.booleanize())
                    .then_some(id)
            })
            .collect();
        if ids.is_empty() {
            false
        } else if let Ok(mut rng) = horde.get("_rng").try_to::<Gd<RandomNumberGenerator>>() {
            let id = &ids[rng.randi() as usize % ids.len()];
            let mut pending = horde.get("_pending").to::<VarArray>();
            pending.push(
                &varray![
                    &StringName::from("common"),
                    at,
                    id,
                    4i64,
                    &StringName::from("mob"),
                    maker
                ]
                .to_variant(),
            );
            true
        } else {
            false
        }
    };
    if !made && let Some(mut mechanics) = obj(game, "map").and_then(|m| obj(&m, "mechanics")) {
        #[cfg(feature = "movers")]
        super::maker::gone(&mut mechanics, maker);
        #[cfg(not(feature = "movers"))]
        mechanics.call("maker_child_gone", vslice![maker]);
    }
}

fn spawn_object(objects: &mut Obj, object: i64, at: Vector3) -> i64 {
    static OBJECTS: Stock = Stock::new("zz_map_objects.gd", &["spawn"]);
    static LOOT: Stock = Stock::new("zz_loot.gd", &["exists"]);
    if !OBJECTS.extends(objects) || OBJECTS.own(objects) != 0 {
        return objects.call("spawn", vslice![object, at]).to();
    }
    let fraction = match object {
        2 => 1.,
        3 => 0.2,
        4 => 0.4,
        5 | 7 => 0.25,
        6 | 8 => 0.45,
        9 => 0.3,
        _ => return -1,
    };
    if !at.is_finite() || at.length() > 20_000. {
        return -1;
    }
    let Some(game) = obj(objects, "game") else {
        return -1;
    };
    let Some(mut loot) = obj(&game, "loot") else {
        return -1;
    };
    let mut lying = Array::<i64>::new();
    let entries = crate::zz_asks::dict(&loot, "entries");
    let custom = !LOOT.extends(&loot) || LOOT.own(&loot) != 0;
    for id in objects.get("_lying").to::<Array<i64>>().iter_shared() {
        let exists = if custom {
            loot.call("exists", vslice![id]).booleanize()
        } else {
            entries.contains_key(id)
        };
        if exists {
            lying.push(id);
        }
    }
    objects.set("_lying", &lying.to_variant());
    let made = int(objects, "_made");
    if lying.len() >= 12 || made >= 48 {
        return -1;
    }
    let ground = super::loot::ray(&game, at + Vector3::UP * 0.5, at + Vector3::DOWN * 3.);
    let kind = StringName::from(if object == 2 { "medkit" } else { "ammo" });
    let id = super::loot::add(
        &mut loot,
        kind,
        StringName::default(),
        if ground == Vector3::INF { at } else { ground },
        120.,
        0,
    );
    if object != 2
        && let Some(row) = entries.get(id)
        && let Ok(mut row) = row.try_to::<VarDictionary>()
    {
        row.set("fraction", fraction);
    }
    lying.push(id);
    objects.set("_made", &(made + 1).to_variant());
    id
}

fn object_place(game: &mut Obj, row: &AnyDictionary) -> Vector3 {
    if GAME.own(game) & 128 != 0 {
        return game.call("_object_place", vslice![*row]).to();
    }
    if let Ok(at) = field(row, "at").try_to::<Vector3>()
        && at != Vector3::ZERO
    {
        return at;
    }
    let name = text(row, "name");
    if name.is_empty() {
        return Vector3::INF;
    }
    let Some(mut map) = obj(game, "map") else {
        return Vector3::INF;
    };
    let Some(node) = crate::zz_asks::starts::named(&mut map, &name) else {
        return Vector3::INF;
    };
    let mut bounds: Option<Aabb> = None;
    for child in node
        .find_children_ex("*")
        .type_("MeshInstance3D")
        .owned(false)
        .done()
        .iter_shared()
    {
        let Ok(mesh) = child.try_cast::<MeshInstance3D>() else {
            continue;
        };
        if mesh.get_mesh().is_none() {
            continue;
        }
        let box_ = mesh.get_global_transform() * mesh.get_aabb();
        bounds = Some(bounds.map_or(box_, |old| old.merge(box_)));
    }
    bounds.map_or(Vector3::INF, |box_| box_.center())
}

pub(crate) fn decide(game: &mut Obj, won: bool, why: &GString) {
    if !GAME.extends(game) || GAME.own(game) & 64 != 0 {
        game.call("_decide", vslice![won, *why]);
        return;
    }
    if flag(game, "_decided") {
        return;
    }
    game.set("_decided", &true.to_variant());
    game.set("_won", &won.to_variant());
    game.set("_why", &why.to_variant());
    if let Some(mut grace) = obj(game, "grace") {
        grace.call("clear", &[]);
    }
    if let Some(mut horde) = obj(game, "horde") {
        #[cfg(all(
            feature = "threat",
            feature = "brain",
            feature = "crowd",
            feature = "npc_director",
            feature = "npc_ai_think",
            feature = "spawn"
        ))]
        crate::zz_horde_tick::waves::pace(&mut horde, false, false, false);
        #[cfg(not(all(
            feature = "threat",
            feature = "brain",
            feature = "crowd",
            feature = "npc_director",
            feature = "npc_ai_think",
            feature = "spawn"
        )))]
        horde.call("stop_pacing", &[]);
    }
    if won {
        let hold = crate::zz_asks::is_survival(game);
        for mut player in active(game) {
            let added = if zz_survivor::is_up(&player) { 15 } else { 10 };
            let points_now = (int(&player, "points") + added).to_variant();
            player.set("points", &points_now);
            if let Some(mut progress) = obj(game, "progress") {
                super::progress::survived(&mut progress, &player.get("player_id"), hold);
            }
        }
    }
    if let Some(mut owner) = obj(game, "map").and_then(|map| obj(&map, "mechanics")) {
        #[cfg(feature = "movers")]
        super::mechanics::events::rounds::decided(&mut owner, won);
        #[cfg(not(feature = "movers"))]
        owner.call("round_decided", vslice![won]);
    }
}

#[godot_api(secondary)]
impl GSSimZzTick {
    #[func]
    fn decide(mut game: Obj, won: bool, why: GString) {
        let _entered = crate::stock::entered(&game, "_decide");
        decide(&mut game, won, &why)
    }
}

fn event(game: &mut Obj, kind: &str, row: &AnyDictionary) {
    match kind {
        "hud_text" | "say" => {
            let raw = if kind == "say" {
                text(row, "text")
            } else {
                text(row, "message")
            };
            let mut line = raw.to_string();
            if kind == "say"
                && let Some(rest) = line.trim().strip_prefix("say ")
            {
                line = rest.trim().to_owned();
            }
            if !line.trim().is_empty() {
                game.emit_signal("notice", vslice![GString::from(line.trim())]);
            }
        }
        "cvar" | "game_rule" => setting(game, row, kind == "game_rule"),
        "round_decide" if flag(game, "authoritative") && int(game, "phase") == 2 => {
            let why = row
                .get("why")
                .map(|v| v.stringify())
                .unwrap_or_else(|| GString::from("the map ended it"));
            decide(game, field(row, "won").booleanize(), &why);
        }
        "round_end" => {
            game.emit_signal(
                "map_ending",
                vslice![
                    field(row, "won").booleanize(),
                    value(row, "time_scale", 1.),
                    value(row, "seconds", 0.),
                    field(row, "camera")
                ],
            );
        }
        "beat" => {
            game.emit_signal(
                "map_beat",
                vslice![number(row, "beat", 0), field(row, "downbeat").booleanize()],
            );
        }
        "sound_fade" => {
            game.emit_signal(
                "map_sound_fade",
                vslice![
                    number(row, "entity", -1),
                    field(row, "in").booleanize(),
                    value(row, "seconds", 0.),
                    value(row, "from", -1.),
                    value(row, "to", -1.)
                ],
            );
        }
        "sound_spin" => {
            game.emit_signal(
                "map_sound_spin",
                vslice![
                    number(row, "entity", -1),
                    value(row, "seconds", 0.),
                    value(row, "from", -1.),
                    value(row, "to", -1.)
                ],
            );
        }
        "score" => score(game, row),
        "ui_active" => ui(game, row),
        "npc_spawn" if flag(game, "authoritative") => spawn(game, row),
        "spawn_object" if flag(game, "authoritative") => {
            if let Some(mut objects) = obj(game, "map_objects") {
                let at = object_place(game, row);
                spawn_object(&mut objects, number(row, "object", 0), at);
            }
        }
        "damage_force" => {
            super::volume_contacts::move_body(game, &field(row, "body"), &field(row, "force"))
        }
        _ => {}
    }
}

#[godot_api(secondary)]
impl GSSimZzTick {
    #[func(gd_self)]
    fn connect_map(this: Gd<Self>, game: Obj, mut map: Obj) {
        let bound = varray![&game];
        for (signal, method) in [
            ("mover_changed", "map_mover"),
            ("logic_event", "map_logic"),
            ("support_broken", "map_support"),
            ("wood_broke", "map_wood"),
            ("copy_changed", "map_copy"),
        ] {
            map.connect(signal, &this.callable(method).bindv(&bound));
        }
        if flag(&game, "authoritative")
            && let Some(mut props) = obj(&map, "phys_props")
        {
            props.connect("exploded", &this.callable("map_exploded").bindv(&bound));
        }
    }
    #[func]
    fn spawn_map_object(mut objects: Obj, object: i64, at: Vector3) -> i64 {
        let _entered = crate::stock::entered(&objects, "spawn");
        spawn_object(&mut objects, object, at)
    }
    #[func(gd_self)]
    fn connect_toy_blast(this: Gd<Self>, mut game: Obj) {
        let bound = varray![&game];
        game.connect("exploded", &this.callable("toy_blast").bindv(&bound));
    }
    #[func]
    fn map_mover(&self, index: i64, mut game: Obj) {
        game.emit_signal("mover_changed", vslice![index]);
    }
    #[func]
    fn map_logic(&self, kind: GString, row: AnyDictionary, mut game: Obj) {
        event(&mut game, &kind.to_string(), &row)
    }
    #[func]
    fn map_support(&self, index: i64, mut game: Obj) {
        game.emit_signal("support_broken", vslice![index]);
    }
    #[func]
    fn map_wood(&self, at: Vector3, size: f64, mut game: Obj) {
        game.emit_signal("wood_broke", vslice![at, size]);
    }
    #[func]
    fn map_copy(&self, id: i64, model: i64, offset: Vector3, alive: bool, mut game: Obj) {
        game.emit_signal("copy_changed", vslice![id, model, offset, alive]);
    }
    #[func]
    fn map_exploded(&self, at: Vector3, amount: f64, radius: f64, by: i64, mut game: Obj) {
        super::hazards::explode(
            &mut game,
            at,
            radius,
            amount,
            by,
            StringName::from("barrel"),
            1.,
            true,
        )
    }
    #[func]
    fn toy_blast(&self, at: Vector3, radius: f64, kind: StringName, game: Obj) {
        crate::zz_prop_carry::GSSimZzPropCarry::blast_props(game, at, radius, kind)
    }
}

pub(crate) fn body_event(game: &mut Obj, told: &[Variant]) {
    static EVENT: Stock = Stock::new("zz_game.gd", &["_body_told"]);
    if !EVENT.extends(game) || EVENT.own(game) != 0 {
        game.call("_body_told", told);
        return;
    }
    let [who, event, place] = told else { return };
    let Ok(mut player) = who.try_to::<Obj>() else {
        return;
    };
    let what = event.to::<i64>();
    match what {
        0 => {
            super::life::die(
                game,
                &mut player,
                StringName::default(),
                StringName::from("bled"),
                None,
            );
            return;
        }
        1 if super::volume_contacts::vulnerable(game, &mut player)
            && obj(&player, "health").is_some_and(|health| !flag(&health, "invulnerable")) =>
        {
            super::life::die(
                game,
                &mut player,
                StringName::default(),
                StringName::from("fell"),
                None,
            );
            return;
        }
        2 => {
            super::life::rescue(game, &mut player);
            return;
        }
        1 | 3 | 4 | 5 => {}
        _ => return,
    }
    let Some(mut map) = obj(game, "map") else {
        return;
    };
    let yaw = obj(&player, "controller")
        .and_then(|controller| obj(&controller, "state"))
        .map_or(0., |state| crate::fps_state::value::<f64>(&state, "yaw"));
    let (at, yaw) = if what != 1
        && let Ok(at) = place.try_to::<Vector3>()
    {
        (at, yaw)
    } else {
        crate::zz_asks::starts::start(&mut map, &GString::from("survivors"), 0)
    };
    super::volume_contacts::warp_player(&mut player, at, yaw);
    if what != 1
        && let Some(mut footing) = obj(game, "footing")
    {
        let count = int(&footing, "rescued") + 1;
        footing.set("rescued", &count.to_variant());
    }
}
