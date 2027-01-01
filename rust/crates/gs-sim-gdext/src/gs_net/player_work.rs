//! `GSSimNetPlayerWork`: `_net_apply_input` and `_net_simulate` of a player behaviour whose game ticks as one. A
//! behaviour names it in `GSNetBehaviour.net_work`; the server tick and the predictor then run it without a script call
//! per player. A behaviour that names none (a script that overrides either method) is called as before.
//!
//! Still the game's, called back: `ensure_game_ticked` once a tick, and for the one predicted player its controller's
//! step and `pull` (which a game whose pull is a native of its own hands over with `pull_by`).
//!
//! A game whose tick is not that shape hands a half to a native of its own (`input_by`, `step_by`).

use godot::classes::Object;
use godot::prelude::*;

use crate::controller_turn;

/// How a command's field reaches the behaviour.
#[derive(Clone, Copy)]
enum Op {
    Copy,
    /// Quarter ticks to ticks; -1 when there is none.
    Quarter,
    /// Whether the bits are held in the command's move.
    Pressed(i64),
}

struct Row {
    target: StringName,
    op: Op,
    source: StringName,
}

struct Names {
    work: StringName,
    movement: StringName,
    buttons: StringName,
    player: StringName,
    bridge: StringName,
    pull_native: StringName,
}

impl Default for Names {
    fn default() -> Self {
        Self {
            work: "net_work".into(),
            movement: "move".into(),
            buttons: "buttons".into(),
            player: "player".into(),
            bridge: "bridge".into(),
            pull_native: "pull_native".into(),
        }
    }
}

fn held(owner: &Gd<Object>, name: &StringName) -> Option<Gd<Object>> {
    // A freed object does not convert.
    owner.get(name).try_to::<Gd<Object>>().ok()
}

