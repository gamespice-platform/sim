//! `GSSimModernView`: a first-person modern weapon's whole frame in one call: its pose, the reload's sound cues, the slide,
//! the scope's hiding of the gun, the hands and the reload in them.

use godot::builtin::{EulerOrder, VarDictionary};
use godot::classes::{Node3D, RefCounted};
use godot::prelude::*;

use super::{alive, live, pose};
use crate::names::{held, names, read, write};

names!(ViewNames {
    pose,
    weapon_id,
    carrier_speed,
    show_arms,
    rig,
    tick,
    grip,
    anchor,
    support,
    kind,
    hold,
    reload,
    prop,
    rot,
    slide,
    cues = "_cues",
    parts = "_parts",
    animated = "_animated",
    arms = "_arms",
    mag_part = "_mag_part",
    scope_zoom = "_scope_zoom",
    palm = "_palm",
    support_point = "_support",
    one_handed = "_one_handed",
    hand_kind = "_hand_kind",
    slide_travel = "_slide_travel",
    held_grip = "_grip",
    reload_now = "_reload",
    reload_for = "_reload_for",
    real_mag = "_real_mag",
});

thread_local! {
    static KEYS: ViewNames = ViewNames::default();
}

/// How far into the aim a fitted scope takes the screen over (`ZzViewModel.SCOPED_AT`).
const SCOPED_AT: f64 = 0.95;

type View = Gd<Node3D>;

/// Plays the reload's sounds that came due. A switch or an end that cut the reload short makes the remaining ones void.
fn run_cues(view: &mut View, reloading: bool, delta: f64, k: &ViewNames) {
    let mut cues: VarArray = read(view, &k.cues);
    if cues.is_empty() {
        return;
    }
    if !reloading {
        cues.clear();
        return;
    }
    // Backwards, so a due cue can leave the list.
    for i in (0..cues.len()).rev() {
        let Some(mut cue) = cues.get(i).and_then(|c| c.try_to::<VarArray>().ok()) else {
            continue;
        };
        let left = cue
            .get(0)
            .and_then(|v| v.try_to_relaxed::<f64>().ok())
            .unwrap_or(0.0)
            - delta;
        cue.set(0, &left.to_variant());
        if left <= 0.0 {
            cues.remove(i);
            if let Some(kind) = cue.get(1).and_then(|v| v.try_to::<StringName>().ok()) {
                super::sound::play(view, kind);
            }
        }
    }
}

/// The slide rides back along the model's own axis (+Z is rearward).
fn move_slide(view: &View, held_pose: &pose::Pose, k: &ViewNames) {
    let parts: VarDictionary = read(view, &k.parts);
    let Some(slide) = parts
        .get(&k.slide)
        .and_then(|p| p.try_to::<VarArray>().ok())
    else {
        return;
    };
    let part = |i: usize| slide.get(i).unwrap_or_default();
    let Some(mut node) = alive::<Node3D>(&part(0)) else {
        return;
    };
    let rest: Vector3 = part(1).try_to().unwrap_or_default();
    let turn: Basis = part(2).try_to().unwrap_or_default();
    let back = read::<f64>(view, &k.slide_travel) * pose::slide_back(held_pose);
    node.set_position(rest + turn * Vector3::new(0.0, 0.0, back as f32));
}

/// Whether the arms' grip is still the one for this weapon on this node; a script call makes a new one.
fn same_grip(
    grip: &Gd<Object>,
    view: &View,
    animated: &Gd<Node3D>,
    one: bool,
    k: &ViewNames,
) -> bool {
    live::<Node3D>(grip, &k.anchor).is_some_and(|a| a == *animated)
        && read::<StringName>(grip, &k.kind) == read::<StringName>(view, &k.hand_kind)
        && read::<Vector3>(grip, &k.support).is_finite() != one
}

