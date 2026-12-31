//! One person's own turn when they are stepped alone: the command of the tick, the move, and what others ask of
//! the body: its eyes, its aim, its hull.
use super::body;
use super::net::roster::GSSimMmPlayer;
use crate::game_frame::{num, obj};
use crate::stock::Stock;
use godot::builtin::AnyDictionary;
use godot::classes::Engine;
use godot::prelude::*;
type Obj = Gd<Object>;

/// `BODY_HEIGHT` of the script.
const TALL: f64 = 1.8;
/// `GSFpsState.Mode.GROUND`.
const GROUND: i64 = 0;
const OWN_BEFORE: u32 = 1;
const OWN_MOVE: u32 = 2;
const OWN_CONTROLLER: u32 = 4;
static PLAYER: Stock = Stock::new(
    "mm_player.gd",
    &["before_tick", "move_tick", "_tick_controller"],
);
/// gs-player-controller's roster walk, one for everybody, kept on the scene tree so it goes when the tree does.
const WALK: &str = "res://addons/gs_player_controller/fp/nodes/gs_fps_roster_walk.gd";
const WALK_KEPT: &str = "mm_roster_walk";

/// The load gate over this body: settling under the cover runs it with its input off.
fn gate_open(node: &Gd<Node>) -> bool {
    static GATE: Stock = Stock::new("gs_load_gate.gd", &["is_open"]);
    let mut at = Some(node.clone());
    while let Some(node) = at {
        if node.has_meta("gs_load_gate")
            && let Ok(mut gate) = node.get_meta("gs_load_gate").try_to::<Obj>()
        {
            if GATE.own(&gate) != 0 {
                return gate.call("is_open", &[]).booleanize();
            }
            return gate.get("_state").to::<i64>() == 2;
        }
        at = node.get_parent();
    }
    true
}

/// The keys of this tick, or an empty command when they do not count. Sampled either way, so presses latched
/// meanwhile are consumed and not replayed later.
#[cfg(all(
    feature = "killview",
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon",
    feature = "present",
    feature = "volumes"
))]
fn sample(sampler: Obj, delta: f64, counts: bool) -> Option<Obj> {
    let made = crate::player_controller::sampler::sample_command(sampler, delta);
    if counts {
        made
    } else {
        crate::player_controller::drive::new_command()
    }
}
#[cfg(not(all(
    feature = "killview",
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon",
    feature = "present",
    feature = "volumes"
)))]
fn sample(mut sampler: Obj, delta: f64, counts: bool) -> Option<Obj> {
    let made = sampler
        .call("sample", &[delta.to_variant()])
        .try_to::<Obj>()
        .ok()?;
    if counts {
        return Some(made);
    }
    made.get_script()?
        .upcast::<Object>()
        .call("new", &[])
        .try_to()
        .ok()
}

/// The command of this tick. False when the body does not move in it.
fn before(player: &Obj, delta: f64) -> bool {
    let Ok(node) = player.clone().try_cast::<Node>() else {
        return false;
    };
    let inside = node.is_inside_tree();
    // The world steps this by name, so a body the load gate froze is skipped here.
    if inside && !node.can_process() {
        return false;
    }
    if let Some(sampler) = obj(player, "sampler")
        && let Some(controller) = obj(player, "controller")
    {
        let counts = (!inside || gate_open(&node)) && !player.get("input_off").booleanize();
        if let Some(command) = sample(sampler, delta, counts) {
            crate::controller_turn::give(&controller, &command.to_variant());
        }
    }
    true
}

fn walker() -> Option<Obj> {
    let mut tree = Engine::singleton().get_main_loop()?;
    if !tree.has_meta(WALK_KEPT) {
        // Null is kept too: an addon without the walk is looked for once.
        let made = godot::tools::try_load::<Script>(WALK).map_or_else(
            |_| Variant::nil(),
            |script| {
                let mut script = script.upcast::<Object>();
                script.call("new", &[])
            },
        );
        if made.is_nil() {
            tree.set_meta(WALK_KEPT, &false.to_variant());
        } else {
            tree.set_meta(WALK_KEPT, &made);
        }
    }
    tree.get_meta(WALK_KEPT).try_to().ok()
}

/// Whether a toy throws them this tick; when none does, the controller is told not to ask again.
fn thrown(controller: &mut Obj, tick: i64) -> bool {
    let (Ok(launcher), Some(state)) = (
        controller.get("launcher").try_to::<Callable>(),
        obj(controller, "state"),
    ) else {
        return false;
    };
    if !launcher.is_valid() || state.get("mode").to::<i64>() != GROUND {
        return false;
    }
    let out = launcher.call(&[state.get("position"), state.get("velocity")]);
    if out.try_to::<AnyDictionary>().is_ok_and(|d| !d.is_empty()) {
        return true;
    }
    controller.set("_unthrown_tick", &tick.to_variant());
    false
}

