//! The tick's falls and stomps, the rewind ring's rows and the flying bullets' clock, once a tick over every player.

use godot::prelude::*;

use super::{float, int, object, path, table, unlag_ring};

/// The falls everybody has before the moves, for the stomps of who lands on whom.
pub(super) fn note_falls(game: &mut Gd<Object>) {
    if !game.get("is_authority").booleanize()
        || !object(game, "config").is_some_and(|c| c.get("stomp_enabled").booleanize())
    {
        return;
    }
    if !game.get("_falls_asked").booleanize() {
        game.set("_falls_asked", &true.to_variant());
        let made = godot::classes::ClassDb::singleton().instantiate("GSSimFalls");
        game.set("_falls", &made);
    }
    if let Some(mut falls) = object(game, "_falls") {
        falls.call("note_all", &[table(game), game.get("_players")]);
    }
}

/// Whoever landed on another player hurts them; what a stomp does is the game's `_stomp`.
pub(super) fn resolve_stomps(game: &mut Gd<Object>) {
    let Some(config) = object(game, "config") else {
        return;
    };
    if !config.get("stomp_enabled").booleanize() || object(game, "combat").is_none() {
        return;
    }
    let Some(mut falls) = object(game, "_falls") else {
        return;
    };
    tell_rules(game, &config, &mut falls);
    let sides = !game.call("teams", &[]).call("is_empty", &[]).booleanize();
    falls.call(
        "land",
        &[
            table(game),
            game.get("_players"),
            config.get("stomp_min_speed"),
            sides.to_variant(),
            game.get("_tick"),
            Callable::from_object_method(game, "_stomp").to_variant(),
        ],
    );
}

/// The server's stomp settings, told again only when one changed.
fn tell_rules(game: &mut Gd<Object>, config: &Gd<Object>, falls: &mut Gd<Object>) {
    let tolerance = float(&config.get("stomp_head_tolerance"));
    let cooldown = float(&config.get("stomp_cooldown_sec"));
    let wait = (cooldown * float(&game.get("tick_rate"))) as i64;
    let same = config.get("stomp_same_team").booleanize();
    if tolerance == float(&game.get("_told_tolerance"))
        && wait == int(&game.get("_told_wait"))
        && same == game.get("_told_same_team").booleanize()
    {
        return;
    }
    let Some(mut tunables) = object(game, "FcPlayerTunables") else {
        return;
    };
    game.set("_told_tolerance", &tolerance.to_variant());
    game.set("_told_wait", &wait.to_variant());
    game.set("_told_same_team", &same.to_variant());
    falls.call(
        "set_stomps",
        &[
            tolerance.to_variant(),
            wait.to_variant(),
            same.to_variant(),
            tunables.call("radius_m", &[]),
            tunables.call("stand_height_m", &[]),
            tunables.call("crouch_height_m", &[]),
        ],
    );
}

/// This tick's feet into the rewind ring.
pub(super) fn record(game: &mut Gd<Object>) {
    let Some(mut ring) = unlag_ring(game) else {
        return;
    };
    let seconds = float(&game.get("UNLAG_SECONDS")) * float(&game.get("tick_rate"));
    let slots = int(&game.get("UNLAG_HISTORY")).max(seconds.ceil() as i64 + 2);
    ring.call("set_history", &[slots.to_variant()]);
    ring.call(
        "record_all",
        &[
            game.get("_tick"),
            table(game),
            game.get("_players"),
            game.get("TELEPORT_CUT"),
        ],
    );
}

/// The bullets in the air move on by the tick.
pub(super) fn step_air(game: &Gd<Object>) {
    if let Some(mut clock) = path(game, &["air", "clock"]) {
        let bullets = path(game, &["bullet_bridge", "bullets"]);
        let tick = int(&game.get("_tick")) as f64;
        clock.call("step", &[tick.to_variant(), bullets.to_variant()]);
    }
}
