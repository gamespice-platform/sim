//! `GSSimMedievalCord`: where a bow's or crossbow's string is, and how far its limbs are bent, at a given pull.
//!
//! `cord` is the art row's `string` entry; `pull` runs from 0 (rest or fired) to 1 (fully drawn or cocked).

use godot::builtin::{AnyArray, AnyDictionary, VarDictionary};
use godot::classes::{RefCounted, Skeleton3D};
use godot::prelude::*;

use super::{number, vector};
use crate::any_dict;

/// The bends of a rigged bow's limbs, joints from the grip outwards.
struct Flex {
    joints: Vec<Vector2>,
    share: Vec<f64>,
    braced: f64,
    drawn: f64,
    bone: String,
}

impl Flex {
    fn angle(&self, pull: f64) -> f64 {
        self.braced + (self.drawn - self.braced) * pull.clamp(0.0, 1.0)
    }
}

/// One weapon's string.
pub(super) struct Cord {
    tips: Vec<Vector3>,
    axis: Vector3,
    nock_height: f64,
    rest: Vector3,
    travel: f64,
    flex: Option<Flex>,
}

impl Cord {
    /// `None` for a row without a string.
    pub(super) fn from_row(cord: &VarDictionary) -> Option<Self> {
        if cord.is_empty() {
            return None;
        }
        let list = |of: &VarDictionary, key: &str| -> Vec<Variant> {
            of.get(key)
                .and_then(|v| v.try_to::<AnyArray>().ok())
                .map(|a| any_dict::array(a).iter_shared().collect())
                .unwrap_or_default()
        };
        let flex = cord
            .get("flex")
            .map(|v| any_dict::element(&v))
            .filter(|f| !f.is_empty())
            .map(|f| Flex {
                joints: list(&f, "joints")
                    .iter()
                    .filter_map(|v| v.try_to().ok())
                    .collect(),
                share: list(&f, "share")
                    .iter()
                    .filter_map(|v| v.try_to_relaxed().ok())
                    .collect(),
                braced: number(&f, "braced", 0.0),
                drawn: number(&f, "drawn", 0.0),
                bone: f.get("bone").map(|v| v.to_string()).unwrap_or_default(),
            });
        Some(Self {
            tips: list(cord, "tips")
                .iter()
                .filter_map(|v| v.try_to().ok())
                .collect(),
            axis: vector(cord, "axis").unwrap_or_default(),
            nock_height: number(cord, "nock_height", 0.0),
            rest: vector(cord, "rest").unwrap_or_default(),
            travel: number(cord, "travel", 0.0),
            flex,
        })
    }

    /// The string's ends, model space: the table's tips carried through the limb joints.
    pub(super) fn tips(&self, pull: f64) -> Vec<Vector3> {
        let Some(flex) = &self.flex else {
            return self.tips.clone();
        };
        let turn = flex.angle(pull).to_radians();
        self.tips
            .iter()
            .map(|&tip| {
                let side = if tip.y < 0.0 { -1.0_f32 } else { 1.0 };
                let mut at = Vector2::new(tip.x, tip.y);
                // Outermost joint first: each turn carries what lies beyond it, as a bone chain does.
                for (joint, share) in flex.joints.iter().zip(&flex.share).rev() {
                    let centre = Vector2::new(joint.x, joint.y * side);
                    at = (at - centre).rotated((turn * share) as f32 * side) + centre;
                }
                Vector3::new(at.x, at.y, tip.z)
            })
            .collect()
    }

    /// The string's centre, model space.
    pub(super) fn point(&self, pull: f64) -> Vector3 {
        if self.flex.is_none() {
            return self.rest + self.axis * (self.travel * pull.clamp(0.0, 1.0)) as f32;
        }
        let (now, braced) = (self.tips(pull), self.tips(0.0));
        let (&[lo, hi, ..], &[lo0, hi0, ..]) = (now.as_slice(), braced.as_slice()) else {
            return Vector3::ZERO;
        };
        // Each half of the string keeps its braced length; the nock sits where both halves reach.
        let h = self.nock_height as f32;
        let across = |length: f32, rise: f32| (length * length - rise * rise).max(0.0).sqrt();
        let reach = across(h - lo0.y, h - lo.y).min(across(hi0.y - h, hi.y - h));
        Vector3::new((lo.x + hi.x) * 0.5, h, hi.z) + self.axis * reach
    }

