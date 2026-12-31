//! `GSSimLookAtMeTick`: Look At Me's whole server tick, the doors a player walks through, the witches' watch, and the
//! house as a frame draws it. The game keeps its lists and settings and is read here; its own scripts are called only
//! for what happens to somebody, and where a game overrides a step.

use godot::builtin::{AnyArray, VarArray, VarDictionary};
use godot::classes::{CollisionObject3D, Node3D, PhysicsDirectSpaceState3D};
use godot::prelude::*;

use super::housed::GSSimLookAtMeHoused;
use super::play::{GSSimLookAtMePlay, PASSES, PLAYER};
use crate::any_dict::{no_array, read as plain};
use crate::game_frame::obj;
use crate::names::{held, names, read, read_dict, write};
use crate::witches::{GSSimWitchDraw, GSSimWitches};

type Obj = Gd<Object>;

/// `LmConfig` in `GSSimWitches.watch`'s order.
const CONFIG: [&str; 25] = [
    "witch_speed_scale",
    "witch_head_sweep",
    "witch_door_seconds",
    "witch_sight_scale",
    "flashlight_sight",
    "witch_cone_scale",
    "exposure_rate",
    "opening_ease",
    "opening_levels",
    "flashlight_exposure",
    "crouch_exposure",
    "still_exposure",
    "witch_listen_hearing",
    "witch_light_range",
    "witch_hear_walls",
    "witch_reaction_seconds",
    "witch_alert_seconds",
    "witch_listens",
    "witch_listen_seconds",
    "witch_listen_confirm",
    "witch_listen_cooldown",
    "witch_turn_delay",
    "witch_chase_seconds",
    "witch_turn_rate",
    "witch_chase_speed",
];
/// Its part of the noise and the meter, in `GSSimWitches.watch_all`'s order.
const RULES: [&str; 7] = [
    "witch_hear_range",
    "run_speed",
    "witch_noise_boost",
    "witch_hear_voice",
    "decay_delay",
    "decay_rate",
    "caught_seconds",
];

names!(Keys {
    tick,
    tick_rate,
    authoritative,
    hold_clock,
    harm_gate,
    config,
    native_walk,
    slam_clear,
    players,
    levels,
    rows = "_rows",
    ready,
    witches = "_witches",
    witch_levels = "_witch_levels",
    witch_slots = "_witch_slots",
    own_doors = "_own_doors",
    own_watch = "_own_watch",
    own_listen = "_own_listen",
    setup_level_witches = "_setup_level_witches",
    watch = "_watch",
    listen = "_listen",
    level_of,
    before_tick,
    simulate,
    put_back = "_put_back",
    fire_events,
    check_warps = "_check_warps",
    check_exit = "_check_exit",
    witch_doors,
    door_rid,
    lift_level,
    set_open_doors,
    player_key,
    listened,
    caught,
    said,
    game,
    player,
    audio,
    camera,
    settings,
    get_bool,
    allow_flashes,
});

fn object(v: &Variant) -> Option<Obj> {
    v.try_to::<Option<Obj>>().ok().flatten()
}

/// A setting as a number, whichever kind the script declares it as.
fn setting(config: &Obj, name: &str) -> f64 {
    let v = config.get(name);
    v.try_to::<f64>()
        .or_else(|_| v.try_to::<i64>().map(|n| n as f64))
        .unwrap_or_else(|_| f64::from(u8::from(v.booleanize())))
}

fn packed(game: &Obj, which: &[&str], k: &Keys) -> PackedFloat64Array {
    held::<Object>(game, &k.config)
        .map(|config| which.iter().map(|name| setting(&config, name)).collect())
        .unwrap_or_default()
}

fn callable(of: &Obj, name: &StringName) -> Callable {
    of.get(name)
        .try_to::<Callable>()
        .unwrap_or_else(|_| Callable::invalid())
}

pub(super) fn space(game: &Obj) -> Option<Gd<PhysicsDirectSpaceState3D>> {
    let node = game.clone().try_cast::<Node3D>().ok()?;
    if !node.is_inside_tree() {
        return None;
    }
    node.get_world_3d()?.get_direct_space_state()
}

