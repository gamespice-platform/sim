//! The nodes of a course that a moment moves (`GSSimCourseDeck.drive` and `pose`): kept from the course's build, so a
//! tick is one call and no node is looked up or carried across for it.

use crate::traps::out;
use godot::classes::physics_server_3d::BodyState;
use godot::classes::{CollisionObject3D, Node3D, PhysicsServer3D};
use godot::prelude::*;
use gs_sim_course::{Deck, Motion, Pose, Slats};
use gs_sim_math::{Vec3, Xform};

enum Drive {
    /// A piece of the deck itself, by its number.
    Piece(usize),
    Part(Motion),
    Belt(Slats, Vec<Gd<Node3D>>),
}

struct Driven {
    node: Gd<Node3D>,
    /// Set for a body: a static body the engine moves a frame late would be swept where it was.
    body: Option<Rid>,
    drive: Drive,
}

#[derive(Default)]
pub struct Nodes {
    driven: Vec<Driven>,
}

fn transform(at: Xform) -> Transform3D {
    Transform3D::new(
        Basis {
            rows: at.rows.map(out),
        },
        out(at.origin),
    )
}

/// The numbers of a part, in the order of [Motion]'s fields. None for a count that does not fit the kind.
fn motion_of(kind: &str, n: &[f64]) -> Option<Motion> {
    Some(match (kind, n) {
        ("spinner", &[speed, phase]) => Motion::Spinner { speed, phase },
        ("pendulum", &[swing, period, phase]) => Motion::Pendulum {
            swing,
            period,
            phase,
        },
        ("pusher", &[x, y, z, yaw, reach, period, phase, duty]) => Motion::Pusher {
            at: Vec3::new(x as f32, y as f32, z as f32),
            yaw,
            reach,
            period,
            phase,
            duty,
        },
        _ => return None,
    })
}

impl Nodes {
    pub fn clear(&mut self) {
        self.driven.clear();
    }

    pub fn add(
        &mut self,
        deck: &Deck,
        index: i64,
        node: Gd<Node3D>,
        kind: &str,
        n: &[f64],
    ) -> bool {
        let drive = match (kind, n) {
            ("piece", &[]) => usize::try_from(index)
                .ok()
                .filter(|i| *i < deck.count())
                .map(Drive::Piece),
            ("slats", &[height, length, speed]) => {
                let slats: Vec<_> = node
                    .get_children()
                    .iter_shared()
                    .filter_map(|c| c.try_cast::<Node3D>().ok())
                    .collect();
                let count = slats.len();
                let belt = Slats {
                    height,
                    length,
                    speed,
                    count,
                };
                Some(Drive::Belt(belt, slats))
            }
            _ => motion_of(kind, n).map(Drive::Part),
        };
        let Some(drive) = drive else {
            return false;
        };
        let body = node
            .clone()
            .try_cast::<CollisionObject3D>()
            .ok()
            .map(|b| b.get_rid());
        self.driven.push(Driven { node, body, drive });
        true
    }

    /// Puts every node where it is at `t` seconds, a body in the physics server too.
    pub fn pose(&mut self, deck: &Deck, t: f64) {
        let mut server = PhysicsServer3D::singleton();
        for d in &mut self.driven {
            if !d.node.is_instance_valid() {
                continue;
            }
            match &mut d.drive {
                Drive::Piece(index) => {
                    let Some(at) = deck.transform_at(*index, t) else {
                        continue;
                    };
                    d.node.set_transform(transform(at));
                    if let Some(rid) = d.body.filter(|_| d.node.is_inside_tree()) {
                        let global = d.node.get_global_transform().to_variant();
                        server.body_set_state(rid, BodyState::TRANSFORM, &global);
                    }
                }
                Drive::Part(motion) => match motion.at(t) {
                    Pose::Turned(euler) => d.node.set_rotation(out(euler)),
                    Pose::Placed(at) => d.node.set_transform(transform(at)),
                },
                Drive::Belt(belt, slats) => {
                    for (slat, at) in slats.iter_mut().zip(belt.at(t)) {
                        if slat.is_instance_valid() {
                            slat.set_position(out(at));
                        }
                    }
                }
            }
        }
    }
}
