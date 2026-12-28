//! `GSSimViewArms.reach_pass`: `GSPlayerViewArms._reach` whole, from putting last frame's stretch back
//! to the skin binds that follow this frame's, in one call. The stages are gs-sim-arms' own.

use std::collections::HashMap;

use godot::classes::{MeshInstance3D, Skeleton3D, Skin};
use godot::prelude::*;
use gs_sim_arms::{
    Aabb as Box3, ArmIn, ArmOut, CLEAR, Cut, EXTEND, Eye, HOLD_CLEAR_TURN, LeanIn, Pose, PoseXform,
    SLIDE, StretchIn, UNWIND, Vec3 as V3, bind_stretch, ease_lean, extend_limit_to, finite, lean,
    reach_arm, stretch,
};
use gs_sim_figure::global_pose;

use crate::arms::{GSSimViewArms, Skel, arm, pxf, v3};

/// `reach_pass`' flags: `extend_reach`, `hold_clear_turn`, the figure leans, the grip takes two hands,
/// the left target is given (world), there is a camera, the left arm is drawn.
const REACH: i64 = 1;
const HOLD: i64 = 2;
const LEAN: i64 = 4;
const TWO: i64 = 8;
const FREE: i64 = 16;
const EYE: i64 = 32;
const LEFT: i64 = 64;

/// The bones and skin binds a reach stretched, and the view mesh's own copy of its skin.
#[derive(Default)]
pub(crate) struct Stretched {
    skeleton: Option<InstanceId>,
    bones: Vec<i32>,
    skin: Option<Gd<Skin>>,
    /// Each bone's bind in `skin`, -1 without one.
    bind_of: HashMap<i32, i32>,
    binds: Vec<(i32, Transform3D)>,
    /// `_hold_cuts`: each arm's upper bind cut past the shoulder (-1: none), its elbow in that
    /// bind's space, and its share of the upper arm.
    cuts: [(i32, Vector3, f64); 2],
    /// The forearm bone of each cut.
    forearms: [i32; 2],
}

impl Stretched {
    /// `_reset_reach`: every stretched bone back at its rest place, every bind as it was.
    fn put_back(&mut self, skel: &mut Skel) {
        let id = skel.gd.instance_id();
        if self.skeleton != Some(id) {
            self.skeleton = Some(id);
            self.bones.clear();
        }
        for bone in self.bones.drain(..) {
            let rest = v3(skel.gd.get_bone_rest(bone).origin);
            skel.set_pos(bone, rest);
        }
        if let Some(skin) = &mut self.skin {
            for &(bind, was) in self.binds.iter().rev() {
                skin.set_bind_pose(bind, was);
            }
        }
        self.binds.clear();
    }

    /// `_stretch_binds`.
    fn stretch_binds(&mut self, skel: &Skel, mesh: &mut Gd<MeshInstance3D>) {
        for i in 0..self.bones.len() {
            let bone = self.bones[i];
            let parent = skel.parent(bone);
            if parent < 0 {
                continue;
            }
            let from = v3(skel.gd.get_bone_rest(bone).origin);
            let by = skel.pose(bone).origin - from;
            let Some(by) = bind_stretch(from, by) else {
                continue;
            };
            // Several children of one parent (the finger roots) stretch it once, by the first.
            if self.bones[..i].iter().any(|&b| skel.parent(b) == parent) {
                continue;
            }
            self.stretch_bind(skel, mesh, parent, &by);
        }
        self.hold_cuts(skel, mesh);
    }

    /// `_hold_cuts`: the arms' cuts stay at the shoulder when the upper arm stretched. No cuts until
    /// [`GSSimViewArms::hold_cuts`] gives them (zeroed shares move nothing).
    fn hold_cuts(&self, skel: &Skel, mesh: &mut Gd<MeshInstance3D>) {
        let Some(mut skin) = mesh.get_skin() else {
            return;
        };
        for (i, &(bind, elbow, share)) in self.cuts.iter().enumerate() {
            let forearm = self.forearms[i];
            if bind < 0 || forearm < 0 || share == 0.0 {
                continue;
            }
            let mut pose = skin.get_bind_pose(bind);
            let rest = skel.gd.get_bone_rest(forearm).origin;
            let by = pose * elbow - rest;
            if (by.length_squared() as f64) < 0.000001 || by.dot(rest) <= 0.0 {
                continue;
            }
            pose.origin -= by * share as f32;
            skin.set_bind_pose(bind, pose);
        }
    }

