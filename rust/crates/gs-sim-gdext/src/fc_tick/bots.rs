//! Fatal Contact's bot tick (fc_bot_threads.gd, fc_bot_coast.gd, fc_bot_state.gd, fc_bot_think_all.gd): the begin
//! pass, the brains and the finish. The state stays on the game's own objects; a brain's `think` is still asked.

use godot::classes::Time;
use godot::prelude::*;

use super::{as_object, int, object};

const CHANNEL: &str = "fc.bots";

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcBotTick {
    scripts: VarDictionary,
}

fn usec() -> i64 {
    Time::singleton().get_ticks_usec() as i64
}

fn size(of: &Variant) -> i64 {
    int(&of.call("size", &[]))
}

fn at(of: &Variant, i: i64) -> Variant {
    of.call("get", &[i.to_variant()])
}

fn ints(of: &Variant) -> PackedInt32Array {
    of.try_to::<PackedInt32Array>().unwrap_or_default()
}

#[godot_api]
impl GSSimFcBotTick {
    /// The scripts and constants the tick asks: `bots`, `mind`, `threads`, `coast`, `state`, `roster_setup`,
    /// `think_all`, `think_lib`, `brain`, `probe`, `walk_told`, `log` (scripts), `attack` and `teleport_jump`.
    #[func]
    fn setup(&mut self, scripts: VarDictionary) {
        self.scripts = scripts;
    }

    /// FcBotThreads.think_all: a command pair into `out` for every bot of `players`.
    #[allow(clippy::too_many_arguments)]
    #[func]
    fn think_all(
        &mut self,
        game: Gd<Object>,
        players: Variant,
        minds: Variant,
        tick: i64,
        tick_rate: f64,
        out: Variant,
    ) {
        crate::calls::hit("GSSimFcBotTick.think_all");
        let mut pending = VarArray::new().to_variant();
        let timers = self.script("threads").get("phase_timers").booleanize();
        let part = if timers { usec() } else { 0 };
        self.begin_all(&game, &players, &minds, tick, tick_rate, &out, &mut pending);
        let state = self.state_at(&game, tick);
        self.phase(timers, "SB_BEGIN", part);
        
        if size(&pending) == 0 {
            return;
        }
        self.decide(&pending, &minds, timers);
        let part = if timers { usec() } else { 0 };
        match state {
            Some(state) => self.finish(state, &pending, tick, tick_rate, &out),
            None => {
                for n in 0..size(&pending) {
                    self.stand(&minds, int(&at(&pending, n)), &out);
                }
            }
        }
        self.phase(timers, "SB_FINISH", part);
    }
}

impl GSSimFcBotTick {
    fn script(&self, name: &str) -> Gd<Object> {
        self.scripts
            .get(name)
            .and_then(|v| as_object(&v))
            .expect("GSSimFcBotTick.setup")
    }

    fn constant(&self, name: &str) -> Variant {
        self.scripts.get(name).unwrap_or_default()
    }

    fn error(&self, text: &str) {
        self.script("log")
            .call("error", &[CHANNEL.to_variant(), text.to_variant()]);
    }

    fn fine(&self) -> bool {
        self.script("probe").get("fine").booleanize()
    }

    fn lap(&self, section: &str, since: i64) {
        if since != 0 {
            self.script("probe").call(
                "lap",
                &[StringName::from(section).to_variant(), since.to_variant()],
            );
        }
    }

    /// FcBotThreads.phase, `part` by the name of its enum value.
    fn phase(&self, timers: bool, part: &str, since: i64) -> i64 {
        if !timers {
            return 0;
        }
        let index: i64 = match part {
            "SB_BEGIN" => 1,
            "SB_MERGE" => 2,
            _ => 3,
        };
        int(&self
            .script("threads")
            .call("phase", &[index.to_variant(), since.to_variant()]))
    }

    /// FcBots.stand into `out[i]`: the mind's own pair, cleared.
    fn stand(&self, minds: &Variant, i: i64, out: &Variant) {
        let Some(mind) = as_object(&at(minds, i)) else {
            return;
        };
        let mut pair = mind.get("out");
        if size(&pair) == 0 {
            pair = self.script("bots").call("pair_of", &[mind.to_variant()]);
        }
        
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
        let table = object(state, "_table");
        for &i in rows.as_slice() {
            self.stand(minds, i as i64, out);
            if let Some(mut table) = table.clone() {
                table.call("stop", &[(i as i64).to_variant()]);
            }
        }
    }

