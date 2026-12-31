//! Fatal Contact's bot tick (fc_bot_threads.gd, fc_bot_coast.gd, fc_bot_state.gd, fc_bot_think_all.gd): the begin
//! pass, the brains and the finish. A game's own brain can override the stock think step.

use godot::builtin::AnyArray;
use godot::prelude::*;

use super::bot_commands::count;
use super::bot_probe::{Probe, usec};
use super::bot_refresh::Begun;
use super::{as_object, bot_world, int, object};
use crate::bot_seats::GSSimBotSeats;
use crate::bot_table::GSSimBotTable;
use crate::roster_bots::GSSimRosterBots;
use crate::roster_setup::GSSimRosterSetup;

const CHANNEL: &str = "fc.bots";

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcBotTick {
    scripts: VarDictionary,
    pub(super) clocks: Probe,
    /// The world of the last tick begun.
    pub(super) begun: Begun,
}

/// The parts of FcBotThreads.phase_us (its SB_ values).
const BEGIN: i64 = 1;
const MERGE: i64 = 2;
const FINISH: i64 = 3;

pub(super) fn size(of: &Variant) -> i64 {
    if let Ok(items) = of.try_to::<godot::builtin::AnyArray>() {
        return items.len() as i64;
    }
    if let Ok(items) = of.try_to::<godot::builtin::AnyDictionary>() {
        return items.len() as i64;
    }
    if let Ok(items) = of.try_to::<PackedInt32Array>() {
        return items.len() as i64;
    }
    if let Ok(items) = of.try_to::<PackedInt64Array>() {
        return items.len() as i64;
    }
    int(&of.call("size", &[]))
}

pub(super) fn at(of: &Variant, i: i64) -> Variant {
    if let Ok(items) = of.try_to::<godot::builtin::AnyArray>() {
        return items.get(i as usize).unwrap_or_default();
    }
    of.call("get", &[i.to_variant()])
}

/// The whole numbers of an array, typed or not.
pub(super) fn longs(of: &Variant) -> PackedInt64Array {
    if let Ok(typed) = of.try_to::<Array<i64>>() {
        return typed.iter_shared().collect();
    }
    (0..size(of)).map(|i| int(&at(of, i))).collect()
}

/// A new array of `like`'s type that holds `one`: a script's typed parameter refuses an untyped array.
fn one_of(like: &Variant, one: &Gd<Object>) -> Variant {
    let made = like.call("slice", &[0.to_variant(), 0.to_variant()]);
    made.call("append", &[one.to_variant()]);
    made
}

#[godot_api]
impl GSSimFcBotTick {
    /// The scripts and constants the tick asks: `bots`, `mind`, `threads`, `coast`, `state`, `roster_setup`,
    /// `think_all`, `think_lib`, `brain`, `probe`, `walk_told`, `log`, `commands`, `cost`,
    /// `phases`, `world`, `settings`, `contacts`, `player`, `objective`, `points`, `contact`, `contact_table`,
    /// `weapon_def`, `move_command`, `fire_command` (scripts), `attack`, `teleport_jump`, `sprint`, `gun_beat`,
    /// `cook_sec`, `give_up_sec`, `phase_bots`, `us_think`, `chest`, `stagger_above`, `personas_off`, `coast_moves` and
    /// `coast_fires`.
    #[func]
    fn setup(&mut self, scripts: VarDictionary) {
        self.scripts = scripts;
    }

    /// FcBots.stand: `mind`'s own command pair, zeroed.
    #[func]
    fn stand_one(&self, mind: Gd<Object>) -> Variant {
        crate::calls::hit("GSSimFcBotTick.stand_one");
        let minds = varray![&mind].to_variant();
        let out = varray![&Variant::nil()].to_variant();
        self.stand(&minds, 0, &out);
        at(&out, 0)
    }

    /// FcBots.think: one bot's command pair; it stands when the game, the bot or the tick's world is missing.
    #[func]
    fn think_one(
        &self,
        game: Option<Gd<Object>>,
        bot: Option<Gd<Object>>,
        mind: Gd<Object>,
        tick: i64,
        tick_rate: f64,
    ) -> Variant {
        crate::calls::hit("GSSimFcBotTick.think_one");
        let (Some(mut game), Some(bot)) = (game, bot) else {
            return self.stand_one(mind);
        };
        let players = one_of(&super::who::players(&mut game), &bot);
        let out = varray![&Variant::nil()].to_variant();
        self.open_probe();
        if let Some(mut world) = self.tick_world(&game, tick)
            && let Some(state) = self.state_of(&mut world)
        {
            let minds = one_of(&state.get("_minds"), &mind);
            self.think_in(&game, &mut world, &players, &minds, (tick, tick_rate), &out);
        }
        self.close_probe();
        let made = at(&out, 0);
        if made.is_nil() {
            self.stand_one(mind)
        } else {
            made
        }
    }

