//! `GSSimFpsControllerTick`: gs-player-controller's `GSFpsController.begin_tick` and `end_tick`, and the pieces of them the
//! batch loops share: the ability gate, the repeated command, the collider, the change report, the event row, the edges
//! and the run statistics.
//!
//! A method a game's own controller overrides is called there; the stock ones are answered here. Nothing is borrowed while
//! a hook or a signal handler runs, so either may tick a controller again.

use std::cell::RefCell;
use std::time::Instant;

use godot::classes::{CapsuleShape3D, GDScript, Node3D, RefCounted, ResourceLoader};
use godot::prelude::*;

use crate::names::{held, names, read, write};
use crate::stock::Stock;

type Object3 = Gd<Object>;

const COMMAND: &str = "res://addons/gs_player_controller/fp/core/gs_fps_command.gd";
/// `GSFpsController.Drive.REMOTE`, `GSFpsState.Mode.GROUND` and `AIR`.
const DRIVE_REMOTE: i64 = 2;
const GROUND: i64 = 0;
const AIR: i64 = 1;
/// Columns of `GSFpsState._f`.
const Y: usize = 1;
const VELOCITY: usize = 3;
const VY: usize = 4;
const MODE: usize = 9;
const YAW: usize = 12;
const BUTTONS: usize = 13;
const SLIDE: usize = 17;
const WALL_RUN: usize = 22;
const CROUCH: usize = 30;
/// The columns `_before_f` keeps.
const BEFORE: [usize; 6] = [MODE, Y, VY, CROUCH, SLIDE, WALL_RUN];
/// `GSFpsMotor.EVENTS_KNOWN` and the change bits beside it.
const EVENTS_KNOWN: i64 = 64;
const EVENT_MODE: i64 = 128;
const EVENT_Y: i64 = 256;
const EVENT_SLIDE: i64 = 512;
const EVENT_WALL_RUN: i64 = 1024;
/// `GSFpsTickEvents.IN` and its side bits.
const EVENT_IN: usize = crate::roster_tick_end::EVENT_IN;
const SIDE_SURFACE: i64 = 1;
const SIDE_MODIFIERS: i64 = 2;
const SIDE_SIMULATED: i64 = 4;
/// `GSFpsStats.PERFECT_WINDOW_TICKS`.
const PERFECT_WINDOW: i64 = 10;
/// `GSFpsController.phase_us` has this many phases; the last is the node's write.
const PHASES: usize = 8;
const PUBLISH: usize = 7;

static OWN: Stock = Stock::new(
    "gs_fps_controller.gd",
    &[
        "_gate_abilities",
        "_repeat_command",
        "_accept_command",
        "_on_pre_simulate",
        "_consume_external_velocity",
        "_publish",
        "_apply_collider",
        "_report_changes",
        "_record_event_row",
        "_emit_early_edges",
        "_emit_late_edges",
        "_on_post_simulate",
    ],
);
const GATE: u32 = 1;
const REPEAT: u32 = 1 << 1;
const ACCEPT: u32 = 1 << 2;
const PRE: u32 = 1 << 3;
const CONSUME: u32 = 1 << 4;
const PLACE: u32 = 1 << 5;
const COLLIDER: u32 = 1 << 6;
const REPORT: u32 = 1 << 7;
const RECORD: u32 = 1 << 8;
const EARLY: u32 = 1 << 9;
const LATE: u32 = 1 << 10;
const POST: u32 = 1 << 11;

static MOTOR: Stock = Stock::new(
    "gs_fps_motor.gd",
    &["batch_events_begin", "batch_events_take", "modifier_at"],
);
const EVENTS_BEGIN: u32 = 1;
const EVENTS_TAKE: u32 = 1 << 1;
const MODIFIER_AT: u32 = 1 << 2;

static STATS: Stock = Stock::new("gs_fps_stats.gd", &["observe"]);

