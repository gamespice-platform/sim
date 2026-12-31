//! Shared figure transforms and the last part of the pose, for both the staged and settled paths.
use super::*;
use crate::stock::Stock;
use crate::worn_pose::GSSimWornPose;
use godot::classes::Skeleton3D;

static SUPPORT: Stock = Stock::new(
    "gs_humanoid_figure_support.gd",
    &["_to_figure", "_apply_support"],
);
static CLIPS: Stock = Stock::new(
    "gs_humanoid_figure_clips.gd",
    &["_worn_step", "_regrip", "stop_action"],
);
static STATE: Stock = Stock::new(
    "gs_humanoid_figure_state.gd",
    &["_apply_swim", "_tell_sprint", "_model_transform"],
);
static WORN: Stock = Stock::new("gs_humanoid_worn.gd", &["follow"]);

pub(super) fn space(f: &Script) -> Transform3D {
    if SUPPORT.own(f) & 1 != 0 {
        return call(f, &"_to_figure".into(), &[])
            .try_to()
            .unwrap_or(Transform3D::IDENTITY);
    }
    if yes(f, &"_frame_tf_ok".into()) {
        return field(f, &"_frame_tf".into()).unwrap_or(Transform3D::IDENTITY);
    }
    let base = Transform3D::new(
        field(f, &"_model_basis".into()).unwrap_or(Basis::IDENTITY),
        field(f, &"_model_origin".into()).unwrap_or_default(),
    );
    let model = field::<Gd<Node3D>>(f, &"_model".into());
    let skeleton = field::<Gd<Skeleton3D>>(f, &"_skeleton".into());
    let out = match (model, skeleton) {
        (Some(model), Some(skeleton)) => crate::figure_held::space(base, &model, &skeleton),
        _ => base,
    };
    if yes(f, &"_frame_tf_on".into()) {
        lower::set(f, &"_frame_tf".into(), out);
        lower::set(f, &"_frame_tf_ok".into(), true);
    }
    out
}

pub(super) fn worn(k: &Kit, f: &Script) {
    let Some(mut worn) = part(f, &k.b._worn) else {
        return;
    };
    if CLIPS.own(f) & 1 != 0 {
        call(f, &k.n._worn_step, &[]);
        return;
    }
    let whole = field::<i64>(f, &"first_person".into()) == Some(0) && !yes(f, &k.b.hide_head);
    if let Ok(mut node) = worn.clone().try_cast::<Node3D>()
        && node.is_visible() != whole
    {
        node.set_visible(whole);
    }
    if let Some(mut mesh) = field::<Gd<Node3D>>(f, &k.n._mesh)
        && mesh.is_visible() == whole
    {
        mesh.set_visible(!whole);
    }
    if !whole {
        return;
    }
    let Some(skeleton) = field::<Gd<Skeleton3D>>(f, &k.b._skeleton) else {
        return;
    };
    if WORN.own(&worn) != 0 {
        worn.call("follow", &[skeleton.to_variant()]);
        return;
    }
    if !yes(&worn, &"_asked".into()) {
        put(&mut worn, &"_asked".into(), true);
        let fit = worn.call("_to_native", &[]);
        worn.set("_native", &fit);
    }
    if let Some(mut native) = field::<Gd<GSSimWornPose>>(&worn, &k.b._native) {
        native.bind_mut().follow(Some(skeleton));
    }
}

pub(super) fn sprint(k: &Kit, f: &Script) {
    if STATE.own(f) & 2 != 0 {
        call(f, &k.n._tell_sprint, &[]);
        return;
    }
    let shown = real(f, &k.b._sprint)
        * (1.0 - part(f, &k.b.carry).map_or(0.0, |carry| real(&carry, &k.b.weight)))
        > 0.0;
    if shown != yes(f, &k.b._sprint_shown) {
        lower::set(f, &k.b._sprint_shown, shown);
        f.clone()
            .emit_signal("sprint_shown_changed", &[shown.to_variant()]);
    }
}

pub(super) fn stop(k: &Kit, f: &Script) {
    if CLIPS.own(f) & 4 != 0 {
        call(f, &k.n.stop_action, &[]);
        return;
    }
    let b = &k.b;
    lower::set(f, &"_action_full".into(), StringName::default());
    lower::set(f, &"_action_from".into(), -1.0);
    lower::set(f, &b._action_left, f64::INFINITY);
    let overlay = field::<StringName>(f, &b.overlay).unwrap_or_default();
    if !overlay.is_empty() {
        if yes(f, &b._overlay_loop) {
            if !yes(f, &b._overlay_stopping) {
                lower::set(f, &b._overlay_stopping, true);
                lower::set(f, &"_stop_time".into(), 0.0);
            }
        } else if !field::<StringName>(f, &b.action)
            .unwrap_or_default()
            .is_empty()
            && let Some(source) =
                field::<Gd<AnimationPlayer>>(f, &b._anim).and_then(|p| p.get_animation(&overlay))
        {
            lower::set(
                f,
                &b._overlay_time,
                real(f, &b._overlay_time).max(f64::from(source.get_length()) - 0.14),
            );
        }
    }
    lower::set(f, &b.action, StringName::default());
}