    /// FcBotThreads.think_all: a command pair into `out` for every bot of `players`.
    #[allow(clippy::too_many_arguments)]
    #[func]
    fn think_all(
        &self,
        game: Gd<Object>,
        players: Variant,
        minds: Variant,
        tick: i64,
        tick_rate: f64,
        out: Variant,
    ) {
        crate::calls::hit("GSSimFcBotTick.think_all");
        self.open_probe();
        if let Some(mut world) = self.tick_world(&game, tick) {
            self.think_in(&game, &mut world, &players, &minds, (tick, tick_rate), &out);
        }
        self.close_probe();
    }

    /// FcBots.Mind.take_back: one bot's beat state back in its mind between ticks.
    #[func]
    fn take_back(&self, mut mind: Gd<Object>) {
        crate::calls::hit("GSSimFcBotTick.take_back");
        self.take_back_one(&mut mind);
    }
}

impl GSSimFcBotTick {
    fn think_in(
        &self,
        game: &Gd<Object>,
        world: &mut Gd<Object>,
        players: &Variant,
        minds: &Variant,
        (tick, tick_rate): (i64, f64),
        out: &Variant,
    ) {
        let mut pending = VarArray::new().to_variant();
        let part = self.phase_start();
        self.begin_all(
            game,
            world,
            players,
            minds,
            tick,
            tick_rate,
            out,
            &mut pending,
        );
        self.phase(BEGIN, part);
        if size(&pending) == 0 {
            return;
        }
        self.decide(&pending, minds);
        let part = self.phase_start();
        match object(world, "bot_state").filter(|state| int(&state.get("_tick")) == tick) {
            Some(state) => self.finish(state, &pending, tick, tick_rate, out),
            None => {
                for n in 0..size(&pending) {
                    self.stand(minds, int(&at(&pending, n)), out);
                }
            }
        }
        self.phase(FINISH, part);
    }

    pub(super) fn script(&self, name: &str) -> Gd<Object> {
        self.scripts
            .get(name)
            .and_then(|v| as_object(&v))
            .expect("GSSimFcBotTick.setup")
    }

    pub(super) fn constant(&self, name: &str) -> Variant {
        self.scripts.get(name).unwrap_or_default()
    }

    pub(super) fn error(&self, text: &str) {
        self.script("log")
            .call("error", &[CHANNEL.to_variant(), text.to_variant()]);
    }

    /// FcBots.stand into `out[i]`: the mind's own pair, cleared.
    fn stand(&self, minds: &Variant, i: i64, out: &Variant) {
        let Some(mind) = as_object(&at(minds, i)) else {
            return;
        };
        let pair = mind.get("out");
        if let Some(mut walk) = as_object(&at(&pair, 0)) {
            walk.set("move", &Vector2::ZERO.to_variant());
            walk.set("yaw", &0.0_f64.to_variant());
            walk.set("pitch", &0.0_f64.to_variant());
            walk.set("buttons", &0_i64.to_variant());
        }
        if let Some(mut fire) = as_object(&at(&pair, 1)) {
            fire.set("slot", &0_i64.to_variant());
            fire.set("buttons", &0_i64.to_variant());
            fire.set("yaw", &0.0_f64.to_variant());
            fire.set("pitch", &0.0_f64.to_variant());
        }
        out.call("set", &[i.to_variant(), pair]);
    }

    /// Still commands for the bots at `rows`, their beats stopped.
    fn stand_rows(
        &self,
        rows: &PackedInt32Array,
        minds: &Variant,
        state: &Gd<Object>,
        out: &Variant,
    ) {
        let table = object(state, "_table").and_then(|v| v.try_cast::<GSSimBotTable>().ok());
        for &i in rows.as_slice() {
            self.stand(minds, i as i64, out);
            if let Some(mut table) = table.clone() {
                table.bind_mut().stop(i as i64);
            }
        }
    }