    /// FcBotCoast.begin_all.
    #[allow(clippy::too_many_arguments)]
    fn begin_all(
        &self,
        game: &Gd<Object>,
        players: &Variant,
        minds: &Variant,
        tick: i64,
        tick_rate: f64,
        out: &Variant,
        pending: &mut Variant,
    ) {
        let gate = if self.fine() { usec() } else { 0 };
        let mut bots = self.script("bots");
        let Some(mut world) = as_object(&bots.call(
            "world_this_tick",
            &[game.to_variant(), tick.to_variant()],
        )) else {
            return;
        };
        let state = match object(&world, "bot_state") {
            Some(state) => state,
            None => {
                let made = self.script("state").call("new", &[]);
                world.set("bot_state", &made);
                let Some(state) = as_object(&made) else {
                    return;
                };
                state
            }
        };
        let got = self.begin(state.clone(), &world, players, minds, tick);
        let native = if got.is_empty() {
            None
        } else {
            self.roster_begin(&got, game, &world, players, minds, tick, tick_rate)
        };
        let Some(mut native) = native else {
            for i in 0..size(players) {
                self.stand(minds, i, out);
            }
            return;
        };
        let coasting = ints(&native.call("coasting", &[]));
        let mut firing = if bots.get("recoil_compensation").booleanize() {
            ints(&native.call("firing", &[]))
        } else {
            PackedInt32Array::new()
        };
        let mut recoil = PackedFloat64Array::new();
        if !firing.is_empty() {
            recoil = native
                .call(
                    "recoil",
                    &[
                        minds.clone(),
                        players.clone(),
                        firing.to_variant(),
                        bots.get("recoil_control"),
                    ],
                )
                .try_to::<PackedFloat64Array>()
                .unwrap_or_default();
            firing = ints(&native.call("firing", &[]));
        }
        self.lap("bt_gate", gate);
        let thinking = ints(&native.call("thinking", &[]));
        if !thinking.is_empty() {
            let setup = if self.fine() { usec() } else { 0 };
            if self.set_up(&mut native, game, &mut world, players, minds) {
                pending.call("append_array", &[Array::<i64>::from_iter(
                    ints(&native.call("thinking", &[]))
                        .as_slice()
                        .iter()
                        .map(|&i| i as i64),
                )
                .to_variant()]);
            } else {
                let rows = ints(&native.call("thinking", &[]));
                self.stand_rows(&rows, minds, &state, out);
            }
            self.lap("bt_setup", setup);
        }
        let standing = ints(&native.call("standing", &[]));
        self.stand_rows(&standing, minds, &state, out);
        if coasting.is_empty() {
            return;
        }
        let since = if self.fine() { usec() } else { 0 };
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
            state.call("_hand_over", &[players.clone(), minds.clone()]);
        }
        state.set("_tick", &tick.to_variant());
        let woken_in = world.get("woken");
        let list = match woken_in.try_to::<VarDictionary>() {
            Ok(by_id) => by_id.keys_array().to_variant(),
            Err(_) => woken_in,
        };
        let mut woken = PackedInt32Array::new();
        for n in 0..size(&list) {
            woken.push(int(&at(&list, n)) as i32);
        }
        let Some(mut table) = object(&state, "_table") else {
            return PackedFloat64Array::new();
        };
        let coasting_on = self.script("bots").call("coasting_on", &[]);
        let got = table
            .call(
                "begin",
                &[
                    tick.to_variant(),
                    coasting_on,
                    woken.to_variant(),
                    self.constant("attack"),
                ],
            )
            .try_to::<PackedFloat64Array>()
            .unwrap_or_default();
        let head = got.as_slice();
        let (bodies, firing) = if head.len() >= 2 {
            (head[0] as i64, head[1] as i64)
        } else {
            (0, 0)
        };
        if head.len() as i64 != 2 + bodies + firing + (size(players) - bodies) * 3 {
            self.error("FcBotState: GSSimBotTable.begin gave the wrong number of values; the bots press nothing this tick");
            state.call("let_go", &[]);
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
    ) -> Option<Gd<Object>> {
        let mut setup = self.script("roster_setup");
        let mut native = as_object(&setup.call("ready", &[]))?;
        let head = got.as_slice();
        let mut world = world.clone();
        if head.len() >= 2 && head.len() as i64 > 2 + head[0] as i64 + head[1] as i64 {
            let since = if self.fine() { usec() } else { 0 };
            world.call("refresh", &[tick.to_variant(), tick_rate.to_variant()]);
            if since != 0 {
                self.script("probe").call(
                    "add",
                    &[StringName::from("bot_refresh").to_variant(), since.to_variant()],
                );
            }
            world.call("personas_for", &[self.script("bots").get("personas_mode")]);
        }
        let make = setup.call(
            "maker",
            &[
                game.to_variant(),
                world.to_variant(),
                players.clone(),
                minds.clone(),
                tick.to_variant(),
            ],
        );
        let began = native.call(
            "begin",
            &[
                got.to_variant(),
                minds.clone(),
                players.clone(),
                world.get("persona_epoch"),
                make,
            ],
        );
        if !began.booleanize() {
            return None;
        }
        let taken = int(&setup.get("taken")) + 1;
        setup.set("taken", &taken.to_variant());
        Some(native)
    }

