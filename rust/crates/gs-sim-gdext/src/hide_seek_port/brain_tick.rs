//! `GSSimHideBrain.tick`: the stand-ins' whole tick, read off the game, its map, its doors and its physics layout here.

use godot::builtin::{AnyArray, AnyDictionary, VarDictionary};
use godot::classes::{CollisionObject3D, World3D};
use godot::prelude::*;

use super::{GSSimHideBrain, HIDERS, SEEKING};
use crate::deathrun_port::Obj;
use crate::door_state::GSSimDoorState;
use crate::doors::GSSimDoorReach;
use crate::names::{alive, held, names, read, read_array, read_dict};
use crate::stock::Stock;

names!(TickKeys {
    players,
    sides,
    phase,
    map,
    map_doc,
    physics,
    doors,
    nav,
    legacy,
    profile,
    tick_now = "_tick",
    tick_rate,
    swings = "_state",
    reach = "_reach",
    layer_mask,
    get_world_3d,
    settings,
    team_of,
    on_hide = "_hide",
    on_seek = "_seek",
    world,
    prop,
    toy,
});

/// What a tick keeps from the one before.
#[derive(Default)]
pub(super) struct TickState {
    keys: TickKeys,
    /// The doors' native state last told a bot's body.
    told: Option<InstanceId>,
    /// The doors' bodies, of which set of doors and how many.
    rids: Array<Rid>,
    rids_of: Option<(InstanceId, usize)>,
    /// How fast a seeker searches, a crouched body's height and how far a detour looks.
    pace: f64,
    crouch: f64,
    look: f64,
}

/// `HsGame.team_of`: a game that answers it itself is asked for everybody's side.
/// `HsBots.settings`: what the game was given (`GSBotSettings.of`). Only a game nobody tuned yet has
/// the script make one.
fn tuning(game: &Obj, bots: &mut Obj, settings: &StringName) -> Option<Obj> {
    static BOTS: Stock = Stock::new("hs_bots.gd", &["settings"]);
    if BOTS.extends(bots)
        && BOTS.own(bots) == 0
        && game.has_meta("gs_bot_settings")
        && let Ok(held) = game.get_meta("gs_bot_settings").try_to::<Obj>()
    {
        return Some(held);
    }
    bots.call(settings, &[]).try_to::<Obj>().ok()
}

static SIDES: Stock = Stock::new("hs_game_state.gd", &["team_of"]);

impl TickState {
    pub(super) fn measure(&mut self, pace: f64, crouch: f64, look: f64) {
        self.pace = pace;
        self.crouch = crouch;
        self.look = look;
        self.told = None;
    }

    /// The bodies of a map's doors, which a look past them leaves out.
    fn door_bodies(&mut self, doors: Option<&Obj>) -> Array<Rid> {
        let Some(doors) = doors else {
            self.rids_of = None;
            self.rids = Array::new();
            return self.rids.clone();
        };
        let rows: AnyArray = read_array(doors, &self.keys.doors);
        let of = Some((doors.instance_id(), rows.len()));
        if self.rids_of != of {
            self.rids_of = of;
            self.rids = rows
                .iter_shared()
                .filter_map(|row| {
                    let row = row.try_to::<VarDictionary>().ok()?;
                    let body = row.get("body")?;
                    let body = body.try_to::<Gd<CollisionObject3D>>().ok()?;
                    Some(body.get_rid())
                })
                .collect();
        }
        self.rids.clone()
    }
}

#[godot_api(secondary)]
impl GSSimHideBrain {
    /// The tick of every stand-in of [param bots] (`HsBots`), before the bodies move: gathered, thought for (an
    /// overridden `_hide` or `_seek` is asked instead) and handed to the controllers. Returns [method finish]'s rows.
    #[func(gd_self)]
    pub(crate) fn tick(mut this: Gd<Self>, bots: Obj) -> VarArray {
        crate::calls::hit("GSSimHideBrain.tick");
        let mut bots = bots;
        let Some(mut game) = this.bind().game.clone() else {
            return VarArray::new();
        };
        let (phase, hooked) = {
            let mut brain = this.bind_mut();
            (
                read::<i64>(&game, &brain.on_tick.keys.phase),
                brain.look_round(&mut game),
            )
        };
        let (players, sides) = this.bind().people_of(&mut game);
        let settings = this.bind().on_tick.keys.settings.clone();
        let settings = tuning(&game, &mut bots, &settings);
        let left = crate::hide_seek_port::client_effects::seconds_left(&mut game);
        let (profile, nav) = {
            let k = &this.bind().on_tick.keys;
            (
                settings.and_then(|s| alive::<Object>(&s, &k.profile)),
                alive::<Object>(&bots, &k.nav),
            )
        };
        let Some(profile) = profile else {
            return VarArray::new();
        };
        if !this
            .bind_mut()
            .open(&game, players, sides, profile, nav, phase, left)
        {
            return VarArray::new();
        }
        let legacy = read::<bool>(&bots, &this.bind().on_tick.keys.legacy);
        if !hooked || legacy || phase == 0 {
            this.bind_mut().run();
            return Self::finish(this);
        }
        // The script's hooks call back into this object, so nothing of it is held while they run.
        let (turns, on_hide, on_seek) = {
            let brain = this.bind();
            let turns: Vec<(Obj, Obj, i64)> = brain
                .turns
                .iter()
                .map(|turn| (turn.player.clone(), turn.command.clone(), turn.side))
                .collect();
            let k = &brain.on_tick.keys;
            (turns, k.on_hide.clone(), k.on_seek.clone())
        };
        for (player, command, side) in turns {
            let hook = if side == HIDERS {
                &on_hide
            } else if phase == SEEKING {
                &on_seek
            } else {
                continue;
            };
            bots.call(hook, &[player.to_variant(), command.to_variant()]);
        }
        Self::finish(this)
    }
}

