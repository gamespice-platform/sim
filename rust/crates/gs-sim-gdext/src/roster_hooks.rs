//! Stock admission rules for Fatal Contact's roster passes. An explicit callable
//! still handles games that supply their own admission policy.
use crate::stock::Stock;
use godot::prelude::*;

static FILL: Stock = Stock::new("fc_player_sim.gd", &["pre_head", "pre_apply"]);
static CONTROLLER: Stock = Stock::new(
    "gs_fps_controller.gd",
    &[
        "apply_command",
        "previous_position",
        "has_external_velocity",
    ],
);
static TURN: Stock = Stock::new(
    "fc_player_sim.gd",
    &[
        "tick_post_head",
        "_post_tail",
        "_post_head",
        "_visit_map_volumes",
        "_volumes_send",
        "_volumes_skip",
        "fit_hitboxes_to_crouch",
    ],
);
static HEALTH: Stock = Stock::new("gs_health.gd", &["is_protected"]);
static WALK: Stock = Stock::new("fc_player_sim.gd", &["head_gate"]);
static READS: Stock = Stock::new("fc_player.gd", &["head_gate", "use_hull_world", "is_alive"]);

fn plain(player: &Gd<Object>, field: &str, hooks: &Stock) -> bool {
    player
        .get(field)
        .try_to::<Gd<Object>>()
        .is_ok_and(|object| hooks.own(&object) == 0)
}

pub(crate) fn fill(player: &Gd<Object>) -> bool {
    FILL.own(player) == 0 && plain(player, "controller", &CONTROLLER)
}

pub(crate) fn turn(player: &Gd<Object>) -> bool {
    TURN.own(player) == 0 && health(player)
}

pub(crate) fn health(player: &Gd<Object>) -> bool {
    plain(player, "health", &HEALTH)
}

pub(crate) fn walk(player: &Gd<Object>) -> bool {
    WALK.own(player) == 0
}

pub(crate) fn reads(player: &Gd<Object>) -> bool {
    READS.own(player) == 0
}

pub(crate) fn accepts(
    hook: &Callable,
    player: &Gd<Object>,
    stock: fn(&Gd<Object>) -> bool,
) -> bool {
    if hook.is_null() {
        return stock(player);
    }
    hook.call(&[player.to_variant()])
        .try_to_relaxed()
        .unwrap_or(false)
}
