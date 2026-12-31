//! What the round's own numbers say: how long a phase has left, who is up, who fell out of
//! the map, and whether two points see each other.
use super::{GSSimPhGame, Obj, all, flag, interval, now, num, obj, players, sides, whole};
use crate::game_frame::float;
use crate::stock::Stock;
use godot::{
    builtin::AnyDictionary,
    classes::{Node3D, PhysicsRayQueryParameters3D},
    prelude::*,
};
const HIDE: i64 = 1;
const SEEK: i64 = 2;
/// `GSMapBoxWorld.kill_height` of a map that names none.
const BOTTOM: f64 = -30.;
static GAME: Stock = Stock::new("ph_game.gd", &["hide_limit", "round_limit"]);
static MAP: Stock = Stock::new("gs_map_box_world.gd", &["kill_height"]);

/// A phase's length: the map's, under the server's, unless the start menu set it.
pub(crate) fn limit(game: &Obj, key: &str) -> f64 {
    let configured = obj(game, "config").map_or(0., |config| num(&config, key));
    let set = game
        .get("start_changes")
        .to::<AnyDictionary>()
        .contains_key(&format!("ph_{key}").to_variant());
    let asked = if set {
        0.
    } else {
        game.get("map_doc")
            .to::<AnyDictionary>()
            .get(&key.to_variant())
            .map_or(0., |v| float(&v))
    };
    if asked > 0. {
        asked.min(configured)
    } else {
        configured
    }
}
pub(crate) fn hide(game: &Obj) -> f64 {
    if GAME.own(game) & 1 != 0 {
        return game.clone().call("hide_limit", &[]).to();
    }
    limit(game, "hide_seconds")
}
pub(crate) fn round(game: &Obj) -> f64 {
    if GAME.own(game) & 2 != 0 {
        return game.clone().call("round_limit", &[]).to();
    }
    limit(game, "round_seconds")
}
pub(crate) fn left(game: &Obj) -> f64 {
    match whole(game, "phase") {
        HIDE => (hide(game) - num(game, "phase_elapsed")).max(0.),
        SEEK => (round(game) - num(game, "seek_elapsed")).max(0.),
        _ => 0.,
    }
}

/// Somebody below the map is out. A height test, not a trigger volume: something falling fast
/// crosses a thin trigger between two ticks without ever being inside it.
pub(super) fn watch(game: &Obj) {
    let (Some(all), Some(mut map)) = (all(game), obj(game, "map")) else {
        return;
    };
    let doc = map.get("doc").to::<AnyDictionary>();
    if doc.is_empty() || whole(game, "phase") == 0 {
        return;
    }
    let floor = if MAP.own(&map) != 0 {
        map.call("kill_height", &[]).to::<f64>()
    } else {
        doc.get(&"kill_y".to_variant())
            .map_or(BOTTOM, |y| float(&y))
    };
    let people = players(game);
    let fallen = all.bind().fallen(people.clone(), floor);
    for id in fallen.iter_shared() {
        // A death may end the round: whoever is left falls in the next one.
        if whole(game, "phase") == 0 {
            return;
        }
        let (Some(player), Some(mut combat)) = (
            people.get(&id).and_then(|p| p.try_to::<Obj>().ok()),
            obj(game, "combat"),
        ) else {
            continue;
        };
        let most = obj(&player, "health").map_or(0., |h| num(&h, "max_health"));
        let to = whole(&player, "entity_id");
        if let Some(mut fall) = crate::gs_combat::direct::make(0, to, most * 10., Variant::nil()) {
            fall.set("tick", &game.get("_tick"));
            fall.set(
                "context",
                &vdict! {"why" => &StringName::from("fell")}.to_variant(),
            );
            crate::gs_combat::direct::apply(&mut combat, fall);
        }
    }
}

/// Whether nothing of the map stands between two points; `furniture` counts as the map too.
pub(super) fn clear(game: &Obj, from: Vector3, to: Vector3, furniture: bool) -> bool {
    let Some(mut space) = game
        .clone()
        .try_cast::<Node3D>()
        .ok()
        .and_then(|node| node.get_world_3d())
        .and_then(|world| world.get_direct_space_state())
    else {
        return true;
    };
    let mut mask = 1;
    if let Some(mut physics) = obj(game, "physics") {
        let mut layer = |name: &str| {
            physics
                .call("layer_mask", &vslice![StringName::from(name)])
                .to::<i64>() as u32
        };
        mask = layer("world");
        if furniture {
            mask |= layer("prop");
        }
    }
    let Some(mut ray) = PhysicsRayQueryParameters3D::create(from, to) else {
        return true;
    };
    ray.set_collision_mask(mask);
    space.intersect_ray(&ray).is_empty()
}

#[godot_api(secondary)]
impl GSSimPhGame {
    #[func(gd_self)]
    fn _watch_world(this: Gd<Self>) {
        watch(&this.upcast());
    }
    #[func(gd_self)]
    fn delta_for_tick(this: Gd<Self>) -> f64 {
        interval(&this.upcast())
    }
    /// Simulated seconds, from the tick: what every timer in the game counts.
    #[func(gd_self)]
    fn _now(this: Gd<Self>) -> f64 {
        now(&this.upcast())
    }
    /// How many of a side are up and in the round.
    #[func(gd_self)]
    fn alive_on(this: Gd<Self>, side: i64) -> i64 {
        let game = this.upcast::<Object>();
        #[cfg(feature = "net_bits")]
        return crate::gs_net::prop_hunt::standing(&game, side);
        #[cfg(not(feature = "net_bits"))]
        all(&game).map_or(0, |all| {
            all.bind().left(players(&game), sides(&game), side)
        })
    }
    #[func(gd_self)]
    fn sides_are_playable(this: Gd<Self>) -> bool {
        let game = this.upcast::<Object>();
        if flag(&game, "authoritative") {
            players(&game).len() >= 2
        } else {
            flag(&game, "remote_playable")
        }
    }
    /// How long the props get to hide.
    #[func(gd_self)]
    fn hide_limit(this: Gd<Self>) -> f64 {
        limit(&this.upcast(), "hide_seconds")
    }
    /// How long the hunters get to seek.
    #[func(gd_self)]
    fn round_limit(this: Gd<Self>) -> f64 {
        limit(&this.upcast(), "round_seconds")
    }
    #[func(gd_self)]
    fn seconds_left(this: Gd<Self>) -> f64 {
        left(&this.upcast())
    }
    #[func(gd_self)]
    fn team_of(this: Gd<Self>, player_id: StringName) -> i64 {
        sides(&this.upcast())
            .get(&player_id.to_variant())
            .map_or(0, |side| float(&side) as i64)
    }
    #[func(gd_self)]
    fn _clear_between(
        this: Gd<Self>,
        from: Vector3,
        to: Vector3,
        #[opt(default = false)] furniture: bool,
    ) -> bool {
        clear(&this.upcast(), from, to, furniture)
    }
}
