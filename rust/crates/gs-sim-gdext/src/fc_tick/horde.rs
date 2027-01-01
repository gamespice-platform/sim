//! The monsters' tick, and the players against the map's loose toys: both read the living players off the state table.

use godot::builtin::AnyArray;
use godot::prelude::*;

use super::{float, object, table};
use crate::director_tick;
use crate::fc_server::chores::GSSimFcChores;
use crate::gs_npc::{director, ticks};
use crate::living::GSSimLivingPlayers;
use crate::player_state::GSSimPlayerState;
use crate::stock::Stock;

static HEAT: Stock = Stock::new("gs_npc_ai_heat_keeper.gd", &["tick"]);
static HORDE: Stock = Stock::new("fc_horde.gd", &["tick"]);

/// A chest's height over the feet, and how a player is heard: silent below the first m/s, else from the second to the
/// third metres as the speed goes to the fourth, times the last when ducking.
const RAISE: f64 = 0.9;
const STILL: f64 = 0.5;
const QUIET: f64 = 4.0;
const LOUD: f64 = 18.0;
const FULL: f64 = 9.0;
const DUCKED: f64 = 0.4;

/// `game.horde`, unless its class has another `tick`.
pub(super) fn tick(horde: &mut Gd<Object>, delta: f64) {
    if HORDE.own(horde) != 0 {
        horde.call("tick", &[delta.to_variant()]);
    } else {
        advance(horde, delta);
    }
}

/// The candidates are read first, so every monster perceives where the players are after they moved; then the spawner,
/// which runs perception and every brain; the director last, because what it spawns depends on the stress of this tick.
pub(super) fn advance(horde: &Gd<Object>, delta: f64) {
    let (Some(spawner), Some(game)) = (object(horde, "spawner"), object(horde, "game")) else {
        return;
    };
    let mut horde = horde.clone();
    // Without the rows the monsters keep the players of the tick before.
    let feet = note(&mut horde, &game).map(|mut living| {
        let mut living = living.bind_mut();
        let rows = (living.names(), living.raised(), living.loudness());
        (rows, living.positions())
    });
    if let Some(((names, raised, loudness), _)) = &feet {
        let names = names.clone().upcast_any_array();
        ticks::set_rows(&spawner, &names, raised, loudness, &"player".into());
        let used = super::int(&horde.get("rows_used")) + 1;
        horde.set("rows_used", &used.to_variant());
    }
    hear_rockets(&horde, &game, &spawner, delta);
    if let Some((_, feet)) = feet
        && let Some(mut heat) = object(&horde, "heat")
    {
        let map =
            object(&game, "map").map_or(StringName::default().to_variant(), |map| map.get("id"));
        let map = map.try_to_relaxed::<StringName>().unwrap_or_default();
        let now = director::now(&spawner).unwrap_or(0.0);
        if HEAT.own(&heat) != 0 {
            let feet: VarArray = feet.as_slice().iter().map(|at| at.to_variant()).collect();
            let args = [
                delta.to_variant(),
                map.to_variant(),
                feet.to_variant(),
                now.to_variant(),
                spawner.to_variant(),
            ];
            heat.call("tick", &args);
        } else {
            crate::npc_ai_world::keep(&heat, delta, &map, || feet, now, &spawner.to_variant());
        }
    }
    ticks::tick(&spawner, delta);
    if let Some(squads) = object(&horde, "squads") {
        crate::gs_npc_ai::squad::prune_squads(&squads);
    }
    let Some(mut director) = object(&horde, "director") else {
        return;
    };
    director.set("enabled", &horde.get("enabled"));
    // Again: the monsters' tick may have hurt or killed some.
    let rows = note(&mut horde, &game).map(|mut living| {
        let mut living = living.bind_mut();
        (living.names(), living.positions(), living.health())
    });
    if let Some((names, positions, health)) = rows {
        director_tick::report_rows(&director, &names.upcast_any_array(), &positions, health);
    }
    director_tick::tick(&director, delta);
}

