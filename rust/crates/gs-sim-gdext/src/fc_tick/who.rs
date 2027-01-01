//! Who plays, on which side and from which eye: what a tick asks the game about its players. A class that overrides one
//! of these questions is asked in script, everybody else is answered here.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::Node3D;
use godot::prelude::*;

pub(crate) mod damage;
mod kill;
use super::{as_object, float, global, int, object, path, vec3};
use crate::stock::Stock;

static GAME: Stock = Stock::new(
    "fc_game.gd",
    &[
        "team_of",
        "teams",
        "player_ids",
        "current_tick",
        "players",
        "player_for",
        "displayed_mode",
    ],
);
static PLAYER: Stock = Stock::new("fc_player.gd", &["muzzle_position", "is_alive"]);
static MODE: Stock = Stock::new("fc_mode.gd", &["is_team_mode"]);
static CLIENT: Stock = Stock::new("fc_client_hud_and_camera.gd", &["_level_mask"]);
const TEAM_OF: u32 = 1;
const TEAMS: u32 = 2;
const IDS: u32 = 4;
const TICK: u32 = 8;
const PLAYERS: u32 = 16;
const PLAYER_FOR: u32 = 32;
const DISPLAYED: u32 = 64;
const MUZZLE: u32 = 1;
const IS_ALIVE: u32 = 2;

static ROSTER: Stock = Stock::new("fc_game.gd", &["roster_generation", "_ensure_roster"]);

/// The walkers need a new list only on membership changes.
pub(crate) fn roster_generation(game: &Gd<Object>) -> i64 {
    if ROSTER.own(game) != 0 || !ROSTER.extends(game) {
        return int(&game.clone().call("roster_generation", &[]));
    }
    if game.get("_roster_dirty").booleanize()
        && let Some(grid) = object(game, "_hull_grid")
    {
        super::game::GSSimFcTickGame {}.ensure_roster(game.clone(), grid);
    }
    int(&game.get("_roster_gen"))
}

/// The game's tick.
pub(crate) fn tick(game: &mut Gd<Object>) -> i64 {
    if GAME.own(game) & TICK != 0 {
        return int(&game.call("current_tick", &[]));
    }
    int(&game.get("_tick"))
}

/// The players' ids, lowest first.
pub(crate) fn ids(game: &mut Gd<Object>) -> Variant {
    if GAME.own(game) & IDS != 0 {
        return game.call("player_ids", &[]);
    }
    let held = game.get("_ids_cache");
    let players = game.get("_players");
    if int(&held.call("size", &[])) == int(&players.call("size", &[])) {
        return held;
    }
    let ids = sorted_ids(game).to_variant();
    // Replaced, never edited: a loop over the former array goes on over it.
    game.set("_ids_cache", &ids);
    ids
}

fn sorted_ids(game: &Gd<Object>) -> Array<i64> {
    let mut ids: Vec<i64> = game
        .get("_players")
        .try_to::<AnyDictionary>()
        .map(|players| {
            players
                .keys_array()
                .iter_shared()
                .map(|id| int(&id))
                .collect()
        })
        .unwrap_or_default();
    ids.sort_unstable();
    ids.into_iter().collect()
}

/// Every player, in the order they joined; a list of the caller's own.
pub(crate) fn players(game: &mut Gd<Object>) -> Variant {
    if GAME.own(game) & PLAYERS != 0 {
        return game.call("players", &[]);
    }
    game.get("_players").call("values", &[])
}

/// Player `id`.
pub(crate) fn player_of(game: &mut Gd<Object>, id: i64) -> Option<Gd<Object>> {
    if GAME.own(game) & PLAYER_FOR != 0 {
        return as_object(&game.call("player_for", &[id.to_variant()]));
    }
    super::player(&game.get("_players"), id)
}

/// Whether `player` lives.
pub(crate) fn living(player: &mut Gd<Object>) -> bool {
    if PLAYER.own(player) & IS_ALIVE != 0 || !PLAYER.extends(player) {
        return player.call("is_alive", &[]).booleanize();
    }
    super::alive(player)
}

/// Whether `game` is Fatal Contact's own game class.
pub(crate) fn is_fc(game: &Gd<Object>) -> bool {
    GAME.extends(game)
}

/// The side of player `id`, 0 without one.
pub(crate) fn side(game: &mut Gd<Object>, id: i64) -> i64 {
    if GAME.own(game) & TEAM_OF != 0 {
        return int(&game.call("team_of", &[id.to_variant()]));
    }
    stock_side(game, id)
}

