//! `GSSimFigureOverlay`: one figure's overlay clip written over its locomotion pose.
//!
//! The twin of the bone loop in gs-player-char's `GSHumanoidFigure._apply_overlays`; the kernel is
//! `gs_sim_figure::overlay`. This side owns each clip's bones and tracks, its first frame and the
//! last drawn rotations; the script says which clip plays, at what time and weight. The engine
//! samples the tracks (`Animation.rotation_track_interpolate`). Drawing only.

use std::collections::HashMap;

use godot::classes::{Animation, Skeleton3D};
use godot::prelude::*;
use gs_sim_figure::overlay::{Blend, Overlay, level_head};
use gs_sim_math::{Quat, Xform};

use crate::figure::{Skel, parents_of};

/// One clip: its (bone, track) pairs in order, and those bones' rotations at time 0.
struct Clip {
    source: Gd<Animation>,
    pairs: Vec<[i32; 2]>,
    first: Vec<Quat>,
}

fn sample(source: &Gd<Animation>, track: i32, t: f64) -> Quat {
    let q = source.rotation_track_interpolate(track, t);
    [q.x, q.y, q.z, q.w]
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFigureOverlay {
    overlay: Overlay,
    clips: HashMap<i64, Clip>,
    armed: i64,
    parents: Vec<i32>,
    /// The bone a slide lays back, its rest rotation and the head.
    spine: Option<(i32, Quat, i32)>,
    poses: Vec<Option<Xform>>,
    rots: Vec<Option<Quat>>,
}

#[godot_api]
impl GSSimFigureOverlay {
    #[constant]
    const API: i64 = 1;

    /// The clip [param source] turns these bones: [param pairs] has each bone with its rotation
    /// track. Told once per clip; the clip is kept until [method forget].
    #[func]
    pub(crate) fn tracks(&mut self, source: Option<Gd<Animation>>, pairs: PackedInt32Array) {
        crate::calls::hit("GSSimFigureOverlay.tracks");
        let Some(source) = source else {
            return;
        };
        let pairs = pairs.as_slice().as_chunks::<2>().0.to_vec();
        let first = pairs.iter().map(|p| sample(&source, p[1], 0.0)).collect();
        let id = source.instance_id().to_i64();
        self.clips.insert(
            id,
            Clip {
                source,
                pairs,
                first,
            },
        );
    }

    /// Writes the clip with instance id [param source] at time [param t] over the pose.
    /// [param most] is the most radians a bone may turn since the last frame, below 0 for no limit.
    /// False when the clip was never told.
    #[func]
    pub(crate) fn write(
        &mut self,
        skeleton: Option<Gd<Skeleton3D>>,
        source: i64,
        t: f64,
        weight: f64,
        gain: f64,
        most: f64,
    ) -> bool {
        crate::calls::hit("GSSimFigureOverlay.write");
        let (Some(mut skeleton), Some(clip)) = (skeleton, self.clips.get(&source)) else {
            return false;
        };
        let id = skeleton.instance_id().to_i64();
        if id != self.armed || self.parents.len() != skeleton.get_bone_count() as usize {
            self.armed = id;
            self.parents = parents_of(&skeleton);
            let (body, head) = (skeleton.find_bone("Body"), skeleton.find_bone("Head"));
            self.spine = (body >= 0 && head >= 0).then(|| {
                let q = skeleton.get_bone_rest(body).basis.get_quaternion();
                (body, [q.x, q.y, q.z, q.w], head)
            });
        }
        let blend = Blend {
            weight,
            gain,
            most: (most >= 0.0).then_some(most),
        };
        let mut pose = Skel::new(
            &mut skeleton,
            &self.parents,
            &mut self.poses,
            &mut self.rots,
        );
        for (slot, (&[bone, track], &first)) in clip.pairs.iter().zip(&clip.first).enumerate() {
            let q = if t == 0.0 {
                first
            } else {
                sample(&clip.source, track, t)
            };
            self.overlay.write(&mut pose, slot, bone, q, &blend);
        }
        true
    }

    /// The clip that holds a gun over the legs' clip: written whole at its first frame, then the head levelled over a body
    /// laid back. No gain: a flinch's belongs to the flinch.
    pub(crate) fn hold(&mut self, skeleton: Gd<Skeleton3D>, source: i64, most: f64) {
        if !self.write(Some(skeleton.clone()), source, 0.0, 1.0, 1.0, most) {
            return;
        }
        let Some((body, rest, head)) = self.spine else {
            return;
        };
        let mut skeleton = skeleton;
        let mut pose = Skel::new(
            &mut skeleton,
            &self.parents,
            &mut self.poses,
            &mut self.rots,
        );
        level_head(&mut pose, body, rest, head);
    }

    /// Nothing plays: the next one-shot clip starts from the pose, not from the last one's.
    #[func]
    pub(crate) fn rest(&mut self) {
        crate::calls::hit("GSSimFigureOverlay.rest");
        self.overlay.rest();
    }

    /// The figure has another body: every clip is told again.
    #[func]
    fn forget(&mut self) {
        crate::calls::hit("GSSimFigureOverlay.forget");
        self.overlay.rest();
        self.clips.clear();
    }
}
