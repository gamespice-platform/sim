//! `GSSimBusesSeats`: what a Buses from Hell snapshot carries that needs the world rather than one player: which bus
//! somebody is in, whom they watch, and who swings a hammer or sounds a horn this tick. One call each a tick.

use std::collections::HashMap;

use godot::builtin::AnyDictionary;
use godot::classes::Node3D;
use godot::obj::InstanceId;
use godot::prelude::*;

use crate::names::{held, names, read, write};
use crate::playlot_port::object;
use crate::stock::Stock;

names!(Keys {
    adopt_watch,
    aim_direction,
    alive,
    bodies = "_bodies",
    buttons,
    carry,
    cooldown,
    eye_position,
    hammer,
    health,
    identity,
    killer,
    last_move,
    local_player_id,
    manager,
    mode,
    mode_of,
    net_bus,
    net_riding,
    net_watch,
    net_watch_target,
    owner_peer_id,
    player,
    player_id,
    prop,
    prop_damage,
    props,
    ridden,
    riding,
    sound_horn,
    swing,
    target,
    target_of,
    views = "_views",
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// `GSSpectatorView.Mode.DEATH_CAM`: the killer is watched, not the target.
const DEATH_CAM: i64 = 1;
/// What a hammer can reach.
const REACHED: i64 = 0xFFF_FFFF;

static SPECTATE: Stock = Stock::new("bfh_spectate.gd", &["mode_of", "target_of"]);
static HAMMERS: Stock = Stock::new("bfh_hammer.gd", &["ready_to_swing", "swing"]);

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimBusesSeats {
    _base: Base<RefCounted>,
}

/// The number of a `u12` player key; 0 for nobody.
fn session_of(key: &str) -> i64 {
    GString::from(key.strip_prefix('u').unwrap_or(key)).to_int()
}

/// Whom somebody out of the round is watching: the mode and the session. Zeroes when they are playing.
fn watched(
    k: &Keys,
    spectate: &mut Gd<Object>,
    views: Option<&AnyDictionary>,
    id: &Variant,
) -> (i64, i64) {
    if SPECTATE.own(spectate) != 0 {
        let mode = spectate
            .call(&k.mode_of, std::slice::from_ref(id))
            .try_to_relaxed()
            .unwrap_or(0);
        if mode == 0 {
            return (0, 0);
        }
        let target = spectate.call(&k.target_of, std::slice::from_ref(id));
        return (mode, session_of(&target.stringify().to_string()));
    }
    let Some(view) = views
        .and_then(|views| views.get(&id.stringify()))
        .and_then(|v| object(&v))
    else {
        return (0, 0);
    };
    let mode: i64 = read(&view, &k.mode);
    if mode == 0 {
        return (0, 0);
    }
    let whom = if mode == DEATH_CAM {
        &k.killer
    } else {
        &k.target
    };
    (mode, session_of(&view.get(whom).stringify().to_string()))
}

#[godot_api]
impl GSSimBusesSeats {
    /// Every player's bus and view onto the wire, once a tick on the server, after the world moved.
    #[func]
    pub(crate) fn pull(
        &self,
        behaviours: AnyDictionary,
        bodies: AnyDictionary,
        spectate: Option<Gd<Object>>,
    ) {
        crate::calls::hit("GSSimBusesSeats.pull");
        KEYS.with(|k| {
            let mut spectate = spectate;
            let views = spectate
                .as_ref()
                .and_then(|s| held::<Object>(s, &k.manager))
                .and_then(|m| m.get(&k.views).try_to::<AnyDictionary>().ok());
            let mut buses: Option<HashMap<InstanceId, i64>> = None;
            for value in behaviours.values_array().iter_shared() {
                let Some(mut wire) = object(&value) else {
                    continue;
                };
                let Some(player) = held::<Object>(&wire, &k.player) else {
                    continue;
                };
                let ridden = if read::<bool>(&player, &k.riding) {
                    held::<Object>(&player, &k.ridden).filter(Gd::is_instance_valid)
                } else {
                    None
                };
                let bus = ridden.map_or(0, |prop| {
                    let known = buses.get_or_insert_with(|| {
                        bodies
                            .iter_shared()
                            .filter_map(|(id, body)| {
                                let prop = held::<Object>(&object(&body)?, &k.prop)?;
                                Some((prop.instance_id(), id.try_to::<i64>().ok()?))
                            })
                            .collect()
                    });
                    known.get(&prop.instance_id()).copied().unwrap_or(0)
                });
                let (mode, target) = spectate.as_mut().map_or((0, 0), |s| {
                    watched(k, s, views.as_ref(), &player.get(&k.player_id))
                });
                write(&mut wire, &k.net_bus, bus);
                write(&mut wire, &k.net_watch, mode);
                write(&mut wire, &k.net_watch_target, target);
            }
        });
    }

    /// One snapshot's bus and view onto a client's player. The bus can be spawned after the snapshot that names it, so it
    /// is looked for every time.
    #[func]
    pub(crate) fn adopt(&self, wire: Gd<Object>, bridge: Option<Gd<Object>>) {
        crate::calls::hit("GSSimBusesSeats.adopt");
        KEYS.with(|k| {
            let (Some(mut player), Some(mut bridge)) = (held::<Object>(&wire, &k.player), bridge)
            else {
                return;
            };
            let bus: i64 = read(&wire, &k.net_bus);
            if bus != 0
                && read::<bool>(&wire, &k.net_riding)
                && let Some(prop) = bridge
                    .get(&k.bodies)
                    .try_to::<AnyDictionary>()
                    .ok()
                    .and_then(|bodies| bodies.get(bus))
                    .and_then(|body| held::<Node3D>(&object(&body)?, &k.prop))
                && held::<Node3D>(&player, &k.ridden).as_ref() != Some(&prop)
            {
                write(&mut player, &k.ridden, prop);
            }
            let id = player.get(&k.player_id);
            let own: i64 = read(&bridge, &k.local_player_id);
            if own != 0 && session_of(&id.stringify().to_string()) == own {
                bridge.call(
                    &k.adopt_watch,
                    &[id, wire.get(&k.net_watch), wire.get(&k.net_watch_target)],
                );
            }
        });
    }

    /// The swing button of everybody a peer drives: a driver's is the horn, a runner's the hammer. After the movement,
    /// because a hammer is swung from where the player ended the tick.
    #[func]
    pub(crate) fn swings(&self, behaviours: AnyDictionary, mut game: Gd<Object>, button: i64) {
        crate::calls::hit("GSSimBusesSeats.swings");
        KEYS.with(|k| {
            for value in behaviours.values_array().iter_shared() {
                let Some(wire) = object(&value) else { continue };
                let pressed = held::<Object>(&wire, &k.last_move)
                    .is_some_and(|command| read::<i64>(&command, &k.buttons) & button != 0);
                if !pressed
                    || held::<Object>(&wire, &k.identity)
                        .is_none_or(|i| read::<i64>(&i, &k.owner_peer_id) <= 0)
                {
                    continue;
                }
                let Some(mut player) = held::<Object>(&wire, &k.player) else {
                    continue;
                };
                if read::<bool>(&player, &k.riding) {
                    #[cfg(all(
                        feature = "buses",
                        feature = "vehicle",
                        feature = "playlot",
                        feature = "motor",
                        feature = "volumes",
                        feature = "events",
                        feature = "players",
                        feature = "weapon",
                        feature = "present",
                        feature = "killview",
                        feature = "hull_view",
                        feature = "rank"
                    ))]
                    if super::world::GAME.extends(&game) {
                        super::world::horn(&mut game, &player);
                        continue;
                    }
                    game.call(&k.sound_horn, &[player.to_variant()]);
                    continue;
                }
                let Some(mut hammer) = held::<Object>(&player, &k.hammer) else {
                    continue;
                };
                if held::<Object>(&player, &k.health).is_some_and(|h| !read::<bool>(&h, &k.alive))
                    || (HAMMERS.own(&hammer) == 0 && read::<f64>(&hammer, &k.cooldown) > 0.0)
                {
                    continue;
                }
                #[cfg(all(
                    feature = "buses",
                    feature = "vehicle",
                    feature = "playlot",
                    feature = "motor",
                    feature = "volumes",
                    feature = "events",
                    feature = "players",
                    feature = "weapon",
                    feature = "present",
                    feature = "killview",
                    feature = "hull_view",
                    feature = "rank"
                ))]
                if super::hammer::player_swing(&game, &player, &mut hammer, REACHED) {
                    continue;
                }
                let eye = player.call(&k.eye_position, &[]);
                let aim = player.call(&k.aim_direction, &[]);
                hammer.call(
                    &k.swing,
                    &[
                        game.to_variant(),
                        eye,
                        aim,
                        game.get(&k.props),
                        game.get(&k.prop_damage),
                        game.get(&k.carry),
                        player.get(&k.player_id),
                        REACHED.to_variant(),
                    ],
                );
            }
        });
    }
}
