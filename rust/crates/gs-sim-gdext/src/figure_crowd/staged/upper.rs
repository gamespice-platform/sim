//! The upper stage of the figures posed in stages: the overlay clip over the pose, the secondary motion, then the arms from
//! what the figure's slot keeps of its hold. A changed binding is rebuilt before the same frame is drawn.

use super::lower::{on, said, set, state_at, vec};
use super::*;
use crate::figure_held as held;
use crate::figure_overlay::GSSimFigureOverlay;
use crate::figure_rig as rig;
use crate::secondary::GSSimSecondary;
use godot::classes::Skeleton3D;

const ANIM_NEAR: f64 = 22.0;
const ANIM_FAR: f64 = super::clip::ANIM_FAR;
const SUPPORT_RANGE: f64 = ANIM_NEAR;
const FREE_FROM: f64 = 0.3;
const BLEND_OUT: f64 = 0.14;
const ACTION_BLEND_OUT: f64 = 0.3;
const SWING_POP_DEG: f64 = 84.0;
const SWING_POP_SPAN: f64 = 1.0 / 15.0;
const CLIP_IDLE_GUN: usize = 1;
const CLIP_DEATH: usize = 11;
const CLIP_SWIM: usize = 16;
const CLIMB: usize = 8;
const SWIM: usize = 9;
const DEAD: usize = 10;

names! {
    _apply_support, _hold_n, _idle_gun, _keyed, _overlay_pairs, _st_held, _st_supported, _tell_wrap, _tune,
    _upper_plain, apply, hit, on_floor, switching, velocity, vertical,
}
thread_local! { pub(super) static UPPER: Rc<Names> = Rc::new(Names::new()); }

fn text(of: &Script, name: &StringName) -> StringName {
    field::<StringName>(of, name).unwrap_or_default()
}

fn whole(of: &Script, name: &StringName) -> i64 {
    field(of, name).unwrap_or(0)
}

/// The overlay's clip, its time and its weight, ended when it has run out.
fn playing(k: &Kit, f: &Script, player: &Gd<AnimationPlayer>) -> (Option<Gd<Animation>>, f64, f64) {
    let overlay = text(f, &k.b.overlay);
    if overlay.is_empty() {
        return (None, 0.0, 0.0);
    }
    let source = player.get_animation(&overlay);
    let looped = yes(f, &k.b._overlay_loop);
    let time = real(f, &k.b._overlay_time);
    let length = source
        .as_ref()
        .map_or(0.0, |clip| f64::from(clip.get_length()));
    if source.is_none() || (!looped && time >= length) {
        set(f, &k.b.overlay, StringName::default());
        set(f, &k.b.action, StringName::default());
        set(f, &k.b._overlay_loop, false);
        return (None, 0.0, 0.0);
    }
    let rise = (time / real(f, &k.b._overlay_blend)).min(1.0);
    if !looped {
        return (source, time, rise * ((length - time) / BLEND_OUT).min(1.0));
    }
    let at = if length > 0.0 {
        time.rem_euclid(length)
    } else {
        0.0
    };
    if !yes(f, &k.n._overlay_stopping) {
        return (source, at, rise);
    }
    let stop = real(f, &k.n._stop_time);
    if stop >= ACTION_BLEND_OUT {
        set(f, &k.b.overlay, StringName::default());
        set(f, &k.b._overlay_loop, false);
        set(f, &k.n._overlay_stopping, false);
        set(f, &k.n._stop_time, 0.0);
        return (None, 0.0, 0.0);
    }
    (
        source,
        at,
        rise * (1.0 - (stop / ACTION_BLEND_OUT).min(1.0)),
    )
}

/// The clip that holds a gun where the legs' clip holds none.
fn gun_idle(k: &Kit, n: &Names, f: &Script, player: &Gd<AnimationPlayer>) -> Option<Gd<Animation>> {
    if whole(f, &k.b.hold) != HOLD_GUN
        || yes(f, &k.b.downed)
        || !text(f, &k.b._action_full).is_empty()
    {
        return None;
    }
    let clip = text(f, &k.b.clip);
    if clip == k.clips.all[CLIP_DEATH]
        || clip == k.clips.all[CLIP_SWIM]
        || clip.to_string().ends_with("_gun")
    {
        return None;
    }
    if let Some(kept) = field::<Gd<Animation>>(f, &n._idle_gun) {
        return Some(kept);
    }
    let found = player.get_animation(&k.clips.all[CLIP_IDLE_GUN])?;
    set(f, &n._idle_gun, found.clone());
    Some(found)
}