    /// `_stretch_bind`.
    fn stretch_bind(
        &mut self,
        skel: &Skel,
        mesh: &mut Gd<MeshInstance3D>,
        bone: i32,
        by: &PoseXform,
    ) {
        let Some(worn) = mesh.get_skin() else {
            return;
        };
        let skin = match &mut self.skin {
            Some(own) if own.instance_id() == worn.instance_id() => own,
            own => {
                let copy = worn.duplicate_resource();
                self.bind_of.clear();
                mesh.set_skin(&copy);
                own.insert(copy)
            }
        };
        let bind = *self
            .bind_of
            .entry(bone)
            .or_insert_with(|| bind_of(skel, skin, bone));
        if bind < 0 {
            return;
        }
        let was = skin.get_bind_pose(bind);
        self.binds.push((bind, was));
        skin.set_bind_pose(bind, engine_xf(&by.mul(&pxf(&was))));
    }
}

/// The first bind of `skin` that drives `bone` (`_bind_bone`), -1 without one.
fn bind_of(skel: &Skel, skin: &Gd<Skin>, bone: i32) -> i32 {
    (0..skin.get_bind_count())
        .find(|&b| {
            let name = skin.get_bind_name(b);
            let drives = if name.is_empty() {
                skin.get_bind_bone(b)
            } else {
                skel.gd.find_bone(&GString::from(&name))
            };
            drives == bone
        })
        .unwrap_or(-1)
}

pub(crate) fn engine_v(v: V3) -> Vector3 {
    Vector3::new(v.x, v.y, v.z)
}

pub(crate) fn engine_xf(x: &PoseXform) -> Transform3D {
    let [a, b, c] = x.rows.map(engine_v);
    Transform3D::new(Basis::from_rows(a, b, c), engine_v(x.origin))
}

/// One arm's state between frames: its turn, last pole and pole speed; a reach that did not run
/// answers these and no gap, depth or stretch.
fn rest_of(turn: f64, pole: V3, speed: f64) -> ArmOut {
    ArmOut {
        extended: 0.0,
        turn,
        depth: 0.0,
        pole,
        speed,
        gap: 0.0,
        target: V3::default(),
    }
}

/// What both arms of one pass read.
struct Frame {
    skel: PoseXform,
    to_skel: PoseXform,
    to_anchor: PoseXform,
    bounds: Box3,
    down: V3,
    up: V3,
    eye: Option<Eye>,
    cut: Cut,
    limit: f64,
    forearm_max: f64,
    extend: bool,
    hold: u32,
}

/// One arm's part of a pass.
struct Hand {
    bones: [i32; 3],
    target: V3,
    slide_to: V3,
    pole: V3,
    flags: u32,
    /// The upper arm and the forearm stretch too (`_stretch_upper`).
    stretch: bool,
    was: ArmOut,
}

impl Frame {
    /// `_stretch_upper` then `_reach_native`; the bones moved are added to `all`.
    fn reach(&self, skel: &mut Skel, h: &Hand, moved: &mut Vec<i32>, all: &mut Vec<i32>) -> ArmOut {
        let joint = self.skel.xform(global_pose(skel, h.bones[0]).origin);
        // The upper arm's own stretch leaves its joint where it was, so one limit serves both.
        let limit = if self.extend {
            extend_limit_to(joint, h.target, self.eye.as_ref(), self.limit, &self.cut)
        } else {
            0.0
        };
        if h.stretch && self.extend && finite(h.target) {
            let input = StretchIn {
                bones: h.bones,
                to_skel: self.to_skel,
                target: h.target,
                leave: limit,
                max: self.limit.max(0.0),
                forearm_max: self.forearm_max,
            };
            let count = skel.gd.get_bone_count();
            let scale = |s: &Skel, bone: i32| s.gd.get_bone_pose_scale(bone).x as f64;
            stretch(skel, &input, count, scale, moved);
            all.extend_from_slice(moved);
        }
        let input = ArmIn {
            bones: h.bones,
            skel: self.skel,
            to_skel: self.to_skel,
            to_anchor: self.to_anchor,
            bounds: self.bounds,
            target: h.target,
            slide_to: h.slide_to,
            pole: h.pole,
            down: self.down,
            up: self.up,
            flags: self.hold
                | if limit == 0.0 {
                    h.flags & !EXTEND
                } else {
                    h.flags
                },
            extend_max: limit.max(0.0),
            prev_turn: h.was.turn,
            last_pole: h.was.pole,
            speed: h.was.speed,
        };
        let out = reach_arm(skel, &input);
        if out.extended > 0.0 {
            all.push(h.bones[0]);
        }
        out
    }
}