/// `[target, op, source, bits]` per row; none when one is not understood.
fn rows_of(table: &AnyArray) -> Option<Vec<Row>> {
    table
        .iter_shared()
        .map(|row| {
            let row = row.try_to::<AnyArray>().ok()?;
            if row.len() < 3 {
                return None;
            }
            let op = match row.at(1).to_string().as_str() {
                "copy" => Op::Copy,
                "quarter" => Op::Quarter,
                "pressed" if row.len() > 3 => Op::Pressed(row.at(3).try_to().ok()?),
                _ => return None,
            };
            Some(Row {
                target: StringName::from(&row.at(0).to_string()),
                op,
                source: StringName::from(&row.at(2).to_string()),
            })
        })
        .collect()
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNetPlayerWork {
    names: Names,
    /// The command onto the behaviour, and onto its player.
    behaviour_rows: Vec<Row>,
    player_rows: Vec<Row>,
    /// The predicted step's method, on the player or else on its controller.
    on_player: bool,
    step: StringName,
    /// That method is the stock `simulate_tick`, run here.
    stock_step: bool,
    /// Whether the game runs the step against the players as the client sees them (`step_against_view`).
    against_view: bool,
    /// Whether a riding player's command is applied without a step.
    rider_waits: bool,
    /// The game's own native for what follows the rows of an input, its method, and whether the tick goes with it.
    input_by: Option<(Gd<Object>, StringName, bool)>,
    /// The game's own native for the whole tick, its method, and the script whose `timer_scale` goes with it.
    step_by: Option<(Gd<Object>, StringName, Gd<Object>)>,
    /// The native of the predicted player's `pull`, its method, and the script whose `timer_scale` goes with it.
    pull_by: Option<(Gd<Object>, StringName, Gd<Object>)>,
    _base: Base<RefCounted>,
}

impl GSSimNetPlayerWork {
    fn copy(
        &self,
        rows: &[Row],
        input: &Gd<Object>,
        movement: &Gd<Object>,
        target: &mut Gd<Object>,
    ) {
        for row in rows {
            let value = match row.op {
                Op::Copy => input.get(&row.source),
                Op::Quarter => {
                    let quarters = input.get(&row.source).try_to_relaxed::<i64>().unwrap_or(-1);
                    let ticks = if quarters >= 0 {
                        quarters as f64 * 0.25
                    } else {
                        -1.0
                    };
                    ticks.to_variant()
                }
                Op::Pressed(bits) => {
                    let buttons = movement
                        .get(&self.names.buttons)
                        .try_to_relaxed::<i64>()
                        .unwrap_or(0);
                    (buttons & bits != 0).to_variant()
                }
            };
            target.set(&row.target, &value);
        }
    }

    fn predict(&self, behaviour: &Gd<Object>, player: &mut Gd<Object>, tick: i64, delta: f64) {
        let Some(controller) = player.get("controller").try_to::<Gd<Object>>().ok() else {
            return;
        };
        if let Ok(last) = behaviour.get("last_move").try_to::<Gd<Object>>() {
            controller_turn::give(&controller, &crate::command_copy::of(&last));
        }
        if !(self.rider_waits && player.get("riding").booleanize()) {
            let id = player.get("player_id");
            let mut step = || {
                if self.on_player {
                    #[cfg(all(
                        feature = "brain",
                        feature = "decks",
                        feature = "motor",
                        feature = "volumes",
                        feature = "players",
                        feature = "weapon",
                        feature = "killview",
                        feature = "events",
                        feature = "present",
                        feature = "hull_view",
                        feature = "rank",
                        feature = "doors",
                        feature = "crowd",
                        feature = "net_core",
                        feature = "net_bits",
                        feature = "snapshot",
                        feature = "net_pack",
                        feature = "weapon_net",
                        feature = "interp"
                    ))]
                    if crate::smash::net::predict(player, tick, delta) {
                        return;
                    }
                    #[cfg(all(
                        feature = "seek",
                        feature = "brain",
                        feature = "net_bits",
                        feature = "motor"
                    ))]
                    if super::prop_hunt::predict(player, tick, delta) {
                        return;
                    }
                    let args = [tick.to_variant(), delta.to_variant()];
                    player.clone().call(&self.step, &args);
                } else if self.stock_step {
                    controller_turn::tick(&controller, tick, delta);
                } else {
                    let args = [tick.to_variant(), delta.to_variant()];
                    controller.clone().call(&self.step, &args);
                }
            };
            let game = held(behaviour, &self.names.bridge)
                .filter(|_| self.against_view)
                .and_then(|bridge| bridge.get("game").try_to::<Gd<Object>>().ok());
            if let Some(game) = game {
                crate::hull_step::against(&game, &id, tick, step);
            } else {
                step();
            }
        }
        if behaviour.is_instance_valid() {
            self.pull(behaviour);
        }
    }

    /// The stepped player back onto its behaviour: the native of [`Self::pull_by`] when the behaviour says its `pull`
    /// is the game's own (`pull_native`), else its `pull`, so an override still runs.
    fn pull(&self, behaviour: &Gd<Object>) {
        match self.pull_by.as_ref() {
            Some((native, method, scale))
                if behaviour.get(&self.names.pull_native).booleanize() =>
            {
                let scale = scale.get("timer_scale");
                #[cfg(all(feature = "motor", feature = "net_pack", feature = "weapon_net"))]
                if let Ok(seat) = native.clone().try_cast::<crate::seat::GSSimSeatWire>() {
                    seat.bind()
                        .pull(behaviour.clone(), scale.try_to_relaxed().unwrap_or(1.));
                    return;
                }
                #[cfg(all(
                    feature = "playlot",
                    feature = "motor",
                    feature = "net_pack",
                    feature = "weapon_net"
                ))]
                if let Ok(seat) = native
                    .clone()
                    .try_cast::<crate::playlot_port::seat::GSSimPlaylotSeatWire>()
                {
                    seat.bind()
                        .pull(behaviour.clone(), scale.try_to_relaxed().unwrap_or(1.));
                    return;
                }
                native
                    .clone()
                    .call(method, &[behaviour.to_variant(), scale]);
            }
            _ => {
                #[cfg(all(
                    feature = "course",
                    feature = "hazards",
                    feature = "net_bits",
                    feature = "snapshot",
                    feature = "killview",
                    feature = "motor",
                    feature = "players",
                    feature = "events",
                    feature = "weapon",
                    feature = "present",
                    feature = "net_pack",
                    feature = "weapon_net"
                ))]
                if crate::wipeout::net::player_update(behaviour, 0, 0) {
                    return;
                }
                #[cfg(all(
                    feature = "net_bits",
                    feature = "motor",
                    feature = "net_pack",
                    feature = "weapon_net"
                ))]
                if crate::zz_ticks::net::player_update(behaviour, 0, 0) {
                    return;
                }
                #[cfg(all(
                    feature = "brain",
                    feature = "decks",
                    feature = "motor",
                    feature = "volumes",
                    feature = "players",
                    feature = "weapon",
                    feature = "killview",
                    feature = "events",
                    feature = "present",
                    feature = "hull_view",
                    feature = "rank",
                    feature = "doors",
                    feature = "crowd",
                    feature = "net_core",
                    feature = "net_bits",
                    feature = "snapshot",
                    feature = "net_pack",
                    feature = "weapon_net",
                    feature = "interp"
                ))]
                if crate::smash::net::player_update(behaviour, 0, 0) {
                    return;
                }
                #[cfg(all(
                    feature = "seek",
                    feature = "brain",
                    feature = "net_bits",
                    feature = "motor",
                    feature = "net_pack",
                    feature = "weapon_net"
                ))]
                if super::prop_hunt::player_update(behaviour, 0, 0) {
                    return;
                }
                #[cfg(all(
                    feature = "net_bits",
                    feature = "motor",
                    feature = "net_pack",
                    feature = "weapon_net"
                ))]
                if super::seat_behaviour::arena(behaviour, 0, 0) {
                    return;
                }
                behaviour.clone().call("pull", &[]);
            }
        }
    }

    /// One behaviour's tick. `driven` lists the bridges that ticked their game already in this pass.
    fn run(&self, behaviour: &Gd<Object>, tick: i64, delta: f64, driven: &mut Vec<InstanceId>) {
        if let Some((native, method, scale)) = self.step_by.as_ref() {
            #[cfg(all(
                feature = "deathrun",
                feature = "net_bits",
                feature = "motor",
                feature = "net_pack",
                feature = "weapon_net"
            ))]
            if let Ok(step) = native
                .clone()
                .try_cast::<crate::deathrun_port::net::GSSimDeathrunNet>()
            {
                step.bind().simulate(
                    behaviour.clone(),
                    tick,
                    delta,
                    scale.get("timer_scale").to(),
                );
                return;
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
                feature = "rank",
                feature = "net_bits",
                feature = "net_core",
                feature = "snapshot",
                feature = "net_pack",
                feature = "weapon_net"
            ))]
            if let Ok(step) = native
                .clone()
                .try_cast::<crate::buses_port::net::GSSimBusesNet>()
            {
                step.bind().simulate(
                    behaviour.clone(),
                    tick,
                    delta,
                    scale.get("timer_scale").to(),
                );
                return;
            }
            #[cfg(all(feature = "motor", any(feature = "snapshot", feature = "predict")))]
            if let Ok(step) = native
                .clone()
                .try_cast::<super::game_player_work::GSSimFcPlayerTick>()
            {
                step.bind()
                    .simulate(behaviour.clone(), tick, delta, Variant::nil());
                return;
            }
            #[cfg(all(
                feature = "playlot",
                feature = "net_bits",
                any(feature = "snapshot", feature = "predict")
            ))]
            if let Ok(step) = native
                .clone()
                .try_cast::<super::game_player_work::GSSimPlaylotPlayerWork>()
            {
                step.bind()
                    .simulate(behaviour.clone(), tick, delta, scale.get("timer_scale"));
                return;
            }
            #[cfg(all(
                feature = "airdrift",
                feature = "net_bits",
                any(feature = "snapshot", feature = "predict")
            ))]
            if let Ok(step) = native
                .clone()
                .try_cast::<super::game_player_work::GSSimAirdriftPlayerWork>()
            {
                step.bind()
                    .simulate(behaviour.clone(), tick, delta, scale.get("timer_scale"));
                return;
            }
            #[cfg(any(feature = "snapshot", feature = "predict"))]
            if let Ok(step) = native
                .clone()
                .try_cast::<super::game_player_work::GSSimHungryPieceWork>()
            {
                step.bind()
                    .simulate(behaviour.clone(), tick, delta, Variant::nil());
                return;
            }
            #[cfg(all(feature = "witches", feature = "net_bits", feature = "net_core"))]
            if let Ok(work) = native
                .clone()
                .try_cast::<crate::lm_port::net::GSSimLookAtMeNet>()
            {
                work.bind().simulate(
                    behaviour.clone(),
                    tick,
                    delta,
                    scale.get("timer_scale").to::<f64>(),
                );
                return;
            }
            #[cfg(all(feature = "deathrun", feature = "doors", feature = "crowd"))]
            if let Ok(work) = native
                .clone()
                .try_cast::<crate::hide_seek_port::net::GSSimHideSeekNet>()
            {
                work.bind().simulate(
                    behaviour.clone(),
                    tick,
                    delta,
                    scale.get("timer_scale").to::<f64>(),
                );
                return;
            }
            let scale = scale.get("timer_scale");
            native.clone().call(
                method,
                &[
                    behaviour.to_variant(),
                    tick.to_variant(),
                    delta.to_variant(),
                    scale,
                ],
            );
            return;
        }
        let Some(mut player) = held(behaviour, &self.names.player) else {
            return;
        };
        let bridge = held(behaviour, &self.names.bridge);
        if bridge
            .as_ref()
            .is_some_and(|b| driven.contains(&b.instance_id()))
        {
            return;
        }
        let authority = behaviour
            .get("identity")
            .try_to::<Gd<Object>>()
            .is_ok_and(|identity| identity.get("is_authoritative").booleanize());
        if !authority {
            self.predict(behaviour, &mut player, tick, delta);
        } else if let Some(mut bridge) = bridge {
            driven.push(bridge.instance_id());
            #[cfg(all(
                feature = "course",
                feature = "hazards",
                feature = "net_bits",
                feature = "snapshot",
                feature = "killview",
                feature = "motor",
                feature = "players",
                feature = "events",
                feature = "weapon",
                feature = "present",
                feature = "net_pack",
                feature = "weapon_net"
            ))]
            if crate::wipeout::net::ensure(&mut bridge, tick) {
                return;
            }
            #[cfg(feature = "net_bits")]
            if crate::zz_ticks::net::ensure_game_ticked(&mut bridge, tick) {
                return;
            }
            #[cfg(all(
                feature = "brain",
                feature = "decks",
                feature = "motor",
                feature = "volumes",
                feature = "players",
                feature = "weapon",
                feature = "killview",
                feature = "events",
                feature = "present",
                feature = "hull_view",
                feature = "rank",
                feature = "doors",
                feature = "crowd",
                feature = "net_core",
                feature = "net_bits",
                feature = "snapshot",
                feature = "net_pack",
                feature = "weapon_net",
                feature = "interp"
            ))]
            if crate::smash::net::ensure(&mut bridge, tick) {
                return;
            }
            #[cfg(all(feature = "seek", feature = "brain", feature = "net_bits"))]
            if super::prop_hunt::ensure(&bridge, tick) {
                return;
            }
            #[cfg(all(
                feature = "brain",
                feature = "doors",
                feature = "crowd",
                feature = "net_bits"
            ))]
            if crate::murder::net::ensure(&bridge, tick) {
                return;
            }
            bridge.call("ensure_game_ticked", &[tick.to_variant()]);
        }
    }
}