pub(super) fn swim(k: &Kit, f: &Script, delta: f64) {
    if STATE.own(f) & 1 != 0 {
        call(f, &"_apply_swim".into(), &[delta.to_variant()]);
        return;
    }
    let Some(mut model) = field::<Gd<Node3D>>(f, &"_model".into()) else {
        return;
    };
    let Some(own) = part(f, &"_own".into()) else {
        return;
    };
    let swimming = lower::state_at(k, f) == Some(9);
    let downed = yes(f, &k.b.downed);
    let propped = yes(f, &"propped".into());
    let swim = real(f, &"_swim_pitch".into());
    let prop = real(f, &"_prop_pitch".into());
    let back = real(f, &"_own_back".into());
    let mode = field::<i64>(&own, &"mode".into()).unwrap_or_default();
    if swim == 0.0 && prop == 0.0 && back == 0.0 && !propped && mode == 0 && !swimming {
        return;
    }
    let speed = ((real(f, &k.b._speed) - 0.2) / 1.3).clamp(0.0, 1.0);
    let wanted = if swimming && !downed {
        1.4 * (0.18 + 0.82 * speed * speed * (3.0 - 2.0 * speed))
    } else {
        0.0
    };
    let lean = if downed && propped { -1.2 } else { 0.0 };
    let next = crate::figure_frame::toward(swim, wanted, delta * 3.0);
    let prone = crate::figure_frame::toward(prop, lean, delta * 3.0);
    let height = real(f, &k.b.height);
    let pitch = real(f, &"_view_pitch".into());
    let offset = if mode != 0 && yes(&own, &"shown".into()) && pitch.is_finite() {
        real(&own, &"look_down_back".into())
            * ((-pitch.to_degrees() - 40.0) / 45.0).clamp(0.0, 1.0)
            * height
            / 1.8
    } else {
        0.0
    };
    lower::set(f, &"_swim_pitch".into(), next);
    lower::set(f, &"_prop_pitch".into(), prone);
    lower::set(f, &"_own_back".into(), offset);
    let total = next + prone;
    if total == 0.0 && offset == 0.0 && godot::global::is_equal_approx(swim + prop + back, 0.0) {
        return;
    }
    let hips = Vector3::UP * (height * 0.55) as f32;
    let tilt = Basis::from_axis_angle(Vector3::RIGHT, -total as f32);
    let lift = real(f, &"floor_lift".into()) - real(f, &k.b._flight_drop);
    let shift = Vector3::new(0.0, lift as f32, offset as f32);
    let base = Transform3D::new(
        field(f, &k.b._model_basis).unwrap_or(Basis::IDENTITY),
        lower::vec(f, &k.b._model_origin),
    );
    let transform = if STATE.own(f) & 4 != 0 {
        call(f, &"_model_transform".into(), &[]).to()
    } else {
        Transform3D::new(tilt, shift + hips - tilt * hips) * base
    };
    model.set_transform(transform);
    lower::set(f, &k.b._frame_tf_ok, false);
}

pub(super) fn regrip(k: &Kit, f: &Script) {
    if CLIPS.own(f) & 2 != 0 {
        call(f, &k.n._regrip, &[]);
        return;
    }
    if !yes(f, &k.b._st_seen) || real(f, &k.b._st_far) > 22.0 {
        return;
    }
    let Some(run) = part(f, &k.b.wall_run) else {
        return;
    };
    let Some(mut turn) = part(f, &"_turn_limit".into())
        .and_then(|v| field::<Gd<crate::figure::GSSimTurnLimit>>(&v, &"_n".into()))
    else {
        return;
    };
    let rides = yes(&run, &"rides_grip".into());
    let weight = real(&run, &k.b.weight);
    let blend = if rides || real(f, &"_climb".into()) > 0.0 {
        1.0
    } else {
        1.0 - weight.clamp(0.0, 1.0)
    };
    if blend <= 0.0 || (!turn.bind().turned() && !(rides && weight > 0.0)) {
        return;
    }
    if super::grip::support(k, f, Some(blend)) {
        turn.bind_mut().drawn_as(field(f, &k.b._skeleton));
    }
}
