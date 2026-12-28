//! `GSSimNetPlayerWork`: `_net_apply_input` and `_net_simulate` of a player behaviour whose game ticks as one. A
//! behaviour names it in `GSNetBehaviour.net_work`; the server tick and the predictor then run it without a script call
//! per player. A behaviour that names none (a script that overrides either method) is called as before.
//!
//! Still the game's, called back: `ensure_game_ticked` once a tick, and for the one predicted player its controller's
//! step and `pull`.

use godot::classes::Object;
use godot::prelude::*;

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
}

impl Default for Names {
    fn default() -> Self {
        Self {
            work: "net_work".into(),
            movement: "move".into(),
            buttons: "buttons".into(),
            player: "player".into(),
            bridge: "bridge".into(),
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
    /// Whether the game runs the step against the players as the client sees them (`step_against_view`).
    against_view: bool,
    /// Whether a riding player's command is applied without a step.
    rider_waits: bool,
    base: Base<RefCounted>,
}

impl GSSimNetPlayerWork {
    fn copy(&self, rows: &[Row], input: &Gd<Object>, movement: &Gd<Object>, target: &mut Gd<Object>) {
        for row in rows {
            let value = match row.op {
                Op::Copy => input.get(&row.source),
                Op::Quarter => {
                    let quarters = input.get(&row.source).try_to::<i64>().unwrap_or(-1);
                    let ticks = if quarters >= 0 { quarters as f64 * 0.25 } else { -1.0 };
                    ticks.to_variant()
                }
                Op::Pressed(bits) => {
                    let buttons = movement.get(&self.names.buttons).try_to::<i64>().unwrap_or(0);
                    (buttons & bits != 0).to_variant()
                }
            };
            target.set(&row.target, &value);
        }
    }

    fn predict(&self, behaviour: &Gd<Object>, player: &mut Gd<Object>, tick: i64, delta: f64) {
        let Some(mut controller) = player.get("controller").try_to::<Gd<Object>>().ok() else {
            return;
        };
        if let Ok(mut last) = behaviour.get("last_move").try_to::<Gd<Object>>() {
            let command = last.call("duplicate_command", &[]);
            controller.call("apply_command", &[command]);
        }
        if !(self.rider_waits && player.get("riding").booleanize()) {
            let args = [tick.to_variant(), delta.to_variant()];
            let mut stepped = if self.on_player { player.clone() } else { controller };
            let game = held(behaviour, &self.names.bridge)
                .filter(|_| self.against_view)
                .and_then(|bridge| bridge.get("game").try_to::<Gd<Object>>().ok());
            if let Some(mut game) = game {
                let work = Callable::from_object_method(&stepped, &self.step).bind(&args);
                game.call(
                    "step_against_view",
                    &[player.get("player_id"), tick.to_variant(), work.to_variant()],
                );
            } else {
                stepped.call(&self.step, &args);
            }
        }
        if behaviour.is_instance_valid() {
            behaviour.clone().call("pull", &[]);
        }
    }

    /// One behaviour's tick. `driven` lists the bridges that ticked their game already in this pass.
    fn run(&self, behaviour: &Gd<Object>, tick: i64, delta: f64, driven: &mut Vec<InstanceId>) {
        let Some(mut player) = held(behaviour, &self.names.player) else {
            return;
        };
        let bridge = held(behaviour, &self.names.bridge);
        if bridge.as_ref().is_some_and(|b| driven.contains(&b.instance_id())) {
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
            bridge.call("ensure_game_ticked", &[tick.to_variant()]);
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
        let (Some(own), Some(seat)) = (rows_of(&behaviour_rows), rows_of(&player_rows)) else {
            godot_error!("GSSimNetPlayerWork.setup: a row is not [target, copy|quarter|pressed, source, bits]");
            return false;
        };
        self.behaviour_rows = own;
        self.player_rows = seat;
        self.step = step;
        self.on_player = on_player;
        self.against_view = against_view;
        self.rider_waits = rider_waits;
        true
    }

    /// A fresh or replayed command onto `behaviour` and its player. An input that is not the game's changes nothing.
    #[func]
    pub(crate) fn apply_input(&self, mut behaviour: Gd<Object>, input: Gd<Object>) {
        let Some(movement) = held(&input, &self.names.movement) else {
            return;
        };
        self.copy(&self.behaviour_rows, &input, &movement, &mut behaviour);
        if self.player_rows.is_empty() {
            return;
        }
        if let Some(mut player) = held(&behaviour, &self.names.player) {
            self.copy(&self.player_rows, &input, &movement, &mut player);
        }
    }

    /// One player's tick: on the authority the whole game's, on a predicting client the player's own.
    #[func]
    pub(crate) fn simulate(&self, behaviour: Gd<Object>, tick: i64, delta: f64) {
        self.run(&behaviour, tick, delta, &mut Vec::new());
    }
}

/// What the server tick and the predictor ask of a behaviour, with the names made once per pass.
#[derive(Default)]
pub(crate) struct Direct {
    names: Names,
    driven: Vec<InstanceId>,
}

impl Direct {
    fn work(&self, behaviour: &Gd<Object>) -> Option<Gd<GSSimNetPlayerWork>> {
        behaviour.get(&self.names.work).try_to::<Gd<GSSimNetPlayerWork>>().ok()
    }

    /// Whether `behaviour` names its work, which then took `input`.
    pub(crate) fn apply_input(&self, behaviour: &Gd<Object>, input: &Variant) -> bool {
        let Some(work) = self.work(behaviour) else {
            return false;
        };
        if let Ok(input) = input.try_to::<Gd<Object>>() {
            work.bind().apply_input(behaviour.clone(), input);
        }
        true
    }

    /// Whether `behaviour` names its work, which then ran `tick`. On the authority a game is ticked once per pass.
    pub(crate) fn simulate(&mut self, behaviour: &Gd<Object>, tick: i64, delta: f64) -> bool {
        let Some(work) = self.work(behaviour) else {
            return false;
        };
        work.bind().run(behaviour, tick, delta, &mut self.driven);
        true
    }
}
