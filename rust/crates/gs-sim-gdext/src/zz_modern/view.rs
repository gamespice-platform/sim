//! `GSSimModernView`: a first-person modern weapon's whole frame in one call: its pose, the reload's sound cues, the slide,
//! the scope's hiding of the gun, the hands and the reload in them.

use godot::builtin::{EulerOrder, VarDictionary};
use godot::classes::{AudioStream, Node3D, RefCounted};
use godot::prelude::*;

use super::{alive, live, pose};
use crate::names::{held, names, read, write};

names!(ViewNames {
    pose,
    carrier_speed,
    show_arms,
    rig,
    tick,
    grip,
    support,
    prop,
    rot,
    slide,
    cues = "_cues",
    parts = "_parts",
    animated = "_animated",
    arms = "_arms",
    scope_zoom = "_scope_zoom",
    palm = "_palm",
    support_point = "_support",
    one_handed = "_one_handed",
    slide_travel = "_slide_travel",
    held_grip = "_grip",
    reload_now = "_reload",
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
            if let Some(kind) = cue
                .get(1)
                .and_then(|v| v.try_to_relaxed::<StringName>().ok())
            {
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

/// The model sets up the grip and reload prop at equip time. During a frame the hand only
/// follows the moving points and samples the active reload.
fn hands(view: &View, arms: &mut Gd<Node3D>, progress: f64, k: &ViewNames) {
    let Some(mut grip) = held::<Object>(arms, &k.held_grip) else {
        return;
    };
    let running = |arms: &Gd<Node3D>| {
        held::<Object>(arms, &k.reload_now).is_some_and(|mut r| crate::view_reload::running(&mut r))
    };
    write(&mut grip, &k.grip, read::<Vector3>(view, &k.palm));
    if !read::<bool>(view, &k.one_handed) && !running(arms) {
        write(
            &mut grip,
            &k.support,
            read::<Vector3>(view, &k.support_point),
        );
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
        hands(view, &mut arms, pose::reload(held_pose), k);
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimModernView {}

#[godot_api]
impl GSSimModernView {
    #[func]
    fn show_weapon(view: Gd<Node3D>, id: StringName, draw: bool) {
        let _entered = crate::stock::entered(&view, "show_weapon");
        super::equip::build::show(view, id, draw);
    }

    #[func]
    fn dress(view: Gd<Node3D>, world: bool) {
        super::equip::dress::apply(view, world);
    }

    #[func]
    fn dress_models(
        model: Option<Gd<Node3D>>,
        id: StringName,
        catalogue: Option<Gd<Object>>,
        fit: Option<Gd<Object>>,
    ) -> i64 {
        model.map_or(0, |model| {
            super::equip::dress::models(model, &id, catalogue, fit)
        })
    }

    #[func]
    fn switched(&self, from: i64, to: i64, view: Gd<Node3D>) {
        let _entered = crate::stock::entered(&view, "_on_switched");
        super::equip::changed(view, Some((from, to)));
    }
    #[func]
    fn carried(&self, view: Gd<Node3D>) {
        super::equip::changed(view, None);
    }

    #[func]
    fn shot(view: Gd<Node3D>, strength: f64, yaw: f64) {
        let _entered = crate::stock::entered(&view, "play_shot");
        super::shot::local(view, strength, yaw);
    }
    #[func]
    fn used(&self, outcome: Option<Gd<Object>>, view: Gd<Node3D>) {
        super::shot::used(outcome, view);
    }
    #[func]
    fn dry(&self, slot: i64, view: Gd<Node3D>) {
        super::shot::dry(slot, view);
    }
    #[func]
    fn reload(&self, slot: i64, view: Gd<Node3D>) {
        super::shot::reload(slot, view);
    }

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

    /// gs-audio's stock sound for a weapon's use, or null.
    #[func]
    fn stock_sound(id: StringName, kind: StringName) -> Option<Gd<AudioStream>> {
        super::sound::stock(&id, &kind)
    }

    /// Draws the pose as it stands, without a step: after a shot, a new weapon or a fitting.
    #[func]
    pub(super) fn apply(view: Gd<Node3D>) {
        crate::calls::hit("GSSimModernView.apply");
        KEYS.with(|k| {
            if let Some(held_pose) = held::<RefCounted>(&view, &k.pose) {
                apply(&view, &held_pose, k);
            }
        });
    }
}
