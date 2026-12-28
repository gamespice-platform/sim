//! `GSHumanoidCrawl`'s step: a crawling body's feet stay planted until the leg is stretched to [`FAR`] of its length, then
//! swing in [`SWING_S`] to where it is bent to [`NEAR`], one at a time. The script object only holds the state.

use godot::classes::Skeleton3D;
use godot::prelude::*;
use gs_sim_figure::{global_pose, smoothstep, two_bone_to};
use gs_sim_math::{Vec3, Xform};
use std::rc::Rc;

use crate::figure::{Skel, parents_of, xf};
use crate::names::{names, read, write};

const FAR: f64 = 0.9;
const NEAR: f64 = 0.35;
const SWING_S: f64 = 0.16;
const LIFT_M: f32 = 0.1;
const BLEND_S: f64 = 0.15;
const LEGS: [[&str; 3]; 2] = [
    ["UpperLeg.L", "LowerLeg.L", "Foot.L"],
    ["UpperLeg.R", "LowerLeg.R", "Foot.R"],
];

names!(Keys { at, swing, weight });

thread_local! { static KEYS: Rc<Keys> = Rc::new(Keys::default()); }

fn v(of: Vector3) -> Vec3 {
    Vec3::new(of.x, of.y, of.z)
}

fn g(of: Vec3) -> Vector3 {
    Vector3::new(of.x, of.y, of.z)
}

fn flat(of: Vector3) -> Vector3 {
    Vector3::new(of.x, 0.0, of.z).normalized_or_zero()
}

/// One leg as the clip has it now, in the world but for `end_local`.
struct Leg {
    bones: [i32; 3],
    end_local: Vec3,
    hip: Vector3,
    ankle: Vector3,
    length: f64,
    land: Vector3,
}