impl GSSimNetPlayerWork {
    fn take(&self, mut behaviour: Gd<Object>, input: Gd<Object>, tick: i64) {
        if !self.behaviour_rows.is_empty() || !self.player_rows.is_empty() {
            let Some(movement) = held(&input, &self.names.movement) else {
                return;
            };
            self.copy(&self.behaviour_rows, &input, &movement, &mut behaviour);
            if let Some(mut player) =
                held(&behaviour, &self.names.player).filter(|_| !self.player_rows.is_empty())
            {
                self.copy(&self.player_rows, &input, &movement, &mut player);
            }
        }
        if let Some((native, method, with_tick)) = self.input_by.as_ref() {
            #[cfg(all(
                feature = "deathrun",
                feature = "net_bits",
                feature = "motor",
                feature = "net_pack",
                feature = "weapon_net"
            ))]
            if let Ok(work) = native
                .clone()
                .try_cast::<crate::deathrun_port::net::GSSimDeathrunNet>()
            {
                work.bind().apply_input(behaviour, input);
                return;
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
                feature = "rank",
                feature = "net_bits",
                feature = "net_core",
                feature = "snapshot",
                feature = "net_pack",
                feature = "weapon_net"
            ))]
            if let Ok(work) = native
                .clone()
                .try_cast::<crate::buses_port::net::GSSimBusesNet>()
            {
                work.bind().apply_input(behaviour, input);
                return;
            }
            #[cfg(all(feature = "motor", feature = "present"))]
            if let Ok(work) = native
                .clone()
                .try_cast::<crate::fatal_contact::net_input::GSSimFcNetInput>()
            {
                work.bind().run(behaviour, input, tick);
                return;
            }
            #[cfg(all(
                feature = "airdrift",
                feature = "net_bits",
                any(feature = "snapshot", feature = "predict")
            ))]
            if let Ok(work) = native
                .clone()
                .try_cast::<super::game_player_work::GSSimAirdriftPlayerWork>()
            {
                work.bind().after_input(behaviour, input);
                return;
            }
            if let Ok(work) = native
                .clone()
                .try_cast::<super::game_player_work::GSSimHungryPieceWork>()
            {
                work.bind().apply_input(behaviour, input);
                return;
            }
            #[cfg(all(feature = "witches", feature = "net_bits", feature = "net_core"))]
            if let Ok(work) = native
                .clone()
                .try_cast::<crate::lm_port::net::GSSimLookAtMeNet>()
            {
                work.bind().apply_input(behaviour, input);
                return;
            }
            #[cfg(all(feature = "deathrun", feature = "doors", feature = "crowd"))]
            if let Ok(work) = native
                .clone()
                .try_cast::<crate::hide_seek_port::net::GSSimHideSeekNet>()
            {
                work.bind().apply_input(behaviour, input);
                return;
            }
            let mut args = vec![behaviour.to_variant(), input.to_variant()];
            if *with_tick {
                args.push(tick.to_variant());
            }
            native.clone().call(method, &args);
        }
    }
}