    /// The world's FcBotState, made when it has none.
    fn state_of(&self, world: &mut Gd<Object>) -> Option<Gd<Object>> {
        object(world, "bot_state").or_else(|| {
            let made = self.script("state").call("new", &[]);
            world.set("bot_state", &made);
            as_object(&made)
        })
    }

    /// FcBotCoast.begin_all.
    #[allow(clippy::too_many_arguments)]
    fn begin_all(
        &self,
        game: &Gd<Object>,
        world: &mut Gd<Object>,
        players: &Variant,
        minds: &Variant,
        tick: i64,
        tick_rate: f64,
        out: &Variant,
        pending: &mut Variant,
    ) {
        let gate = self.lap_start();
        let bots = self.script("bots");
        let Some(state) = self.state_of(world) else {
            return;
        };
        let got = self.begin(state.clone(), world, players, minds, tick);
        let native = if got.is_empty() {
            None
        } else {
            self.roster_begin(&got, game, world, players, minds, tick, tick_rate)
        };
        let Some(mut native) = native else {
            for i in 0..size(players) {
                self.stand(minds, i, out);
            }
            return;
        };
        let coasting = native.bind().coasting();
        let mut firing = if bots.get("recoil_compensation").booleanize() {
            native.bind().firing()
        } else {
            PackedInt32Array::new()
        };
        let mut recoil = PackedFloat64Array::new();
        if !firing.is_empty()
            && let (Ok(minds), Ok(players)) =
                (minds.try_to::<AnyArray>(), players.try_to::<AnyArray>())
        {
            recoil = native.bind_mut().recoil(
                minds,
                players,
                firing,
                super::float(&bots.get("recoil_control")),
            );
            firing = native.bind().firing();
        }
        self.lap("bt_gate", gate);
        let thinking = native.bind().thinking();
        if !thinking.is_empty() {
            let setup = self.lap_start();
            if self.set_up(&mut native, game, world, players, minds) {
                pending.call("append_array", &[native.bind().thinking().to_variant()]);
            } else {
                let rows = native
                    .bind()
                    .thinking()
                    .iter_shared()
                    .map(|i| i as i32)
                    .collect();
                self.stand_rows(&rows, minds, &state, out);
            }
            self.lap("bt_setup", setup);
        }
        let standing = native.bind().standing();
        self.stand_rows(&standing, minds, &state, out);
        if coasting.is_empty() {
            return;
        }
        let since = self.lap_start();
        if !self.coast(state, &coasting, &firing, &recoil, tick, tick_rate, out) {
            for &i in coasting.as_slice() {
                self.stand(minds, i as i64, out);
            }
        }
        self.lap("bt_coast", since);
    }

    /// FcBotState.begin: gs-sim's bot table says who coasts, fires and thinks.
    fn begin(
        &self,
        mut state: Gd<Object>,
        world: &Gd<Object>,
        players: &Variant,
        minds: &Variant,
        tick: i64,
    ) -> PackedFloat64Array {
        let takes = self.script("mind").get("takes");
        if tick != int(&state.get("_tick")) + 1
            || state.get("_takes") != takes
            || *minds != state.get("_minds")
            || *players != state.get("_players")
        {
            self.hand_over(&mut state, players, minds);
        }
        state.set("_tick", &tick.to_variant());
        let woken_in = world.get("woken");
        let list = if woken_in.get_type() == VariantType::DICTIONARY {
            woken_in.call("keys", &[])
        } else {
            woken_in
        };
        let woken: PackedInt32Array = longs(&list)
            .as_slice()
            .iter()
            .map(|&id| id as i32)
            .collect();
        let Some(mut table) =
            object(&state, "_table").and_then(|v| v.try_cast::<GSSimBotTable>().ok())
        else {
            return PackedFloat64Array::new();
        };
        let got = table.bind_mut().begin(
            tick,
            bot_world::coasting_on(&self.script("bots")),
            woken,
            int(&self.constant("attack")),
        );
        let head = got.as_slice();
        let (bodies, firing) = if head.len() >= 2 {
            (head[0] as i64, head[1] as i64)
        } else {
            (0, 0)
        };
        if head.len() as i64 != 2 + bodies + firing + (size(players) - bodies) * 3 {
            self.error("FcBotState: GSSimBotTable.begin gave the wrong number of values; the bots press nothing this tick");
            self.let_go(&mut state);
            return PackedFloat64Array::new();
        }
        let mut script = self.script("state");
        let ticks = int(&script.get("native_ticks")) + 1;
        script.set("native_ticks", &ticks.to_variant());
        got
    }