/// The hands on the weapon and the magazine change in them.
fn hands(view: &View, arms: &mut Gd<Node3D>, animated: &Gd<Node3D>, progress: f64, k: &ViewNames) {
    let palm: Vector3 = read(view, &k.palm);
    let support: Vector3 = read(view, &k.support_point);
    let one: bool = read(view, &k.one_handed);
    let id = view.get(&k.weapon_id);
    let running = |arms: &Gd<Node3D>| {
        held::<Object>(arms, &k.reload_now).is_some_and(|mut r| crate::view_reload::running(&mut r))
    };
    match held::<Object>(arms, &k.held_grip).filter(|g| same_grip(g, view, animated, one, k)) {
        Some(mut grip) => {
            write(&mut grip, &k.grip, palm);
            if !one && !running(arms) {
                write(&mut grip, &k.support, support);
            }
        }
        None => {
            arms.call(
                &k.hold,
                &[
                    animated.to_variant(),
                    id.clone(),
                    palm.to_variant(),
                    support.to_variant(),
                ],
            );
        }
    }
    if arms.get(&k.reload_for) != id {
        arms.call(
            &k.reload,
            &[id, progress.to_variant(), view.get(&k.mag_part)],
        );
        return;
    }
    let Some(mut reload) = held::<Object>(arms, &k.reload_now) else {
        return;
    };
    crate::view_reload::apply(&mut reload, arms.get(&k.held_grip), progress);
    if !read::<bool>(arms, &k.real_mag)
        && let Some(mut prop) = live::<Node3D>(&reload, &k.prop)
    {
        prop.set_visible(running(arms));
    }
}

fn apply(view: &View, held_pose: &pose::Pose, k: &ViewNames) {
    let profile = pose::profile(held_pose);
    let Some(mut animated) = live::<Node3D>(view, &k.animated).filter(|_| !profile.is_empty())
    else {
        return;
    };
    let aimed = pose::aimed(held_pose);
    // The gun rests turned a little in and canted (the style's "rot", degrees) so the firing hand and the fore-end are not
    // hidden behind the receiver; aiming squares it up.
    let rot = profile
        .get(&k.rot)
        .and_then(|r| r.try_to::<Vector3>().ok())
        .unwrap_or_default()
        * (1.0 - aimed) as f32;
    let rest = Transform3D::new(
        Basis::from_euler(
            EulerOrder::YXZ,
            Vector3::new(rot.x.to_radians(), rot.y.to_radians(), rot.z.to_radians()),
        ),
        pose::hold(held_pose, &profile),
    );
    // A rotation about the grip, not about the camera: the origin is the grip, so applying the offset in the weapon's own
    // frame turns the gun in the hand instead of swinging it across the screen.
    animated.set_transform(rest * pose::offset(held_pose));
    move_slide(view, held_pose, k);
    let scoped = read::<f64>(view, &k.scope_zoom) > 0.0 && aimed >= SCOPED_AT;
    animated.set_visible(!scoped);
    if let Some(mut arms) = live::<Node3D>(view, &k.arms) {
        arms.set_visible(read::<bool>(view, &k.show_arms) && !scoped);
        hands(view, &mut arms, &animated, pose::reload(held_pose), k);
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimModernView {}

#[godot_api]
impl GSSimModernView {
    /// One frame of a `ZzViewModel`.
    #[func]
    pub(super) fn step(mut view: Gd<Node3D>, delta: f64) {
        crate::calls::hit("GSSimModernView.step");
        KEYS.with(|k| {
            let Some(mut held_pose) = held::<RefCounted>(&view, &k.pose) else {
                return;
            };
            let speed: f64 = read(&view, &k.carrier_speed);
            pose::advance(&mut held_pose, delta, speed);
            run_cues(&mut view, pose::reload(&held_pose) >= 0.0, delta, k);
            apply(&view, &held_pose, k);
            let rig = live::<Node3D>(&view, &k.arms).and_then(|a| live::<Object>(&a, &k.rig));
            if let Some(mut rig) = rig {
                #[cfg(feature = "arms")]
                if let Ok(mut arms) = rig.clone().try_cast::<Node3D>() {
                    crate::arms_tick::pose(&mut arms, speed, delta);
                    return;
                }
                rig.call(&k.tick, &[speed.to_variant(), delta.to_variant()]);
            }
        });
    }

    /// Draws the pose as it stands, without a step: after a shot, a new weapon or a fitting.
    #[func]
    fn apply(view: Gd<Node3D>) {
        crate::calls::hit("GSSimModernView.apply");
        KEYS.with(|k| {
            if let Some(held_pose) = held::<RefCounted>(&view, &k.pose) {
                apply(&view, &held_pose, k);
            }
        });
    }
}