#[godot_api(secondary)]
impl GSSimViewArms {
    /// Both arms' whole reach (`GSPlayerViewArms._reach` past the bone lookup), the figure's lean and
    /// the stretched skin binds included. What it stretched it puts back at the next call, or at
    /// [`Self::reach_release`].
    ///
    /// `bones`: the right arm's three, then the left's. `points`: right target, support target, slide
    /// end, left target (world with `FREE`, else the figure's space), the lean before, elbow pole,
    /// support elbow pole, last pole right and left, the held weapon's box and its size. `numbers`:
    /// max lean, lean ahead, the lean's step, `extend_limit()` (below 0: none), forearm max, the
    /// camera's lens and edge, the shoulder's margin, cut and scale, then turn and pole speed, right
    /// and left. `flags`: 1 extend, 2 hold a clear turn, 4 lean, 8 two-hand grip, 16 the left target is
    /// given, 32 a camera, 64 the left arm.
    ///
    /// Returns `[state, above right, above left]`: `state` is the lean, then for each arm `[extended,
    /// turn, depth, pole.xyz, speed, gap]`, then the left target reached and how many bones moved;
    /// `above` is the pose (skeleton space) of the bone each arm hangs off.
    #[allow(clippy::too_many_arguments)]
    #[func]
    pub(crate) fn reach_pass(
        &mut self,
        mut skeleton: Gd<Skeleton3D>,
        mut figure: Gd<Node3D>,
        mesh: Option<Gd<MeshInstance3D>>,
        bones: PackedInt32Array,
        view_xf: Transform3D,
        eye_inverse: Transform3D,
        anchor_xf: Transform3D,
        points: PackedVector3Array,
        numbers: PackedFloat64Array,
        flags: i64,
    ) -> VarArray {
        crate::calls::hit("GSSimViewArms.reach_pass");
        let (Some((right, left)), Ok(p), Ok(n)) = (
            bones.as_slice().split_at_checked(3),
            <&[Vector3; 11]>::try_from(points.as_slice()),
            <[f64; 14]>::try_from(numbers.as_slice()),
        ) else {
            godot_error!("GSSimViewArms.reach_pass: 6 bones, 11 points and 14 numbers");
            return VarArray::new();
        };
        let (Some(right), Some(left)) = (
            arm(&PackedInt32Array::from(right)),
            arm(&PackedInt32Array::from(left)),
        ) else {
            godot_error!("GSSimViewArms.reach_pass: 6 bones");
            return VarArray::new();
        };
        let p = p.map(v3);
        let on = |flag: i64| flags & flag != 0;
        let mut skel = self.rig.on(&mut skeleton);
        self.pass.put_back(&mut skel);
        let above = |bone: i32| match skel.parent(bone) {
            up if up >= 0 => global_pose(&skel, up),
            _ => PoseXform::IDENTITY,
        };
        let above = [above(right[0]), above(left[0])];

        let view = pxf(&view_xf);
        let mut leaned = V3::default();
        if on(LEAN) {
            let to = lean(
                &skel,
                &LeanIn {
                    right,
                    left: (on(LEFT) && on(TWO) && finite(p[1])).then_some(left),
                    target: p[0],
                    support: p[1],
                    skel: pxf(&skel.gd.get_global_transform()),
                    view,
                    max: n[0],
                    ahead: n[1],
                },
            );
            leaned = ease_lean(p[4], to, n[2]);
            let at = figure.get_global_position() + engine_v(leaned);
            figure.set_global_position(at);
        }

        let body = pxf(&figure.get_global_transform());
        let world = pxf(&skel.gd.get_global_transform());
        let to_skel = world.affine_inverse();
        let bounds = Box3 {
            position: p[9],
            size: p[10],
        };
        let solid = p[10].x > 0.0 && p[10].y > 0.0 && p[10].z > 0.0;
        let turned = |v: V3| to_skel.basis_xform(view.basis_xform(v));
        let frame = Frame {
            skel: world,
            to_skel,
            to_anchor: if solid {
                pxf(&anchor_xf).affine_inverse().mul(&world)
            } else {
                PoseXform::IDENTITY
            },
            bounds,
            down: turned(V3::new(0.0, -1.0, 0.0)),
            up: turned(V3::new(0.0, 1.0, 0.0)),
            eye: on(EYE).then(|| Eye {
                inv: pxf(&eye_inverse),
                lens: n[5],
                edge: n[6],
            }),
            cut: Cut {
                margin: n[7],
                past_shoulder: n[8],
                scale: n[9],
            },
            limit: n[3],
            forearm_max: n[4],
            extend: on(REACH),
            hold: if on(HOLD) { HOLD_CLEAR_TURN } else { 0 },
        };

        let out = to_skel.basis_xform(body.basis_xform(p[5]));
        let firing = Hand {
            bones: right,
            target: p[0],
            slide_to: p[0],
            pole: out,
            flags: EXTEND | CLEAR,
            stretch: true,
            was: rest_of(n[10], p[7], n[11]),
        };
        let was_left = rest_of(n[12], p[8], n[13]);
        let all = &mut self.pass.bones;
        let mut arms = [
            frame.reach(&mut skel, &firing, &mut self.moved, all),
            was_left,
        ];
        if on(LEFT) {
            let gripped = on(TWO) && !on(FREE);
            let target = if gripped {
                p[1]
            } else if on(FREE) {
                p[3]
            } else {
                body.xform(p[3])
            };
            let support = Hand {
                bones: left,
                target,
                slide_to: if gripped { p[2] } else { target },
                // `_left_out`.
                pole: if on(TWO) && finite(p[6]) && p[6].length_squared() as f64 > 0.000001 {
                    to_skel.basis_xform(body.basis_xform(p[6]))
                } else {
                    V3::new(-out.x, out.y, out.z)
                },
                flags: match (gripped, on(TWO)) {
                    (true, _) => EXTEND | SLIDE | CLEAR,
                    (false, true) => CLEAR,
                    (false, false) => UNWIND,
                },
                stretch: gripped,
                was: was_left,
            };
            arms[1] = frame.reach(&mut skel, &support, &mut self.moved, all);
        }
        if let Some(mut mesh) = mesh {
            self.pass.stretch_binds(&skel, &mut mesh);
        }

        let mut state = Vec::with_capacity(23);
        let push = |state: &mut Vec<f64>, v: V3| state.extend([v.x, v.y, v.z].map(f64::from));
        push(&mut state, leaned);
        for a in &arms {
            state.extend([a.extended, a.turn, a.depth]);
            push(&mut state, a.pole);
            state.extend([a.speed, a.gap]);
        }
        push(&mut state, arms[1].target);
        state.push(self.pass.bones.len() as f64);
        varray![
            &PackedFloat64Array::from(state),
            engine_xf(&above[0]),
            engine_xf(&above[1])
        ]
    }

