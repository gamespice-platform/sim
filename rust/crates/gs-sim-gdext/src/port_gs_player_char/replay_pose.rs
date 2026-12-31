//! `GSSimReplayPose`: one figure's drawn pose as a row, and that figure drawn between two rows. It took over
//! gs-player-char's `GSHumanoidPoseRecord` and `GSHumanoidFigure.pose_record`, `pose_apply`, `_mark_unheld`,
//! `_apply_record` and `_solve_unheld`. [`crate::killcam_poses`] and [`crate::killcam_draw`] do the same for every
//! ordinary body of a kill view at once; this is for the bodies they leave out.
//!
//! A row is `[bone count, the model's basis and origin (12), every bone's rotation (4 each), the root bones' positions
//! (3 each)]`. The bone count is negated when a gun was held but its hold was not solved.

use godot::classes::{Node3D, Skeleton3D};
use godot::prelude::*;

use crate::figure_crowd::part;
use crate::figure_own::scale_hidden;
use crate::figure_steps::GSSimFigureSteps;
use crate::killview_roster::names;
use crate::roster_tick::{field, put};
use crate::{figure_tick, pose};

/// `GSHumanoidFigure.Hold.GUN` and `GSHumanoidOwnView.THIRD`.
const GUN: i64 = 1;
const THIRD: i64 = 0;
/// `GSHumanoidFigure.SUPPORT_RANGE`, the nearer of it and `ANIM_FAR`.
const HELD_WITHIN: f64 = 22.0;
const DEATH: &str = "death";

names! {
    _skeleton, _model, _worn, _own, carry, weight, hold, downed, clip, first_person, _st_seen, _st_far,
    _support_weight, _regrip_blend,
    // The skeleton's metas.
    pose_roots, pose_roots_n,
}

thread_local! {
    static NAMES: std::rc::Rc<Names> = std::rc::Rc::new(Names::new());
}

/// Bones whose position a clip moves: those without a parent and their children (the hips). Found once per skeleton
/// and bone count (kept in its meta), since a rig's parents do not change.
pub(crate) fn roots(skeleton: &Gd<Skeleton3D>) -> PackedInt32Array {
    let n = NAMES.with(std::rc::Rc::clone);
    let count = skeleton.get_bone_count();
    if skeleton.has_meta(&n.pose_roots)
        && skeleton.has_meta(&n.pose_roots_n)
        && skeleton.get_meta(&n.pose_roots_n).try_to::<i64>().ok() == Some(i64::from(count))
        && let Ok(known) = skeleton.get_meta(&n.pose_roots).try_to()
    {
        return known;
    }
    let mut found = PackedInt32Array::new();
    for bone in 0..count {
        let parent = skeleton.get_bone_parent(bone);
        if parent < 0 || skeleton.get_bone_parent(parent) < 0 {
            found.push(bone);
        }
    }
    let mut skeleton = skeleton.clone();
    skeleton.set_meta(&n.pose_roots, &found.to_variant());
    skeleton.set_meta(&n.pose_roots_n, &i64::from(count).to_variant());
    found
}

/// Whether the row of [param figure] is one whose hold was not solved: the body was off every camera or far, or is the
/// player's own, with no gun model to reach for.
fn unheld(n: &Names, figure: &Gd<Object>) -> bool {
    if field::<i64>(figure, &n.hold) != Some(GUN)
        || field::<bool>(figure, &n.downed).unwrap_or(false)
        || field::<StringName>(figure, &n.clip).is_some_and(|clip| clip == DEATH)
    {
        return false;
    }
    field::<i64>(figure, &n.first_person) != Some(THIRD)
        || !field::<bool>(figure, &n._st_seen).unwrap_or(false)
        || field::<f64>(figure, &n._st_far).is_none_or(|far| far > HELD_WITHIN)
}

/// The pose of [param figure] as drawn now (overlays, aim and swim tilt included); empty without a body.
pub(crate) fn read(figure: &Gd<Object>) -> PackedFloat32Array {
    let n = NAMES.with(std::rc::Rc::clone);
    let (Some(skeleton), Some(model)) = (
        field::<Gd<Skeleton3D>>(figure, &n._skeleton),
        field::<Gd<Node3D>>(figure, &n._model),
    ) else {
        return PackedFloat32Array::new();
    };
    let mut row = pose::read(&skeleton, &model, &roots(&skeleton));
    if !row.is_empty() && unheld(&n, figure) {
        row[0] = -row[0];
    }
    row
}