/// One frame. The clip's feet scrape the ground at a pace of their own, so they are held still in the world and stepped
/// by IK when the leg runs out of reach. A phase-timed plant overreaches: the legs are short and the clip surges the hips.
pub(crate) fn step(
    crawl: &mut Gd<Object>,
    figure: &Gd<Node3D>,
    skeleton: &mut Gd<Skeleton3D>,
    active: bool,
    speed: f64,
    delta: f64,
) {
    let k = KEYS.with(Rc::clone);
    let to = if speed >= 0.1 { 1.0 } else { 0.0 };
    let was: f64 = read(crawl, &k.weight);
    let by = delta / BLEND_S;
    let weight = if (to - was).abs() <= by {
        to
    } else {
        was + (to - was).signum() * by
    };
    let mut at: Array<Vector3> = read(crawl, &k.at);
    if !active || weight <= 0.0 {
        at.clear();
        write(crawl, &k.weight, 0.0_f64);
        return;
    }
    write(crawl, &k.weight, weight);
    let bones = LEGS.map(|names| names.map(|name| skeleton.find_bone(name)));
    if bones.iter().flatten().any(|bone| *bone < 0) {
        return;
    }

    // In the world, about the figure's own upright frame: the model may still be tilting out of a pose.
    let to_world = skeleton.get_global_transform();
    let world = xf(&to_world);
    let to_skeleton = world.affine_inverse();
    let sized = f64::from(to_world.basis.get_scale().y);
    let stands = figure.get_global_transform();
    let (right, back) = (flat(stands.basis.col_a()), flat(stands.basis.col_c()));
    let rests = bones.map(|leg| {
        (
            xf(&skeleton.get_bone_global_rest(leg[1])),
            v(skeleton.get_bone_global_rest(leg[2]).origin),
        )
    });
    let parents = parents_of(skeleton);
    let (mut poses, mut rots) = (Vec::new(), Vec::new());
    let mut pose = Skel::new(skeleton, &parents, &mut poses, &mut rots);
    let measure = |pose: &Skel, side: usize| {
        let leg = bones[side];
        let (knee_rest, foot_rest) = &rests[side];
        let end_local = knee_rest.affine_inverse().xform(*foot_rest);
        let top = global_pose(pose, leg[0]).origin;
        let knee = global_pose(pose, leg[1]);
        let hip = g(world.xform(top));
        let ankle = g(world.xform(knee.xform(end_local)));
        let length =
            (f64::from(top.distance_to(knee.origin)) + f64::from(end_local.length())) * sized;
        // On the floor at the standing ankle's height, beside the hip as the clip has it, bent to NEAR.
        let floor_y = f64::from(stands.origin.y) + f64::from(foot_rest.y) * sized;
        let aside = (ankle - hip).dot(right);
        let across = f64::from(Vector2::new(aside, (f64::from(hip.y) - floor_y) as f32).length());
        let bent = length * NEAR;
        let behind = (bent * bent - across * across).max(0.0001).sqrt();
        let mut land = hip + right * aside + back * behind as f32;
        land.y = floor_y as f32;
        Leg {
            bones: leg,
            end_local,
            hip,
            ankle,
            length,
            land,
        }
    };
    let legs = [measure(&pose, 0), measure(&pose, 1)];

    let (mut held, mut swing) = if at.len() == 2 {
        let kept: Array<f64> = read(crawl, &k.swing);
        (
            [at.at(0), at.at(1)],
            [kept.get(0).unwrap_or(-1.0), kept.get(1).unwrap_or(-1.0)],
        )
    } else {
        let under = |leg: &Leg| Vector3::new(leg.ankle.x, leg.land.y, leg.ankle.z);
        ([under(&legs[0]), under(&legs[1])], [-1.0; 2])
    };
    // One foot at a time, the more stretched first; a leg at full length steps regardless, or it drags.
    let stretch = [0, 1].map(|i| f64::from(legs[i].hip.distance_to(held[i])) / legs[i].length);
    let first = usize::from(stretch[0] < stretch[1]);
    for i in [first, 1 - first] {
        let other_down = swing[1 - i] < 0.0;
        if swing[i] < 0.0 && (stretch[i] > FAR && other_down || stretch[i] > 0.98) {
            swing[i] = 0.0;
        }
    }
    let on = smoothstep(0.0, 1.0, weight) as f32;
    for (i, leg) in legs.iter().enumerate() {
        let mut target = held[i];
        if swing[i] >= 0.0 {
            swing[i] = (swing[i] + delta / SWING_S).min(1.0);
            let s = swing[i];
            target = held[i].lerp(leg.land, smoothstep(0.0, 1.0, s) as f32)
                + Vector3::UP * LIFT_M * (std::f64::consts::PI * s).sin() as f32;
            if s >= 1.0 {
                held[i] = leg.land;
                swing[i] = -1.0;
            }
        }
        // Knees out to the side, as a body crawling flat pushes: the clip's leg is too straight to steer by (its bend
        // flips from frame to frame), and a knee pointed at the floor would go through it.
        let hip_x = global_pose(&pose, leg.bones[0]).origin.x;
        let out = if hip_x < 0.0 { -1.0 } else { 1.0 };
        let ankle = two_bone_to(
            &mut pose,
            leg.bones[0],
            leg.bones[1],
            leg.end_local,
            to_skeleton.xform(v(leg.ankle.lerp(target, on))),
            Vec3::new(out, -0.3, 0.0),
            1.0,
        );
        // The rig's feet hang off the root, so the foot is put on the shin's end by hand.
        let under: Xform = global_pose(&pose, gs_sim_figure::Pose::parent(&pose, leg.bones[2]));
        gs_sim_figure::Pose::set_pos(&mut pose, leg.bones[2], under.affine_inverse().xform(ankle));
    }
    at.clear();
    at.push(held[0]);
    at.push(held[1]);
    let mut kept: Array<f64> = read(crawl, &k.swing);
    kept.clear();
    kept.push(swing[0]);
    kept.push(swing[1]);
}