#[cfg(all(
    feature = "killview",
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon",
    feature = "present"
))]
fn walked(walk: Obj, controller: &Obj, tick: i64, delta: f64) -> bool {
    crate::player_controller::drive::walk_one(walk, controller.clone(), tick, delta)
}
#[cfg(not(all(
    feature = "killview",
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon",
    feature = "present"
)))]
fn walked(_walk: Obj, _controller: &Obj, _tick: i64, _delta: f64) -> bool {
    false
}

/// The controller's tick: through the roster walk while `native_player_walk` is on, or its own. Its own too on a tick
/// a toy throws them, and for a controller script that extends this game's, whose hooks may do anything.
fn controller_tick(player: &Obj, tick: i64, delta: f64) {
    let Some(mut controller) = obj(player, "controller") else {
        return;
    };
    let walking = obj(player, "config").is_some_and(|c| c.get("native_player_walk").booleanize())
        && controller.get_script().is_some_and(|script| {
            script
                .get_path()
                .to_string()
                .ends_with("/mm_controller.gd")
        });
    if walking
        && let Some(mut walk) = walker()
        && !thrown(&mut controller, tick)
    {
        if walked(walk.clone(), &controller, tick, delta) {
            return;
        }
        let own = walk.get("own_ticks").to::<i64>() + 1;
        walk.set("own_ticks", &own.to_variant());
    }
    crate::controller_turn::tick(&controller, tick, delta);
}

/// The movement, and the body on its feet.
fn moved(player: &mut Obj, tick: i64, delta: f64) {
    if PLAYER.own(player) & OWN_CONTROLLER != 0 {
        player.call("_tick_controller", vslice![tick, delta]);
    } else {
        controller_tick(player, tick, delta);
    }
    if let Some(state) = state(player) {
        player.set("global_position", &state.get("position"));
    }
}

fn state(player: &Obj) -> Option<Obj> {
    obj(player, "controller").and_then(|c| obj(&c, "state"))
}

#[godot_api(secondary)]
impl GSSimMmPlayer {
    /// One simulated tick, on the server and offline; a client predicts through its behaviour.
    #[func(gd_self)]
    fn simulate(this: Gd<Self>, tick: i64, delta: f64) {
        let mut player = this.upcast::<Object>();
        let own = PLAYER.own(&player);
        let moves = if own & OWN_BEFORE != 0 {
            player.call("before_tick", vslice![delta]).booleanize()
        } else {
            before(&player, delta)
        };
        if !moves {
            return;
        }
        if own & OWN_MOVE != 0 {
            player.call("move_tick", vslice![tick, delta]);
        } else {
            moved(&mut player, tick, delta);
        }
    }

    #[func(gd_self)]
    fn before_tick(this: Gd<Self>, delta: f64) -> bool {
        before(&this.upcast(), delta)
    }

    #[func(gd_self)]
    fn move_tick(this: Gd<Self>, tick: i64, delta: f64) {
        moved(&mut this.upcast(), tick, delta);
    }

    #[func(gd_self)]
    fn _tick_controller(this: Gd<Self>, tick: i64, delta: f64) {
        controller_tick(&this.upcast(), tick, delta);
    }

    // An override of the next four that calls its parent lands here, so none of them asks for the override.

    /// Where this player's eyes are.
    #[func(gd_self)]
    fn eye_position(this: Gd<Self>) -> Vector3 {
        state(&this.upcast()).map_or(Vector3::ZERO, |state| {
            state.get("position").to::<Vector3>()
                + Vector3::new(0.0, body::stock_eye_height(&state) as f32, 0.0)
        })
    }

    /// Which way they are looking, as a unit vector: from yaw and pitch, never a camera.
    #[func(gd_self)]
    fn aim_direction(this: Gd<Self>) -> Vector3 {
        state(&this.upcast()).map_or(Vector3::FORWARD, |state| body::stock_aim(&state))
    }

    /// The hull's height now.
    #[func(gd_self)]
    fn hull_height(this: Gd<Self>) -> f64 {
        obj(&this.upcast(), "controller")
            .and_then(|c| obj(&c, "tunables"))
            .map_or(TALL, |t| num(&t, "stand_height"))
    }

    #[func(gd_self)]
    fn is_alive(this: Gd<Self>) -> bool {
        body::stock_alive(&this.upcast())
    }
}
