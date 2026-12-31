//! The clip stage of the figures posed in stages: every one's limits undone, then its clip stepped at the matched rate on
//! the pool, the bones written here in order. Script is called when a clip changes, seeks or drops its fingers.

use super::*;
use crate::clip_batch::Job;
use gs_sim_clips::stride::Gait;

/// Past here a figure's fingers are left alone (`GSHumanoidFigure.ANIM_FAR`).
pub(super) const ANIM_FAR: f64 = 45.0;

const WALK: usize = 1;
const RUN: usize = 2;
const CROUCH_WALK: usize = 4;

names! {
    _action_from, _play, _seek_clip, _set_clip_detail, velocity,
}

thread_local! {
    static CLIP_STAGE: Rc<Names> = Rc::new(Names::new());
}

/// The clip each figure was told to play, at its rate.
fn played(k: &Kit, n: &Names, f: &mut Script) {
    let b = &k.b;
    if empty(f, &b._anim) {
        return;
    }
    let wanted = field::<VarArray>(f, &b._st_wanted).unwrap_or_default();
    let clip: StringName = wanted
        .get(0)
        .and_then(|name| name.try_to().ok())
        .unwrap_or_default();
    let rate: f64 = wanted
        .get(1)
        .and_then(|rate| rate.try_to().ok())
        .unwrap_or(1.0);
    if field::<StringName>(f, &b.clip).is_some_and(|now| now == clip) {
        if num(f, &b._rate_set) != Some(rate)
            || !same(f, &b._rate_clips, f, &b._clips)
            || !same(f, &b._rate_anim, f, &b._anim)
        {
            write_rate(b, f, rate);
            if let Some(mut clips) = field::<Gd<GSSimClipPlayer>>(f, &b._clips) {
                clips.bind_mut().scale(rate as f32);
            }
        }
        put(f, &b._clip_seeded, true);
    } else {
        call(f, &n._play, &[clip.to_variant(), rate.to_variant()]);
    }
    let from = num(f, &n._action_from).unwrap_or(-1.0);
    if from >= 0.0 && field::<StringName>(f, &b.clip) == field(f, &b._action_full) {
        call(f, &n._seek_clip, &[from.to_variant()]);
        put(f, &n._action_from, -1.0);
    }
}

/// The figure's clip step as plain data, its player moved out.
fn job(k: &Kit, n: &Names, f: &Script) -> Option<(Gd<GSSimClipPlayer>, Job)> {
    let b = &k.b;
    let mut clips = field::<Gd<GSSimClipPlayer>>(f, &b._clips)?;
    let far = real(f, &b._st_far) > ANIM_FAR;
    if far != yes(f, &b._clips_far) {
        call(f, &n._set_clip_detail, &[far.to_variant()]);
    }
    let clip: StringName = field(f, &b.clip)?;
    let state: StringName = field(f, &b.state).unwrap_or_default();
    let strides = [WALK, RUN, CROUCH_WALK]
        .iter()
        .any(|at| k.states.get(*at) == Some(&state));
    let table = if strides && k.clips.strides(&clip) {
        stride_table(k, f, &clip)
    } else {
        PackedFloat32Array::new()
    };
    let legs = part(f, &b.legs)?;
    let moved = field::<AnyDictionary>(f, &b._motion)
        .is_some_and(|motion| motion.contains_key(&n.velocity.to_variant()));
    let gait = Gait {
        speed: if moved {
            real(&legs, &b.along_speed)
        } else {
            real(f, &b._st_speed)
        },
        dt: real(f, &b._st_delta),
        back: if yes(&legs, &b.backward) { -1.0 } else { 1.0 },
        max_rate: real(f, &b.stride_max_rate),
        span: real(f, &b.stride_rate_span),
    };
    let (player, set, which) = clips.bind_mut().take_job(&clip)?;
    let job = Job {
        player,
        set,
        clip: which,
        table: table.to_vec(),
        gait,
        matched: f64::NAN,
    };
    Some((clips, job))
}

/// The clip's stride table; script fills it once per body.
pub(crate) fn stride_table(k: &Kit, f: &Script, clip: &StringName) -> PackedFloat32Array {
    let name = clip.to_variant();
    field::<AnyDictionary>(f, &k.n._strides)
        .and_then(|all| all.get(&name))
        .unwrap_or_else(|| call(f, &k.n._stride_for, &[name]))
        .try_to()
        .unwrap_or_default()
}

/// The clip stage for every figure in [param live].
pub(super) fn step(steps: &Gd<GSSimFigureSteps>, k: &Kit, live: &mut [Script], threads: i64) {
    let slots: PackedInt32Array = live
        .iter()
        .map(|f| field::<i64>(f, &k.b._step_slot).unwrap_or(-1) as i32)
        .collect();
    steps.clone().bind_mut().restore(slots);

    let n = CLIP_STAGE.with(Rc::clone);
    let mut jobs = Vec::with_capacity(live.len());
    let mut owners = Vec::with_capacity(live.len());
    for (at, f) in live.iter_mut().enumerate() {
        played(k, &n, f);
        if let Some((clips, job)) = job(k, &n, f) {
            jobs.push(job);
            owners.push((at, clips));
        }
    }
    crate::pool::each(&mut jobs, threads.max(0) as usize, Job::run);
    for ((at, mut clips), job) in owners.into_iter().zip(jobs) {
        clips.bind_mut().put_job(job.player);
        write_rate(&k.b, &mut live[at], job.matched);
    }
}