#[godot_api]
impl GSSimNetPlayerWork {
    /// Once. The rows are `[target, op, source, bits]`: `copy`, `quarter` (quarter ticks to ticks, -1 for none) or
    /// `pressed` (whether `bits` are held in the move). `step` names the predicted step's method, on the player with
    /// `on_player`, else on its controller. False: a row was not understood and nothing was set.
    #[func]
    fn setup(
        &mut self,
        behaviour_rows: AnyArray,
        player_rows: AnyArray,
        step: StringName,
        on_player: bool,
        against_view: bool,
        rider_waits: bool,
    ) -> bool {
        crate::calls::hit("GSSimNetPlayerWork.setup");
        let (Some(own), Some(seat)) = (rows_of(&behaviour_rows), rows_of(&player_rows)) else {
            godot_error!(
                "GSSimNetPlayerWork.setup: a row is not [target, copy|quarter|pressed, source, bits]"
            );
            return false;
        };
        self.behaviour_rows = own;
        self.player_rows = seat;
        self.stock_step = step == "simulate_tick";
        self.step = step;
        self.on_player = on_player;
        self.against_view = against_view;
        self.rider_waits = rider_waits;
        true
    }

    /// What follows the rows of every input goes to `native.method(behaviour, input[, tick])`. With no rows, the
    /// native is handed every input and tells the game's command itself.
    #[func]
    fn input_by(&mut self, native: Gd<Object>, method: StringName, with_tick: bool) {
        crate::calls::hit("GSSimNetPlayerWork.input_by");
        self.input_by = Some((native, method, with_tick));
    }