    /// FcRosterSetup.begin: the roster takes the table's rows; brains are made through the script's own maker.
    #[allow(clippy::too_many_arguments)]
    fn roster_begin(
        &self,
        got: &PackedFloat64Array,
        game: &Gd<Object>,
        world: &Gd<Object>,
        players: &Variant,
        minds: &Variant,
        tick: i64,
        tick_rate: f64,
    ) -> Option<Gd<GSSimRosterSetup>> {
        let mut setup = self.script("roster_setup");
        let mut native = bot_world::made(&mut setup)?
            .try_cast::<GSSimRosterSetup>()
            .ok()?;
        let head = got.as_slice();
        let mut world = world.clone();
        if head.len() >= 2 && head.len() as i64 > 2 + head[0] as i64 + head[1] as i64 {
            let since = self.lap_start();
            self.refresh(&mut world, tick, tick_rate);
            if since != 0 {
                self.probe("bot_refresh", since);
            }
            self.personas(&mut world);
        }
        let players = players.try_to::<AnyArray>().ok()?;
        let minds = minds.try_to::<AnyArray>().ok()?;
        let mut bots = self.script("bots");
        let began = native.bind_mut().begin_with(
            got.clone(),
            minds.clone(),
            players.clone(),
            int(&world.get("persona_epoch")),
            |i| {
                let Some(player) = players.get(i) else {
                    return false;
                };
                let Some(mind) = minds.get(i) else {
                    return false;
                };
                bots.call(
                    "make_brain",
                    &[
                        game.to_variant(),
                        player,
                        mind,
                        tick.to_variant(),
                        world.to_variant(),
                    ],
                )
                .booleanize()
            },
        );
        if !began {
            return None;
        }
        let taken = int(&setup.get("taken")) + 1;
        setup.set("taken", &taken.to_variant());
        Some(native)
    }

    /// FcBotCoast._set_up: the thinking bots' brain steps, as gs-sim's plan names them.
    fn set_up(
        &self,
        native: &mut Gd<GSSimRosterSetup>,
        game: &Gd<Object>,
        world: &mut Gd<Object>,
        players: &Variant,
        minds: &Variant,
    ) -> bool {
        let Some(contacts) = object(world, "_native_contacts") else {
            return false;
        };
        let Some(table) = bot_world::filled_table(&contacts, world) else {
            return false;
        };
        #[cfg(not(feature = "contacts"))]
        return false;
        #[cfg(feature = "contacts")]
        {
            let Some(mut sim) = object(&contacts, "_sim")
                .and_then(|v| v.try_cast::<crate::contacts::GSSimBotContacts>().ok())
            else {
                return false;
            };
            let base = self.base_of(world, game);
            let (Ok(minds), Ok(players), Ok(index)) = (
                minds.try_to::<AnyArray>(),
                players.try_to::<AnyArray>(),
                table.get("_index").try_to(),
            ) else {
                return false;
            };
            native
                .bind_mut()
                .gather(minds.clone(), players, index, int(&world.get("plan_gen")));
            let rows = native.bind().rows();
            if rows.is_empty() {
                return true;
            }
            let objective = object(world, "objective").filter(|o| o.get("active").booleanize());
            let revision = base.map_or(0, |b| int(&b.get("revision")));
            let acts = sim.bind_mut().setup_plan(
                native.bind().ids(),
                rows.clone(),
                native.bind().flags(),
                int(&world.get("plan_epoch")),
                revision,
                objective.is_some(),
            );
            let planned = acts.len() == rows.len();
            if planned {
                count(&mut self.script("coast"), "planned", rows.len() as i64)
            } else {
                world.clone().set(
                    "plan_epoch",
                    &(int(&world.get("plan_epoch")) + 1).to_variant(),
                );
            }
            if !planned || acts.as_slice().iter().any(|v| *v != 0) {
                let (Ok(brains), Ok(teams)) =
                    (world.get("brains").try_to(), table.get("teams").try_to())
                else {
                    return false;
                };
                native
                    .bind()
                    .run_plan(acts, minds.clone(), brains, objective, teams);
            }
            let Ok(views) = table.get("views").try_to::<VarArray>() else {
                return false;
            };
            let hops = sim.bind_mut().setup_views(
                table,
                views.clone(),
                rows.clone(),
                native.bind().turns(),
                native.bind().last(),
                super::float(&self.constant("teleport_jump")),
            );
            if hops.len() != rows.len() {
                self.error("FcBotCoast: GSSimBotContacts.setup_views declined these bots; they stand this tick");
                return false;
            }
            count(
                &mut self.script("contacts"),
                "setup_bots",
                rows.len() as i64,
            );
            native
                .bind()
                .done(minds, hops, views.upcast_any_array(), world.clone());
        }
        true
    }