/// The shared clock every machine poses the witches by.
fn clock(game: &Obj, k: &Keys) -> f64 {
    read::<i64>(game, &k.tick) as f64 / read::<i64>(game, &k.tick_rate).max(1) as f64
}

/// Has the game register `level`'s witches the first time it is met.
fn know(game: &mut Obj, level: &Obj, k: &Keys) {
    let key = level.instance_id().to_i64();
    if !plain(read_dict(game, &k.witch_levels)).contains_key(key) {
        game.call(
            &k.setup_level_witches,
            &[level.to_variant(), key.to_variant()],
        );
    }
}

/// Who stands in which house, taken off [`GSSimLookAtMeHoused`] so no script is called while it is borrowed.
struct Housed {
    players: Array<Obj>,
    houses: Array<Obj>,
    distinct: Array<Obj>,
    outside: VarArray,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimLookAtMeTick {
    #[init(val = GSSimLookAtMePlay::new_gd())]
    play: Gd<GSSimLookAtMePlay>,
    #[init(val = GSSimLookAtMeHoused::new_gd())]
    housed: Gd<GSSimLookAtMeHoused>,
    #[init(val = GSSimWitchDraw::new_gd())]
    draw: Gd<GSSimWitchDraw>,
    k: Keys,
    ear: super::voice::EarKeys,
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimLookAtMeTick {
    /// One tick of [param game], its `tick` already counted: the lifts, and where it is `authoritative` the doors,
    /// everybody's walk, the witches' watch, and whoever an event, a warp or the way out is due for. Under the cover
    /// (`hold_clock`) bodies only settle.
    #[func]
    pub(super) fn step(&self, mut game: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimLookAtMeTick.step");
        let k = &self.k;
        let seconds = clock(&game, k);
        let levels = read_dict(&game, &k.levels);
        self.play.bind().pose(levels, seconds);
        if !read::<bool>(&game, &k.authoritative) {
            return;
        }
        let hold = callable(&game, &k.hold_clock);
        let still = hold.is_valid()
            && if hold
                .method_name()
                .is_some_and(|method| method == "_covered")
                && let Some(client) = hold.object()
            {
                super::world::covered(&client)
            } else {
                hold.call(&[]).booleanize()
            };
        let everybody: VarArray = read_dict(&game, &k.players)
            .iter_shared()
            .map(|(_, player)| player)
            .collect();
        self.open(&mut game, everybody.upcast_any_array());
        let playing = self.walk(&mut game, delta, still);
        if still {
            return;
        }
        self.watch_everybody(&mut game, &playing, seconds, delta);
        let clear = held::<Object>(&game, &k.config).map_or(0.0, |c| setting(&c, "slam_clear"));
        let due = self.play.bind().due(
            Some(game.clone()),
            playing.upcast_any_array(),
            read_dict(&game, &k.levels),
            clear,
        );
        for player in due.iter_shared() {
            let who = std::slice::from_ref(&player);
            game.call(&k.fire_events, who);
            game.call(&k.check_warps, who);
            game.call(&k.check_exit, who);
        }
    }

    /// The doors [param player] walks through now: what he opened, and what a witch holds open by the clock every
    /// machine shares, so a predicting client agrees with the server.
    #[func]
    pub(super) fn doors(&self, mut game: Gd<Object>, player: Gd<Object>) {
        crate::calls::hit("GSSimLookAtMeTick.doors");
        self.open(&mut game, varray![&player].upcast_any_array());
    }

    /// The stock `hear_voice`: the witches near `key` hear them for a moment.
    #[func]
    fn voice_heard(&self, game: Gd<Object>, key: Variant) {
        crate::calls::hit("GSSimLookAtMeTick.voice_heard");
        super::voice::speaks(&game, &key, &self.ear);
    }

    /// Every witch on [param player]'s level looks for them, and their meter moves; without [param fills] the witches
    /// only listen and turn.
    #[func]
    fn watch(
        &self,
        mut game: Gd<Object>,
        player: Gd<Object>,
        seconds: f64,
        delta: f64,
        fills: bool,
    ) {
        crate::calls::hit("GSSimLookAtMeTick.watch");
        let who = varray![&player].upcast_any_array();
        self.look(&mut game, who, seconds, delta, fills);
    }

    /// How fast witch [param index] of [param level] fills [param player]'s meter, per second; 0 when she cannot see
    /// them.
    #[func]
    fn rate(
        &self,
        mut game: Gd<Object>,
        player: Gd<Object>,
        level: Gd<Object>,
        index: i64,
        seconds: f64,
    ) -> f64 {
        crate::calls::hit("GSSimLookAtMeTick.rate");
        let Some(witches) = held::<GSSimWitches>(&game, &self.k.witches) else {
            return 0.0;
        };
        know(&mut game, &level, &self.k);
        let config = packed(&game, &CONFIG, &self.k);
        let rates = GSSimWitches::rates_at(witches, player, level, config, seconds, space(&game));
        usize::try_from(index)
            .ok()
            .and_then(|i| rates.get(i))
            .unwrap_or(0.0)
    }

    /// How far off a witch hears [param player] right now, in metres.
    #[func]
    fn noise(&self, game: Gd<Object>, player: Gd<Object>) -> f64 {
        crate::calls::hit("GSSimLookAtMeTick.noise");
        let k = &self.k;
        held::<GSSimWitches>(&game, &k.witches).map_or(0.0, |witches| {
            witches
                .bind()
                .noise_of(player, packed(&game, &CONFIG, k), packed(&game, &RULES, k))
        })
    }

    /// Witch [param index]'s pose for [param player], as `GSSimWitchDraw.pose` answers it.
    #[func]
    fn pose(
        &self,
        mut game: Gd<Object>,
        player: Gd<Object>,
        level: Gd<Object>,
        index: i64,
        seconds: f64,
    ) -> VarDictionary {
        crate::calls::hit("GSSimLookAtMeTick.pose");
        let k = &self.k;
        let Some(witches) = held::<GSSimWitches>(&game, &k.witches) else {
            return VarDictionary::new();
        };
        know(&mut game, &level, k);
        let slots = self.slots(&game, &level);
        let config = packed(&game, &CONFIG, k);
        self.draw
            .bind()
            .pose(witches, config, player, level, slots, index, seconds)
    }

    /// The house for one frame of [param client]: the doors its predicting player walks through, where its ears are,
    /// and `GSSimWitchDraw.world`.
    #[func]
    pub(super) fn frame(&self, client: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimLookAtMeTick.frame");
        let k = &self.k;
        let (Some(mut game), Some(player)) = (
            held::<Object>(&client, &k.game),
            held::<Object>(&client, &k.player),
        ) else {
            return;
        };
        let witches = held::<GSSimWitches>(&game, &k.witches);
        let level = super::world::level(&game, &player);
        let mut slots = no_array();
        if let Some(level) = &level {
            // The predicting controller passes the doors a witch has open, as the server's does.
            self.open(&mut game, varray![&player].upcast_any_array());
            if witches.is_some() {
                know(&mut game, level, k);
                slots = self.slots(&game, level);
            }
        }
        if let (Some(audio), Some(camera)) = (
            held::<Object>(&client, &k.audio),
            held::<Node3D>(&client, &k.camera),
        ) {
            crate::audio_ear::listen(&audio, camera.get_global_position());
        }
        let flashes = held::<Object>(&client, &k.settings)
            .and_then(|own| held::<Object>(&own, &k.settings))
            .is_none_or(|mut kept| {
                kept.call(
                    &k.get_bool,
                    &[k.allow_flashes.to_variant(), true.to_variant()],
                )
                .booleanize()
            });
        let (config, space) = (packed(&game, &CONFIG, k), space(&game));
        self.draw.bind().world(
            client, game, player, level, witches, config, space, slots, flashes, delta,
        );
    }
}

impl GSSimLookAtMeTick {
    fn slots(&self, game: &Obj, level: &Obj) -> AnyArray {
        plain(read_dict(game, &self.k.witch_slots))
            .get(level.instance_id().to_i64())
            .and_then(|v| v.try_to::<AnyArray>().ok())
            .unwrap_or_else(no_array)
    }

    fn gather(&self, game: &Obj, who: AnyArray, harms: bool) -> Housed {
        let k = &self.k;
        let gate = if harms {
            callable(game, &k.harm_gate)
        } else {
            Callable::invalid()
        };
        let mut housed = self.housed.clone();
        let mut housed = housed.bind_mut();
        housed.gather(game.clone(), who, read_dict(game, &k.levels), harms, gate);
        Housed {
            players: housed.players.clone(),
            houses: housed.houses.clone(),
            distinct: housed.distinct.clone(),
            outside: housed.outside.clone(),
        }
    }

    /// The doors each of `who` walks through now, one native call for everybody.
    fn open(&self, game: &mut Obj, who: AnyArray) {
        let k = &self.k;
        let here = self.gather(game, who, false);
        for mut player in here.outside.iter_shared().filter_map(|v| object(&v)) {
            write(&mut player, &k.lift_level, Variant::nil());
            if PLAYER.own(&player) & PASSES != 0 {
                player.call(&k.set_open_doors, &[Array::<Rid>::new().to_variant()]);
                continue;
            }
            let (Some(mut body), Ok(own)) = (
                obj(&player, "controller").and_then(|controller| obj(&controller, "body")),
                player.try_cast::<CollisionObject3D>(),
            ) else {
                continue;
            };
            body.set("exclude", &array![own.get_rid()].to_variant());
        }
        if here.players.is_empty() {
            return;
        }
        let Some(witches) = held::<GSSimWitches>(game, &k.witches) else {
            return;
        };
        let seconds = clock(game, k);
        let mut open = VarDictionary::new();
        for mut level in here.distinct.iter_shared() {
            know(game, &level, k);
            let id = level.instance_id().to_i64();
            let own = plain(read_dict(game, &k.own_doors));
            if own.get(id).is_some_and(|v| v.booleanize()) {
                let rids = self.asked_doors(game, &mut level, seconds);
                open.set(id, &rids);
            }
        }
        let config = packed(game, &CONFIG, k);
        witches
            .bind()
            .open_doors(here.players, here.houses, config, seconds, open);
    }

    /// What `level`'s own `witch_doors`, which its script overrides, holds open now.
    fn asked_doors(&self, game: &Obj, level: &mut Obj, seconds: f64) -> Array<Rid> {
        let k = &self.k;
        let Some(config) = held::<Object>(game, &k.config) else {
            return Array::new();
        };
        let ids = level.call(
            &k.witch_doors,
            &[
                seconds.to_variant(),
                config.get("witch_speed_scale"),
                config.get("witch_head_sweep"),
                config.get("witch_door_seconds"),
            ],
        );
        let ids = ids.try_to::<AnyArray>().unwrap_or_else(|_| no_array());
        ids.iter_shared()
            .filter_map(|id| level.call(&k.door_rid, &[id]).try_to::<Rid>().ok())
            .collect()
    }

    /// Everybody's movement tick: who moves, whoever rides a lift, and the walk as one native loop. Answers who is in
    /// play, which is not a caught player waiting to be put back.
    fn walk(&self, game: &mut Obj, delta: f64, still: bool) -> VarArray {
        let k = &self.k;
        let players = read_dict(game, &k.players);
        let tick: i64 = read(game, &k.tick);
        let wanted = delta > 0.
            && held::<Object>(game, &k.config).is_some_and(|c| read::<bool>(&c, &k.native_walk));
        #[cfg(all(
            feature = "motor",
            feature = "players",
            feature = "events",
            feature = "hull_view",
            feature = "killview",
            feature = "weapon",
            feature = "present"
        ))]
        let rows = if wanted {
            held::<Object>(game, &k.rows)
                .and_then(|mut wrapper| super::world::rows(&mut wrapper, &players, delta))
        } else {
            None
        };
        #[cfg(all(
            feature = "motor",
            feature = "players",
            feature = "events",
            feature = "hull_view",
            feature = "killview",
            feature = "weapon",
            feature = "present"
        ))]
        let native = rows.is_some();
        #[cfg(not(all(
            feature = "motor",
            feature = "players",
            feature = "events",
            feature = "hull_view",
            feature = "killview",
            feature = "weapon",
            feature = "present"
        )))]
        let native = false;
        let mut play = self.play.clone();
        let (playing, back, asked, at, mut on) = {
            let mut play = play.bind_mut();
            let rate = read(game, &k.tick_rate);
            play.begin(players, still, native, delta, tick, rate);
            (
                play.playing.clone(),
                play.back.clone(),
                play.asked.clone(),
                play.asked_at.clone(),
                play.on.clone(),
            )
        };
        for player in back.iter_shared() {
            game.call(&k.put_back, &[player]);
        }
        if !native {
            for mut player in playing.iter_shared().filter_map(|v| object(&v)) {
                super::world::single(player, tick, delta);
            }
            return playing;
        }
        // This machine's own keys, and a script that overrides the step before the walk.
        for (at, player) in at.as_slice().iter().zip(asked.iter_shared()) {
            let Some(mut player) = object(&player) else {
                continue;
            };
            let moves = super::world::before(player, tick, delta);
            if let Some(slot) = on.as_mut_slice().get_mut(*at as usize) {
                *slot = u8::from(moves);
            }
        }
        #[cfg(all(
            feature = "motor",
            feature = "players",
            feature = "events",
            feature = "hull_view",
            feature = "killview",
            feature = "weapon",
            feature = "present"
        ))]
        if let Some(rows) = rows {
            rows.run(tick, delta, on);
        }
        playing
    }

    /// The tick's watch: in one call, or by the game's own `_watch` each where a script overrides it.
    fn watch_everybody(&self, game: &mut Obj, playing: &VarArray, seconds: f64, delta: f64) {
        let k = &self.k;
        let own = read::<bool>(game, &k.own_watch) && held::<Object>(game, &k.witches).is_some();
        if !own {
            let who = playing.clone().upcast_any_array();
            self.look(game, who, seconds, delta, true);
            return;
        }
        for player in playing.iter_shared() {
            if object(&game.call(&k.level_of, std::slice::from_ref(&player))).is_some() {
                game.call(
                    &k.watch,
                    &[player, seconds.to_variant(), delta.to_variant()],
                );
            }
        }
    }

    /// Every witch on each of `who`'s levels looks for them, and their meters move. Behind its client's cover a player
    /// sees nothing, so `harm_gate` keeps a witch's look from filling its meter.
    fn look(&self, game: &mut Obj, who: AnyArray, seconds: f64, delta: f64, fills: bool) {
        let k = &self.k;
        let Some(witches) = held::<GSSimWitches>(game, &k.witches) else {
            return;
        };
        let here = self.gather(game, who, fills);
        for level in here.distinct.iter_shared() {
            know(game, &level, k);
        }
        if here.players.is_empty() {
            return;
        }
        let key = |at: i32| -> Option<Variant> {
            let player = here.players.get(usize::try_from(at).ok()?)?;
            Some(read::<Variant>(&player, &k.player_key))
        };
        if fills && read::<bool>(game, &k.own_listen) {
            for (player, level) in here.players.iter_shared().zip(here.houses.iter_shared()) {
                game.call(
                    &k.listen,
                    &[
                        player.to_variant(),
                        level.to_variant(),
                        seconds.to_variant(),
                        delta.to_variant(),
                    ],
                );
            }
            let filled = GSSimWitches::fill_all(
                witches,
                here.players.clone(),
                here.houses.clone(),
                packed(game, &CONFIG, k),
                packed(game, &RULES, k),
                seconds,
                delta,
                space(game),
            );
            for key in filled.as_slice().iter().filter_map(|at| key(*at)) {
                self.catch(game, &key);
            }
            return;
        }
        let told = GSSimWitches::watch_all(
            witches,
            here.players.clone(),
            here.houses.clone(),
            packed(game, &CONFIG, k),
            packed(game, &RULES, k),
            seconds,
            delta,
            space(game),
            fills,
        );
        for pair in told.as_slice().as_chunks::<2>().0 {
            let Some(key) = key(pair[0]) else { continue };
            if pair[1] >= 0 {
                game.emit_signal(&k.listened, &[key, i64::from(pair[1]).to_variant()]);
            } else {
                self.catch(game, &key);
            }
        }
    }

    fn catch(&self, game: &mut Obj, key: &Variant) {
        game.emit_signal(&self.k.caught, std::slice::from_ref(key));
        game.emit_signal(&self.k.said, &[key.clone(), "SHE SEES YOU".to_variant()]);
    }
}
