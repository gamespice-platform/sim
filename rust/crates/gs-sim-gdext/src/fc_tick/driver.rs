//! `GSSimFcDriver`: Fatal Contact's server tick in its order. The players and what they fire, then the shots against
//! the world as it is after everyone moved, then the rest of the world. Every system and rule a game may replace is
//! still asked by its own name.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;

use super::bot_commands::count_at;
use super::client_bits::GSSimFcClientBits;
use super::game::GSSimFcTickGame;
use super::probe::Probe;
use super::vehicles::GSSimFcTickVehicles;
use super::{
    driver_parts, falls_air, float, gun_turn, int, object, path, vehicles_after, world_pass,
};
use crate::stock::Stock;

static GAME_TICK: Stock = Stock::new("fc_game.gd", &["tick"]);

/// The server and the solo client enter the same driver, including a game's explicit tick override.
pub(crate) fn advance(mut game: Gd<Object>, commands: Variant) {
    if GAME_TICK.own(&game) != 0 || !GAME_TICK.extends(&game) {
        game.call("tick", &[commands]);
        return;
    }
    let Some(driver) = object(&game, "_driver").and_then(|d| d.try_cast::<GSSimFcDriver>().ok())
    else {
        godot_error!("Fatal Contact has no game driver");
        return;
    };
    driver.bind().advance_game(game, commands);
}

/// A game can still replace the toys' response to a shot.
static GAME: Stock = Stock::new("fc_game.gd", &["_shoot_toys"]);

/// Fatal Contact's server tick.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcDriver {
    warmup: std::cell::Cell<i64>,
    noclip: std::cell::Cell<i64>,
}

/// One tick's own things.
struct Turn {
    game: Gd<Object>,
    commands: Variant,
    shots: Variant,
    delta: f64,
    authority: bool,
    probe: Probe,
}

#[godot_api]
impl GSSimFcDriver {
    /// gs-match's warm-up state and gs-player-controller's noclip mode.
    #[func]
    fn set_states(&self, warmup: i64, noclip: i64) {
        crate::calls::hit("GSSimFcDriver.set_states");
        self.warmup.set(warmup);
        self.noclip.set(noclip);
    }

    /// A fresh typed shot list for this turn. The previous list can still be held by a listener.
    #[func]
    fn advance_game(&self, game: Gd<Object>, commands: Variant) {
        let shots = game
            .get("_pc_shots")
            .call("slice", &[0_i64.to_variant(), 0_i64.to_variant()]);
        self.tick(game, commands, shots);
    }

    /// Advances the whole game one tick. `commands` is `{player id: [GSFpsCommand, GSWeaponCommand]}`; the tick's shots
    /// are added to `shots`.
    #[func]
    fn tick(&self, game: Gd<Object>, commands: Variant, shots: Variant) {
        crate::calls::hit("GSSimFcDriver.tick");
        if self.run(game, commands, shots).is_none() {
            godot_error!("GSSimFcDriver: the game lacks a part of its tick");
        }
    }

    /// Every player's motor takes the map's mirror, or lets it go (a predicting client's tick asks too).
    #[func]
    fn bind_mirror(&self, game: Gd<Object>, players: Variant) {
        crate::calls::hit("GSSimFcDriver.bind_mirror");
        driver_parts::bind_mirror(&game, &players);
    }
}