    /// `GSPlayerViewArms._find_cuts`' answer, right then left: the upper bind (-1: none), the elbow
    /// in its space, its share of the upper arm, and the forearm bone. Applied after every stretch
    /// of the skin binds from then on (`_hold_cuts`).
    #[func]
    fn hold_cuts(
        &mut self,
        binds: PackedInt32Array,
        elbows: PackedVector3Array,
        shares: PackedFloat64Array,
        forearms: PackedInt32Array,
    ) {
        crate::calls::hit("GSSimViewArms.hold_cuts");
        for i in 0..2 {
            self.pass.cuts[i] = match (binds.get(i), elbows.get(i), shares.get(i)) {
                (Some(bind), Some(elbow), Some(share)) => (bind, elbow, share),
                _ => (-1, Vector3::ZERO, 0.0),
            };
            self.pass.forearms[i] = forearms.get(i).unwrap_or(-1);
        }
    }

    /// Puts back what the last [`Self::reach_pass`] stretched: a reach let go, or taken up by the script.
    #[func]
    pub(crate) fn reach_release(&mut self, mut skeleton: Gd<Skeleton3D>) {
        crate::calls::hit("GSSimViewArms.reach_release");
        self.pass.put_back(&mut self.rig.on(&mut skeleton));
    }
}