    /// FcBotCoast._set_up: the thinking bots' brain steps, as gs-sim's plan names them.
    fn set_up(
        &self,
        native: &mut Gd<Object>,
        game: &Gd<Object>,
        world: &mut Gd<Object>,
        players: &Variant,
        minds: &Variant,
    ) -> bool {
        let Some(mut contacts) = object(world, "_native_contacts") else {
            return false;
        };
        if !contacts
            .call("setup_ready", &[world.to_variant()])
            .booleanize()
        {
            return false;
        }
        let Some(table) = as_object(&world.call("table", &[])) else {
            return false;
        };
        let base = self
            .script("bots")
            .call("settings_base", &[world.to_variant(), game.to_variant()]);
        native.call(
            "gather",
            &[
                minds.clone(),
                players.clone(),
                table.get("_index"),
                world.get("plan_gen"),
            ],
        );
        let rows = native.call("rows", &[]);
        if size(&rows) == 0 {
            return true;
        }
        let objective = match object(world, "objective") {
            Some(o) if o.get("active").booleanize() => o.to_variant(),
            _ => Variant::nil(),
        };
        let revision = as_object(&base).map_or(Variant::nil(), |b| b.get("revision"));
        let acts = contacts.call(
            "setup_plan",
            &[
                native.call("ids", &[]),
                rows.clone(),
                native.call("flags", &[]),
                world.get("plan_epoch"),
                revision,
                (!objective.is_nil()).to_variant(),
            ],
        );
        let planned = size(&acts) == size(&rows);
        if planned {
            let mut coast = self.script("coast");
            let total = int(&coast.get("planned")) + size(&rows);
            coast.set("planned", &total.to_variant());
        } else {
            // No plan: every step is taken, and the next plan starts over.
            let epoch = int(&world.get("plan_epoch")) + 1;
            world.set("plan_epoch", &epoch.to_variant());
        }
        if !planned || int(&acts.call("count", &[0_i64.to_variant()])) != size(&acts) {
            native.call(
                "run_plan",
                &[
                    acts,
                    minds.clone(),
                    world.get("brains"),
                    objective,
                    table.get("teams"),
                ],
            );
        }
        let hops = contacts.call(
            "setup_views",
            &[
                rows.clone(),
                native.call("turns", &[]),
                native.call("last", &[]),
                self.constant("teleport_jump"),
            ],
        );
        if size(&hops) != size(&rows) {
            self.error("FcBotCoast: GSSimBotContacts.setup_views declined these bots; they stand this tick");
            return false;
        }
        native.call(
            "done",
            &[minds.clone(), hops, table.get("views"), world.to_variant()],
        );
        true
    }

    /// FcBotCoast.state_at.
    fn state_at(&self, game: &Gd<Object>, tick: i64) -> Option<Gd<Object>> {
        let world = as_object(&self.script("bots").call(
            "world_this_tick",
            &[game.to_variant(), tick.to_variant()],
        ))?;
        object(&world, "bot_state").filter(|state| int(&state.get("_tick")) == tick)
    }