impl GSSimFcDriver {
    fn run(&self, mut game: Gd<Object>, commands: Variant, shots: Variant) -> Option<()> {
        let tick = int(&game.get("_tick")) + 1;
        game.set("_tick", &tick.to_variant());
        let walks = GSSimFcTickGame {};
        walks.sync_round_freeze(game.clone());
        let mut turn = Turn {
            delta: 1.0 / float(&game.get("tick_rate")),
            authority: game.get("is_authority").booleanize(),
            probe: Probe::new(object(&game, "FcFrameProbe")?),
            game,
            commands,
            shots,
        };
        let vehicles = object(&turn.game, "vehicles");
        let drives = GSSimFcTickVehicles {};
        if let Some(vehicles) = &vehicles
            && object(vehicles, "_rides").is_some()
        {
            drives.before_players(
                vehicles.clone(),
                turn.commands.clone(),
                vehicles.get("_chores"),
                vehicles.get("_command_script"),
                vehicles
                    .get("_launcher")
                    .try_to()
                    .unwrap_or_else(|_| Callable::invalid()),
            );
        }
        let started = Probe::now();
        // A part missing in the players' loop costs that loop; the match goes on.
        if turn.players(&walks).is_none() {
            godot_error!("GSSimFcDriver: the players' loop lacks a part");
        }
        turn.probe.add("tick_players", started);

        // The toys after everybody moved: a walk into a ball sends it on. Then every shot that passes one pushes it,
        // before the combat resolves the shot, which a toy never stops.
        if turn.authority {
            world_pass::advance_toys(turn.game.clone(), turn.delta);
            if GAME.own(&turn.game) == 0 {
                world_pass::shoot_toys(turn.game.clone(), turn.shots.clone());
            } else {
                turn.game
                    .call("_shoot_toys", std::slice::from_ref(&turn.shots));
            }
            walks.respawn_in_warmup(turn.game.clone(), self.warmup.get());
        }
        if let Some(vehicles) = &vehicles {
            vehicles_after::run(&drives, vehicles, turn.delta, &turn.shots);
        }
        turn.fire();
        let Turn {
            game,
            delta,
            mut probe,
            ..
        } = turn;
        world_pass::run(&walks, game, delta, &mut probe, self.noclip.get());
        Some(())
    }
}

impl Turn {
    /// Everything the players do: their part before their motor, the motors, what follows, the native tick.
    fn players(&mut self, walks: &GSSimFcTickGame) -> Option<()> {
        let mut lap = self.probe.lap_start();
        let mut grid = object(&self.game, "_hull_grid")?;
        walks.ensure_roster(self.game.clone(), grid.clone());
        falls_air::note_falls(&mut self.game);
        // Native motors collide against the map's mirror on the server and the predicting client alike.
        driver_parts::bind_mirror(&self.game, &self.game.get("_roster"));
        gun_turn::begin(&self.game, self.authority)?;
        let world = driver_parts::hull_world(&mut self.game);
        lap = self.probe.lap("tp_hullw", lap);
        grid.set("_native", &world.to_variant());
        grid.set("live", &world.is_some().to_variant());
        lap = self.probe.lap("tp_grid", lap);
        if self.authority {
            self.hook_drops();
        }
        if let Some(world) = &world
            && driver_parts::start_motors(&mut self.game, self.delta)
        {
            lap = self.probe.lap("tp_start", lap);
            driver_parts::open_chutes(&self.game, &self.commands);
            if self.batched(world).is_none() {
                godot_error!("GSSimFcDriver: the batched players lack a part");
            }
            driver_parts::step_native(&self.game, world, self.delta);
            let mut phases = object(&self.game, "FcNativePhases")?;
            let motor = int(&phases.get("MOTOR"));
            count_at(&mut phases, "native_calls", motor, 1);
        }
        lap = self.probe.lap("tp_loop", lap);
        grid.set("live", &false.to_variant());
        if let Some(mut world) =
            world.and_then(|w| w.try_cast::<crate::hulls::GSSimHullWorld>().ok())
        {
            world.bind_mut().end();
        }
        self.finish_guns()?;
        self.probe.lap("tp_end", lap);
        Some(())
    }