    /// The whole tick goes to `native.method(behaviour, tick, delta, timer_scale)`, the scale read from `scale`.
    #[func]
    fn step_by(&mut self, native: Gd<Object>, method: StringName, scale: Gd<Object>) {
        crate::calls::hit("GSSimNetPlayerWork.step_by");
        self.step_by = Some((native, method, scale));
    }

    /// The predicted player's `pull` goes to `native.method(behaviour, timer_scale)` for a behaviour whose
    /// `pull_native` is true, the scale read from `scale`.
    #[func]
    fn pull_by(&mut self, native: Gd<Object>, method: StringName, scale: Gd<Object>) {
        crate::calls::hit("GSSimNetPlayerWork.pull_by");
        self.pull_by = Some((native, method, scale));
    }

    /// A fresh or replayed command onto `behaviour` and its player. An input that is not the game's changes nothing.
    /// For a script's call; a game that asked for the tick is called through [`Self::apply_input_at`].
    #[func]
    pub(crate) fn apply_input(&self, behaviour: Gd<Object>, input: Gd<Object>) {
        crate::calls::hit("GSSimNetPlayerWork.apply_input");
        self.take(behaviour, input, 0);
    }

    /// [`Self::apply_input`] with the tick the command is for.
    #[func]
    pub(crate) fn apply_input_at(&self, behaviour: Gd<Object>, input: Gd<Object>, tick: i64) {
        crate::calls::hit("GSSimNetPlayerWork.apply_input_at");
        self.take(behaviour, input, tick);
    }