impl GSSimHideBrain {
    /// The space, the layers and the doors the looks go by; whether a hook is overridden.
    fn look_round(&mut self, game: &mut Obj) -> bool {
        let map = alive::<Object>(game, &self.on_tick.keys.map);
        let doors = map.and_then(|map| alive::<Object>(&map, &self.on_tick.keys.doors));
        let rids = self.on_tick.door_bodies(doors.as_ref());
        let k = &self.on_tick.keys;
        let swings: Option<Gd<GSSimDoorState>> =
            doors.as_ref().and_then(|doors| held(doors, &k.swings));
        let reach: Option<Gd<GSSimDoorReach>> =
            doors.as_ref().and_then(|doors| held(doors, &k.reach));
        let (mut solid, mut walls) = (1, 1);
        if let Some(mut layout) = alive::<Object>(game, &k.physics) {
            let mut mask = |layer: &StringName| -> i64 {
                layout
                    .call(&k.layer_mask, &[layer.to_variant()])
                    .try_to_relaxed()
                    .unwrap_or(0)
            };
            walls = mask(&k.world) | mask(&k.prop);
            solid = walls | mask(&k.toy);
        }
        let space = game
            .call(&k.get_world_3d, &[])
            .try_to::<Gd<World3D>>()
            .ok()
            .and_then(|world| world.get_direct_space_state());
        let now = swings.as_ref().map(Gd::instance_id);
        if now != self.on_tick.told {
            self.on_tick.told = now;
            if let Some(mut swings) = swings.clone() {
                let shape = &self.scene.shape;
                swings.bind_mut().set_body(
                    shape.radius,
                    shape.step + 0.1,
                    self.on_tick.crouch,
                    self.on_tick.look,
                );
            }
        }
        self.door_state = swings;
        self.reach = reach;
        self.bind_space(space, solid, walls, rids);
        self.hooked
    }

    /// The players, and everybody's side: the game's own table, or a subclass's answers.
    fn people_of(&self, game: &mut Obj) -> (AnyDictionary, AnyDictionary) {
        let k = &self.on_tick.keys;
        let players = read_dict(game, &k.players);
        if SIDES.own(game) == 0 {
            return (players, read_dict(game, &k.sides));
        }
        let mut sides = VarDictionary::new();
        for id in players.keys_array().iter_shared() {
            let side = game.call(&k.team_of, std::slice::from_ref(&id));
            sides.set(&id, &side);
        }
        (players, sides.upcast_any_dictionary())
    }

    #[allow(clippy::too_many_arguments)]
    fn open(
        &mut self,
        game: &Obj,
        players: AnyDictionary,
        sides: AnyDictionary,
        profile: Obj,
        nav: Option<Obj>,
        phase: i64,
        seconds_left: f64,
    ) -> bool {
        let k = &self.on_tick.keys;
        let asked = read_dict(game, &k.map_doc)
            .get("seeker_pace")
            .and_then(|pace| pace.try_to_relaxed::<f64>().ok())
            .unwrap_or(0.0);
        let pace = if asked > 0.0 {
            asked.clamp(0.1, 1.0)
        } else {
            self.on_tick.pace
        };
        let tick: i64 = read(game, &k.tick_now);
        let rate: i64 = read(game, &k.tick_rate);
        let (swings, reach) = (self.door_state.take(), self.reach.take());
        self.begin(
            players,
            sides,
            profile,
            nav,
            swings,
            reach,
            tick,
            rate,
            phase,
            seconds_left,
            pace,
        )
    }
}