fn stock_side(game: &Gd<Object>, id: i64) -> i64 {
    if !game.get("is_authority").booleanize()
        && let Ok(told) = game.get("replicated_teams").try_to::<AnyDictionary>()
        && let Some(side) = told.get(id)
    {
        return int(&side);
    }
    path(game, &["match_node", "teams"]).map_or(0, |teams| {
        crate::script_answers::team_of(&teams, &id.to_string())
    })
}

/// Whether the game is played in sides.
pub(crate) fn has_sides(game: &mut Gd<Object>) -> bool {
    let teams = if GAME.own(game) & TEAMS != 0 {
        game.call("teams", &[])
    } else {
        stock_sides(game)
    };
    teams
        .try_to::<AnyArray>()
        .is_ok_and(|teams| !teams.is_empty())
}

/// Whether `mode` is played in sides.
pub(crate) fn team_mode(mode: &Gd<Object>) -> bool {
    if MODE.own(mode) != 0 {
        return mode.clone().call("is_team_mode", &[]).booleanize();
    }
    int(&mode.get("team_count")) >= 2
}

/// The collision mask of the level (the world and its props) for a client's cameras, 1 without a layout.
pub(crate) fn level_mask(client: &Gd<Object>) -> Variant {
    if CLIENT.own(client) != 0 {
        return client.clone().call("_level_mask", &[]);
    }
    let Some(mut layout) = path(client, &["game", "player_stack", "physics", "layout"]) else {
        return 1i64.to_variant();
    };
    let names = ["world", "prop"].map(StringName::from);
    stock_mask(&layout, &names).map_or_else(
        || {
            // Not built yet, or a layer is missing: the layout builds itself or says so.
            let ids: Array<StringName> = names.iter().cloned().collect();
            layout.call("mask_of", &[ids.to_variant()])
        },
        |mask| mask.to_variant(),
    )
}

/// The bits of the named layers of a built layout.
pub(super) fn stock_mask(layout: &Gd<Object>, names: &[StringName]) -> Option<i64> {
    let by_id = layout.get("_by_id").try_to::<AnyDictionary>().ok()?;
    let layers = layout.get("layers").try_to::<AnyArray>().ok()?;
    if !layout.get("_built").booleanize() || by_id.len() != layers.len() {
        return None;
    }
    names.iter().try_fold(0, |mask, name| {
        let layer = as_object(&by_id.get(name)?)?;
        Some(mask | 1 << int(&layer.get("bit")))
    })
}

/// The sides in play, empty in a free-for-all.
pub(crate) fn sides(game: &mut Gd<Object>) -> Variant {
    if GAME.own(game) & TEAMS != 0 {
        return game.call("teams", &[]);
    }
    stock_sides(game)
}

/// The mode a client shows: the server's once it told one, else the one it started in.
fn displayed_mode(game: &mut Gd<Object>) -> Option<Gd<Object>> {
    if GAME.own(game) & DISPLAYED != 0 {
        return as_object(&game.call("displayed_mode", &[]));
    }
    object(game, "shown_mode").or_else(|| object(game, "mode"))
}

fn stock_sides(game: &mut Gd<Object>) -> Variant {
    // A client's own match is the mode it started in, not the one the server plays: its sides are those of the mode it
    // is shown.
    if !game.get("is_authority").booleanize()
        && let Some(mut shown) = displayed_mode(game)
        && int(&shown.get("team_count")) >= 2
    {
        if object(game, "_shown_sides_for").as_ref() != Some(&shown) {
            let sides = shown.call("teams", &[]);
            game.set("_shown_sides_for", &shown.to_variant());
            game.set("_shown_sides", &sides);
        }
        return game.get("_shown_sides");
    }
    path(game, &["match_node", "teams"])
        .map_or_else(|| game.get("_no_sides"), |teams| teams.get("teams"))
}

/// Metres of the avatar body in play from one of the tunables' unit counts.
fn body_metres(units: &str) -> f64 {
    super::asks::tunables().map_or(0.0, |t| {
        float(&t.get(units)) * float(&t.get("avatar_unit_metres"))
    })
}

/// Radius, standing height and crouched height of a player's body, metres.
pub(crate) fn body() -> [f64; 3] {
    [
        body_metres("avatar_radius_units"),
        body_metres("avatar_height_units"),
        body_metres("avatar_crouch_units"),
    ]
}

/// Standing eye height above the feet, metres: the height less half the radius, as the motor has it.
pub(crate) fn eye_height() -> f64 {
    let [radius, stand, _] = body();
    stand - radius * 0.5
}

/// Where a player's shots start: the view when it has one, as the arsenal is given that one.
pub(crate) fn muzzle(player: &mut Gd<Object>) -> Vector3 {
    if PLAYER.own(player) & MUZZLE != 0 {
        return vec3(&player.call("muzzle_position", &[]));
    }
    stock_muzzle(player)
}

