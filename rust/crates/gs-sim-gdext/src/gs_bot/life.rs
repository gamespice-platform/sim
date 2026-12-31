//! A bot's death and its next life: what `GSBotBrain` forgets. Its goal, style and tricks reset by name, once a life.

use crate::brain::GSSimBotMind;
use crate::names::{held, names, read, write};
use crate::stock::Stock;
use godot::prelude::*;

static BRAIN: Stock = Stock::new(
    "gs_bot_brain.gd",
    &["think", "_respawned", "_forget_target", "_body_out"],
);

names!(Names {
    aim,
    forget,
    goal,
    last,
    pitch,
    reset,
    settings,
    state,
    style,
    target_id,
    tricks,
    yaw,
    body_mind = "_body_mind",
    climb = "_climb",
    heard_at = "_heard_at",
    hurt_at = "_hurt_at",
    hurt_pending_at = "_hurt_pending_at",
    last_seen_at,
    last_seen_was = "_last_seen_at",
    last_seen_pos = "_last_seen_pos",
    mem_dirty = "_mem_dirty",
    n = "_n",
    ride_reached = "_ride_reached",
    route_goal = "_route_goal",
    row_out = "_row_out",
    row_plain = "_row_plain",
    strafe = "_strafe",
    strafe_eased = "_strafe_eased",
    strafe_until = "_strafe_until",
    visible = "_visible",
    was_alive = "_was_alive",
    waypoint = "_waypoint",
});

thread_local! {
    static NAMES: Names = Names::default();
    static DEAD: StringName = StringName::from("dead");
}

type Obj = Gd<Object>;

/// Whether `brain`'s class leaves a new life to [`respawned`].
pub(crate) fn stock(brain: &Obj) -> bool {
    BRAIN.own(brain) == 0
}

/// `GSBotBrain._row_end`: no row of the last think stands any more.
pub(crate) fn row_end(brain: &mut Obj) {
    super::plain::settle(brain);
    NAMES.with(|k| {
        write(brain, &k.row_plain, false);
        brain.set(&k.row_out, &Variant::nil());
    });
}

/// `GSBotBrain._body_out`: the body's state back from the mind that stepped it.
pub(crate) fn body_out(brain: &mut Obj) {
    NAMES.with(|k| {
        let Some(mind) = held::<GSSimBotMind>(brain, &k.body_mind) else {
            return;
        };
        let row = mind.bind().body_state();
        brain.set(&k.body_mind, &Variant::nil());
        if let Some(&[strafe, until, eased]) = row.as_slice().get(4..7) {
            write(brain, &k.strafe, strafe);
            write(brain, &k.strafe_until, until);
            write(brain, &k.strafe_eased, eased);
        }
    });
}

/// `GSBotBrain._forget_target`: nobody seen, nobody aimed at.
pub(crate) fn forget_target(brain: &mut Obj) {
    NAMES.with(|k| {
        write(brain, &k.target_id, -1i64);
        write(brain, &k.visible, false);
        write(brain, &k.last_seen_pos, Vector3::INF);
        write(brain, &k.last_seen_was, f64::NEG_INFINITY);
        if let Some(mut aim) = held::<Object>(brain, &k.aim) {
            write(&mut aim, &k.target_id, -1i64);
            write(&mut aim, &k.last_seen_at, f64::NEG_INFINITY);
            if let Some(mut mind) = held::<Object>(&aim, &k.n) {
                mind.call(&k.forget, &[]);
            }
        }
        write(brain, &k.mem_dirty, true);
    });
}

/// The end of a life, whatever the last think was doing.
pub(crate) fn die(brain: &mut Obj) {
    NAMES.with(|k| write(brain, &k.was_alive, false));
    body_out(brain);
    forget_target(brain);
    NAMES.with(|k| {
        if let Some(mut tricks) = held::<Object>(brain, &k.tricks) {
            tricks.call(&k.reset, &[]);
        }
    });
}

/// `GSBotBrain._dead`: [`die`], and the intent of a dead bot in `out`.
pub(crate) fn dead(brain: &mut Obj, out: &mut Obj) {
    die(brain);
    NAMES.with(|k| {
        DEAD.with(|word| write(out, &k.state, word.clone()));
        if let Some(aim) = held::<Object>(brain, &k.aim) {
            out.set(&k.yaw, &aim.get(&k.yaw));
            out.set(&k.pitch, &aim.get(&k.pitch));
        }
        brain.set(&k.last, &out.to_variant());
    });
}

/// `GSBotBrain._respawned`: a new life starts with no target, no plan and the view the spawn gave.
pub(crate) fn respawned(brain: &mut Obj) {
    NAMES.with(|k| write(brain, &k.was_alive, true));
    body_out(brain);
    forget_target(brain);
    NAMES.with(|k| {
        write(brain, &k.waypoint, Vector3::INF);
        write(brain, &k.route_goal, Vector3::INF);
        write(brain, &k.ride_reached, -1i64);
        brain.set(&k.climb, &Variant::nil());
        write(brain, &k.heard_at, f64::NEG_INFINITY);
        write(brain, &k.hurt_at, f64::NEG_INFINITY);
        write(brain, &k.hurt_pending_at, f64::INFINITY);
        write(brain, &k.mem_dirty, true);
        if let Some(mut goal) = held::<Object>(brain, &k.goal) {
            goal.call(&k.reset, &[]);
        }
        if let Some(mut style) = held::<Object>(brain, &k.style) {
            if let Some(settings) = held::<Object>(brain, &k.settings) {
                super::style::respawn(&mut style, &settings);
            }
        }
    });
}