    /// The trace is built later than the drop layer: once it is there, the drops hear its rays.
    fn hook_drops(&self) {
        let game = &self.game;
        let Some(mut drops) = object(game, "weapon_drops") else {
            return;
        };
        let Some(mut trace) = path(game, &["combat", "trace"]) else {
            return;
        };
        let hears = trace
            .get("ray_observer")
            .try_to::<Callable>()
            .is_ok_and(|observer| observer.is_valid());
        if hears {
            return;
        }
        #[cfg(feature = "spawn")]
        {
            static TRACE: crate::stock::Stock = crate::stock::Stock::new("gs_trace.gd", &[]);

            static GLASS: crate::stock::Stock = crate::stock::Stock::new("fc_glass_trace.gd", &[]);
            if TRACE.extends(&trace) {
                drops.set("can_see", &trace.callable("line_of_sight").to_variant());
                if crate::drop_shots::GSSimDropShots::hook(trace.clone(), drops.clone())
                    && GLASS.extends(&trace)
                {
                    trace.set("drops", &drops.to_variant());
                    let drops_observer = trace.get("ray_observer");
                    trace.set("drops_observer", &drops_observer);
                }
                return;
            }
        }
        if let Some(mut wiring) = object(game, "FcWeaponDropWiring") {
            wiring.call("hook_shots", &[game.to_variant()]);
        }
    }

    /// The players' loop with the motors in gs-sim's batch: every player's part before its motor in roster order, then
    /// each motor and the rest of that player's tick. A player whose tick ends elsewhere than its motor left it (a
    /// pit, a death) has the later rows run again.
    fn batched(&mut self, world: &Gd<Object>) -> Option<()> {
        if self.game.get("shot_debug").booleanize() {
            self.game.set("_debug_commands", &self.commands);
        }
        let since = self.probe.lap_start();
        let game = &mut self.game;
        let ids = roster_ids(game);
        let count = ids.call("size", &[]);
        let surfing = object(game, "surf_rides").is_some_and(|rides| {
            super::rides::native(&rides).is_some_and(|native| native.bind().begin_tick(rides))
        });
        game.set("_surf_after", &surfing.to_variant());
        let mut rows = game.get("_batch_rows").try_to::<PackedInt32Array>().ok()?;
        let pairs = game.get("_batch_pairs");
        if (rows.len() as i64) < int(&count) {
            rows.resize(int(&count) as usize);
            game.set("_batch_rows", &rows.to_variant());
            pairs.call("resize", &[count]);
        }
        let native_on = game.get("_native_tick_on");
        game.set("_head_due", &native_on);
        if native_on.booleanize() {
            let mut guns = path(game, &["_rust_tick", "guns"])?;
            let armed = gun_turn::arm(&mut guns).to_variant();
            driver_parts::keep_hands(game, armed, &guns);
        }
        game.set("_head_ids", &ids);
        object(game, "_ctl_batch")?;
        let since = self.probe.lap("tb_setup", since);
        let game = &self.game;
        pair_up(&self.commands, &ids, &game.get("_NO_PAIR"), &pairs)?;
        let knives = object(game, "knives").is_some() && game.get("_knife_charges").booleanize();
        let players = object(game, "_players_call")?
            .try_cast::<super::players_call::GSSimFcPlayersCall>()
            .ok()?;
        players.bind().tick(
            game.clone(),
            self.delta,
            world.to_variant(),
            self.shots.clone(),
            ids.clone(),
            knives,
            surfing,
            game.get("_tick_events"),
            self.probe.fine,
        );
        let since = self.probe.lap("tb_players", since);
        flush_posts(game, self.shots.clone());
        let since = self.probe.lap("tb_flush", since);
        world_pass::close_batch(game, ids, &mut self.probe, since)
    }

