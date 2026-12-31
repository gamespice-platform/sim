//! A whole tick of the bot drivers and of the stuck clocks, read from the game's own nodes: what the settings, the bowl
//! and the props say now, whom each bot chases, and what became of every horn and every bus that ran out of patience.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{Node3D, RigidBody3D};
use godot::global::is_same;
use godot::prelude::*;

use super::GSSimBusPilot;
use crate::bus_roads::GSSimBusRoads;
use crate::names::{held, names, read, read_array, read_dict, write};

names!(Keys {
    aggression,
    alive,
    arena,
    autopilot = "_autopilot",
    body = "node",
    bot_aim_past,
    bot_horn_range,
    bot_ramp_leg_speed,
    bot_ramp_speed,
    bot_route_clearance,
    bot_route_replan,
    bot_steer_clearance,
    bot_unwedge_after,
    bot_unwedge_seconds,
    bus_ids = "_bus_ids",
    bus_pinned_radius,
    bus_pinned_seconds,
    bus_stuck_break_seconds,
    bus_stuck_hop_seconds,
    bus_stuck_reset_seconds,
    bus_top_speed,
    buses = "_vehicles",
    chassis,
    command,
    config,
    def,
    drive,
    freed = "_on_bus_freed",
    id,
    is_bot,
    live_props,
    nearest_runner = "_nearest_runner",
    player_id,
    players,
    prediction,
    props,
    ride,
    riders = "_rider_vehicle",
    riding,
    route_clearance,
    runners,
    sides,
    sound_horn,
    steer_clearance,
    streets = "routes_through_streets",
    vehicles,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// What the game chooses itself, as `set_own_choices` is told.
#[derive(Default)]
pub(super) struct Own {
    chase: bool,
    quarry: bool,
}

/// The bots at a wheel: the key in `players`, the bot, its bus.
type Seated = (Variant, Gd<Object>, Gd<Object>);

fn seated(
    k: &Keys,
    players: &AnyDictionary,
    riders: &AnyDictionary,
    buses: &AnyDictionary,
) -> Vec<Seated> {
    players
        .iter_shared()
        .filter_map(|(id, player)| {
            let player = player.try_to::<Gd<Object>>().ok()?;
            if !read::<bool>(&player, &k.riding) || !read::<bool>(&player, &k.is_bot) {
                return None;
            }
            let bus = buses.get(&riders.get(&player.get(&k.player_id))?)?;
            let bus = bus.try_to::<Gd<Object>>().ok()?;
            read::<bool>(&bus, &k.alive).then_some((id, player, bus))
        })
        .collect()
}

#[godot_api(secondary)]
impl GSSimBusPilot {
    /// Whether the game overrides whom the bots chase (`runners`), and one bot's own pick (`_nearest_runner`).
    #[func]
    pub(super) fn set_own_choices(&mut self, chase: bool, quarry: bool) {
        crate::calls::hit("GSSimBusPilot.set_own_choices");
        self.own = Own { chase, quarry };
    }

    /// The numbers a bot drives by: the game's settings, and `skill` taken relative to `medium`.
    #[func]
    fn turn_knobs(&mut self, config: Gd<Object>, skill: Gd<Object>, medium: Gd<Object>) {
        crate::calls::hit("GSSimBusPilot.turn_knobs");
        let row = KEYS.with(|k| {
            let set = |name: &StringName| read::<f64>(&config, name);
            let over = |name: &StringName| read::<f64>(&skill, name) - read::<f64>(&medium, name);
            [
                set(&k.bus_top_speed),
                set(&k.bot_aim_past),
                set(&k.bot_horn_range),
                set(&k.bot_steer_clearance),
                set(&k.bot_ramp_speed),
                set(&k.bot_ramp_leg_speed),
                set(&k.bot_unwedge_after),
                set(&k.bot_unwedge_seconds),
                set(&k.bot_route_replan),
                over(&k.aggression),
                over(&k.prediction),
            ]
        });
        self.set_knobs(PackedFloat64Array::from(row));
    }

    /// One tick of every ridden bus of `game`: hands over what changed, drives them, and sounds the horns the bots press. A
    /// game with an `_autopilot` of its own is asked for each bot's command instead.
    #[func(gd_self)]
    pub(crate) fn drive_game(
        mut this: Gd<Self>,
        mut game: Gd<Object>,
        roads: Option<Gd<GSSimBusRoads>>,
        skill: Gd<Object>,
        medium: Gd<Object>,
        delta: f64,
    ) {
        crate::calls::hit("GSSimBusPilot.drive_game");
        KEYS.with(|k| {
            let (Some(config), Some(mut arena)) = (
                held::<Object>(&game, &k.config),
                held::<Object>(&game, &k.arena),
            ) else {
                return;
            };
            let (Some(vehicles), Some(ride)) = (
                held::<Object>(&game, &k.vehicles),
                held::<Object>(&game, &k.ride),
            ) else {
                return;
            };
            write(
                &mut arena,
                &k.steer_clearance,
                read::<f64>(&config, &k.bot_steer_clearance),
            );
            let clearance = read::<f64>(&config, &k.bot_route_clearance);
            static ROUTE: crate::stock::Stock =
                crate::stock::Stock::new("bfh_arena.gd", &["street_route"]);
            if ROUTE.extends(&arena) && ROUTE.own(&arena) == 0 {
                let old = arena.get("_route_clearance").to::<f64>();
                if (old - clearance).abs() >= (old.abs() * 0.00001).max(0.00001) {
                    arena.set("_route_clearance", &clearance.to_variant());
                    arena.set("_route", &Variant::nil());
                }
            } else {
                write(&mut arena, &k.route_clearance, clearance);
            }
            this.bind_mut().roads = roads;
            this.bind_mut().hold_blocks(k, &game);
            this.bind_mut().turn_knobs(config, skill, medium);

            let players = read_dict(&game, &k.players);
            let sides = read_dict(&game, &k.sides);
            let riders = read_dict(&ride, &k.riders);
            let buses = read_dict(&vehicles, &k.buses);
            let (own_drive, own_chase, own_quarry) = {
                let me = this.bind();
                (me.own_bots, me.own.chase, me.own.quarry)
            };
            let bots = if own_drive || own_quarry {
                seated(k, &players, &riders, &buses)
            } else {
                Vec::new()
            };
            let chased = if own_quarry && !own_drive {
                let mut picked = VarDictionary::new();
                for (id, _, bus) in &bots {
                    let at = held::<RigidBody3D>(bus, &k.body)
                        .map_or(Vector3::ZERO, |body| body.get_global_position());
                    picked.set(id, &game.call(&k.nearest_runner, &[at.to_variant()]));
                }
                picked.to_variant()
            } else if own_chase {
                game.call(&k.runners, &[])
            } else {
                Variant::nil()
            };
            static ARENA: crate::stock::Stock =
                crate::stock::Stock::new("bfh_arena.gd", &["routes_through_streets"]);
            let streets = if ARENA.own(&arena) != 0 || !ARENA.extends(&arena) {
                arena.call(&k.streets, &[]).booleanize()
            } else {
                !arena.get("district").stringify().is_empty()
            };
            let horns = this.bind_mut().drive(
                Some(arena),
                players.clone(),
                riders,
                buses,
                sides,
                chased,
                streets,
                delta,
            );
            for id in horns.iter_shared() {
                if let Some(player) = players.get(&id) {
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
                    if let Ok(player) = player.try_to::<Gd<Object>>() {
                        super::world::horn(&mut game, &player);
                        continue;
                    }
                    game.call(&k.sound_horn, &[player]);
                }
            }
            if own_drive {
                for (_, player, mut bus) in bots {
                    let command = game.call(
                        &k.autopilot,
                        &[player.to_variant(), bus.to_variant(), delta.to_variant()],
                    );
                    write(&mut bus, &k.command, command.clone());
                    if let Some(mut chassis) = held::<Object>(&bus, &k.chassis) {
                        crate::vehicle::wheeled::drive(&mut chassis, command, delta);
                    }
                }
            }
        });
    }

    /// One tick of every bus's stuck clock and roof clock, by the settings as they stand: `game._on_bus_freed(bus, event)`
    /// for each that ran out, with the events of [method clocks].
    #[func(gd_self)]
    pub(crate) fn run_clocks(mut this: Gd<Self>, mut game: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimBusPilot.run_clocks");
        KEYS.with(|k| {
            let (Some(config), Some(vehicles)) = (
                held::<Object>(&game, &k.config),
                held::<Object>(&game, &k.vehicles),
            ) else {
                return;
            };
            let set = |name: &StringName| read::<f64>(&config, name);
            this.bind_mut().set_patience(
                set(&k.bus_pinned_radius),
                set(&k.bus_pinned_seconds),
                set(&k.bus_stuck_break_seconds),
                set(&k.bus_stuck_hop_seconds),
                set(&k.bus_stuck_reset_seconds),
            );
            let buses = read_dict(&vehicles, &k.buses);
            let due = this
                .bind_mut()
                .clocks(buses.clone(), read_array(&game, &k.bus_ids), delta);
            for event in due.as_slice().chunks_exact(2) {
                if let Some(bus) = buses.get(&event[0].to_variant()) {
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
                    if let Ok(bus) = bus.try_to::<Gd<Object>>()
                        && super::hazards::freed(&mut game, bus, event[1])
                    {
                        continue;
                    }
                    game.call(&k.freed, &[bus, event[1].to_variant()]);
                }
            }
        });
    }
}

impl GSSimBusPilot {
    /// The blocks go to the lookout again when the live list is another one.
    fn hold_blocks(&mut self, k: &Keys, game: &Gd<Object>) {
        let (Some(lookout), Some(mut props)) = (&mut self.lookout, held::<Object>(game, &k.props))
        else {
            return;
        };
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
        let live = super::hazards::live(&mut props);
        #[cfg(not(all(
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
        )))]
        let live = props.call(&k.live_props, &[]);
        if is_same(&live, &self.live) {
            return;
        }
        let block = StringName::from("block");
        let blocks: VarArray = live
            .try_to::<AnyArray>()
            .map(|live| {
                live.iter_shared()
                    .filter_map(|prop| prop.try_to::<Gd<Object>>().ok())
                    .filter(|prop| {
                        held::<Object>(prop, &k.def)
                            .is_some_and(|def| read::<StringName>(&def, &k.id) == block)
                    })
                    .filter_map(|prop| held::<Node3D>(&prop, &k.body))
                    .map(|body| body.to_variant())
                    .collect()
            })
            .unwrap_or_default();
        lookout.bind_mut().set_blocks(blocks.upcast_any_array());
        self.live = live;
    }
}
