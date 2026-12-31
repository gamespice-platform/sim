//! Arm the whole-frame path once a figure can be drawn with its resident clip, carry and floor bindings.
use super::lower::{set, state_at, vec};
use super::*;
use crate::figure_overlay::GSSimFigureOverlay;
use crate::secondary::GSSimSecondary;
use crate::stock::Stock;

static FRAME: Stock = Stock::new("gs_humanoid_figure_frame.gd", &["settle", "arm", "plain"]);

pub(super) fn arm(this: &Gd<GSSimFigureSteps>, k: &Kit, f: &Script, frame: &Script) {
    if FRAME.own(frame) != 0 {
        call(frame, &k.n.settle, &[this.to_variant(), f.to_variant()]);
        return;
    }
    let b = &k.b;
    let Some(state) = state_at(k, f).filter(|at| *at <= 4) else {
        return;
    };
    if [&b.downed, &b.seated, &b.driving, &b.propped, &b._lower_tune]
        .into_iter()
        .any(|key| yes(f, key))
        || [&b._action_full, &b.action]
            .into_iter()
            .any(|key| !empty(f, key))
        || real(f, &b._traverse_weight) > 0.0
        || real(f, &b._swim_pitch) + real(f, &b._prop_pitch) != 0.0
        || real(f, &b._own_back) != 0.0
    {
        return;
    }
    let overlay = field::<StringName>(f, &b.overlay).unwrap_or_default();
    if !overlay.is_empty() && (overlay != StringName::from("hit") || yes(f, &b._overlay_loop)) {
        return;
    }
    let Some(own) = part(f, &b._own) else { return };
    let Some(crawl) = part(f, &b._crawl) else {
        return;
    };
    let Some(run) = part(f, &b.wall_run) else {
        return;
    };
    let Some(movement) = part(f, &b.move_pose) else {
        return;
    };
    let Some(arms) = part(f, &b.arms) else { return };
    let Some(carry) = part(f, &b.carry) else {
        return;
    };
    if field::<i64>(&own, &b.mode) != Some(0)
        || yes(&own, &b.hide_head)
        || real(&crawl, &b.weight) != 0.0
        || field::<AnyArray>(&crawl, &b.at).is_some_and(|at| !at.is_empty())
        || real(&run, &b.weight) > 0.0
        || !empty(&movement, &b.kind)
        || real(&arms, &b.release_at) < 1.0
        || real(&arms, &b.charge) >= 0.0
        || real(&arms, &b._hold_left) > 0.0
    {
        return;
    }
    let Some(player) = field::<Gd<AnimationPlayer>>(f, &b._anim) else {
        return;
    };
    let Some(clips) = field::<Gd<GSSimClipPlayer>>(f, &b._clips) else {
        return;
    };
    let Some(mut track) = field::<Gd<GSSimFigureOverlay>>(f, &b._overlay_n) else {
        return;
    };
    let Some(sway) = part(f, &b.secondary) else {
        return;
    };
    let Some(native) = field::<Gd<GSSimSecondary>>(&sway, &b._native) else {
        return;
    };
    let near = yes(f, &b._st_seen) && real(f, &b._st_far) <= clip::ANIM_FAR;
    if !upper::UPPER.with(|n| upper::is_told(k, n, f, &carry, near))
        || (near && !yes(f, &b._told_arm))
    {
        return;
    }
    let clip = field::<StringName>(f, &b.clip).unwrap_or_default();
    if field::<AnyArray>(f, &b._st_wanted)
        .and_then(|a| a.get(0))
        .as_ref()
        != Some(&clip.to_variant())
    {
        return;
    }
    let mut side = 0.0;
    let mut sides = 0;
    let mut which = k.clips.all.iter().position(|name| *name == clip);
    for (at, left, right) in &k.clips.sided {
        if *left == clip || *right == clip || k.clips.all[*at] == clip {
            which = Some(*at);
            if *left == clip {
                side = 1.0
            } else if *right == clip {
                side = -1.0
            }
            sides =
                i32::from(player.has_animation(left)) + 2 * i32::from(player.has_animation(right));
            break;
        }
    }
    let Some(which) = which else { return };
    let Some(animation) = player.get_animation(&clip) else {
        return;
    };
    let tracks = field::<AnyDictionary>(f, &b._overlay_tracks);
    let source = if clip.to_string().ends_with("_gun") {
        0
    } else {
        let Some(idle) = field::<Gd<Animation>>(f, &"_idle_gun".into()) else {
            return;
        };
        if !tracks
            .as_ref()
            .is_some_and(|d| d.contains_key(&idle.to_variant()))
        {
            return;
        }
        idle.instance_id().to_i64()
    };
    let Some(bones) = field::<AnyDictionary>(&sway, &"_keyed".into())
        .and_then(|d| d.get(&animation.to_variant()))
        .and_then(|v| v.try_to::<PackedInt32Array>().ok())
    else {
        return;
    };
    let strides = k.clips.strides(&clip);
    let table = if strides {
        clip::stride_table(k, f, &clip)
    } else {
        PackedFloat32Array::new()
    };
    let stride = strides && matches!(state, 1 | 2 | 4);
    let up = vec(f, &b._st_up);
    let turn = 84.0_f64.to_radians();
    let floor = real(f, &b.run_flight_floor_m);
    let plan = 1
        + 2 * i32::from(stride)
        + 4 * i32::from(in_tree(f))
        + 32 * i32::from(floor > 0.0 && state == 2);
    let leg = real(f, &b.limb_turn_rate);
    let arm = real(f, &b.arm_turn_rate);
    let rate = real(f, &b.stride_max_rate);
    let span = real(f, &b.stride_rate_span);
    let leg_turn = field::<AnyDictionary>(f, &"_leg_turns".into())
        .and_then(|d| d.get(&clip.to_variant()))
        .and_then(|v| v.try_to_relaxed::<f64>().ok())
        .unwrap_or_default();
    let gain = real(f, &b._overlay_gain);
    let numbers = [
        state as f64,
        which as f64,
        side,
        f64::from(sides),
        22.0,
        clip::ANIM_FAR,
        22.0,
        rate,
        span,
        leg.max(0.0).to_radians(),
        leg_turn,
        if arm > 0.0 { arm.to_radians() } else { -1.0 },
        if yes(f, &b._overlay_loop) {
            -1.0
        } else {
            turn * 15.0
        },
        turn / 4.0,
        gain,
        f64::from(up.x),
        f64::from(up.y),
        f64::from(up.z),
        f64::from(plan),
    ];
    set(f, &b._frame_source, source != 0);
    set(f, &b._frame_gain, gain);
    set(f, &b._frame_up, up);
    set(f, &b._frame_clips, clips.clone());
    set(
        f,
        &b._frame_rates,
        Vector4::new(leg as f32, arm as f32, floor as f32, rate as f32),
    );
    set(f, &b._frame_span, span);
    let slot = field::<i32>(f, &b._step_slot).unwrap_or(-1);
    let mut steps = this.clone();
    let armed = steps.bind_mut().frame_arm(
        slot,
        Some(clips),
        clip,
        if stride {
            table.clone()
        } else {
            PackedFloat32Array::new()
        },
        Some(track.clone()),
        source,
        Some(native),
        bones,
        PackedFloat64Array::from(&numbers[..]),
    );
    set(f, &b._frame_armed, armed);
    if !armed {
        return;
    }
    let mut parts = VarArray::new();
    for key in [
        &b.carry,
        &b.arms,
        &b.legs,
        &b.secondary,
        &b.wall_run,
        &b.move_pose,
    ] {
        parts.push(&f.get(key));
    }
    steps.bind_mut().frame_ease(slot, part(f, &b._ease));
    steps.bind_mut().frame_crowd(
        slot,
        parts.upcast_any_array(),
        field(f, &b.state).unwrap_or_default(),
        table,
    );
    if !overlay.is_empty()
        && let Some(hit) = player.get_animation(&overlay)
        && !tracks.is_some_and(|d| d.contains_key(&hit.to_variant()))
    {
        let pairs = call(f, &"_overlay_pairs".into(), &[hit.to_variant()])
            .try_to()
            .unwrap_or_default();
        track.bind_mut().tracks(Some(hit), pairs);
    }
}
