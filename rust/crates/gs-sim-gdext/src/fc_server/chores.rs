//! Walks of Fatal Contact's roster that a script used to make: the held bots' brains told to forget they stood still,
//! the motor rows rewritten for players a script wrote after the batch ran, and the riding bots' minds asked.

use godot::builtin::AnyArray;
use godot::prelude::*;

use crate::roster_tick::{field, put};

/// The admin modifier that holds a player still (`GSFpsAdminModifiers.FREEZE`).
const FREEZE: &str = "admin_freeze";

/// Fatal Contact's roster walks, one call each.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcChores {}

fn object(of: &Gd<Object>, name: &str) -> Option<Gd<Object>> {
    of.get(name).try_to::<Option<Gd<Object>>>().ok().flatten()
}

/// Whether an admin, a countdown or a match end holds this controller. The controller's own rule is asked only for one
/// with a modifier at all; nearly every player has none.
fn held_still(controller: &mut Gd<Object>) -> bool {
    crate::movement_modifiers::has(controller, &StringName::from(FREEZE))
}

fn seated(owner: &Gd<Object>) -> VarDictionary {
    owner.get("seated").try_to().unwrap_or_default()
}

/// One riding bot's row. The crew's mind, and what a bot that may no longer ride does, are the owner's own methods.
fn aboard(owner: &mut Gd<Object>, id: i64, command: &Gd<Object>, rows: &mut VarArray) {
    let Some(vehicle) = crate::fc_tick::fleet::of_player(owner, id) else {
        return;
    };
    let Ok(held) = seated(owner)
        .get(id)
        .unwrap_or_default()
        .try_to::<VarDictionary>()
    else {
        return;
    };
    let row = |look: Variant, fire: bool| varray![id, &held, &vehicle, &look, fire].to_variant();
    let Some(crew) = object(owner, "crew") else {
        rows.push(&row(Variant::nil(), false));
        return;
    };
    let rider = StringName::from(&id.to_string());
    let seat = held.get("seat").unwrap_or_default();
    let drives = object(&vehicle, "def")
        .and_then(|def| crate::vehicle_eye::seat_of(&def, &seat))
        .is_some_and(|seat| seat.get("drives").booleanize());
    let Some(mut game) = object(owner, "game") else {
        return;
    };
    let cvar = if drives {
        "bot_vehicle_drive"
    } else {
        "bot_vehicle_ride"
    };
    let instance = vehicle.get("instance_id");
    let drive = |owner: &Gd<Object>, what: &Variant| {
        if let Some(mut spawner) = object(owner, "spawner") {
            #[cfg(feature = "vehicle")]
            crate::vehicle_ride::command(&mut spawner, instance.to::<i64>(), &rider, what);
            #[cfg(not(feature = "vehicle"))]
            spawner.call("set_command", vslice![instance, rider, what]);
        }
    };
    if !game.get(cvar).booleanize() {
        // The cvar went off with the bot aboard: it gets out. A vehicle too fast or too high to leave is braked
        // meanwhile, or the last command would hold its throttle down.
        if let Some(mut player) = crate::fc_tick::who::player_of(&mut game, id) {
            #[cfg(feature = "vehicle")]
            crate::fc_tick::boarding::toggle(owner, &mut player);
            #[cfg(not(feature = "vehicle"))]
            owner.call("toggle", vslice![player]);
        }
        if drives && seated(owner).contains_key(id) {
            let mut stop = command.clone();
            if let Ok(mut stop) = stop.call("new", &[]).try_to::<Gd<Object>>() {
                stop.set("brake", &1.0f64.to_variant());
                drive(owner, &stop.to_variant());
            }
        }
        rows.push(&row(Variant::nil(), false));
        return;
    }
    let step = 1.0
        / game
            .get("tick_rate")
            .try_to_relaxed::<f64>()
            .unwrap_or(60.0);
    let Some(made) = decide(&crew, &rider, &vehicle, &seat, step) else {
        return;
    };
    if made.leave {
        if let Some(mut player) = crate::fc_tick::who::player_of(&mut game, id) {
            #[cfg(feature = "vehicle")]
            crate::fc_tick::boarding::toggle(owner, &mut player);
            #[cfg(not(feature = "vehicle"))]
            owner.call("toggle", vslice![player]);
        }
        return;
    }
    if !made.command.is_nil() {
        drive(owner, &made.command);
    }
    rows.push(&row(made.look, made.fire));
}