    /// FcBotState._tell: the player table the bot table tells each weapon command.
    fn tell(&self, state: &mut Gd<Object>) {
        let to = self.script("walk_told").get("to");
        if state.get("_told_to") != to {
            state.set("_told_to", &to);
            if let Some(mut table) =
                object(state, "_table").and_then(|v| v.try_cast::<GSSimBotTable>().ok())
            {
                table.bind_mut().tell_to(to.try_to().ok());
            }
        }
    }

    /// FcBotState.coast: the coasting bots' commands.
    #[allow(clippy::too_many_arguments)]
    fn coast(
        &self,
        mut state: Gd<Object>,
        coasting: &PackedInt32Array,
        firing: &PackedInt32Array,
        recoil: &PackedFloat64Array,
        tick: i64,
        tick_rate: f64,
        out: &Variant,
    ) -> bool {
        let n = coasting.len() as i64;
        self.tell(&mut state);
        let Some(mut table) =
            object(&state, "_table").and_then(|v| v.try_cast::<GSSimBotTable>().ok())
        else {
            return false;
        };
        let got = table
            .bind_mut()
            .coast(tick, tick_rate, firing.clone(), recoil.clone());
        let len = got.len() as i64;
        let wrong = len < n * 4 || (len - n * 4) % 6 != 0;
        let taken = !wrong
            && object(&state, "_commands")
                .and_then(|c| object(&c, "roster"))
                .and_then(|mut roster| bot_world::made(&mut roster))
                .and_then(|v| v.try_cast::<GSSimRosterBots>().ok())
                .is_some_and(|native| {
                    state.get("_minds").try_to::<AnyArray>().is_ok_and(|minds| {
                        native
                            .bind()
                            .coast(got, coasting.clone(), minds, out.clone())
                    })
                });
        if !taken {
            self.error(if wrong {
                "FcBotState: GSSimBotTable.coast gave the wrong number of values; the bots press nothing this tick"
            } else {
                "FcBotState: GSSimRosterBots.coast took no command; the bots press nothing this tick"
            });
            self.script("walk_told").set("to", &Variant::nil());
            self.let_go(&mut state);
        }
        taken
    }

    /// FcBotState.finish: the thinking bots' commands from their intents.
    fn finish(
        &self,
        mut state: Gd<Object>,
        pending: &Variant,
        tick: i64,
        tick_rate: f64,
        out: &Variant,
    ) {
        self.tell(&mut state);
        let Some(mut commands) = object(&state, "_commands") else {
            return;
        };
        let tiers = self.native_tiers();
        let minds = state.get("_minds");
        let done = self.act(
            &mut commands,
            state.get("_table"),
            &tiers,
            &state.get("_players"),
            &minds,
            pending,
            (tick, tick_rate),
            out,
        );
        if !done {
            self.error("FcBotState: gs-sim took no intent; the bots press nothing this tick");
            for n in 0..size(pending) {
                self.stand(&minds, int(&at(pending, n)), out);
            }
            self.let_go(&mut state);
        }
    }

    /// FcBotThreads._decide and _merge: gs-bot's one call for every pending brain, then the brains it leaves out.
    fn decide(&self, pending: &Variant, minds: &Variant) {
        let started = usec();
        let (left, now) = self.run(pending, minds);
        for &i in left.as_slice() {
            let Some(mut mind) = as_object(&at(minds, i as i64)) else {
                continue;
            };
            let Some(mut brain) = object(&mind, "brain") else {
                continue;
            };
            let intent = think_one(&mut brain, &mind, now);
            mind.set("t_intent", &intent);
        }
        self.probe("bot_brain", started);
        let part = self.phase_start();
        let mut brain = self.script("brain");
        if brain.get("phase_timers").booleanize() {
            merge(&mut brain, pending, minds);
        }
        self.phase(MERGE, part);
    }

