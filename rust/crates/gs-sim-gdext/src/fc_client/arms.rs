//! `GSSimFcArms`: Fatal Contact's first-person arms each frame (`game/fc_view_arms.gd`): placed on the view and fitted
//! to the gun by [`GSSimViewFollow`], kept on the gun's render layer, stepped, and their gloves' cuffs turned to the
//! forearms. The kill view's arms go through the same layer and cuff steps ([`Dress`]). Nothing is bound across a
//! script call.

use crate::killview_roster::names;
use crate::roster_tick::field;
use crate::view_follow::{GSSimViewFollow, holding, model_of};
use godot::builtin::AnyArray;
use godot::builtin::math::ApproxEq;
use godot::classes::{MeshInstance3D, Node, Node3D, Skeleton3D, VisualInstance3D};
use godot::prelude::*;
use std::rc::Rc;

names! {
    // The host.
    arms, body, camera, fallback, _depth, draw_at_gun_depth,
    // The rig, its figure and its hands.
    look, _build_stage, _arms, _skeleton, _hands, _mesh, tick,
    // The view model.
    view_layer,
    // The cuff script.
    most, _fit,
}

thread_local! {
    static NAMES: Rc<Names> = Rc::new(Names::new());
}

type Script = Gd<Object>;

/// What a rig was last put on: a rebuild makes new meshes on layer 1, so its layer is set again after each one.
#[derive(Default)]
pub(crate) struct Dress {
    cuff: Option<Script>,
    rig: i64,
    look: Option<InstanceId>,
    layer: i64,
    built: bool,
}

impl Dress {
    pub(crate) fn set_cuff(&mut self, script: Script) {
        self.cuff = Some(script);
    }

    /// Puts `arms` on `model`'s view layer when either changed since the last call.
    pub(crate) fn follow_layer(&mut self, arms: &Script, model: &Script) {
        let n = NAMES.with(Rc::clone);
        let rig = arms.instance_id().to_i64();
        let look = field::<Script>(arms, &n.look).map(|l| l.instance_id());
        let layer = field(model, &n.view_layer).unwrap_or(0);
        let built = field::<i64>(arms, &n._build_stage) == Some(0);
        if rig == self.rig && look == self.look && layer == self.layer && built == self.built {
            return;
        }
        (self.rig, self.look, self.layer, self.built) = (rig, look, layer, built);
        if (1..=32).contains(&layer)
            && let Ok(node) = arms.clone().try_cast::<Node>()
        {
            put_meshes(node, 1 << (layer - 1));
        }
    }

    /// Turns the cuffs of `arms`' drawn hands to their forearms; call after its tick.
    pub(crate) fn turn_cuffs(&self, arms: &Script) {
        let n = NAMES.with(Rc::clone);
        let Some(cuff) = &self.cuff else { return };
        let Some(skeleton) = field::<Script>(arms, &n._arms)
            .and_then(|figure| field::<Gd<Skeleton3D>>(&figure, &n._skeleton))
        else {
            return;
        };
        let Some(hands) = field::<AnyArray>(arms, &n._hands).filter(|h| h.len() >= 2) else {
            return;
        };
        let most = field::<f64>(cuff, &n.most).unwrap_or(0.0);
        for (hand, forearm) in hands.iter_shared().zip(["LowerArm.R", "LowerArm.L"]) {
            if let Ok(hand) = hand.try_to::<Gd<Node3D>>() {
                turn_cuff(&n, cuff, &skeleton, hand, forearm, most);
            }
        }
    }
}

fn put_meshes(node: Gd<Node>, mask: u32) {
    if let Ok(mut drawn) = node.clone().try_cast::<VisualInstance3D>() {
        drawn.set_layer_mask(mask);
    }
    for child in node.get_children().iter_shared() {
        put_meshes(child, mask);
    }
}