/// Makes the bone count of [param row] positive; whether it was negated.
fn unmark(row: &mut PackedFloat32Array) -> bool {
    let marked = row.as_slice().first().is_some_and(|&count| count < 0.0);
    if marked {
        row[0] = -row[0];
    }
    marked
}

/// Draws [param figure] between two rows, [param alpha] of the way to [param b]. False (and nothing changed) when
/// either is from another skeleton.
pub(crate) fn draw(
    figure: &mut Gd<Node3D>,
    mut a: PackedFloat32Array,
    mut b: PackedFloat32Array,
    alpha: f64,
) -> bool {
    let n = NAMES.with(std::rc::Rc::clone);
    let mut f = figure.clone().upcast::<Object>();
    let (Some(mut skeleton), Some(mut model)) = (
        field::<Gd<Skeleton3D>>(&f, &n._skeleton),
        field::<Gd<Node3D>>(&f, &n._model),
    ) else {
        return false;
    };
    let a_marked = unmark(&mut a);
    let b_marked = unmark(&mut b);
    let roots = roots(&skeleton);
    if !pose::blend(
        &mut skeleton,
        &mut model,
        a.as_slice(),
        b.as_slice(),
        alpha,
        roots.as_slice(),
    ) {
        return false;
    }
    let dead = field::<StringName>(&f, &n.clip).is_some_and(|clip| clip == DEATH);
    if (a_marked || b_marked) && !dead {
        solve_hold(&n, &mut f, &mut skeleton);
    }
    figure_tick::replayed(figure);
    if !f.get(&n._worn).is_nil() {
        GSSimFigureSteps::figure_worn(f);
    }
    true
}

/// Both hands on the gun at full weight, whatever the live body does by now: it may have died or let go since the row
/// was recorded, and its eased-out weights would leave one arm hanging. The live state is put back after. Every bone
/// was just written, so the solve starts from the row and does not add up.
fn solve_hold(n: &Names, f: &mut Gd<Object>, skeleton: &mut Gd<Skeleton3D>) {
    let Some(mut carry) = part(f, &n.carry) else {
        return;
    };
    let eased = [&n._support_weight, &n._regrip_blend, &n.downed];
    let was = eased.map(|name| f.get(name));
    let weight = carry.get(&n.weight);
    put(f, &n._support_weight, 1.0_f64);
    put(f, &n._regrip_blend, 1.0_f64);
    put(f, &n.downed, false);
    put(&mut carry, &n.weight, 1.0_f64);
    // The player's own first-person body stands collapsed between steps: nothing to solve on.
    let own = part(f, &n._own);
    if let Some(own) = &own {
        scale_hidden(own, skeleton, false);
    }
    GSSimFigureSteps::figure_carry(f.clone());
    GSSimFigureSteps::figure_support(f.clone());
    if let Some(own) = &own {
        scale_hidden(own, skeleton, true);
    }
    carry.set(&n.weight, &weight);
    for (name, value) in eased.into_iter().zip(&was) {
        f.set(name, value);
    }
}

/// The script's way to one figure's row, for tools and checks.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimReplayPose {}

#[godot_api]
impl GSSimReplayPose {
    /// The pose of [param figure] (a `GSHumanoidFigure`) as drawn now; [method apply] puts it back.
    #[func]
    fn record(figure: Gd<Object>) -> PackedFloat32Array {
        crate::calls::hit("GSSimReplayPose.record");
        read(&figure)
    }

    /// Draws [param figure] between two [method record]s, [param alpha] of the way to [param b]. False (and nothing
    /// changed) when either is from another skeleton.
    #[func]
    fn apply(
        mut figure: Gd<Node3D>,
        a: PackedFloat32Array,
        b: PackedFloat32Array,
        alpha: f64,
    ) -> bool {
        crate::calls::hit("GSSimReplayPose.apply");
        draw(&mut figure, a, b, alpha)
    }
}