fn stock_muzzle(player: &Gd<Object>) -> Vector3 {
    if let Some(view) = object(player, "view").and_then(|view| view.try_cast::<Node3D>().ok())
        && view.is_inside_tree()
    {
        return view.get_global_position();
    }
    let feet = path(player, &["controller", "state"]).map(|state| vec3(&state.get("position")));
    feet.unwrap_or_default() + Vector3::new(0.0, eye_height() as f32, 0.0)
}

/// Whose flashlight and weapon turn `GSSimWorld` takes; a player class of the game's own keeps the script ones.
pub(super) fn mark_lamps(rust: &mut Gd<Object>, roster: &Variant, on: bool) {
    let Ok(roster) = roster.try_to::<AnyArray>() else {
        return;
    };
    for row in roster.iter_shared() {
        let Some(mut player) = as_object(&row) else {
            continue;
        };
        if !on {
            player.set("rust_lamp", &false.to_variant());
        } else if !player.get("rust_lamp").booleanize() {
            let stock = is_stock(rust, &player);
            player.set("rust_lamp", &stock.to_variant());
        }
    }
}

fn is_stock(rust: &Gd<Object>, player: &Gd<Object>) -> bool {
    let file = player
        .get_script()
        .map_or_else(String::new, |script| script.get_path().to_string());
    if file.rsplit('/').next() == Some(PLAYER.file()) {
        return true;
    }
    let id = player.get("player_id");
    let told = rust.get("_overridden");
    if !told.call("has", std::slice::from_ref(&id)).booleanize() {
        told.call("set", &[id.clone(), true.to_variant()]);
        if let Some(mut log) = global("GSLog") {
            let text = format!(
                "sv_rust_tick: player {id}'s flashlight and weapon turns stay in script: {file} overrides FcPlayer"
            );
            log.call(
                "info",
                &[
                    StringName::from("rust_tick").to_variant(),
                    text.to_variant(),
                ],
            );
        }
    }
    false
}

/// What the round sets on somebody it holds: no harm, no shots (the hands still switch weapons) and no steps. An admin's
/// own freeze or god mode is left alone.
pub(super) fn hold(game: &Gd<Object>, id: i64, player: &Gd<Object>, on: bool) -> Option<()> {
    let mut held = game.get("_round_frozen_ids").to::<Dictionary<i64, bool>>();
    let mut controller = object(player, "controller")?;
    let mut health = object(player, "health")?;
    let mut arsenal = object(player, "arsenal")?;
    let freeze = StringName::from("admin_freeze");
    let god = if on {
        if held.contains_key(id) || crate::movement_modifiers::has(&mut controller, &freeze) {
            return None;
        }
        held.set(id, health.get("invulnerable").booleanize());
        true.to_variant()
    } else {
        held.remove(id)?.to_variant()
    };
    health.set("invulnerable", &god);
    // An older gs-weapon can only disable the whole arsenal.
    let trigger = if arsenal.get("holds_fire").is_nil() {
        "disabled"
    } else {
        "holds_fire"
    };
    arsenal.set(trigger, &on.to_variant());
    if let Some(mut motor) = object(&controller, "motor")
        && crate::movement_modifiers::index(&mut motor, &StringName::from("admin_noclip")) >= 0
    {
        crate::movement_modifiers::change(&mut controller, &freeze, on);
    }
    Some(())
}

/// The game's own answers, for its script methods of the same names; a class that overrides one still reaches these.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub(super) struct GSSimFcWho {}

#[godot_api]
impl GSSimFcWho {
    #[func]
    fn player_ids(&self, mut game: Gd<Object>) -> Array<i64> {
        crate::calls::hit("GSSimFcWho.player_ids");
        let held = game.get("_ids_cache").try_to::<Array<i64>>();
        let players = game.get("_players");
        if let Ok(held) = held
            && held.len() as i64 == int(&players.call("size", &[]))
        {
            return held;
        }
        let ids = sorted_ids(&game);
        game.set("_ids_cache", &ids.to_variant());
        ids
    }

    #[func]
    fn team_of(&self, game: Gd<Object>, id: i64) -> i64 {
        crate::calls::hit("GSSimFcWho.team_of");
        stock_side(&game, id)
    }

    /// The sides in play, empty in a free-for-all. Callers only read it.
    #[func]
    fn teams(&self, mut game: Gd<Object>) -> Variant {
        crate::calls::hit("GSSimFcWho.teams");
        stock_sides(&mut game)
    }