/// Who lives and where, read into the horde's `_living`; `None` while the rows are not of this tick.
pub(super) fn note(horde: &mut Gd<Object>, game: &Gd<Object>) -> Option<Gd<GSSimLivingPlayers>> {
    let state = table(game).try_to::<Gd<GSSimPlayerState>>().ok()?;
    let mut living = match horde.get("_living").try_to::<Gd<GSSimLivingPlayers>>() {
        Ok(living) => living,
        Err(_) => {
            let mut living = GSSimLivingPlayers::new_gd();
            living
                .bind_mut()
                .configure(RAISE, STILL, QUIET, LOUD, FULL, DUCKED);
            horde.set("_living", &living.to_variant());
            living
        }
    };
    if living.bind_mut().note(state.clone()) {
        return Some(living);
    }
    let noted = push_stale(game) && living.bind_mut().note(state);
    noted.then_some(living)
}

/// The motor rows a script wrote after the batch (a respawn), brought up to date. False when there was none.
fn push_stale(game: &Gd<Object>) -> bool {
    super::who::players(&mut game.clone())
        .try_to::<AnyArray>()
        .is_ok_and(|players| GSSimFcChores {}.push_stale(players))
}

/// Every rocket in the air is a danger with its splash as its reach, for this tick only: a monster flees from the rocket
/// coming at it, not from the muzzle it left. Every detonation is an explosion, heard across the arena.
fn hear_rockets(horde: &Gd<Object>, game: &Gd<Object>, spawner: &Gd<Object>, delta: f64) {
    let (Some(mut missiles), Some(mut noise)) =
        (object(game, "projectiles"), object(horde, "_rocket_noise"))
    else {
        return;
    };
    let told = horde.callable("_on_detonated");
    if !missiles.is_connected("detonated", &told) {
        missiles.connect("detonated", &told);
    }
    let args = [
        missiles.get("_live"),
        horde.get("sounds"),
        director::now(spawner).unwrap_or(0.0).to_variant(),
        (delta * 1.5).to_variant(),
        horde.get("DANGER_MARGIN"),
    ];
    noise.call("hear", &args);
}

/// Everybody living against the loose toys: gs-props pushes those they walk into.
pub(super) fn push_toys(game: &Gd<Object>, toys: &mut Gd<Object>) {
    let Ok(state) = table(game).try_to::<Gd<GSSimPlayerState>>() else {
        return;
    };
    let (Ok(mut walkers), Some(sizes)) = (
        game.get("_toy_walkers").try_to::<Gd<GSSimLivingPlayers>>(),
        super::asks::tunables(),
    ) else {
        return;
    };
    let metres = float(&sizes.get("avatar_unit_metres"));
    let [stand, duck, radius] = [
        "avatar_height_units",
        "avatar_crouch_units",
        "avatar_radius_units",
    ]
    .map(|name| float(&sizes.get(name)) * metres);
    // Without a row to bring up to date, the values last known serve.
    if !walkers.bind_mut().note_walkers(state.clone(), stand, duck) && push_stale(game) {
        walkers.bind_mut().note_walkers(state, stand, duck);
    }
    let (feet, velocities, heights) = {
        let walkers = walkers.bind();
        (
            walkers.walker_feet(),
            walkers.walker_velocities(),
            walkers.walker_heights(),
        )
    };
    let radii = PackedFloat64Array::from([radius]);
    crate::toy_box::push_all(toys, &feet, &velocities, &radii, &heights);
}

/// The first toy along each pellet, nearer than any wall (`wall_mask`), pushed as gs-props' `shot` does.
pub(super) fn shoot_toys(game: &Gd<Object>, toys: &Gd<Object>, shots: Variant, wall_mask: i64) {
    let on = |of: &Gd<Object>, name: &str| of.get(name).booleanize();
    if !on(toys, "authoritative") || !object(toys, "rules").is_some_and(|r| on(&r, "enabled")) {
        return;
    }
    let Ok(node) = toys.clone().try_cast::<Node3D>() else {
        return;
    };
    if !node.is_inside_tree() {
        return;
    }
    let (Some(space), Some(mut native)) = (
        node.get_world_3d()
            .and_then(|world| world.get_direct_space_state()),
        object(game, "_toy_shots"),
    ) else {
        return;
    };
    let mask =
        wall_mask | super::int(&toys.get("loose_layer")) | super::int(&toys.get("solid_layer"));
    native.call(
        "push",
        &[
            space.to_variant(),
            shots,
            mask.to_variant(),
            toys.to_variant(),
        ],
    );
}