/// What a riding bot does this tick; `command` and `look` are nil for none.
struct Act {
    command: Variant,
    look: Variant,
    fire: bool,
    leave: bool,
}

/// The crew's mind.
#[cfg(feature = "vehicle")]
fn decide(
    crew: &Gd<Object>,
    rider: &StringName,
    vehicle: &Gd<Object>,
    seat: &Variant,
    step: f64,
) -> Option<Act> {
    let act = crate::vehicle_mind::think(crew, &rider.to_variant(), vehicle, seat, step);
    Some(Act {
        command: act.command.map_or_else(Variant::nil, |c| c.to_variant()),
        look: act.aim.map_or_else(Variant::nil, |aim| aim.to_variant()),
        fire: act.fire,
        leave: act.leave,
    })
}

/// A build without vehicles has no mind for them.
#[cfg(not(feature = "vehicle"))]
fn decide(_: &Gd<Object>, _: &StringName, _: &Gd<Object>, _: &Variant, _: f64) -> Option<Act> {
    None
}

/// Each of `players` that is held still: its brain in `minds` forgets that it pushed and did not move.
pub(crate) fn rest(players: &AnyArray, minds: &AnyArray) {
    for (player, mind) in players.iter_shared().zip(minds.iter_shared()) {
        let (Ok(player), Ok(mind)) = (player.try_to::<Gd<Object>>(), mind.try_to::<Gd<Object>>())
        else {
            continue;
        };
        let Some(mut brain) = object(&mind, "brain") else {
            continue;
        };
        let Some(mut controller) = object(&player, "controller") else {
            continue;
        };
        if held_still(&mut controller) {
            #[cfg(feature = "brain")]
            crate::gs_bot::life::ride_ended(&mut brain);
            #[cfg(not(feature = "brain"))]
            brain.call("ride_ended", &[true.to_variant()]);
        }
    }
}

#[godot_api]
impl GSSimFcChores {
    /// A bot held still pushes and does not move: its brain forgets that, or every held bot reports itself stranded.
    /// The caller sets how often.
    #[func]
    fn rest_held(&self, players: AnyArray, minds: AnyArray) {
        crate::calls::hit("GSSimFcChores.rest_held");
        rest(&players, &minds);
    }

    /// What each riding bot of `ids` does in its seat, as rows for `GSSimVehicleMatch.crew`: `[id, seat, vehicle,
    /// look, fire]`, with no look for a gun left alone. A bot that got out has none, or only a body to still. `owner`
    /// is the game's vehicle node, `command` the vehicle command's script.
    #[func]
    pub(crate) fn crew(
        &self,
        mut owner: Gd<Object>,
        ids: PackedInt64Array,
        command: Gd<Object>,
    ) -> VarArray {
        crate::calls::hit("GSSimFcChores.crew");
        let mut rows = VarArray::new();
        for &id in ids.as_slice() {
            aboard(&mut owner, id, &command, &mut rows);
        }
        rows
    }

    /// Rewrites the motor rows of the living players whose state changed since the batch ran. False when there was none.
    #[func]
    pub(crate) fn push_stale(&self, players: AnyArray) -> bool {
        crate::calls::hit("GSSimFcChores.push_stale");
        let dirty_name = StringName::from("batch_dirty");
        let mut pushed = false;
        for player in players.iter_shared() {
            let Ok(player) = player.try_to::<Gd<Object>>() else {
                continue;
            };
            let Some(controller) = object(&player, "controller") else {
                continue;
            };
            let (Some(mut state), Some(mut motor)) =
                (object(&controller, "state"), object(&controller, "motor"))
            else {
                continue;
            };
            if field::<bool>(&state, &dirty_name) != Some(true) {
                continue;
            }
            let alive = object(&player, "health").is_some_and(|h| h.get("alive").booleanize());
            let slot = motor
                .get("batch_slot")
                .try_to_relaxed::<i64>()
                .unwrap_or(-1);
            if !alive || slot < 0 || object(&motor, "batch_slot_state").as_ref() != Some(&state) {
                continue;
            }
            let Some(mut owner) = object(&motor, "batch_slot_owner") else {
                continue;
            };
            owner.call("slot_push", &[slot.to_variant(), state.get("_f")]);
            put(&mut state, &dirty_name, false);
            motor.set("batch_slot_position", &state.get("position"));
            motor.set("batch_slot_velocity", &state.get("velocity"));
            pushed = true;
        }
        pushed
    }
}