fn overlays(
    k: &Kit,
    n: &Names,
    f: &Script,
    skeleton: &Gd<Skeleton3D>,
    player: &Gd<AnimationPlayer>,
) {
    let (mut source, mut time, mut weight) = playing(k, f, player);
    let mut shown = 0.0;
    if source.is_some() && !(text(f, &k.b.overlay) == n.hit && whole(f, &k.b.hold) == HOLD_GUN) {
        shown = weight.clamp(0.0, 1.0);
    }
    set(f, &k.b._overlay_weight, shown);
    let held = source.is_none();
    if held {
        source = gun_idle(k, n, f, player);
        (time, weight) = (0.0, 1.0);
    }
    let Some(mut native) = field::<Gd<GSSimFigureOverlay>>(f, &k.b._overlay_n) else {
        return;
    };
    let Some(source) = source.filter(|_| weight > 0.0) else {
        if yes(f, &k.b._overlay_wrote) {
            set(f, &k.b._overlay_wrote, false);
            native.bind_mut().rest();
        }
        return;
    };
    let known = field::<AnyDictionary>(f, &k.b._overlay_tracks)
        .is_some_and(|tracks| tracks.contains_key(&source.to_variant()));
    if !known {
        let pairs = call(f, &n._overlay_pairs, &[source.to_variant()]);
        native
            .bind_mut()
            .tracks(Some(source.clone()), pairs.try_to().unwrap_or_default());
    }
    set(f, &k.b._overlay_wrote, true);
    let most = if yes(f, &k.b._overlay_loop) {
        -1.0
    } else {
        let pop = SWING_POP_DEG.to_radians();
        (pop * real(f, &k.b._st_delta).max(0.0) / SWING_POP_SPAN).min(pop / 4.0)
    };
    let id = source.instance_id().to_i64();
    let covered = super::lower::covered(k, f);
    if held && !covered {
        native.bind_mut().hold(skeleton.clone(), id, most);
        return;
    }
    let gain = real(f, &k.b._overlay_gain);
    let weight = if covered { 0.0 } else { weight.clamp(0.0, 1.0) };
    native
        .bind_mut()
        .write(Some(skeleton.clone()), id, time, weight, gain, most);
}

/// The springs of the chest and head: stepped always, drawn near and seen.
fn springs(
    k: &Kit,
    n: &Names,
    f: &Script,
    state: Option<usize>,
    body: Option<(&Gd<Skeleton3D>, &Gd<AnimationPlayer>)>,
) {
    let Some(own) = part(f, &k.b.secondary) else {
        return;
    };
    let Some(mut native) = field::<Gd<GSSimSecondary>>(&own, &k.b._native) else {
        return;
    };
    if !yes(&own, &k.b._tuned) {
        call(&own, &n._tune, &[]);
    }
    let motion = field::<AnyDictionary>(f, &k.b._motion);
    let facing = field::<Basis>(f, &k.b._st_facing).unwrap_or(Basis::IDENTITY);
    let speed = real(f, &k.b._st_speed);
    let mut velocity = said(&motion, &n.velocity)
        .and_then(|v| v.try_to::<Vector3>().ok())
        .unwrap_or_else(|| -facing.col_c().normalized_or_zero() * speed as f32);
    if let Some(up) = said(&motion, &n.vertical) {
        velocity.y = up.try_to_relaxed::<f64>().unwrap_or(0.0) as f32;
    }
    let held_still = [&k.b.downed, &k.b.seated, &k.b.driving]
        .into_iter()
        .any(|name| yes(f, name))
        || on(&motion, &k.n.wall_running, false)
        || !text(f, &k.b._action_full).is_empty()
        || state.is_some_and(|at| at == DEAD || at == SWIM || at == CLIMB);
    native.bind_mut().step(
        real(f, &k.b._st_delta),
        velocity,
        facing,
        on(&motion, &n.on_floor, true),
        real(f, &k.b.crouch_amount),
        real(f, &k.b.aim_pitch),
        whole(f, &k.b.hold) == HOLD_GUN,
        real(f, &k.b._sprint),
        !held_still,
    );
    let far = real(f, &k.b._st_far);
    if !yes(f, &k.b._st_seen) || far > ANIM_FAR {
        return;
    }
    let (Some((skeleton, player)), Some(model)) = (body, field::<Gd<Node3D>>(f, &k.b._model))
    else {
        return;
    };
    let Some(clip) = player.get_animation(&text(f, &k.b.clip)) else {
        return;
    };
    let along = ((far - ANIM_NEAR) / (ANIM_FAR - ANIM_NEAR)).clamp(0.0, 1.0);
    let wall = part(f, &k.b.wall_run)
        .map_or(0.0, |run| real(&run, &k.b.weight))
        .clamp(0.0, 1.0);
    let fade = (1.0 - along * along * (3.0 - 2.0 * along)) * (1.0 - wall);
    let base = Transform3D::new(
        field::<Basis>(f, &k.b._model_basis).unwrap_or(Basis::IDENTITY),
        vec(f, &k.b._model_origin),
    );
    let space = held::space(base, &model, skeleton);
    let bones = field::<AnyDictionary>(&own, &n._keyed)
        .and_then(|keyed| keyed.get(&clip.to_variant()))
        .and_then(|bones| bones.try_to::<PackedInt32Array>().ok());
    if let Some(bones) = bones {
        native
            .bind_mut()
            .apply(Some(skeleton.clone()), bones, space, speed, fade);
    } else {
        // Once per clip: the script looks the clip's bones up and keeps them.
        let told = [
            skeleton.to_variant(),
            model.to_variant(),
            clip.to_variant(),
            space.to_variant(),
            speed.to_variant(),
            fade.to_variant(),
        ];
        call(&own, &n.apply, &told);
    }
}

