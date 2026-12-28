//! `GSSimFigureStrike`: one figure's blow or throw posed over its clip (`gs_sim_figure::melee`).
//!
//! The script begins a stroke and asks for one pose a drawn frame while it lasts; the time, the keys
//! and the bones are here. Drawing only.

use godot::classes::Skeleton3D;
use godot::prelude::*;
use gs_sim_figure::melee::{self, Bones};
use gs_sim_math::{Quat, Xform};

use crate::figure::{Skel, parents_of, xf};

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFigureStrike {
    kind: i64,
    /// Seconds into the stroke, at or past its length when none plays.
    time: f64,
    length: f64,
    entry: f64,
    /// The pose a stroke begun inside another starts at.
    from: Option<melee::Key>,
    armed: i64,
    bones: Option<Bones>,
    stance: melee::Stance,
    /// How much of the hips', legs' and head's part is drawn (0: arms and chest only).
    #[var]
    #[init(val = 1.0)]
    body: f64,
    parents: Vec<i32>,
    poses: Vec<Option<Xform>>,
    rots: Vec<Option<Quat>>,
}

#[godot_api]
impl GSSimFigureStrike {
    #[constant]
    const API: i64 = 1;
    #[constant]
    const SLASH: i64 = melee::SLASH;
    #[constant]
    const STAB: i64 = melee::STAB;
    #[constant]
    const PUNCH: i64 = melee::PUNCH;
    #[constant]
    const KNIFE_THROW: i64 = melee::KNIFE_THROW;
    #[constant]
    const GRENADE_THROW: i64 = melee::GRENADE_THROW;
    #[constant]
    const BASH: i64 = melee::BASH;

    /// Starts a stroke of [param kind]. [param entry] is how much of its first pose is drawn already
    /// (a throw's wind-up, 0 to 1). The same kind told again as it starts is one stroke: a throw is
    /// heard of twice, by its use and by its wind-up ending.
    #[func]
    fn begin(&mut self, kind: i64, entry: f64) {
        crate::calls::hit("GSSimFigureStrike.begin");
        if kind == self.kind && self.time < self.length.min(0.2) {
            return;
        }
        // A stroke begun inside another goes on from what is drawn now.
        let drawn = (self.time < self.length)
            .then(|| melee::sample(self.kind, self.time / self.length, self.entry, self.from))
            .flatten();
        self.from = drawn.map(|d| d.0);
        self.kind = kind;
        self.entry = drawn.map_or(entry, |d| d.1);
        self.time = 0.0;
        self.length = melee::seconds(kind);
    }

    /// Ends the stroke: the figure died, or took a gun.
    #[func]
    pub(crate) fn stop(&mut self) {
        crate::calls::hit("GSSimFigureStrike.stop");
        self.length = 0.0;
    }

    /// Steps the stroke by [param delta] seconds and writes it over the pose. [param to_figure] is
    /// skeleton space to the figure's frame. False once it has ended.
    #[func]
    pub(crate) fn pose(
        &mut self,
        skeleton: Option<Gd<Skeleton3D>>,
        to_figure: Transform3D,
        delta: f64,
    ) -> bool {
        crate::calls::hit("GSSimFigureStrike.pose");
        if delta.is_finite() && delta > 0.0 {
            self.time += delta;
        }
        let Some(mut skeleton) = skeleton else {
            return self.time < self.length;
        };
        let t = if self.length > 0.0 {
            self.time / self.length
        } else {
            1.0
        };
        let Some((key, weight)) = melee::sample(self.kind, t, self.entry, self.from) else {
            return false;
        };
        let id = skeleton.instance_id().to_i64();
        if id != self.armed || self.parents.len() != skeleton.get_bone_count() as usize {
            self.armed = id;
            self.parents = parents_of(&skeleton);
            let find = |name: &str| skeleton.find_bone(name);
            let leg =
                |side: &str| ["UpperLeg", "LowerLeg", "Foot"].map(|n| find(&format!("{n}.{side}")));
            let legs = [leg("L"), leg("R")];
            // The bone both legs and the trunk hang from: `Body` in the kit's rig, else the hips.
            let mut pelvis = find("Body");
            if pelvis < 0 {
                pelvis = find("Hips");
            }
            let under = |mut at: i32| {
                while at >= 0 && at != pelvis {
                    at = self.parents.get(at as usize).copied().unwrap_or(-1);
                }
                at >= 0
            };
            let chest = find("Torso");
            if !(under(legs[0][0]) && under(legs[1][0]) && under(chest)) {
                pelvis = -1;
            }
            self.stance = melee::Stance::default();
            self.bones = Some(Bones {
                chest,
                head: find("Head"),
                pelvis,
                legs,
                right: [find("UpperArm.R"), find("LowerArm.R"), find("Middle1.R")],
                left: [find("UpperArm.L"), find("LowerArm.L"), find("Middle1.L")],
            });
        }
        let Some(bones) = self.bones else {
            return false;
        };
        let mut pose = Skel::new(
            &mut skeleton,
            &self.parents,
            &mut self.poses,
            &mut self.rots,
        );
        melee::apply(
            &mut pose,
            &bones,
            &xf(&to_figure),
            &key,
            weight,
            self.body,
            self.kind != melee::BASH,
            &mut self.stance,
        );
        true
    }
}
