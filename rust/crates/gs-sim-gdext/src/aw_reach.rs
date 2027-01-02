//! Weapon grip and support hand placement, including the running fist and magazine hand.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use godot::classes::MeshInstance3D;
use godot::prelude::*;

use crate::aw_rig::{FINGER_THICKNESS, GSSimAwRig};
use crate::names::{alive, names, read, write};
use crate::stock::Stock;

const GRIP: f32 = 0.017;
const FIST: f32 = 0.004;
static ARMS: Stock = Stock::new("aw_view_arms.gd", &["reach"]);
names!(Keys {
    pose = "_pose", grip = "_reach_grip", fore = "_reach_muzzle",
    grip_axis = "_reach_grip_axis", fore_axis = "_reach_fore_axis",
    radius = "_reach_radius", fore_radius = "_reach_fore_radius",
    reaching = "_reaching", built = "_built", style = "_style_built",
    right, left, right_node = "_right", left_node = "_left", right_shoulder, left_shoulder,
    run, run_phase, throw_grip, support_free, last_hands, arm_offset, forearm_width,
    pistol, melee, thrown, fists, heavy, rigged, gloves
});
thread_local! { static KEYS: Keys = Keys::default(); }

struct Hand {
    point: Vector3,
    shoulder: Vector3,
    axis: Vector3,
    radius: f32,
    square: bool,
    open: f32,
}

struct Reach {
    grip: Vector3,
    fore: Vector3,
    pose: StringName,
    grip_axis: Vector3,
    fore_axis: Vector3,
    radius: f32,
    fore_radius: f32,
}

#[allow(clippy::too_many_arguments)] // Takes the values its script callers hold.
pub(crate) fn place(
    mut arms: Gd<Node3D>,
    grip: Vector3,
    fore: Vector3,
    pose: StringName,
    grip_axis: Vector3,
    fore_axis: Vector3,
    radius: f32,
    fore_radius: f32,
) {
    if !ARMS.extends(&arms) || ARMS.own(&arms) != 0 {
        arms.call(
            "reach",
            &[
                grip.to_variant(),
                fore.to_variant(),
                pose.to_variant(),
                grip_axis.to_variant(),
                fore_axis.to_variant(),
                radius.to_variant(),
                fore_radius.to_variant(),
            ],
        );
        return;
    }
    apply(
        arms,
        Reach {
            grip,
            fore,
            pose,
            grip_axis,
            fore_axis,
            radius,
            fore_radius,
        },
    );
}

#[derive(GodotClass)]
#[class(base = Node3D, init)]
pub struct GSSimAwArms {
    base: Base<Node3D>,
}

#[godot_api]
impl GSSimAwArms {
    #[func]
    fn hand_targets(pose: StringName, grip: Vector3, fore: Vector3, rigged: bool) -> VarDictionary {
        crate::calls::hit("GSSimAwArms.hand_targets");
        KEYS.with(|k| {
            let (shoulder, left, left_shoulder) = targets(k, &pose, grip, fore, rigged, false);
            points(k, grip, shoulder, left, left_shoulder)
        })
    }

    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)] // The arguments are the script API.
    fn reach_arms(
        this: Gd<Self>,
        grip: Vector3,
        fore: Vector3,
        pose: StringName,
        grip_axis: Vector3,
        fore_axis: Vector3,
        radius: f32,
        fore_radius: f32,
    ) {
        apply(
            this.upcast(),
            Reach {
                grip,
                fore,
                pose,
                grip_axis,
                fore_axis,
                radius,
                fore_radius,
            },
        );
    }
}

fn targets(
    k: &Keys,
    pose: &StringName,
    grip: Vector3,
    fore: Vector3,
    rigged: bool,
    free: bool,
) -> (Vector3, Vector3, Vector3) {
    let shoulder = if pose == &k.heavy {
        Vector3::new(grip.x, -0.52, (grip.z + 0.2).min(-0.09))
    } else {
        Vector3::new(grip.x + 0.08, -0.44, (grip.z + 0.24).min(-0.09))
    };
    let left = if pose == &k.pistol && !free {
        grip + Vector3::new(if rigged { 0.0 } else { -0.03 }, -0.035, -0.01)
    } else if pose == &k.melee || pose == &k.thrown {
        Vector3::new(-0.17, -0.23, -0.36)
    } else if pose == &k.fists {
        Vector3::new(-grip.x * 0.85, grip.y, grip.z - 0.04)
    } else {
        fore
    };
    let left_shoulder = Vector3::new(
        (left.x - 0.05).min(-0.05),
        -0.46,
        (left.z + 0.26).min(-0.09),
    );
    (shoulder, left, left_shoulder)
}