/// Whether the figure's slot still keeps what the arms are made from, so only this frame's numbers are needed.
pub(super) fn is_told(k: &Kit, n: &Names, f: &Script, carry: &Script, near: bool) -> bool {
    let b = &k.b;
    let slot = field::<i64>(f, &b._step_slot).unwrap_or(-1);
    let explicit_two = yes(carry, &b.explicit)
        && part(carry, &b.style).is_some_and(|style| yes(&style, &b.two_handed));
    if part(f, &b._ease).is_some_and(|cut| real(&cut, &b.left) > 0.0)
        || (explicit_two && (yes(carry, &n.switching) || real(carry, &b.swap) >= FREE_FROM))
        || [&b._rig, &n._hold_n]
            .into_iter()
            .any(|name| part(f, name).is_none())
        || [&b._ease, &b._state]
            .into_iter()
            .any(|name| part(carry, name).is_none())
        || field::<i64>(f, &b._mood_frame) != Some(Engine::singleton().get_process_frames() as i64)
    {
        return false;
    }
    if slot < 0
        || field::<i64>(f, &b._told_slot) != Some(slot)
        || !yes(f, &b._step_bound)
        || text(f, &b.clip) != text(f, &b._rig_clip)
        || !same(f, &b._rig_skeleton, f, &b._skeleton)
        || !is(&f.get(&b._rig_carry), carry.instance_id())
        || !same(f, &b._rig_ease, carry, &b._ease)
        || !same(f, &b._told_style, carry, &b.style)
    {
        return false;
    }
    let unbound = || {
        !yes(f, &b._told_arm)
            || yes(carry, &b._native_stale)
            || !same(carry, &b._native, f, &b._carry_n)
    };
    if near && real(carry, &b.weight) > 0.001 && unbound() {
        return false;
    }
    yes(f, &b._told_hand) == bind::hand_on_gun(k, f)
        && same(f, &b._told_clips, f, &b._clips)
        && real(f, &b._told_height) == real(f, &b.height)
        && same(f, &b._told_node, f, &b.support_node)
        && f.get(&b._told_offset) == f.get(&b.support_node_offset)
        && f.get(&b._told_basis) == f.get(&b._model_basis)
        && f.get(&b._told_origin) == f.get(&b._model_origin)
        && (!vec(f, &b.support_point).is_finite() || vec(f, &b._support_local).is_finite())
}

