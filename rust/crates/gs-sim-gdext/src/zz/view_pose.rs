//! The bones of a drawn zombie: its measured legs and gait, and what is laid over the clip each posed frame.

use godot::classes::{AnimationPlayer, MeshInstance3D, Skeleton3D};
use godot::prelude::*;
use gs_sim_figure::{Pose, quat_axis_angle};
use gs_sim_math::{Quat, Vec3, Xform, quat_mul, quat_slerp, rotation_quaternion};
use gs_sim_zombie::legs::{Leg, Look, Stride, ZombieLegs};
use gs_sim_zombie::shamble::{Bones, Frame, Gait, Numbers, Rests, pitch, roll};

use super::view_clips::{self as clips, Clips, anim};
use super::view_motion::{Motion, toward};
use crate::figure::{Skel, parents_of, v3, xf};
use crate::zombie_legs::{pelvis, under};

const HOLD_TURN: f64 = 0.35;
const HEEL_PER_LEG: f32 = 0.12;
const TOE_PER_LEG: f32 = 0.5;
const SHOE_AHEAD: f64 = 2.2;
const SHOE_BEHIND: f64 = 0.8;
const LADDER_CYCLE: f64 = 0.9;
/// Where in a swing the blow lands.
const HIT_AT: f64 = 0.37;
const NO_TURN: Quat = [0.0, 0.0, 0.0, 1.0];
const RIGHT: Vec3 = Vec3::new(1.0, 0.0, 0.0);
const FORWARD: Vec3 = Vec3::new(0.0, 0.0, -1.0);
const HEADSHOT: i64 = 1;
const ARM: i64 = 3;
const LEG: i64 = 4;
/// The skeleton's metadata of the bones a cut or a burst took (`GSNpcGibs.COLLAPSED`).
pub(super) const COLLAPSED: &str = "gs_npc_collapsed_bones";

/// The bones a pose turns, -1 where the model has none. Pairs are left, right.
#[derive(Clone, Copy)]
pub(super) struct Names {
    abdomen: i32,
    torso: i32,
    head: i32,
    hips: i32,
    jaw: i32,
    upper_arm: [i32; 2],
    lower_arm: [i32; 2],
    upper_leg: [i32; 2],
    lower_leg: [i32; 2],
    foot: [i32; 2],
    shoe: [i32; 2],
}

impl Names {
    fn of(s: &Gd<Skeleton3D>) -> Self {
        let pair = |part: &str| {
            [
                s.find_bone(&format!("{part}.L")),
                s.find_bone(&format!("{part}.R")),
            ]
        };
        Self {
            abdomen: s.find_bone("Abdomen"),
            torso: s.find_bone("Torso"),
            head: s.find_bone("Head"),
            hips: s.find_bone("Hips"),
            jaw: s.find_bone("BottomMouth"),
            upper_arm: pair("UpperArm"),
            lower_arm: pair("LowerArm"),
            upper_leg: pair("UpperLeg"),
            lower_leg: pair("LowerLeg"),
            foot: pair("Foot"),
            shoe: pair("Shoe"),
        }
    }
}

pub(super) struct Rig {
    pub owner: Gd<Node3D>,
    pub skeleton: Gd<Skeleton3D>,
    pub anim: Gd<AnimationPlayer>,
    pub mesh: Option<Gd<MeshInstance3D>>,
    pub clips: Clips,
    pub legs: ZombieLegs,
    pub shape_scales: Vec<(i32, Vector3)>,
    pub dead_scales: Vec<(i32, Vector3)>,
    pub shadowed: bool,
    parents: Vec<i32>,
    poses: Vec<Option<Xform>>,
    rots: Vec<Option<Quat>>,
    rests: Vec<Quat>,
    hips_rest: Vec3,
    names: Names,
    gait: Gait,
    pelvis_name: String,
    pelvis_rest: Vector3,
    before: Vec<Quat>,
    before_hips: Vec3,
    hold_yaw: f64,
}

/// The look's numbers the measuring needs.
pub(super) struct Built {
    pub look: Look,
    pub numbers: Numbers,
}

fn turn<P: Pose>(p: &mut P, bone: i32, axis: Vec3, angle: f64) {
    if bone >= 0 {
        let q = quat_mul(quat_axis_angle(axis, angle as f32), p.rot(bone));
        p.set_rot(bone, q);
    }
}

