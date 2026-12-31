//! The tick's falls and stomps, the rewind ring's rows and the flying bullets' clock, once a tick over every player.

#[cfg(all(feature = "players", feature = "events"))]
use crate::falls::GSSimFalls;
use godot::prelude::*;

use super::{float, int, object, path, table, unlag_ring};

/// The falls everybody has before the moves, for the stomps of who lands on whom.
pub(super) fn note_falls(game: &mut Gd<Object>) {
    if !game.get("is_authority").booleanize()
        || !object(game, "config").is_some_and(|c| c.get("stomp_enabled").booleanize())
    {
        return;
    }
    #[cfg(all(feature = "players", feature = "events"))]
    {
        if !game.get("_falls_asked").booleanize() {
            game.set("_falls_asked", &true.to_variant());
            game.set("_falls", &GSSimFalls::new_gd().to_variant());
        }
        if let Ok(mut falls) = game.get("_falls").try_to::<Gd<GSSimFalls>>()
            && let Ok(players) = game.get("_players").try_to()
        {
            falls
                .bind_mut()
                .note_all(table(game).try_to().ok(), players);
        }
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
    #[cfg(all(feature = "players", feature = "events"))]
    {
        let Ok(mut falls) = game.get("_falls").try_to::<Gd<GSSimFalls>>() else {
            return;
        };
        tell_rules(game, &config, &mut falls);
        let sides = super::who::has_sides(game);
        let Ok(players) = game.get("_players").try_to() else {
            return;
        };
        GSSimFalls::land(
            falls,
            table(game).try_to().ok(),
            players,
            float(&config.get("stomp_min_speed")),
            sides,
            int(&game.get("_tick")),
            Callable::from_object_method(game, "_stomp"),
        );
    }
}

#[cfg(all(feature = "players", feature = "events"))]
/// The server's stomp settings, told again only when one changed.
fn tell_rules(game: &mut Gd<Object>, config: &Gd<Object>, falls: &mut Gd<GSSimFalls>) {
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
    let [radius, stand, crouch] = super::who::body();
    game.set("_told_tolerance", &tolerance.to_variant());
    game.set("_told_wait", &wait.to_variant());
    game.set("_told_same_team", &same.to_variant());
    falls
        .bind_mut()
        .set_stomps(tolerance, wait, same, radius, stand, crouch);
}

/// This tick's feet into the rewind ring.
pub(super) fn record(game: &mut Gd<Object>) {
    #[cfg(all(feature = "players", feature = "events", feature = "unlag"))]
    {
        let Some(mut ring) =
            unlag_ring(game).and_then(|r| r.try_cast::<crate::unlag::GSSimUnlagRing>().ok())
        else {
            return;
        };
        let seconds = float(&game.get("UNLAG_SECONDS")) * float(&game.get("tick_rate"));
        let slots = int(&game.get("UNLAG_HISTORY")).max(seconds.ceil() as i64 + 2);
        let mut ring = ring.bind_mut();
        ring.set_history(slots);
        if let Ok(players) = game.get("_players").try_to() {
            ring.record_all(
                int(&game.get("_tick")),
                table(game).try_to().ok(),
                players,
                float(&game.get("TELEPORT_CUT")),
            );
        }
    }
}

/// The bullets in the air move on by the tick.
pub(super) fn step_air(game: &Gd<Object>) {
    if let Some(mut clock) = path(game, &["air", "clock"]) {
        let bullets = path(game, &["bullet_bridge", "bullets"]);
        let tick = int(&game.get("_tick")) as f64;
        #[cfg(feature = "weather")]
        if let Ok(native) = clock.clone().try_cast::<crate::match_air::GSSimMatchAir>() {
            crate::match_air::GSSimMatchAir::step(native, tick, bullets);
            return;
        }
        clock.call("step", &[tick.to_variant(), bullets.to_variant()]);
    }
}