names!(Keys {
    // The controller.
    started = "_started", drive, state, motor, tunables, body, stats, observe_stats, allow_noclip, current_command,
    gate_abilities = "_gate_abilities", repeat_command = "_repeat_command", accept_command = "_accept_command",
    pre = "_on_pre_simulate", post = "_on_post_simulate", consume = "_consume_external_velocity", place = "_publish",
    apply_collider = "_apply_collider", report_changes = "_report_changes", record_row = "_record_event_row",
    early = "_emit_early_edges", late = "_emit_late_edges", step_up = "_step_up", turn = "_view_turn",
    position_two_back = "_position_two_back", previous_state = "_previous_state", before_f = "_before_f",
    before_surface = "_before_surface", before_launches = "_before_launches", before_dashes = "_before_dashes",
    before_wall_jumps = "_before_wall_jumps", external_velocity = "_external_velocity", replaying = "_replaying",
    own_tick = "_tick", body_node = "_body_node", capsule = "_capsule", collider = "_collider", event_rows, event_entity,
    ev_side = "_ev_side", ev_surface_from = "_ev_surface_from", ev_surface_to = "_ev_surface_to",
    ev_added = "_ev_added", ev_removed = "_ev_removed", last_modifiers = "_last_modifiers",
    stats_previous = "_stats_previous",
    key_crouch = "_key_crouch", key_stand = "_key_stand", key_crouched = "_key_crouched", key_radius = "_key_radius",
    key_capsule = "_key_capsule", sent_height = "_sent_height", held_height = "_held_height",
    sent_radius = "_sent_radius", held_radius = "_held_radius", sent_centre = "_sent_centre",
    held_centre = "_held_centre",
    // Its signals.
    mode_changed, landed, jumped, crouch_changed, slide_changed, launched, dashed, wall_jumped, wall_run_changed,
    surface_changed, modifier_added, modifier_removed, simulated,
    // The motor.
    launches, dashes, wall_jumps, view_turn, batch_events_begin, batch_events_take, batch_events, tick_events,
    batch_before, batch_events_allowed, batch_slot, perf_caches, modifier_at, modifier_order = "_modifier_order",
    modifier_defs, id,
    // The state.
    f = "_f", position, velocity, mode, time_since_grounded, crouch_fraction, surface, modifiers, airborne_time,
    batch_dirty, ground_ticks,
    // The tunables.
    can_noclip, collision_mask, step_height, stand_height, crouch_height, radius,
    // A command.
    new, buttons, yaw, pitch, moved = "move",
    // The event table.
    slots_ready, record_slot, mark_side, rows, side, row_count,
    // The statistics.
    observe, ticks, jumps, perfect_jumps, measured_jumps, strafes, sync_measures, sync_hits, max_speed, max_jump_speed,
    speed_sum = "_speed_sum", last_strafe = "_last_strafe", last_yaw = "_last_yaw", had_yaw = "_had_yaw",
    was_grounded = "_was_grounded",
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

fn columns(state: &Object3, k: &Keys) -> Option<PackedFloat64Array> {
    let f: PackedFloat64Array = read(state, &k.f);
    (f.len() > CROUCH).then_some(f)
}

fn feet(f: &[f64]) -> Vector3 {
    Vector3::new(f[0] as f32, f[1] as f32, f[2] as f32)
}

/// `GSFpsController._gate_abilities`.
pub(crate) fn gate(c: &Object3) {
    KEYS.with(|k| {
        let Some(mut tunables) = held::<Object>(c, &k.tunables) else {
            return;
        };
        if read::<bool>(&tunables, &k.can_noclip) && !read::<bool>(c, &k.allow_noclip) {
            write(&mut tunables, &k.can_noclip, false);
        }
    });
}

/// A new command that holds `buttons` and looks where the state looks.
fn command(state: &Object3, repeats: bool) -> Variant {
    KEYS.with(|k| {
        let made = ResourceLoader::singleton()
            .load(COMMAND)
            .and_then(|r| r.try_cast::<GDScript>().ok())
            .and_then(|mut s| s.call(&k.new, &[]).try_to::<Object3>().ok());
        let Some(mut made) = made else {
            godot_error!("[GameSpice Sim] {COMMAND} does not make a command");
            return Variant::nil();
        };
        if let Some(f) = columns(state, k) {
            if repeats {
                write(&mut made, &k.buttons, f[BUTTONS] as i64);
            }
            write(&mut made, &k.yaw, f[YAW]);
        }
        made.set(&k.pitch, &state.get(&k.pitch));
        made.to_variant()
    })
}

/// `GSFpsController._repeat_command`: movement is dropped but buttons are kept, so a held crouch stays held through a
/// dropped packet and nobody walks off a ledge on a direction they may have released.
pub(crate) fn repeated(c: &Object3) -> Variant {
    KEYS.with(|k| {
        held::<Object>(c, &k.state).map_or_else(Variant::nil, |state| command(&state, true))
    })
}

/// `GSFpsController._consume_external_velocity`.
pub(crate) fn consume(c: &mut Object3, state: &mut Object3, replaying: bool) {
    KEYS.with(|k| {
        let push: Vector3 = read(c, &k.external_velocity);
        if push == Vector3::ZERO || replaying {
            return;
        }
        let now: Vector3 = read(state, &k.velocity);
        write(state, &k.velocity, now + push);
        if push.y > 0.0 {
            write(state, &k.mode, AIR);
            write(state, &k.time_since_grounded, 1000.0);
        }
        write(c, &k.external_velocity, Vector3::ZERO);
    });
}

/// `GSFpsMotor.batch_events_begin`; `hooked`: the controller's class has its own `_on_pre_simulate`.
pub(crate) fn events_begin(c: &Object3, motor: &mut Object3, hooked: bool) {
    KEYS.with(|k| {
        let external = c.get(&k.external_velocity);
        if MOTOR.own(motor) & EVENTS_BEGIN != 0 {
            let _ = motor.call(
                &k.batch_events_begin,
                &[c.get_script().to_variant(), external],
            );
            return;
        }
        write(motor, &k.batch_events, 0i64);
        write(motor, &k.tick_events, 0i64);
        write(motor, &k.batch_before, false);
        let still = external.try_to::<Vector3>().unwrap_or_default() == Vector3::ZERO;
        write(motor, &k.batch_events_allowed, !hooked && still);
    });
}

/// Whether the controller's class overrides `_on_pre_simulate`.
pub(crate) fn hooks_pre(c: &Object3) -> bool {
    OWN.own(c) & PRE != 0
}

/// `GSFpsController._apply_collider`: the shape and the node are written only when they differ, and read only when what
/// they follow changed. Both hold 32-bit floats, so what was last written and what it read back as is kept.
pub(crate) fn collider(c: &mut Object3, state: &Object3) {
    KEYS.with(|k| {
        let Some(mut capsule) = held::<CapsuleShape3D>(c, &k.capsule) else {
            return;
        };
        let Some(tunables) = held::<Object>(c, &k.tunables) else {
            return;
        };
        let crouch: f64 = read(state, &k.crouch_fraction);
        let stand: f64 = read(&tunables, &k.stand_height);
        let crouched: f64 = read(&tunables, &k.crouch_height);
        let radius: f64 = read(&tunables, &k.radius);
        let known = |name: &StringName, now: f64| read::<f64>(c, name) == now;
        if known(&k.key_crouch, crouch)
            && known(&k.key_stand, stand)
            && known(&k.key_crouched, crouched)
            && known(&k.key_radius, radius)
            && c.get(&k.key_capsule) == capsule.to_variant()
        {
            return;
        }
        write(c, &k.key_crouch, crouch);
        write(c, &k.key_stand, stand);
        write(c, &k.key_crouched, crouched);
        write(c, &k.key_radius, radius);
        c.set(&k.key_capsule, &capsule.to_variant());

        let height = stand + (crouched - stand) * crouch.clamp(0.0, 1.0);
        let tall = height.max(radius * 2.0);
        let due = |c: &Object3, now: f64, to: f64, sent: &StringName, kept: &StringName| {
            now != to && !(to == read::<f64>(c, sent) && now == read::<f64>(c, kept))
        };
        if due(
            c,
            f64::from(capsule.get_height()),
            tall,
            &k.sent_height,
            &k.held_height,
        ) {
            capsule.set_height(tall as f32);
            write(c, &k.sent_height, tall);
            write(c, &k.held_height, f64::from(capsule.get_height()));
        }
        if due(
            c,
            f64::from(capsule.get_radius()),
            radius,
            &k.sent_radius,
            &k.held_radius,
        ) {
            capsule.set_radius(radius as f32);
            write(c, &k.sent_radius, radius);
            write(c, &k.held_radius, f64::from(capsule.get_radius()));
        }
        if let Some(mut node) = held::<Node3D>(c, &k.collider) {
            // The collider's origin is its centre and the body's is its feet.
            let centre = height * 0.5;
            let mut at = node.get_position();
            if due(c, f64::from(at.y), centre, &k.sent_centre, &k.held_centre) {
                at.y = centre as f32;
                node.set_position(at);
                write(c, &k.sent_centre, centre);
                write(c, &k.held_centre, f64::from(node.get_position().y));
            }
        }
    });
}

/// The id of the modifier at `index` of the motor's order; `None` when it has none there.
fn modifier_id(motor: &mut Object3, index: i32, k: &Keys) -> Option<StringName> {
    let definition = if MOTOR.own(motor) & MODIFIER_AT != 0 {
        motor.call(&k.modifier_at, &[index.to_variant()])
    } else {
        let order = motor.get(&k.modifier_order);
        let order = order.try_to::<Array<StringName>>().ok()?;
        let id = order.get(usize::try_from(index).ok()?)?;
        crate::any_dict::read(motor.get(&k.modifier_defs).try_to().ok()?).get(&id.to_variant())?
    };
    let definition = definition.try_to::<Option<Object3>>().ok().flatten()?;
    Some(read(&definition, &k.id))
}

/// `GSFpsController._report_changes`: one edge per surface and modifier change, held in the controller's side fields while it
/// has an event table. The modifiers are compared with a baseline that lasts across ticks: one applied between ticks is
/// already there when the next starts.
pub(crate) fn report(c: &mut Object3, before_crouched: bool, before_surface: &StringName) {
    KEYS.with(|k| {
        let (Some(state), Some(mut motor)) =
            (held::<Object>(c, &k.state), held::<Object>(c, &k.motor))
        else {
            return;
        };
        let crouched = columns(&state, k).is_some_and(|f| f[CROUCH] > 0.001);
        if crouched != before_crouched {
            c.emit_signal(&k.crouch_changed, &[crouched.to_variant()]);
        }
        let holds = !c.get(&k.event_rows).is_nil();
        let surface: StringName = read(&state, &k.surface);
        if surface != *before_surface {
            if holds {
                write(c, &k.ev_surface_from, before_surface.clone());
                write(c, &k.ev_surface_to, surface);
                let side: i64 = read(c, &k.ev_side);
                write(c, &k.ev_side, side | SIDE_SURFACE);
            } else {
                c.emit_signal(
                    &k.surface_changed,
                    &[before_surface.to_variant(), surface.to_variant()],
                );
            }
        }
        let now: Array<Vector2i> = read(&state, &k.modifiers);
        let before: Array<Vector2i> = read(c, &k.last_modifiers);
        if now == before {
            return;
        }
        let now = now.duplicate_shallow();
        write(c, &k.last_modifiers, now.clone());
        let new_in = |of: &Array<Vector2i>, than: &Array<Vector2i>| -> Vec<i32> {
            let indices = of.iter_shared().map(|e| e.x);
            indices
                .filter(|&x| !than.iter_shared().any(|e| e.x == x))
                .collect()
        };
        let mut any = false;
        for (indices, list, signal) in [
            (new_in(&now, &before), &k.ev_added, &k.modifier_added),
            (new_in(&before, &now), &k.ev_removed, &k.modifier_removed),
        ] {
            let mut ids: Array<StringName> = if holds { read(c, list) } else { Array::new() };
            ids.clear();
            for index in indices {
                let Some(id) = modifier_id(&mut motor, index, k) else {
                    continue;
                };
                if holds {
                    ids.push(&id);
                    any = true;
                } else {
                    c.emit_signal(signal, &[id.to_variant()]);
                }
            }
        }
        if any {
            let side: i64 = read(c, &k.ev_side);
            write(c, &k.ev_side, side | SIDE_MODIFIERS);
        }
    });
}

fn bits(f: &[f64]) -> f64 {
    f64::from(u8::from(f[0] > 0.001) | u8::from(f[1] >= 0.0) << 1 | u8::from(f[2] >= 0.0) << 2)
}

fn single(v: f64) -> f64 {
    f64::from(v as f32)
}

/// `GSFpsController._record_event_row`: this tick's before and after as a row of the event table.
pub(crate) fn record(c: &Object3, events: &mut Object3) {
    KEYS.with(|k| {
        let (Some(state), Some(motor)) = (held::<Object>(c, &k.state), held::<Object>(c, &k.motor))
        else {
            return;
        };
        let was: PackedFloat64Array = read(c, &k.before_f);
        let Some(f) = columns(&state, k).filter(|_| was.len() > CROUCH) else {
            return;
        };
        let (f, was) = (f.as_slice(), was.as_slice());
        let step = held::<Object>(c, &k.tunables).map_or(0.0, |t| read::<f64>(&t, &k.step_height));
        let tally = |of: &Object3, name: &StringName| read::<i64>(of, name) as f64;
        let row: [f64; EVENT_IN] = [
            tally(c, &k.event_entity),
            f64::from(u8::from(read::<bool>(c, &k.replaying))),
            step,
            was[MODE].trunc(),
            single(was[Y]),
            single(was[VY]),
            bits(&[was[CROUCH], was[SLIDE], was[WALL_RUN]]),
            tally(c, &k.before_launches),
            tally(c, &k.before_dashes),
            tally(c, &k.before_wall_jumps),
            f[MODE].trunc(),
            single(f[Y]),
            single(f[VY]),
            bits(&[f[CROUCH], f[SLIDE], f[WALL_RUN]]),
            tally(&motor, &k.launches),
            tally(&motor, &k.dashes),
            tally(&motor, &k.wall_jumps),
            read(&motor, &k.view_turn),
        ];
        let mut rows: PackedFloat64Array = read(events, &k.rows);
        let mut side: PackedInt32Array = read(events, &k.side);
        // The table lets go of its arrays meanwhile, so neither is copied to be written.
        write(events, &k.rows, PackedFloat64Array::new());
        write(events, &k.side, PackedInt32Array::new());
        let at = read::<i64>(events, &k.row_count) as usize;
        let end = (at + 1) * EVENT_IN;
        if rows.len() < end {
            rows.resize((rows.len() * 2).max(end));
        }
        if side.len() <= at {
            side.resize((side.len() * 2).max(at + 1));
        }
        rows.as_mut_slice()[at * EVENT_IN..end].copy_from_slice(&row);
        side.as_mut_slice()[at] = 0;
        write(events, &k.rows, rows);
        write(events, &k.side, side);
        write(events, &k.row_count, at as i64 + 1);
    });
}

/// `GSFpsStats.observe`: one simulated tick folded into a run's statistics.
pub(crate) fn observe(stats: &mut Object3, state: &Object3, command: &Object3) {
    KEYS.with(|k| {
        let Some(f) = columns(state, k) else {
            return;
        };
        let up = |of: &mut Object3, name: &StringName| {
            let now: i64 = read(of, name);
            write(of, name, now + 1);
        };
        let top = |of: &mut Object3, name: &StringName, to: f64| {
            let now: f64 = read(of, name);
            write(of, name, if now > to { now } else { to });
        };
        up(stats, &k.ticks);
        let speed = f64::from(Vector2::new(f[VELOCITY] as f32, f[VELOCITY + 2] as f32).length());
        let sum: f64 = read(stats, &k.speed_sum);
        write(stats, &k.speed_sum, sum + speed);
        top(stats, &k.max_speed, speed);

        // Detected from the state transition, not the button: a refused press is not a jump.
        let grounded = f[MODE] as i64 == GROUND;
        if !grounded && f[VY] as f32 > 0.0 && read::<bool>(stats, &k.was_grounded) {
            up(stats, &k.jumps);
            top(stats, &k.max_jump_speed, speed);
            // The count before this tick's leap: 1 means the player touched down on this very tick.
            let ground: i64 = read(state, &k.ground_ticks);
            if ground <= PERFECT_WINDOW {
                up(stats, &k.measured_jumps);
                if ground <= 1 {
                    up(stats, &k.perfect_jumps);
                }
            }
        }

        let side = f64::from(read::<Vector2>(command, &k.moved).x);
        let strafe = i64::from(side > 0.01) - i64::from(side < -0.01);
        if strafe != 0 && strafe != read::<i64>(stats, &k.last_strafe) {
            up(stats, &k.strafes);
        }
        let yaw: f64 = read(command, &k.yaw);
        if !grounded && strafe != 0 && read::<bool>(stats, &k.had_yaw) {
            up(stats, &k.sync_measures);
            // The shortest signed turn. Yaw is counter-clockwise about +Y, so turning right is decreasing yaw.
            let turn = godot::global::wrapf(yaw - read::<f64>(stats, &k.last_yaw), -180.0, 180.0);
            if turn.abs() > 0.0001 && (turn < 0.0) == (strafe > 0) {
                up(stats, &k.sync_hits);
            }
        }
        write(stats, &k.last_strafe, strafe);
        write(stats, &k.last_yaw, yaw);
        write(stats, &k.had_yaw, true);
        write(stats, &k.was_grounded, grounded);
    });
}

/// The controller's statistics of a tick that is no replay, and the command they compare the next one with.
pub(crate) fn watch(c: &mut Object3, state: &Object3, motor: &Object3, delta: f64) {
    KEYS.with(|k| {
        if !read::<bool>(c, &k.observe_stats) {
            return;
        }
        let Some(command) = held::<Object>(c, &k.current_command) else {
            return;
        };
        let previous = c.get(&k.stats_previous);
        if let Some(mut stats) = held::<Object>(c, &k.stats) {
            tell_stats(&mut stats, state, &command, &previous, delta);
        }
        // Only whether there was a previous command is asked, so with `perf_caches` one object is kept.
        if previous.is_nil() || !read::<bool>(motor, &k.perf_caches) {
            c.set(&k.stats_previous, &crate::command_copy::of(&command));
        }
    });
}

/// `stats.observe`, by the game's own class when it has one.
pub(crate) fn tell_stats(
    stats: &mut Object3,
    state: &Object3,
    command: &Object3,
    previous: &Variant,
    delta: f64,
) {
    if STATS.own(stats) != 0 {
        let args = [
            state.to_variant(),
            command.to_variant(),
            previous.clone(),
            delta.to_variant(),
        ];
        KEYS.with(|k| {
            let _ = stats.call(&k.observe, &args);
        });
    } else {
        observe(stats, state, command);
    }
}

/// Whether the tick may have changed what `bit` stands for (`GSFpsMotor.may_change`).
fn may(motor: &Object3, bit: i64, k: &Keys) -> bool {
    let told: i64 = read(motor, &k.tick_events);
    told == 0 || told & bit != 0
}

/// `GSFpsController._emit_early_edges`: mode, landing, jump and step.
fn early(c: &mut Object3, k: &Keys) {
    let (Some(state), Some(motor)) = (held::<Object>(c, &k.state), held::<Object>(c, &k.motor))
    else {
        return;
    };
    let was: PackedFloat64Array = read(c, &k.before_f);
    if was.len() <= CROUCH {
        return;
    }
    let before = was[MODE] as i64;
    let mode = |state: &Object3| read::<i64>(state, &k.mode);
    // A handler may write the state, so it is read again after each signal.
    if may(&motor, EVENT_MODE, k) && before != mode(&state) {
        c.emit_signal(
            &k.mode_changed,
            &[before.to_variant(), mode(&state).to_variant()],
        );
        let now = mode(&state);
        if now == GROUND && before == AIR {
            c.emit_signal(&k.landed, &[single(was[VY]).abs().to_variant()]);
        } else if now == AIR && before == GROUND && read::<Vector3>(&state, &k.velocity).y > 0.0 {
            c.emit_signal(&k.jumped, &[]);
        }
    }
    // A grounded tick that gained height is a stair step, not a jump: the view absorbs it.
    if may(&motor, EVENT_Y, k) && mode(&state) == GROUND {
        let gained = f64::from(read::<Vector3>(&state, &k.position).y) - single(was[Y]);
        let step = held::<Object>(c, &k.tunables).map_or(0.0, |t| read::<f64>(&t, &k.step_height));
        if gained > 0.001 && gained <= step + 0.01 {
            super::batch_loop::step_up(c, gained);
        }
    }
}

/// `GSFpsController._emit_late_edges`: slide, launch, dash, wall jump, wall run and view turn.
fn late(c: &mut Object3, k: &Keys) {
    let (Some(state), Some(motor)) = (held::<Object>(c, &k.state), held::<Object>(c, &k.motor))
    else {
        return;
    };
    let was: PackedFloat64Array = read(c, &k.before_f);
    if was.len() <= CROUCH {
        return;
    }
    let runs = |column: usize| columns(&state, k).is_some_and(|f| f[column] >= 0.0);
    if may(&motor, EVENT_SLIDE, k) && runs(SLIDE) != (was[SLIDE] >= 0.0) {
        c.emit_signal(&k.slide_changed, &[runs(SLIDE).to_variant()]);
    }
    for (now, before, signal) in [
        (&k.launches, &k.before_launches, &k.launched),
        (&k.dashes, &k.before_dashes, &k.dashed),
        (&k.wall_jumps, &k.before_wall_jumps, &k.wall_jumped),
    ] {
        if read::<i64>(&motor, now) != read::<i64>(c, before) {
            c.emit_signal(signal, &[]);
        }
    }
    if may(&motor, EVENT_WALL_RUN, k) && runs(WALL_RUN) != (was[WALL_RUN] >= 0.0) {
        c.emit_signal(&k.wall_run_changed, &[runs(WALL_RUN).to_variant()]);
    }
    let turn: f64 = read(&motor, &k.view_turn);
    if turn != 0.0 {
        super::batch_loop::turn(c, turn);
    }
}

/// The phases of a timed tick.
struct Clock(Option<Instant>);

impl Clock {
    fn new(timed: bool) -> Self {
        Self(timed.then(Instant::now))
    }

    fn lap(&mut self, laps: &RefCell<[i64; PHASES]>, phase: usize) {
        if let Some(at) = &mut self.0 {
            laps.borrow_mut()[phase] += at.elapsed().as_micros() as i64;
            *at = Instant::now();
        }
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFpsControllerTick {
    #[init(val = RefCell::new([0; PHASES]))]
    laps: RefCell<[i64; PHASES]>,
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimFpsControllerTick {
    /// `GSFpsController.begin_tick` of `controller`; false when the tick does not run. `timed`: fills [`Self::laps`].
    #[func]
    pub(crate) fn begin(
        &self,
        mut controller: Gd<Object>,
        tick: i64,
        delta: f64,
        timed: bool,
    ) -> bool {
        crate::calls::hit("GSSimFpsControllerTick.begin");
        KEYS.with(|k| self.begin_with(k, &mut controller, tick, delta, timed))
            .is_some()
    }

    /// `GSFpsController.end_tick` of `controller`.
    #[func]
    pub(crate) fn end(&self, mut controller: Gd<Object>, tick: i64, delta: f64, timed: bool) {
        crate::calls::hit("GSSimFpsControllerTick.end");
        KEYS.with(|k| {
            let _ = self.end_with(k, &mut controller, tick, delta, timed);
        });
    }

    /// Microseconds per phase since the last call, in `GSFpsController.phase_us`' order (the motor's stays 0).
    #[func]
    fn laps(&self) -> PackedInt64Array {
        crate::calls::hit("GSSimFpsControllerTick.laps");
        PackedInt64Array::from(self.laps.replace([0; PHASES]))
    }

    /// The stock `_gate_abilities`.
    #[func]
    fn gate(&self, controller: Gd<Object>) {
        crate::calls::hit("GSSimFpsControllerTick.gate");
        gate(&controller);
    }

    /// The stock `_repeat_command`.
    #[func]
    fn repeated(&self, controller: Gd<Object>) -> Variant {
        crate::calls::hit("GSSimFpsControllerTick.repeated");
        repeated(&controller)
    }

    /// The stock `_consume_external_velocity`.
    #[func]
    fn consume(&self, mut controller: Gd<Object>, mut state: Gd<Object>, replaying: bool) {
        crate::calls::hit("GSSimFpsControllerTick.consume");
        consume(&mut controller, &mut state, replaying);
    }

    /// The stock `_publish`: the body node where the state is, and its collider.
    #[func]
    fn publish(&self, mut controller: Gd<Object>) {
        crate::calls::hit("GSSimFpsControllerTick.publish");
        KEYS.with(|k| self.place(k, &mut controller, false));
    }

    /// The stock `_apply_collider`.
    #[func]
    fn collider(&self, mut controller: Gd<Object>, state: Gd<Object>) {
        crate::calls::hit("GSSimFpsControllerTick.collider");
        collider(&mut controller, &state);
    }

    /// The stock `_report_changes`.
    #[func]
    fn report(
        &self,
        mut controller: Gd<Object>,
        before_crouched: bool,
        before_surface: StringName,
    ) {
        crate::calls::hit("GSSimFpsControllerTick.report");
        report(&mut controller, before_crouched, &before_surface);
    }

    /// The stock `_record_event_row`.
    #[func]
    fn record(&self, controller: Gd<Object>, mut events: Gd<Object>) {
        crate::calls::hit("GSSimFpsControllerTick.record");
        record(&controller, &mut events);
    }

    /// The stock `_emit_early_edges`.
    #[func]
    fn early_edges(&self, mut controller: Gd<Object>) {
        crate::calls::hit("GSSimFpsControllerTick.early_edges");
        KEYS.with(|k| early(&mut controller, k));
    }

    /// The stock `_emit_late_edges`.
    #[func]
    fn late_edges(&self, mut controller: Gd<Object>) {
        crate::calls::hit("GSSimFpsControllerTick.late_edges");
        KEYS.with(|k| late(&mut controller, k));
    }

    /// `GSFpsStats.observe`.
    #[func]
    fn observe(&self, mut stats: Gd<Object>, state: Gd<Object>, command: Gd<Object>) {
        crate::calls::hit("GSSimFpsControllerTick.observe");
        observe(&mut stats, &state, &command);
    }
}

impl GSSimFpsControllerTick {
    fn begin_with(
        &self,
        k: &Keys,
        c: &mut Object3,
        tick: i64,
        delta: f64,
        timed: bool,
    ) -> Option<()> {
        if !read::<bool>(c, &k.started) || read::<i64>(c, &k.drive) == DRIVE_REMOTE {
            return None;
        }
        let mut clock = Clock::new(timed);
        let own = OWN.own(c);
        let mut state: Object3 = held(c, &k.state)?;
        // Every tick, so nothing that touches the tunables between ticks can undo it.
        if own & GATE != 0 {
            let _ = c.call(&k.gate_abilities, &[]);
        } else {
            gate(c);
        }
        if c.get(&k.current_command).is_nil() {
            // A starved tick repeats the last command, as the netcode expects.
            let again = if own & REPEAT != 0 {
                c.call(&k.repeat_command, &[])
            } else {
                repeated(c)
            };
            c.set(&k.current_command, &again);
        }
        if own & ACCEPT != 0 {
            let asked = [c.get(&k.current_command)];
            if !c.call(&k.accept_command, &asked).booleanize() {
                // Replaced, not skipped: skipping leaves the tick counter behind the server's.
                c.set(&k.current_command, &command(&state, false));
            }
        }
        let mut motor: Object3 = held(c, &k.motor)?;
        let f = columns(&state, k)?;
        keep_before(c, &state, &motor, f.as_slice(), k);
        clock.lap(&self.laps, 0);
        if own & PRE != 0 {
            #[cfg(all(feature = "course", feature = "hazards"))]
            let handled = crate::wipeout::walk::before(c, tick);
            #[cfg(not(all(feature = "course", feature = "hazards")))]
            let handled = false;
            if !handled {
                let _ = c.call(&k.pre, &[tick.to_variant(), delta.to_variant()]);
            }
        }
        events_begin(c, &mut motor, own & PRE != 0);
        let replaying: bool = read(c, &k.replaying);
        if own & CONSUME != 0 {
            let _ = c.call(&k.consume, &[state.to_variant(), replaying.to_variant()]);
        } else {
            consume(c, &mut state, replaying);
        }
        mask(c, k);
        clock.lap(&self.laps, 1);
        Some(())
    }

    /// `GSFpsController._publish`; a game's own `_apply_collider` still sizes the collider.
    fn place(&self, k: &Keys, c: &mut Object3, timed: bool) {
        let mut clock = Clock::new(timed);
        let Some(state) = held::<Object>(c, &k.state) else {
            return;
        };
        // Written only when the node is elsewhere: a write walks the whole body subtree.
        if let (Some(mut node), Some(f)) = (held::<Node3D>(c, &k.body_node), columns(&state, k)) {
            let at = feet(f.as_slice());
            if node.get_global_position() != at {
                node.set_global_position(at);
            }
        }
        clock.lap(&self.laps, PUBLISH);
        if OWN.own(c) & COLLIDER != 0 {
            let _ = c.call(&k.apply_collider, &[state.to_variant()]);
        } else {
            collider(c, &state);
        }
    }

    fn end_with(
        &self,
        k: &Keys,
        c: &mut Object3,
        tick: i64,
        delta: f64,
        timed: bool,
    ) -> Option<()> {
        let mut clock = Clock::new(timed);
        let own = OWN.own(c);
        let mut state: Object3 = held(c, &k.state)?;
        let mut motor: Object3 = held(c, &k.motor)?;
        write(c, &k.own_tick, tick);
        if MOTOR.own(&motor) & EVENTS_TAKE != 0 {
            let _ = motor.call(&k.batch_events_take, &[]);
        } else {
            let told: i64 = read(&motor, &k.batch_events);
            write(&mut motor, &k.tick_events, told);
            write(&mut motor, &k.batch_events, 0i64);
        }
        if own & PLACE != 0 {
            let _ = c.call(&k.place, &[]);
        } else {
            self.place(k, c, timed);
        }
        let mut rows: Option<Object3> = held(c, &k.event_rows);
        write(c, &k.ev_side, 0i64);
        if rows.is_none() {
            if own & EARLY != 0 {
                let _ = c.call(&k.early, &[]);
            } else {
                early(c, k);
            }
        }
        clock.lap(&self.laps, 3);
        // The crouch edge rides in the table with the motor's other edges.
        let crouched = if rows.is_none() {
            read::<PackedFloat64Array>(c, &k.before_f).get(CROUCH)
        } else {
            columns(&state, k).map(|f| f[CROUCH])
        };
        let crouched = crouched.is_some_and(|c| c > 0.001);
        let surface: StringName = read(c, &k.before_surface);
        if own & REPORT != 0 {
            let _ = c.call(
                &k.report_changes,
                &[crouched.to_variant(), surface.to_variant()],
            );
        } else {
            report(c, crouched, &surface);
        }
        clock.lap(&self.laps, 4);
        let replaying: bool = read(c, &k.replaying);
        if let Some(rows) = &mut rows {
            self.fill_row(k, c, &state, &motor, rows, own & RECORD != 0);
            let side: i64 = read(c, &k.ev_side);
            super::batch_loop::mark(rows, side | SIDE_SIMULATED);
        } else if !replaying {
            if own & LATE != 0 {
                let _ = c.call(&k.late, &[]);
            } else {
                late(c, k);
            }
        }
        // Not during a replay: the statistics have seen that tick.
        if !replaying {
            let air = if read::<i64>(&state, &k.mode) == AIR {
                read::<f64>(&state, &k.airborne_time) + delta
            } else {
                0.0
            };
            write(&mut state, &k.airborne_time, air);
            watch(c, &state, &motor, delta);
        }
        clock.lap(&self.laps, 5);
        if own & POST != 0 {
            #[cfg(all(feature = "course", feature = "hazards"))]
            let handled = crate::wipeout::walk::after(c, tick);
            #[cfg(not(all(feature = "course", feature = "hazards")))]
            let handled = false;
            if !handled {
                let _ = c.call(&k.post, &[tick.to_variant(), delta.to_variant()]);
            }
        }
        if rows.is_none() {
            c.emit_signal(&k.simulated, &[tick.to_variant(), state.to_variant()]);
        }
        clock.lap(&self.laps, 6);
        Some(())
    }

    /// The tick's row of the event table: a marker when the motor batch's own row holds before and after.
    fn fill_row(
        &self,
        k: &Keys,
        c: &mut Object3,
        state: &Object3,
        motor: &Object3,
        rows: &mut Object3,
        own: bool,
    ) {
        let resident = read::<bool>(motor, &k.batch_before)
            && read::<i64>(motor, &k.tick_events) & EVENTS_KNOWN != 0
            && !read::<bool>(state, &k.batch_dirty)
            && super::batch_loop::slots(rows);
        if resident {
            let step =
                held::<Object>(c, &k.tunables).map_or(0.0, |t| read::<f64>(&t, &k.step_height));
            let replaying = i64::from(read::<bool>(c, &k.replaying));
            let entity = c.get(&k.event_entity);
            let args = [
                entity,
                replaying.to_variant(),
                step.to_variant(),
                motor.get(&k.batch_slot),
            ];
            if let Ok(driver) = rows
                .get("_native")
                .try_to::<Gd<crate::server_tick::GSSimServerTick>>()
            {
                let _ = driver;
                let row = [
                    args[0].to::<i64>() as f64,
                    replaying as f64,
                    step,
                    args[3].to::<i64>() as f64,
                ];
                crate::roster_tick::GSSimRosterTick::new_gd()
                    .bind()
                    .record(rows, &[row]);
            } else {
                rows.call(&k.record_slot, &args);
            }
        } else if own {
            let _ = c.call(&k.record_row, &[rows.to_variant()]);
        } else {
            record(c, rows);
        }
    }
}

/// What a tick's end compares with, and what the drawing blends from.
pub(crate) fn before(c: &mut Object3, state: &Object3, motor: &Object3, f: &[f64]) {
    KEYS.with(|k| keep_before(c, state, motor, f, k));
}

fn keep_before(c: &mut Object3, state: &Object3, motor: &Object3, f: &[f64], k: &Keys) {
    if let Some(mut previous) = held::<Object>(c, &k.previous_state) {
        c.set(&k.position_two_back, &previous.get(&k.position));
        write(&mut previous, &k.position, feet(f));
        write(&mut previous, &k.crouch_fraction, f[CROUCH]);
    }
    let mut before: PackedFloat64Array = read(c, &k.before_f);
    if before.len() > CROUCH {
        let to = before.as_mut_slice();
        for column in BEFORE {
            to[column] = f[column];
        }
        write(c, &k.before_f, before);
    }
    c.set(&k.before_surface, &state.get(&k.surface));
    for (to, from) in [
        (&k.before_launches, &k.launches),
        (&k.before_dashes, &k.dashes),
        (&k.before_wall_jumps, &k.wall_jumps),
    ] {
        c.set(to, &motor.get(from));
    }
}

/// The body on its tunables' mask: a game sets it after setup.
pub(crate) fn body_mask(c: &Object3) {
    KEYS.with(|k| mask(c, k));
}

fn mask(c: &Object3, k: &Keys) {
    // `GSFpsBody` is a script object, not a collision node: its mask is a property.
    if let (Some(mut body), Some(tunables)) =
        (held::<Object>(c, &k.body), held::<Object>(c, &k.tunables))
    {
        let mask = read::<i64>(&tunables, &k.collision_mask);
        if read::<i64>(&body, &k.collision_mask) != mask {
            body.set(&k.collision_mask, &mask.to_variant());
        }
    }
}