    /// FcBotThinkAll.run: the rows gs-sim left out of the one call, and the world's clock.
    fn run(&self, pending: &Variant, minds: &Variant) -> (PackedInt32Array, f64) {
        let rows: PackedInt32Array = (0..size(pending))
            .map(|n| int(&at(pending, n)) as i32)
            .collect();
        let world = rows
            .get(0)
            .and_then(|i| as_object(&at(minds, i64::from(i))))
            .and_then(|mind| object(&mind, "t_world"));
        let Some(world) = world else {
            return (rows, 0.0);
        };
        let now = self.world_now(&world);
        let Some(seats) = self.seats() else {
            return (rows, now);
        };
        let mut think = self.script("think_all");
        let native = object(&think, "_native")
            .and_then(|v| v.try_cast::<GSSimRosterBots>().ok())
            .unwrap_or_else(|| {
                let native = GSSimRosterBots::new_gd();
                think.set("_native", &native.to_variant());
                native
            });
        let lists = ["_brains", "_mes", "_intents"].map(|name| think.get(name));
        let [brains, mes, intents] = &lists;
        let array = |of: &Variant| of.try_to::<AnyArray>().ok();
        let (Some(all), Some(bodies), Some(out)) = (array(brains), array(mes), array(intents))
        else {
            return (rows, now);
        };
        let (Ok(pending), Ok(minds)) = (pending.try_to::<AnyArray>(), minds.try_to::<AnyArray>())
        else {
            return (rows, now);
        };
        native
            .bind()
            .thinkers(pending.clone(), minds.clone(), brains.clone(), mes.clone());
        let threads = int(&self.script("threads").get("threads")).max(1);
        let words =
            GSSimBotSeats::run_rows(seats, all, bodies, Some(world), now, threads, out.clone());
        let left = native.bind().thought(pending, minds, words, out);
        for list in &lists {
            list.call("clear", &[]);
        }
        (left, now)
    }

    /// gs-bot's seats; GSBotThinkAll makes them the first time.
    fn seats(&self) -> Option<Gd<GSSimBotSeats>> {
        let mut lib = self.script("think_lib");
        let seats = object(&lib, "_seats").or_else(|| {
            lib.call("available", &[]);
            object(&lib, "_seats")
        });
        seats?.try_cast().ok()
    }
}

fn think_one(brain: &mut Gd<Object>, mind: &Gd<Object>, now: f64) -> Variant {
    #[cfg(feature = "brain")]
    {
        static BRAIN: crate::stock::Stock = crate::stock::Stock::new("gs_bot_brain.gd", &["think"]);
        if BRAIN.extends(brain) && BRAIN.own(brain) == 0 {
            thread_local! {
                static INTENT:Option<Gd<godot::classes::Script>>=try_load::<godot::classes::Script>("res://addons/gs_bot/core/gs_bot_intent.gd").ok();
            }
            let out = INTENT.with(|script| {
                script
                    .as_ref()?
                    .clone()
                    .call("new", &[])
                    .try_to::<Gd<Object>>()
                    .ok()
            });
            if let Some(mut out) = out {
                return crate::gs_bot::think::think(
                    brain,
                    object(mind, "t_me"),
                    object(mind, "t_world"),
                    now,
                    &mut out,
                );
            }
        }
    }
    brain.call("think", vslice![mind.get("t_me"), mind.get("t_world"), now])
}
fn merge(script: &mut Gd<Object>, pending: &Variant, minds: &Variant) {
    let mut us = script.get("phase_us").to::<PackedInt64Array>();
    let mut calls = script.get("phase_calls").to::<PackedInt64Array>();
    static CLOCK: crate::stock::Stock = crate::stock::Stock::new("gs_bot_clock.gd", &["fold"]);
    for i in 0..size(pending) {
        let Some(mut clock) = as_object(&at(minds, int(&at(pending, i))))
            .and_then(|m| object(&m, "brain"))
            .and_then(|b| object(&b, "_clock"))
        else {
            continue;
        };
        if CLOCK.own(&clock) != 0 {
            clock.call("fold", vslice![us, calls]);
            continue;
        }
        let elapsed = clock.get("us").to::<PackedInt64Array>();
        if elapsed.is_empty() {
            continue;
        }
        let hits = clock.get("calls").to::<PackedInt64Array>();
        for j in 0..elapsed.len().min(us.len()).min(calls.len()).min(hits.len()) {
            us[j] += elapsed[j];
            calls[j] += hits[j];
        }
        let zeros = PackedInt64Array::from([0; 26]);
        clock.set("us", &zeros.to_variant());
        clock.set("calls", &zeros.to_variant());
    }
    script.set("phase_us", &us.to_variant());
    script.set("phase_calls", &calls.to_variant());
}