    /// Bends a rigged bow's limbs, each bone by its share about the bow's plane normal (+Z), as [`Cord::tips`] does.
    pub(super) fn bend(&self, skeleton: &mut Gd<Skeleton3D>, pull: f64) {
        let Some(flex) = &self.flex else {
            return;
        };
        let turn = flex.angle(pull).to_radians();
        for (name, side) in [("top", 1.0), ("bot", -1.0)] {
            for (i, share) in flex.share.iter().enumerate() {
                let bone = flex
                    .bone
                    .replacen("%s", name, 1)
                    .replacen("%d", &i.to_string(), 1);
                let bone = skeleton.find_bone(&bone);
                if bone < 0 {
                    continue;
                }
                let axis = (skeleton.get_bone_global_rest(bone).basis.inverse() * Vector3::BACK)
                    .normalized_or_zero();
                if axis == Vector3::ZERO {
                    continue;
                }
                let rest = skeleton
                    .get_bone_rest(bone)
                    .basis
                    .orthonormalized()
                    .get_quaternion();
                let bent = rest * Quaternion::from_axis_angle(axis, (turn * share * side) as f32);
                skeleton.set_bone_pose_rotation(bone, bent);
            }
        }
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimMedievalCord {}

#[godot_api]
impl GSSimMedievalCord {
    /// Where the string's centre is; zero for a row without one.
    #[func]
    fn point(cord: AnyDictionary, pull: f64) -> Vector3 {
        crate::calls::hit("GSSimMedievalCord.point");
        Cord::from_row(&any_dict::read(cord)).map_or(Vector3::ZERO, |c| c.point(pull))
    }

    /// The string's two ends; empty for a row without one.
    #[func]
    fn tips(cord: AnyDictionary, pull: f64) -> VarArray {
        crate::calls::hit("GSSimMedievalCord.tips");
        Cord::from_row(&any_dict::read(cord)).map_or_else(VarArray::new, |c| {
            c.tips(pull).iter().map(ToGodot::to_variant).collect()
        })
    }

    /// Bends `skeleton`'s limbs; nothing for a rigid row.
    #[func]
    fn bend(skeleton: Option<Gd<Skeleton3D>>, cord: AnyDictionary, pull: f64) {
        crate::calls::hit("GSSimMedievalCord.bend");
        if let (Some(mut skeleton), Some(c)) =
            (skeleton, Cord::from_row(&any_dict::read(cord)))
        {
            c.bend(&mut skeleton, pull);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bow() -> Cord {
        Cord {
            tips: vec![Vector3::new(0.5, -0.7, 0.0), Vector3::new(0.5, 0.7, 0.0)],
            axis: Vector3::RIGHT,
            nock_height: 0.0,
            rest: Vector3::ZERO,
            travel: 0.0,
            flex: Some(Flex {
                joints: vec![Vector2::new(0.0, 0.2), Vector2::new(0.1, 0.4)],
                share: vec![0.5, 0.5],
                braced: 0.0,
                drawn: -30.0,
                bone: String::new(),
            }),
        }
    }

    #[test]
    fn a_braced_bow_keeps_its_tips_and_a_drawn_one_keeps_its_string() {
        let bow = bow();
        assert!((bow.tips(0.0)[1] - Vector3::new(0.5, 0.7, 0.0)).length() < 1e-5);
        let half = |pull: f64| (bow.point(pull) - bow.tips(pull)[1]).length();
        assert!((half(0.0) - half(1.0)).abs() < 1e-4);
        assert!((bow.tips(1.0)[0].y + bow.tips(1.0)[1].y).abs() < 1e-5);
    }

    #[test]
    fn a_rigid_string_slides_along_its_axis() {
        let mut bolt = bow();
        bolt.flex = None;
        bolt.rest = Vector3::UP;
        bolt.travel = 0.2;
        assert_eq!(bolt.point(2.0), Vector3::new(0.2, 1.0, 0.0));
    }
}