    /// One player's tick: on the authority the whole game's, on a predicting client the player's own.
    #[func]
    pub(crate) fn simulate(&self, behaviour: Gd<Object>, tick: i64, delta: f64) {
        crate::calls::hit("GSSimNetPlayerWork.simulate");
        self.run(&behaviour, tick, delta, &mut Vec::new());
    }
}

/// What the server tick and the predictor ask of a behaviour, with the names made once per pass.
#[derive(Default)]
pub(crate) struct Direct {
    names: Names,
    driven: Vec<InstanceId>,
}

static BEHAVIOUR: crate::stock::Stock = crate::stock::Stock::new(
    "gs_net_behaviour.gd",
    &["_net_apply_input", "_net_simulate"],
);
static FC_PLAYER: crate::stock::Stock =
    crate::stock::Stock::new("fc_player_net.gd", &["_net_predicts"]);

pub(crate) fn predicts(behaviour: &Gd<Object>) -> Option<bool> {
    if !FC_PLAYER.extends(behaviour) || FC_PLAYER.own(behaviour) != 0 {
        return None;
    }
    Some(
        crate::game_frame::obj(behaviour, "player")
            .and_then(|player| crate::game_frame::obj(&player, "health"))
            .is_some_and(|health| health.get("alive").booleanize()),
    )
}

impl Direct {
    fn work(&self, behaviour: &Gd<Object>) -> Option<Gd<GSSimNetPlayerWork>> {
        behaviour
            .get(&self.names.work)
            .try_to::<Gd<GSSimNetPlayerWork>>()
            .ok()
    }

    /// Whether `behaviour` names its work, which then took `input`.
    pub(crate) fn apply_input(&self, behaviour: &Gd<Object>, input: &Variant, tick: i64) -> bool {
        #[cfg(all(
            feature = "net_core",
            feature = "net_bits",
            feature = "snapshot",
            feature = "coin_grab"
        ))]
        if super::template::movement(behaviour, input) {
            return true;
        }

        let Some(work) = self.work(behaviour) else {
            return BEHAVIOUR.extends(behaviour) && BEHAVIOUR.own(behaviour) & 1 == 0;
        };
        if let Ok(input) = input.try_to::<Gd<Object>>() {
            work.bind().apply_input_at(behaviour.clone(), input, tick);
        }
        true
    }

    /// Whether `behaviour` names its work, which then ran `tick`. On the authority a game is ticked once per pass.
    pub(crate) fn simulate(&mut self, behaviour: &Gd<Object>, tick: i64, delta: f64) -> bool {
        #[cfg(all(
            feature = "net_core",
            feature = "net_bits",
            feature = "snapshot",
            feature = "coin_grab"
        ))]
        if super::template::simulate(behaviour, delta) {
            return true;
        }

        let Some(work) = self.work(behaviour) else {
            #[cfg(all(feature = "hunger", feature = "motor2d", feature = "net_bits"))]
            if super::hungry::match_tick(behaviour, tick) {
                return true;
            }
            #[cfg(feature = "vehicle")]
            if super::vehicle::simulate(behaviour) {
                return true;
            }
            return BEHAVIOUR.extends(behaviour) && BEHAVIOUR.own(behaviour) & 2 == 0;
        };
        work.bind().run(behaviour, tick, delta, &mut self.driven);
        true
    }
}