fn points(
    k: &Keys,
    grip: Vector3,
    shoulder: Vector3,
    left: Vector3,
    left_shoulder: Vector3,
) -> VarDictionary {
    let mut hands = VarDictionary::new();
    hands.set(&k.right, grip);
    hands.set(&k.left, left);
    hands.set(&k.right_shoulder, shoulder);
    hands.set(&k.left_shoulder, left_shoulder);
    hands
}

fn apply(mut arms: Gd<Node3D>, reach: Reach) {
    KEYS.with(|k| {
        write(&mut arms, &k.pose, reach.pose.clone());
        write(&mut arms, &k.grip, reach.grip);
        write(&mut arms, &k.fore, reach.fore);
        write(&mut arms, &k.grip_axis, reach.grip_axis);
        write(&mut arms, &k.fore_axis, reach.fore_axis);
        write(&mut arms, &k.radius, reach.radius);
        write(&mut arms, &k.fore_radius, reach.fore_radius);
        write(&mut arms, &k.reaching, true);
        if !read::<bool>(&arms, &k.built) {
            return;
        }

        let style: StringName = read(&arms, &k.style);
        let rigged = style == k.rigged;
        let pistol = reach.pose == k.pistol;
        let fists = reach.pose == k.fists;
        let thrown = reach.pose == k.thrown;
        let one_hand = thrown || reach.pose == k.melee;
        let run = read::<f32>(&arms, &k.run);
        let running = one_hand && run > 0.01;
        let grip = reach.grip;
        let free = pistol && read::<bool>(&arms, &k.support_free);
        let (shoulder, mut left, mut left_shoulder) =
            targets(k, &reach.pose, grip, reach.fore, rigged, free);
        if running {
            let pump = (std::f32::consts::TAU * read::<f32>(&arms, &k.run_phase)).sin() * 0.07;
            left = Vector3::new(-0.2, -0.62, -0.3).lerp(
                Vector3::new(-0.2, -0.3 - pump, -0.36 + pump),
                run.clamp(0.0, 1.0),
            );
            left_shoulder = Vector3::new(-0.24, -0.5, (left.z + 0.26).min(-0.09));
        }
        write(
            &mut arms,
            &k.last_hands,
            points(k, grip, shoulder, left, left_shoulder),
        );

        let size = if reach.radius > 0.0 {
            (reach.radius / GRIP).clamp(if rigged { 0.9 } else { 0.6 }, 1.2)
        } else {
            1.0
        };
        let radius = if reach.radius > 0.0 && !fists {
            reach.radius
        } else {
            FIST
        };
        let left_radius = if running {
            FIST
        } else if pistol {
            radius + FINGER_THICKNESS
        } else if reach.fore_radius > 0.0 {
            reach.fore_radius
        } else {
            radius
        };
        let open = if one_hand {
            let start = if thrown { 0.1 } else { 0.0 };
            start + (0.2 - start) * read::<f32>(&arms, &k.throw_grip).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let right = Hand {
            point: grip,
            shoulder,
            axis: reach.grip_axis,
            radius,
            square: thrown || fists,
            open,
        };
        let left = Hand {
            point: left,
            shoulder: left_shoulder,
            radius: left_radius,
            axis: if running {
                Vector3::UP
            } else if pistol {
                reach.grip_axis
            } else {
                reach.fore_axis
            },
            square: running || thrown || fists,
            open: if running { 0.0 } else { open },
        };
        let offset = read(&arms, &k.arm_offset);
        let width = read(&arms, &k.forearm_width);
        for (key, hand, mirror) in [(&k.right_node, right, false), (&k.left_node, left, true)] {
            let Some(mut arm) = alive::<Node3D>(&arms, key) else {
                continue;
            };
            if mirror {
                arm.set_visible(!one_hand || running);
            } else if rigged {
                arm.set_visible(true);
            }
            if !rigged && style != k.gloves {
                stretch(&mut arm, &hand, offset, width);
                continue;
            }
            let rear = if rigged && !mirror && !one_hand && !fists {
                -reach.fore_axis
            } else {
                Vector3::ZERO
            };
            let (frame, shoulder) = hand.frame(rear, mirror);
            if rigged {
                if let Ok(rig) = arm.try_cast::<GSSimAwRig>() {
                    GSSimAwRig::pose_arm(
                        rig,
                        frame,
                        hand.point + offset,
                        shoulder + offset,
                        hand.radius,
                        size,
                        hand.open,
                        if mirror { -1.0 } else { 1.0 },
                    );
                }
            } else {
                glove(
                    &mut arm,
                    frame,
                    hand.point + offset,
                    shoulder + offset,
                    size,
                    width,
                );
            }
        }
    });
}

impl Hand {
    fn frame(&self, rear: Vector3, mirror: bool) -> (Basis, Vector3) {
        let y = if self.axis.length() > 0.001 {
            self.axis.normalized()
        } else {
            Vector3::UP
        };
        let toward = self.shoulder - self.point;
        let toward = if toward.length() < 0.001 {
            Vector3::BACK
        } else {
            toward
        };
        let mut z = toward - y * toward.dot(y);
        let back = rear - y * rear.dot(y);
        if back.length() > 0.3 {
            z = if z.length() > 0.001 {
                back.normalized().slerp(z.normalized(), 0.15)
            } else {
                back
            };
        }
        if z.length() < 0.001 {
            z = y.cross(Vector3::RIGHT);
        }
        let z = z.normalized_or_zero();
        let x = y.cross(z) * if mirror { -1.0 } else { 1.0 };
        let mut shoulder = self.shoulder;
        if self.square {
            shoulder = self.point + z * toward.length();
            shoulder.z = shoulder.z.min(-0.09);
        }
        (Basis::from_cols(x, y, z), shoulder)
    }
}

fn sleeve(axis: Vector3, length: f32, width: f32, depth: f32) -> Basis {
    let mut side = axis.cross(Vector3::BACK);
    if side.length() < 0.01 {
        side = axis.cross(Vector3::RIGHT);
    }
    let side = side.normalized();
    Basis::from_cols(
        side * width,
        axis * length,
        side.cross(axis).normalized() * depth,
    )
}

fn tube(arm: &Gd<Node3D>, part: &str, from: Vector3, to: Vector3, width: f32) {
    let Some(mut tube) = arm.try_get_node_as::<Node3D>(part) else {
        return;
    };
    let along = to - from;
    let length = along.length();
    tube.set_visible(length >= 0.001);
    if length >= 0.001 {
        tube.set_transform(Transform3D::new(
            sleeve(along / length, length, width, width),
            (from + to) * 0.5,
        ));
    }
}

fn glove(
    arm: &mut Gd<Node3D>,
    frame: Basis,
    point: Vector3,
    shoulder: Vector3,
    size: f32,
    width: f32,
) {
    arm.set_transform(Transform3D::IDENTITY);
    let basis = frame.scaled(Vector3::ONE * size);
    if let Some(mut hand) = arm.try_get_node_as::<Node3D>("Hand") {
        hand.set_transform(Transform3D::new(basis, point));
    }
    let heel = point + basis * Vector3::new(GRIP * 0.4, 0.0, GRIP + 0.03);
    let out = (shoulder - heel).normalized_or_zero();
    let cuff = heel + out * (0.05 * size);
    tube(
        arm,
        "Cuff",
        heel - out * (0.012 * size),
        cuff,
        width * 0.85 * size,
    );
    tube(arm, "Sleeve", cuff - out * 0.005, shoulder, width);
}

fn stretch(arm: &mut Gd<Node3D>, hand: &Hand, offset: Vector3, width: f32) {
    let down = hand.shoulder - hand.point;
    if down.length() < 0.001 {
        return;
    }
    let mut bounds = arm
        .clone()
        .try_cast::<MeshInstance3D>()
        .ok()
        .and_then(|mesh| mesh.get_mesh())
        .map(|mesh| mesh.get_aabb());
    let children = arm
        .find_children_ex("*")
        .type_("MeshInstance3D")
        .owned(false)
        .done();
    for node in children.iter_shared() {
        let Ok(child) = node.try_cast::<MeshInstance3D>() else {
            continue;
        };
        let Some(mesh) = child.get_mesh() else {
            continue;
        };
        let local = if arm.is_inside_tree() {
            arm.get_global_transform().affine_inverse() * child.get_global_transform()
        } else {
            child.get_transform()
        };
        let aabb = local * mesh.get_aabb();
        bounds = Some(bounds.map_or(aabb, |current| current.merge(aabb)));
    }
    let bounds = bounds.unwrap_or(Aabb::new(
        Vector3::new(-0.2, -1.0, -0.2),
        Vector3::new(0.4, 1.0, 0.4),
    ));
    let size = bounds.size;
    let basis = sleeve(
        down.normalized(),
        down.length() / size.y.max(0.001),
        width / size.x.max(0.001),
        width / size.z.max(0.001),
    );
    let top = bounds.position + Vector3::new(size.x * 0.5, size.y, size.z * 0.5);
    arm.set_transform(Transform3D::new(
        basis,
        hand.shoulder + offset - basis * top,
    ));
}