    #[func]
    fn muzzle_position(&self, player: Gd<Object>) -> Vector3 {
        crate::calls::hit("GSSimFcWho.muzzle_position");
        stock_muzzle(&player)
    }

    /// Holds a player for the round, or lets a held one go.
    #[func]
    fn hold(&self, game: Gd<Object>, id: i64, player: Gd<Object>, on: bool) {
        crate::calls::hit("GSSimFcWho.hold");
        let _done = hold(&game, id, &player, on);
    }

    /// Scales a player's movement by their class.
    #[func]
    fn apply_class_movement(&self, mut player: Gd<Object>, def: Gd<Object>) {
        crate::calls::hit("GSSimFcWho.apply_class_movement");
        super::class_spawn::stock_movement(&mut player, &def);
    }

    /// Writes RULES' movement numbers into one player.
    #[func]
    fn apply_movement_rules(&self, mut player: Gd<Object>, rules: VarDictionary) {
        crate::calls::hit("GSSimFcWho.apply_movement_rules");
        super::class_spawn::stock_movement_rules(&mut player, &rules);
    }

    /// Writes one movement rule onto `tunables`, in the type they hold it in.
    #[func]
    fn set_rule(&self, mut tunables: Gd<Object>, key: GString, value: Variant) {
        super::class_spawn::set_rule(&mut tunables, &key.to_string(), &value);
    }

    /// `GSHealth.alive_changed`: a death or a return, which the drawn flash rows are rebuilt on.
    #[func]
    fn alive_changed(&self, _alive: bool, mut player: Gd<Object>) {
        let seen = int(&player.get("flash_revision"));
        player.set("flash_revision", &(seen + 1).to_variant());
    }

    /// The server's match state (once a second and at every change), put where the client's HUD already reads it: the
    /// client's own `GSMatch` never runs. The script hears only a change of state, through `_on_match_state(was)`.
    #[func]
    fn match_info(&self, info: VarDictionary, mut client: Gd<Object>) {
        crate::calls::hit("GSSimFcWho.match_info");
        let Some(game) = object(&client, "game") else {
            return;
        };
        let Some(mut node) = object(&game, "match_node") else {
            return;
        };
        let told = |name: &str| info.get(name).map_or(0, |v| int(&v));
        let was = int(&node.get("state"));
        let now = told("state");
        node.set("state", &now.to_variant());
        node.set("round_number", &told("round").to_variant());
        if was != now {
            client.call("_on_match_state", &[was.to_variant()]);
        }
        // What the HUD's "24 / 35" divides by. This match's rules are its own copy, so writing them touches nothing shared.
        if let Some(limit) = info.get("score_limit")
            && let Some(mut rules) = object(&node, "rules")
        {
            rules.set("score_limit", &int(&limit).to_variant());
        }
        // Ticks, divided by our rate, which HELLO set to the server's.
        let ticks = told("remaining_ticks");
        let seconds = if ticks < 0 {
            -1.0
        } else {
            ticks as f64 / int(&game.get("tick_rate")).max(1) as f64
        };
        client.set("_match_seconds_remaining", &seconds.to_variant());
        if let Some(mut hud) = object(&client, "hud") {
            hud.set("remaining_override", &seconds.to_variant());
        }
    }

    /// Writes the wall run numbers a class sets onto `tunables`; answers how many it set.
    #[func]
    fn class_attributes(&self, def: Gd<Object>, mut tunables: Gd<Object>) -> i64 {
        super::class_spawn::class_attributes(&def, &mut tunables)
    }

    #[func]
    fn look_down_back(&self, def: Gd<Object>, usual: f64) -> f64 {
        super::class_spawn::look_down_back(&def, usual)
    }
}

/// Where a command looks (`aim_direction` of its yaw and pitch); a script that says it in its own way is asked.
pub(crate) fn command_aim(command: &Gd<Object>) -> Vector3 {
    if crate::zz_own::says_again(command, &["aim_direction"]) {
        let said = command.clone().call("aim_direction", &[]);
        return said.try_to().unwrap_or(Vector3::FORWARD);
    }
    let of = |name: &str| super::float(&command.get(name));
    let [x, y, z] = gs_sim_snapshot::net_rest::aim_direction(of("yaw"), of("pitch"));
    Vector3::new(x, y, z)
}

/// `FcPlayer.aim_direction`: where the player's last command looks.
pub(crate) fn player_aim(player: &Gd<Object>) -> Vector3 {
    if !crate::zz_own::says_again(player, &["aim_direction"])
        && let Some(command) = super::object(player, "_command")
    {
        return command_aim(&command);
    }
    let said = player.clone().call("aim_direction", &[]);
    said.try_to().unwrap_or(Vector3::FORWARD)
}
