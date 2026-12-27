//! `GSSimZzGait`: sprint and slide for Zombie Zone's stand-ins, one call after a drive has made their commands. It
//! reads each stand-in's run from the bots' memory and adds the buttons to the command its controller holds.

use godot::builtin::AnyArray;
use godot::prelude::*;
use gs_sim_survivors::{Gait, gait};
use std::collections::HashMap;

/// `GSFpsState.Mode.GROUND`.
const GROUND: i64 = 0;
/// A shorter move than this is a stand-in that is not running.
const MOVING: f32 = 0.3;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzGait {
    // Stand-in -> (its command, the buttons the bots gave it), so a command applied again starts clean.
    seen: HashMap<i64, (InstanceId, i64)>,
}

fn object(of: Variant) -> Option<Gd<Object>> {
    of.try_to().ok()
}

fn read<T: FromGodot + Default>(of: &Gd<Object>, name: &str) -> T {
    of.get(name).try_to().unwrap_or_default()
}

#[godot_api]
impl GSSimZzGait {
    #[constant]
    const API: i64 = 1;

    /// `roster` is the team, `memories` the bots' `player_id -> memory` with `last_command`, `goal` and `aiming`.
    #[func]
    fn drive(&mut self, roster: AnyArray, memories: VarDictionary) {
        crate::calls::hit("GSSimZzGait.drive");
        for entry in roster.iter_shared() {
            let Some(mut player) = object(entry) else {
                continue;
            };
            if !read::<bool>(&player, "is_bot")
                || read::<bool>(&player, "watching")
                || !player.call("is_up", &[]).booleanize()
                || player.call("is_pinned", &[]).booleanize()
            {
                continue;
            }
            let Some(memory) = memories
                .get(&player.get("player_id"))
                .and_then(|m| m.try_to::<VarDictionary>().ok())
            else {
                continue;
            };
            let Some(mut command) = memory.get("last_command").and_then(object) else {
                continue;
            };
            let Some(controller) = object(player.get("controller")) else {
                continue;
            };
            let (Some(mut state), Some(tunables)) = (
                object(controller.get("state")),
                object(controller.get("tunables")),
            ) else {
                continue;
            };
            let key = player.instance_id().to_i64();
            let buttons = match self.seen.get(&key) {
                Some(&(id, base)) if id == command.instance_id() => base,
                _ => read(&command, "buttons"),
            };
            self.seen.insert(key, (command.instance_id(), buttons));
            let movement: Vector2 = read(&command, "move");
            let aiming = memory.get("aiming").is_some_and(|a| a.booleanize());
            let goal = memory.get("goal").and_then(|g| g.try_to::<Vector3>().ok());
            let run = match goal {
                Some(goal) if !aiming && goal.is_finite() && movement.length() > MOVING => {
                    let away = goal - player.call("feet", &[]).try_to().unwrap_or(goal);
                    f64::from(Vector2::new(away.x, away.z).length())
                }
                _ => -1.0,
            };
            let out = gait(
                &Gait {
                    buttons,
                    forward: movement.y,
                    run,
                    speed: state
                        .call("horizontal_speed", &[])
                        .try_to()
                        .unwrap_or_default(),
                    sliding: state.call("is_sliding", &[]).booleanize(),
                    sprinting: read(&state, "sprinting"),
                    grounded: read::<i64>(&state, "mode") == GROUND,
                    cooling: read::<f64>(&state, "slide_cooldown_left") > 0.0,
                },
                read(&tunables, "slide_min_speed"),
            );
            command.set("buttons", &out.to_variant());
        }
    }
}