/// The arms from the slot's hold and this frame's numbers, and what the rig answers written back.
pub(super) fn arms(
    this: &mut Gd<GSSimFigureSteps>,
    k: &Kit,
    n: &Names,
    f: &Script,
    carry: &mut Script,
    state: Option<usize>,
) {
    let b = &k.b;
    let (seen, far) = (yes(f, &b._st_seen), real(f, &b._st_far));
    let near = far <= ANIM_FAR;
    let given = vec(f, &b.support_point).is_finite();
    if given && seen && near && !yes(f, &b._told_wrap) {
        bind::wrap(k, f, carry);
    }
    let twist = part(f, &b.legs).map_or(0.0, |legs| real(&legs, &b.twist));
    let resting = state.is_some_and(|at| at == DEAD || at == SWIM || at == CLIMB);
    let now = [
        (twist.abs() >= 0.00001, held::TWISTED),
        (seen, held::SEEN),
        (near, held::NEAR),
        (far <= SUPPORT_RANGE, held::IN_RANGE),
        (yes(f, &b.downed), held::DOWNED),
        (!resting, held::AIMS),
        (yes(carry, &b.explicit), held::EXPLICIT),
        (given, held::GIVEN),
    ]
    .into_iter()
    .filter_map(|(is_on, bit)| is_on.then_some(bit))
    .sum::<i64>();
    let slot = field::<i64>(f, &b._step_slot).unwrap_or(-1) as i32;
    let mut row = [0.0; held::FRAME];
    row[0] = f64::from(slot);
    row[1] = now as f64;
    row[2] = real(f, &b.aim_pitch);
    row[3] = twist;
    rig::put(&mut row, 4, vec(f, &b._st_up));
    row[7] = real(f, &b._overlay_weight);
    row[8] = real(f, &b._speed);
    rig::put(&mut row, 9, vec(carry, &b.support_grip));
    rig::put(&mut row, 12, vec(f, &b._support_local));
    let drawn = this
        .bind_mut()
        .figure(slot)
        .and_then(|figure| held::draw(figure, &row))
        .unwrap_or(held::UNDRAWN);
    let bits = drawn[3] as i64;
    let carried = drawn[held::TOLD - 1] != 0.0;
    let (eased, supported) = (bits & rig::EASED != 0, bits & rig::SUPPORTED != 0);
    set(f, &n._st_held, carried);
    put(
        carry,
        &b.support_grip,
        Vector3::new(drawn[0] as f32, drawn[1] as f32, drawn[2] as f32),
    );
    put(carry, &b.eased, eased);
    set(f, &b._wrap_w, drawn[4]);
    set(f, &n._st_supported, supported);
    if carried && eased && supported && bits & rig::RESOLVED == 0 {
        grip::support(k, f, None);
    }
}

pub(crate) fn finish_rig(f: &Script, row: &[f64]) {
    let b = BASE.with(Rc::clone);
    let n = UPPER.with(Rc::clone);
    let Some(mut carry) = part(f, &b.carry) else {
        return;
    };
    let bits = row[3] as i64;
    let eased = bits & rig::EASED != 0;
    let supported = bits & rig::SUPPORTED != 0;
    put(
        &mut carry,
        &b.support_grip,
        Vector3::new(row[0] as f32, row[1] as f32, row[2] as f32),
    );
    put(&mut carry, &b.eased, eased);
    set(f, &b._wrap_w, row[4]);
    set(f, &n._st_supported, supported);
    if yes(f, &n._st_held) && eased && supported && bits & rig::RESOLVED == 0 {
        grip::support(k, f, None);
    }
}

#[godot_api(secondary)]
impl GSSimFigureSteps {
    /// The upper stage of every figure in [param figures]. True when a figure went through the script's own steps, which may
    /// have queued a row for its rig.
    #[func(gd_self)]
    pub(crate) fn upper_all(mut this: Gd<Self>, figures: AnyArray, states: AnyArray) -> bool {
        crate::calls::hit("GSSimFigureSteps.upper_all");
        let k = Kit {
            b: BASE.with(Rc::clone),
            n: OWN.with(Rc::clone),
            clips: CLIP_NAMES.with(Rc::clone),
            states: states
                .iter_shared()
                .map(|name| name.try_to().unwrap_or_default())
                .collect(),
        };
        let n = UPPER.with(Rc::clone);
        let mut plain = false;
        for figure in figures.iter_shared() {
            let Ok(f) = figure.try_to::<Script>() else {
                continue;
            };
            let state = state_at(&k, &f);
            let skeleton = field::<Gd<Skeleton3D>>(&f, &k.b._skeleton);
            let player = field::<Gd<AnimationPlayer>>(&f, &k.b._anim);
            let body = skeleton.as_ref().zip(player.as_ref());
            if let Some((skeleton, player)) = body {
                overlays(&k, &n, &f, skeleton, player);
            }
            springs(&k, &n, &f, state, body);
            let near = yes(&f, &k.b._st_seen) && real(&f, &k.b._st_far) <= ANIM_FAR;
            match part(&f, &k.b.carry) {
                Some(mut carry) if is_told(&k, &n, &f, &carry, near) => {
                    arms(&mut this, &k, &n, &f, &mut carry, state)
                }
                Some(mut carry) => {
                    if !bind::draw(&mut this, &k, &n, &f, &mut carry, state) {
                        call(&f, &n._upper_plain, &[]);
                        plain = true;
                    }
                }
                None => {}
            }
        }
        plain
    }
}
