//! A discontinuity updates the movement row, replay history, sampler, body
//! and smoothing in a single operation. A borrowed roster row is invalidated
//! before another tick can read its old coordinates.

use crate::motor::GSSimFpsBody;
use crate::stock::Stock;
use godot::prelude::*;

type Obj = Gd<Object>;
static CTRL: Stock = Stock::new("gs_fps_controller.gd", &["teleport"]);
static STATE: Stock = Stock::new("gs_fps_state.gd", &["copy_from", "mark_dirty"]);
static SAMPLER: Stock = Stock::new("gs_fps_sampler.gd", &["look_at_angles"]);
static VIEW: Stock = Stock::new("gs_fps_view.gd", &["snap"]);
static MOTION: Stock = Stock::new("gs_fps_view_motion.gd", &["snap"]);
static FC: Stock = Stock::new("fc_player_build.gd", &["_volumes_send", "_forget_drawn"]);

fn child(o: &Obj, key: &str) -> Option<Obj> {
    o.get(key).try_to().ok()
}
fn number(o: &Obj, key: &str) -> f64 {
    o.get(key).try_to_relaxed().unwrap_or_default()
}
fn whole(o: &Obj, key: &str) -> i64 {
    o.get(key).try_to_relaxed().unwrap_or_default()
}
fn clear_history(o: &mut Obj) {
    o.set(
        "_position_two_back",
        &Vector3::new(f32::NAN, f32::NAN, f32::NAN).to_variant(),
    );
}

pub(crate) fn stale(state: &mut Obj) {
    if state.get("batch_dirty").booleanize() {
        return;
    }
    if STATE.own(state) & 2 != 0 {
        state.call("mark_dirty", &[]);
        return;
    }
    state.set("batch_dirty", &true.to_variant());
    if let Ok(mut sink) = state
        .get("batch_sink")
        .try_to::<Gd<crate::batch::GSSimMotorBatch>>()
    {
        sink.bind_mut().slot_stale(whole(state, "batch_sink_slot"));
    }
}

pub(crate) fn offset(state: &mut Obj, velocity: Vector3) {
    if !STATE.extends(state) {
        let at = state
            .get("position")
            .try_to::<Vector3>()
            .unwrap_or_default();
        state.set("position", &(at + velocity).to_variant());
        return;
    }
    let Ok(mut columns) = state.get("_f").try_to::<PackedFloat64Array>() else {
        return;
    };
    let f = columns.as_mut_slice();
    if f.len() < 3 {
        return;
    }
    let at = Vector3::new(f[0] as f32, f[1] as f32, f[2] as f32) + velocity;
    f[0..3].copy_from_slice(&[at.x as f64, at.y as f64, at.z as f64]);
    state.set("_f", &columns.to_variant());
    stale(state);
}

fn history(previous: &mut Obj, state: &Obj, mods: &Array<Vector2i>) {
    if STATE.own(previous) & 1 != 0 || !STATE.extends(previous) {
        previous.call("copy_from", &[state.to_variant()]);
        return;
    }
    // Through the typed value: a packed array in a Variant is shared, and the two rows must part.
    if let Ok(row) = state.get("_f").try_to::<PackedFloat64Array>() {
        previous.set("_f", &row.to_variant());
    }
    stale(previous);
    for key in [
        "pitch",
        "surface",
        "ground_ticks",
        "stamina",
        "stamina_exhausted",
        "stamina_delay_left",
        "sprinting",
        "tick",
    ] {
        previous.set(key, &state.get(key));
    }
    if !mods.is_empty() || !previous.get("modifiers").to::<Array<Vector2i>>().is_empty() {
        previous.set("modifiers", &mods.duplicate_shallow().to_variant());
    }
}

pub(crate) fn look(sampler: &mut Obj, yaw: f64, pitch: f64) {
    if SAMPLER.own(sampler) != 0 || !SAMPLER.extends(sampler) {
        sampler.call("look_at_angles", vslice![yaw, pitch]);
        return;
    }
    let Some(t) = child(sampler, "tunables") else {
        return;
    };
    let pitch = pitch.clamp(number(&t, "pitch_min"), number(&t, "pitch_max"));
    sampler.set(
        "yaw",
        &((yaw + 180.0).rem_euclid(360.0) - 180.0).to_variant(),
    );
    sampler.set("pitch", &pitch.to_variant());
    sampler.set("_mouse_delta", &Vector2::ZERO.to_variant());
}