fn turn_cuff(
    n: &Names,
    script: &Script,
    skeleton: &Gd<Skeleton3D>,
    hand: Gd<Node3D>,
    forearm: &str,
    most: f64,
) -> Option<()> {
    if !hand.is_visible() {
        return None;
    }
    let mesh = field::<Gd<MeshInstance3D>>(&hand.clone().upcast(), &n._mesh)?;
    let elbow = skeleton.find_bone(forearm);
    let mut bones = mesh.get_parent()?.try_cast::<Skeleton3D>().ok()?;
    if elbow < 0 {
        return None;
    }
    let mut cuff = bones.find_bone("Cuff");
    if cuff < 0 {
        // Once per built hand: the wrist joint is made and weighted by the script.
        cuff = script
            .clone()
            .call(&n._fit, &[mesh.to_variant(), bones.to_variant()])
            .try_to::<i32>()
            .ok()
            .filter(|&bone| bone >= 0)?;
    }
    let frame = hand.get_global_transform();
    // A throw scales the hand to nothing: there is no frame to turn the cuff in, and orthonormalizing it panics.
    if frame.basis.determinant() == 0.0 {
        return None;
    }
    let joint = skeleton.get_global_transform() * skeleton.get_bone_global_pose(elbow).origin;
    let line = frame.basis.orthonormalized().inverse() * (frame.origin - joint);
    let turn = cuff_turn(line, most);
    if !turn.approx_eq(&bones.get_bone_pose_rotation(cuff)) {
        bones.set_bone_pose_rotation(cuff, turn);
    }
    Some(())
}

/// The cuff's turn in the hand's frame for a forearm running along `line` (elbow to wrist), by `limit` degrees at most.
fn cuff_turn(line: Vector3, limit: f64) -> Quaternion {
    let axis = Vector3::UP.cross(line);
    if axis.length() < 0.0001 {
        return Quaternion::default();
    }
    let angle = f64::from(Vector3::UP.angle_to(line)).min(limit.to_radians());
    Quaternion::from_axis_angle(axis.normalized(), angle as f32)
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcArms {
    dress: Dress,
}

#[godot_api]
impl GSSimFcArms {
    /// Takes the script that makes a glove's wrist joint (`fc_glove_cuff.gd`).
    #[func]
    fn setup(&mut self, cuff: Script) {
        crate::calls::hit("GSSimFcArms.setup");
        self.dress.set_cuff(cuff);
    }

    /// One frame of `host`'s arms. False when its plain fallback gave up on them, so the host stops asking.
    #[func(gd_self)]
    pub(crate) fn frame(
        mut this: Gd<Self>,
        host: Gd<Node3D>,
        follow: Gd<GSSimViewFollow>,
        delta: f64,
    ) -> bool {
        crate::calls::hit("GSSimFcArms.frame");
        let Some(speed) = follow.bind().follow_frame(host.clone()) else {
            return true;
        };
        let n = NAMES.with(Rc::clone);
        let host: Script = host.upcast();
        let Some(mut arms) = field::<Script>(&host, &n.arms) else {
            return true;
        };
        let model = model_of(&host);
        if let Some(model) = &model {
            this.bind_mut().dress.follow_layer(&arms, model);
        }
        let deep = field(&host, &n.draw_at_gun_depth).unwrap_or(false) && holding(&host, &arms);
        let depth: f64 = if deep {
            field(&host, &n._depth).unwrap_or(1.0)
        } else {
            1.0
        };
        let camera =
            field::<Script>(&host, &n.body).and_then(|body| field::<Script>(&body, &n.camera));
        if let Some(mut fallback) = field::<Script>(&host, &n.fallback) {
            let args = [
                arms.to_variant(),
                model.to_variant(),
                camera.to_variant(),
                depth.to_variant(),
            ];
            if !fallback.call(&n.tick, &args).try_to().unwrap_or(false) {
                return false;
            }
        }
        // Not while dead: a tick counts as a drawn frame, so the next life's first grip would be eased in from the dead
        // hand's pose.
        if speed < 0.0 {
            return true;
        }
        #[cfg(feature = "arms")]
        if let Ok(mut node) = arms.clone().try_cast::<Node3D>() {
            crate::arms_tick::pose(&mut node, speed, delta);
        }
        #[cfg(not(feature = "arms"))]
        arms.call(&n.tick, &[speed.to_variant(), delta.to_variant()]);
        this.bind().dress.turn_cuffs(&arms);
        true
    }
}