    /// The weapon turns gs-sim ran, their outcomes posted and their shots offered to the shot turn.
    fn finish_guns(&mut self) -> Option<()> {
        let game = &self.game;
        gun_turn::flush(game, &self.commands, self.delta)?;
        let mut guns = path(game, &["_rust_tick", "guns"])?;
        #[cfg(all(feature = "present", feature = "players"))]
        {
            let posts = object(game, "_posts")?
                .try_cast::<crate::fatal_contact::posts::GSSimFcPosts>()
                .ok()?;
            let sums = posts.bind().post_all(
                game.clone(),
                guns.get("post_ids").try_to().ok()?,
                game.get("_players").try_to().ok()?,
                guns.get("post_moves").try_to().ok()?,
                guns.get("post_outcomes").try_to().ok()?,
                self.shots.try_to().ok()?,
                outcome_fast(game).booleanize(),
            );
            GSSimFcClientBits {}.count_posts(game.clone(), sums);
        }
        guns.set("post_ids", &PackedInt64Array::new().to_variant());
        #[cfg(all(feature = "present", feature = "players", feature = "unlag"))]
        if let Some(native) = path(&guns, &["shots", "rust"]).and_then(|v| {
            v.try_cast::<crate::fatal_contact::shots::GSSimFcShots>()
                .ok()
        }) {
            native.bind().offer(self.shots.try_to().ok()?);
        }
        Some(())
    }

    /// The tick's shots, against the world as it is after everyone moved.
    fn fire(&mut self) {
        let started = Probe::now();
        if self.authority {
            let lap = self.probe.lap_start();
            falls_air::record(&mut self.game);
            falls_air::step_air(&self.game);
            let lap = self.probe.lap("s_unlag", lap);
            #[cfg(all(feature = "present", feature = "players", feature = "unlag"))]
            if let Some(turn) = object(&self.game, "_shot_turn").and_then(|v| {
                v.try_cast::<crate::fatal_contact::shot_turn::GSSimFcShotTurn>()
                    .ok()
            }) && let Ok(shots) = self.shots.try_to::<AnyArray>()
                && let Ok(commands) = self.commands.try_to::<AnyDictionary>()
            {
                turn.bind().run(self.game.clone(), shots, commands);
            }
            let lap = self.probe.lap("s_resolve", lap);
            if let Some(mut bridge) = object(&self.game, "bullet_bridge") {
                let tick = int(&self.game.get("_tick"));
                #[cfg(feature = "weapon")]
                crate::gs_weapon::bullet_bridge::tick(&mut bridge, tick);
                #[cfg(not(feature = "weapon"))]
                bridge.call("tick", &[(tick as f64).to_variant()]);
                self.probe.lap("s_bullets", lap);
            }
        }
        self.probe.add("tick_shots", started);
    }
}

/// `FcGame.player_ids`: sorted once per change of the roster.
pub(super) fn roster_ids(game: &mut Gd<Object>) -> Variant {
    super::who::ids(game)
}

/// Each player's commands beside its id, `none` for a player who sent none.
fn pair_up(commands: &Variant, ids: &Variant, none: &Variant, pairs: &Variant) -> Option<()> {
    let commands = commands.try_to::<AnyDictionary>().ok()?;
    let ids = ids.try_to::<AnyArray>().ok()?;
    for (row, id) in ids.iter_shared().enumerate() {
        let pair = commands.get(&id).unwrap_or_else(|| none.clone());
        pairs.call("set", &[(row as i64).to_variant(), pair]);
    }
    Some(())
}

fn outcome_fast(game: &Gd<Object>) -> Variant {
    object(game, "FcPlayer").map_or(Variant::nil(), |player| player.get("post_outcome_fast"))
}

/// The idle players' posts, stepped and counted at once.
pub(crate) fn flush_posts(game: &Gd<Object>, shots: Variant) {
    let parts = || {
        Some((
            object(game, "_posts")?,
            object(game, "FcHullGrid")?,
            object(game, "FcFrameProbe")?,
            object(game, "FcWeaponCensus")?,
        ))
    };
    let Some((posts, grid, probe, census)) = parts() else {
        godot_error!("GSSimFcDriver: the idle players' posts are missing");
        return;
    };
    GSSimFcTickGame {}.flush_posts(
        game.clone(),
        posts,
        game.get("_post_native"),
        shots,
        outcome_fast(game),
        grid,
        probe,
        census,
    );
}