fn snap(view: &mut Obj) {
    if !VIEW.extends(view) || VIEW.own(view) != 0 {
        view.call("snap", &[]);
        return;
    }
    view.set("external_offset", &Vector3::ZERO.to_variant());
    if let Some(mut native) = child(view, "_native") {
        native.call("snap", &[]);
    }
}

pub(crate) fn teleport(controller: &mut Obj, at: Vector3, yaw: f64, pitch: f64) {
    if CTRL.own(controller) != 0 || !CTRL.extends(controller) {
        controller.call("teleport", vslice![at, yaw, pitch]);
        return;
    }
    stock(controller, at, yaw, pitch);
}

fn stock(controller: &mut Obj, at: Vector3, yaw: f64, pitch: f64) {
    let Some(mut state) = child(controller, "state") else {
        return;
    };
    let Ok(mut columns) = state.get("_f").try_to::<PackedFloat64Array>() else {
        return;
    };
    let f = columns.as_mut_slice();
    if f.len() < 16 {
        return;
    }
    f[0..3].copy_from_slice(&[at.x as f64, at.y as f64, at.z as f64]);
    f[3..6].fill(0.0);
    f[9] = 1.0;
    f[15] = 0.0;
    if yaw.is_finite() {
        f[12] = yaw;
    }
    let yaw = f[12];
    state.set("_f", &columns.to_variant());
    stale(&mut state);
    state.set("airborne_time", &0.0.to_variant());
    if pitch.is_finite()
        && let Some(t) = child(controller, "tunables")
    {
        state.set(
            "pitch",
            &pitch
                .clamp(number(&t, "pitch_min"), number(&t, "pitch_max"))
                .to_variant(),
        );
    }
    let mods = state.get("modifiers").to::<Array<Vector2i>>();
    if let Some(mut previous) = child(controller, "_previous_state") {
        history(&mut previous, &state, &mods);
    }
    clear_history(controller);
    controller.set("_last_modifiers", &mods.duplicate_shallow().to_variant());
    if let Some(mut sampler) = child(controller, "sampler") {
        look(&mut sampler, yaw, number(&state, "pitch"));
    }
    if let Ok(mut body) = controller.get("_body_node").try_to::<Gd<Node3D>>() {
        body.set_global_position(at);
    }
    if let Some(mut view) = child(controller, "view") {
        snap(&mut view);
    }
}

pub(crate) fn forget(player: &mut Obj) {
    let Some(state) = child(player, "controller").and_then(|c| child(&c, "state")) else {
        return;
    };
    let yaw = state
        .get("_f")
        .try_to::<PackedFloat64Array>()
        .ok()
        .and_then(|f| f.get(12))
        .unwrap_or_default();
    player.set("_yaw_before_tick", &yaw.to_variant());
    clear_history(player);
    if let Some(mut eye) = child(player, "_eye") {
        eye.call("forget", &[state.get("tick")]);
    }
    for key in ["camera_motion", "body_motion"] {
        if let Some(mut motion) = child(player, key) {
            if !MOTION.extends(&motion) || MOTION.own(&motion) != 0 {
                motion.call("snap", &[]);
            } else if let Some(mut native) = child(&motion, "native") {
                native.call("snap", &[]);
            }
        }
    }
}

fn send(player: &mut Obj, at: Vector3, yaw: f64) {
    let Some(mut controller) = child(player, "controller") else {
        return;
    };
    teleport(&mut controller, at, yaw, 0.0);
    player.set("_post_moved", &true.to_variant());
    if FC.own(player) & 2 != 0 {
        player.call("_forget_drawn", &[]);
    } else {
        forget(player);
    }
}

pub(crate) fn landing(player: &mut Obj, at: Vector3, yaw: f64) {
    if FC.own(player) & 1 != 0 || !FC.extends(player) {
        player.call("_volumes_send", vslice![at, yaw]);
    } else {
        send(player, at, yaw);
    }
}

#[godot_api(secondary)]
impl GSSimFpsBody {
    #[func]
    fn teleport_controller(mut controller: Obj, at: Vector3, yaw: f64, pitch: f64) {
        crate::calls::hit("GSSimFpsBody.teleport_controller");
        stock(&mut controller, at, yaw, pitch);
    }
    #[func]
    fn forget_drawn(mut player: Obj) {
        crate::calls::hit("GSSimFpsBody.forget_drawn");
        forget(&mut player);
    }
    #[func]
    fn volume_landing(mut player: Obj, at: Vector3, yaw: f64) {
        crate::calls::hit("GSSimFpsBody.volume_landing");
        send(&mut player, at, yaw);
    }
}