    /// FcBotState._tell: the player table the bot table tells each weapon command.
    fn tell(&self, state: &mut Gd<Object>) {
        let to = self.script("walk_told").get("to");
        if state.get("_told_to") != to {
            state.set("_told_to", &to);
            if let Some(mut table) = object(state, "_table") {
                table.call("tell_to", &[to]);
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
        let Some(mut table) = object(&state, "_table") else {
            return false;
        };
        let got = table.call(
            "coast",
            &[
                tick.to_variant(),
                tick_rate.to_variant(),
                firing.to_variant(),
                recoil.to_variant(),
            ],
        );
        let len = size(&got);
        let wrong = len < n * 4 || (len - n * 4) % 6 != 0;
        let taken = !wrong
            && object(&state, "_commands")
                .and_then(|c| object(&c, "roster"))
                .and_then(|mut r| as_object(&r.call("ready", &[])))
                .is_some_and(|mut native| {
                    native
                        .call(
                            "coast",
                            &[got, coasting.to_variant(), state.get("_minds"), out.clone()],
                        )
                        .booleanize()
                });
        if !taken {
            self.error(if wrong {
                "FcBotState: GSSimBotTable.coast gave the wrong number of values; the bots press nothing this tick"
            } else {
                "FcBotState: GSSimRosterBots.coast took no command; the bots press nothing this tick"
            });
            self.script("walk_told").set("to", &Variant::nil());
            state.call("let_go", &[]);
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
        let tiers = self.script("state").call("native_tiers", &[]);
        let minds = state.get("_minds");
        let done = commands
            .call(
                "act",
                &[
                    state.get("_table"),
                    tiers,
                    state.get("_players"),
                    minds.clone(),
                    pending.clone(),
                    tick.to_variant(),
                    tick_rate.to_variant(),
                    out.clone(),
                ],
            )
            .booleanize();
        if !done {
            self.error("FcBotState: gs-sim took no intent; the bots press nothing this tick");
            for n in 0..size(pending) {
                self.stand(&minds, int(&at(pending, n)), out);
            }
            state.call("let_go", &[]);
        }
    }

    /// FcBotThreads._decide and _merge: gs-bot's one call for every pending brain, then the brains it leaves out.
    fn decide(&self, pending: &Variant, minds: &Variant, timers: bool) {
        let started = usec();
        let left = self.run(pending, minds);
        for &i in left.as_slice() {
            let Some(mind) = as_object(&at(minds, i as i64)) else {
                continue;
            };
            let Some(mut brain) = object(&mind, "brain") else {
                continue;
            };
            let world = mind.get("t_world");
            let now = world.call("now", &[]);
            let intent = brain.call("think", &[mind.get("t_me"), world, now]);
            mind.set("t_intent", &intent);
        }
        self.script("probe").call(
            "add",
            &[StringName::from("bot_brain").to_variant(), started.to_variant()],
        );
        let part = if timers { usec() } else { 0 };
        let mut brain = self.script("brain");
        if brain.get("phase_timers").booleanize() {
            // The brain's own array type, filled only while the phase timers are on.
            let think = self.script("think_all");
            let mut brains = think.get("_brains").call("duplicate", &[]);
            brains.call("clear", &[]);
            for n in 0..size(pending) {
                if let Some(mind) = as_object(&at(minds, int(&at(pending, n)))) {
                    brains.call("append", &[mind.get("brain")]);
                }
            }
            brain.call("merge_phases", &[brains]);
        }
        self.phase(timers, "SB_MERGE", part);
    }

    /// FcBotThinkAll.run: the rows gs-sim left out of the one call.
    fn run(&self, pending: &Variant, minds: &Variant) -> PackedInt32Array {
        let all = || {
            let mut rows = PackedInt32Array::new();
            for n in 0..size(pending) {
                rows.push(int(&at(pending, n)) as i32);
            }
            rows
        };
        let mut lib = self.script("think_lib");
        if !lib.call("available", &[]).booleanize() {
            return all();
        }
        let mut think = self.script("think_all");
        let mut native = match object(&think, "_native") {
            Some(native) => native,
            None => {
                let Some(native) = godot::classes::ClassDb::singleton()
                    .instantiate("GSSimRosterBots")
                    .try_to::<Gd<Object>>()
                    .ok()
                else {
                    return all();
                };
                think.set("_native", &native.to_variant());
                native
            }
        };
        let mut brains = think.get("_brains");
        let mut mes = think.get("_mes");
        let mut intents = think.get("_intents");
        native.call(
            "thinkers",
            &[pending.clone(), minds.clone(), brains.clone(), mes.clone()],
        );
        let Some(world) = as_object(&at(minds, int(&at(pending, 0))))
            .map(|mind| mind.get("t_world"))
        else {
            return all();
        };
        let threads = int(&self.script("threads").get("threads")).max(1);
        let now = world.call("now", &[]);
        let words = lib.call(
            "run_rows",
            &[
                brains.clone(),
                mes.clone(),
                world,
                now,
                threads.to_variant(),
                intents.clone(),
            ],
        );
        let left = ints(&native.call(
            "thought",
            &[pending.clone(), minds.clone(), words, intents.clone()],
        ));
        intents.call("clear", &[]);
        brains.call("clear", &[]);
        mes.call("clear", &[]);
        left
    }
}