fn both<P: Pose>(p: &mut P, bones: [i32; 2], angle: f64) {
    pitch(p, bones[0], angle);
    pitch(p, bones[1], angle);
}

/// How far the arms are down on the blow of a swing: back first, down at [`HIT_AT`], then up again.
fn strike_curve(phase: f64) -> f64 {
    if phase < HIT_AT {
        let x = (phase / HIT_AT).clamp(0.0, 1.0);
        return -0.35 + 1.35 * (x * x * (3.0 - 2.0 * x));
    }
    let q = (phase - HIT_AT) / (1.0 - HIT_AT);
    if q < 0.625 {
        1.0 - (q * 1.6).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn measure_leg(s: &Gd<Skeleton3D>, n: &Names, i: usize) -> Option<Leg> {
    let (upper, lower, foot, shoe) = (n.upper_leg[i], n.lower_leg[i], n.foot[i], n.shoe[i]);
    if upper < 0 || lower < 0 || foot < 0 {
        return None;
    }
    let turned = s.get_bone_global_rest(if shoe >= 0 { shoe } else { foot });
    let rest = turned.origin;
    let ankle = s.get_bone_global_rest(lower).affine_inverse() * rest;
    let length = s.get_bone_rest(lower).origin.length() + ankle.length();
    let back = s.get_bone_global_rest(foot).affine_inverse();
    let heel = back * Vector3::new(rest.x, 0.0, rest.z - length * HEEL_PER_LEG);
    let toe = back * Vector3::new(rest.x, 0.0, rest.z + length * TOE_PER_LEG);
    let (up, long) = (f64::from(rest.y), f64::from(length));
    let shod = shoe >= 0;
    Some(Leg {
        upper,
        lower,
        foot,
        shoe,
        ankle: v3(ankle),
        rest: v3(rest),
        sole: [v3(heel), v3(toe)],
        length: long,
        up,
        ahead: if shod {
            up * SHOE_AHEAD
        } else {
            long * f64::from(TOE_PER_LEG)
        },
        behind: if shod {
            up * SHOE_BEHIND
        } else {
            long * f64::from(HEEL_PER_LEG)
        },
        rest_turn: rotation_quaternion(&xf(&turned).rows),
        shoe_rest: if shod {
            rotation_quaternion(&xf(&s.get_bone_rest(shoe)).rows)
        } else {
            NO_TURN
        },
    })
}

impl Rig {
    pub fn new(
        owner: Gd<Node3D>,
        skeleton: Gd<Skeleton3D>,
        player: Gd<AnimationPlayer>,
        mesh: Option<Gd<MeshInstance3D>>,
        built: Built,
    ) -> Self {
        let names = Names::of(&skeleton);
        let count = skeleton.get_bone_count();
        let rests: Vec<Quat> = (0..count)
            .map(|i| rotation_quaternion(&xf(&skeleton.get_bone_rest(i)).rows))
            .collect();
        let rest = |bone: i32| usize::try_from(bone).map_or(NO_TURN, |i| rests[i]);
        let gait = Gait {
            bones: Bones {
                spine: [names.abdomen, names.torso, names.head],
                torso: names.torso,
                hips: names.hips,
                head: names.head,
                upper_leg: names.upper_leg,
                lower_leg: names.lower_leg,
                foot: names.foot,
                upper_arm: names.upper_arm,
                lower_arm: names.lower_arm,
            },
            rests: Rests {
                upper_leg: names.upper_leg.map(rest),
                lower_leg: names.lower_leg.map(rest),
                hips: rest(names.hips),
            },
            numbers: built.numbers,
        };
        let rows: Vec<Leg> = (0..2)
            .filter_map(|i| measure_leg(&skeleton, &names, i))
            .collect();
        // One leg is no pair to walk on.
        let rows = if rows.len() == 2 { rows } else { Vec::new() };
        let above = rows
            .first()
            .map_or(-1, |l| skeleton.get_bone_parent(l.upper));
        let (pelvis_name, pelvis_rest) = if above >= 0 {
            (
                skeleton.get_bone_name(above).to_string(),
                skeleton.get_bone_rest(above).origin,
            )
        } else {
            (String::new(), Vector3::ZERO)
        };
        let arms = (0..2)
            .filter(|&i| names.upper_arm[i] >= 0 && names.lower_arm[i] >= 0)
            .map(|i| {
                let lower = names.lower_arm[i];
                (names.upper_arm[i], lower, under(&skeleton, lower))
            })
            .collect();
        let mut legs = ZombieLegs::default();
        legs.bind(rows, built.look, arms);
        let hips_rest = if names.hips >= 0 {
            v3(skeleton.get_bone_rest(names.hips).origin)
        } else {
            v3(Vector3::ZERO)
        };
        Self {
            parents: parents_of(&skeleton),
            clips: Clips::new(&player),
            owner,
            skeleton,
            anim: player,
            mesh,
            legs,
            shape_scales: Vec::new(),
            dead_scales: Vec::new(),
            shadowed: true,
            poses: Vec::new(),
            rots: Vec::new(),
            rests,
            hips_rest,
            names,
            gait,
            pelvis_name,
            pelvis_rest,
            before: Vec::new(),
            before_hips: hips_rest,
            hold_yaw: 0.0,
        }
    }

    /// Whether the nodes are all still there.
    pub fn alive(&self) -> bool {
        self.owner.is_instance_valid()
            && self.skeleton.is_instance_valid()
            && self.anim.is_instance_valid()
    }

    fn write_scales(&mut self, dead: bool) {
        let scales = if dead {
            &self.dead_scales
        } else {
            &self.shape_scales
        };
        for &(bone, size) in scales {
            self.skeleton.set_bone_pose_scale(bone, size);
        }
        if self.skeleton.has_meta(COLLAPSED) {
            let gone = self.skeleton.get_meta(COLLAPSED);
            if let Ok(gone) = gone.try_to::<VarArray>() {
                for bone in gone.iter_shared() {
                    if let Ok(bone) = bone.try_to::<i64>() {
                        self.skeleton
                            .set_bone_pose_scale(bone as i32, Vector3::ONE * 0.001);
                    }
                }
            }
        }
    }

    /// Lays everything the moment asks for over the clip's pose. The clip is advanced already.
    pub fn pose(&mut self, m: &mut Motion, a: i64) {
        let dead = Motion::dead(a);
        self.write_scales(dead);
        let clip = m.clip.unwrap_or(clips::IDLE);
        let at = self.anim.get_current_animation_position();
        let length = self.anim.get_current_animation_length();
        let (base, mean) = if self.pelvis_name.is_empty() {
            (Vector3::ZERO, Vector3::ZERO)
        } else {
            self.clips
                .pelvis(clip, &self.pelvis_name, at, self.pelvis_rest)
        };
        let hips = pelvis(base, mean);
        let to_world = self.skeleton.get_global_transform();
        let me = self.owner.get_global_transform();
        let yaw = f64::from(self.owner.get_global_rotation().y);
        let names = self.names;
        let count = self.rests.len() as i32;
        let Self {
            skeleton,
            parents,
            poses,
            rots,
            legs,
            rests,
            before,
            before_hips,
            ..
        } = self;
        let p = &mut Skel::new(skeleton, parents, poses, rots);

        if m.shape.hunch > 0.0 && !dead {
            turn(p, names.torso, RIGHT, m.shape.hunch * 0.6);
        }
        if (m.shamble > 0.01 || m.legs_held > 0.01) && !dead {
            self.gait.apply(
                p,
                &Frame {
                    shamble: m.shamble,
                    phase: at / length.max(0.01),
                    stride: m.stride,
                    variant: m.variant,
                    lean: if m.running { m.lean } else { 0.0 },
                    tucked: matches!(a, anim::WALK | anim::RUN | anim::SHAMBLE),
                },
            );
            if legs.has_legs() {
                m.drop_kept = legs.plant(
                    p,
                    &Stride {
                        to_world: xf(&to_world),
                        velocity: v3(m.velocity),
                        pelvis: hips,
                        phase: m.stride_phase,
                        speed: m.speed,
                        held: m.legs_held,
                        delta: m.gait_delta,
                        running: m.running,
                        crawling: m.crawling,
                        drop_kept: m.drop_kept,
                        lean: m.lean,
                        frame: godot::classes::Engine::singleton().get_process_frames() as i64,
                        frame_delta: m.gait_delta,
                    },
                );
            }
        } else {
            let standing = clips::stands(a) && clip != clips::CRAWL;
            let off = (yaw - self.hold_yaw + std::f64::consts::PI)
                .rem_euclid(std::f64::consts::TAU)
                - std::f64::consts::PI;
            let turned = off.abs() > HOLD_TURN;
            let still = m.speed < 0.15 && !turned;
            if turned || !standing || m.speed >= 0.15 {
                self.hold_yaw = yaw;
                legs.let_go();
            }
            if !standing {
                legs.rest(p);
            } else if legs.has_legs() {
                legs.ground(p, &xf(&to_world), &hips, m.legs_held, still);
            }
        }

        let eased = |p: &Skel| -> (Vec<Quat>, Vec3) {
            let spot = if names.hips >= 0 {
                p.pose(names.hips).origin
            } else {
                Vec3::new(0.0, 0.0, 0.0)
            };
            ((0..count).map(|b| p.rot(b)).collect(), spot)
        };
        let down = a == anim::STRIKE_DOWN;
        if down || a == anim::PIN {
            let blend = m.kneel < 1.0;
            if blend {
                (*before, *before_hips) = eased(p);
            }
            for (bone, q) in (0..count).zip(rests.iter()) {
                p.set_rot(bone, *q);
            }
            if down {
                kneel(p, &names, m, self.hips_rest);
            } else {
                hold(p, &names, m);
            }
            if blend {
                let w = m.kneel as f32;
                for (bone, was) in (0..count).zip(before.iter()) {
                    let q = quat_slerp(*was, p.rot(bone), w);
                    p.set_rot(bone, q);
                }
                if names.hips >= 0 {
                    let now = p.pose(names.hips).origin;
                    let was = *before_hips;
                    p.set_pos(
                        names.hips,
                        Vec3::new(
                            was.x + (now.x - was.x) * w,
                            was.y + (now.y - was.y) * w,
                            was.z + (now.z - was.z) * w,
                        ),
                    );
                }
            }
            if down && names.hips >= 0 && legs.has_legs() {
                legs.seat(p, names.hips);
            }
        } else {
            act(p, &names, m, a);
        }

        if m.on_ladder(a) {
            climb(p, &names, m);
        }
        if !dead {
            let nod = 0.18 * (m.shown * 1.3 + m.variant as f64).sin();
            turn(p, names.head, FORWARD, nod);
        }
        if matches!(a, anim::SCREAM | anim::RAGE | anim::VOMIT | anim::SPIT) {
            turn(p, names.jaw, RIGHT, 0.7);
        }
        if m.flinch > 0.0 {
            flinch(p, &names, m);
        }
        if !dead && (!m.shape.common || clip == clips::CRAWL || m.shape.long_arms) {
            let to_self = xf(&(me.affine_inverse() * to_world));
            legs.floor_hands(p, &to_self);
        }
    }
}

/// The poses that go over a clip while an attack or a leap plays.
fn act<P: Pose>(p: &mut P, n: &Names, m: &Motion, a: i64) {
    let t = m.shown + m.variant as f64;
    match a {
        anim::ATTACK if m.shape.lunges => {
            let hit = strike_curve(m.strike_phase);
            pitch(p, n.torso, 0.35 * hit);
            both(p, n.upper_arm, 0.9 * hit);
        }
        anim::LEAP => {
            pitch(p, n.torso, 0.3);
            both(p, n.upper_arm, 2.0);
            both(p, n.upper_leg, 0.7);
            both(p, n.lower_leg, -1.0);
        }
        anim::TONGUE => {
            pitch(p, n.torso, -0.12);
            for (i, bone) in n.upper_arm.into_iter().enumerate() {
                let pull = 0.5 + 0.5 * (t * 6.0 + i as f64 * std::f64::consts::PI).sin();
                pitch(p, bone, 0.8 + 0.8 * pull);
            }
        }
        anim::GRAB => {
            pitch(p, n.torso, 0.25);
            pitch(p, n.upper_arm[0], 1.6 + 0.4 * (t * 4.0).sin());
            let other = (t * 4.0 + std::f64::consts::PI).sin();
            pitch(p, n.upper_arm[1], 1.0 + 0.5 * other);
        }
        _ => {}
    }
}

/// On its knees over a downed body, both arms coming down on it.
fn kneel<P: Pose>(p: &mut P, n: &Names, m: &Motion, hips_rest: Vec3) {
    let hit = strike_curve(m.strike_phase);
    if n.hips >= 0 {
        let drop = (0.32 * m.shape.height / 1.75) as f32;
        p.set_pos(
            n.hips,
            Vec3::new(hips_rest.x, hips_rest.y - drop, hips_rest.z),
        );
    }
    pitch(p, n.abdomen, 0.5 + 0.5 * hit);
    pitch(p, n.torso, 0.4 + 0.4 * hit);
    pitch(p, n.head, 0.3);
    both(p, n.upper_leg, 0.9);
    both(p, n.lower_leg, -1.3);
    both(p, n.upper_arm, 1.7 - 0.7 * hit);
}

/// Holding a survivor, by how each kind does it.
fn hold<P: Pose>(p: &mut P, n: &Names, m: &Motion) {
    let t = m.shown + m.variant as f64;
    if m.shape.rider {
        pitch(p, n.torso, 0.25 + 0.12 * (t * 5.0).sin());
        both(p, n.upper_leg, 1.2);
        both(p, n.lower_leg, -1.0);
        both(p, n.upper_arm, 2.5 + 0.25 * (t * 9.0).sin());
    } else if m.shape.strangler {
        pitch(p, n.torso, 0.2);
        both(p, n.upper_arm, 1.5 + 0.1 * (t * 7.0).sin());
    } else if m.shape.ram {
        let slam = (t * 6.0).sin().max(0.0);
        pitch(p, n.torso, 0.7 * slam);
        both(p, n.upper_arm, 2.4 - 1.3 * slam);
    } else {
        pitch(p, n.torso, 0.6);
        for (i, bone) in n.upper_arm.into_iter().enumerate() {
            let swipe = (t * 11.0 + i as f64 * std::f64::consts::PI).sin().max(0.0);
            pitch(p, bone, 1.2 - 0.6 * swipe);
        }
    }
}

/// Hand over hand and foot over foot, by the height climbed.
fn climb<P: Pose>(p: &mut P, n: &Names, m: &Motion) {
    let phase = (m.last_y / LADDER_CYCLE).rem_euclid(1.0) * std::f64::consts::TAU;
    pitch(p, n.torso, 0.15);
    for i in 0..2 {
        let r = (phase + i as f64 * std::f64::consts::PI).sin();
        pitch(p, n.upper_arm[i], 2.3 + 0.5 * r);
        pitch(p, n.lower_arm[i], 0.35 - 0.3 * r);
        pitch(p, n.upper_leg[i], 0.75 - 0.55 * r);
        pitch(p, n.lower_leg[i], -1.1 + 0.6 * r);
    }
}

/// The jerk of a hit, away from its side and at the limb it struck.
fn flinch<P: Pose>(p: &mut P, n: &Names, m: &Motion) {
    let snap = (m.flinch * std::f64::consts::PI).sin() * 0.45;
    let axis = Vec3::new(-1.0, 0.0, (m.flinch_side * 0.4) as f32).normalized();
    turn(p, n.torso, axis, snap);
    let head = if m.flinch_region == HEADSHOT {
        1.7
    } else {
        -0.5
    };
    turn(p, n.head, RIGHT, -snap * head);
    let i = usize::from(m.flinch_side <= 0.0);
    match m.flinch_region {
        ARM => {
            pitch(p, n.upper_arm[i], -snap * 2.2);
            pitch(p, n.lower_arm[i], snap * 1.2);
        }
        LEG => {
            pitch(p, n.upper_leg[i], snap * 0.9);
            pitch(p, n.lower_leg[i], -snap * 1.6);
            roll(p, n.hips, m.flinch_side * snap * 0.35);
        }
        _ => {}
    }
}

/// Fades a flinch by a frame.
pub(super) fn fade_flinch(m: &mut Motion, delta: f64) {
    m.flinch = toward(m.flinch, 0.0, 4.0 * delta);
}
