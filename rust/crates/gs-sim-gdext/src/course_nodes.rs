//! The nodes of a course that a moment moves (`GSSimCourseDeck.drive` and `pose`): kept from the course's build, so a
//! tick is one call and no node is looked up or carried across for it.

use crate::traps::out;
use godot::classes::physics_server_3d::BodyState;
use godot::classes::{
    CollisionObject3D, Material, MeshInstance3D, Node3D, PhysicsServer3D, StandardMaterial3D,
};
use godot::prelude::*;
use gs_sim_course::{Deck, Motion, Pose, Slats};
use gs_sim_math::{Vec3, Xform};

enum Drive {
    /// A piece of the deck itself, by its number.
    Piece(usize),
    Part(Motion),
    Belt(Slats, Vec<Gd<Node3D>>),
    Grid(Grid),
    Fall(Fall),
}

/// How far below its place a tile that has dropped is put.
const DROPPED: f32 = 60.0;
/// The seconds a sheet of water takes to come down, and to run out.
const SHEET_SECONDS: f64 = 0.3;
/// The seconds of drips before a sheet comes down.
const DRIP_SECONDS: f64 = 0.7;

struct Tile {
    node: Gd<Node3D>,
    body: Option<Rid>,
    /// Where it stands while it is up, in the grid's space.
    rest: Vector3,
    mesh: Option<Gd<MeshInstance3D>>,
    /// What it wore before it warned.
    material: Option<Gd<Material>>,
    warned: bool,
}

struct Grid {
    piece: usize,
    tiles: Vec<Tile>,
    hazard: Option<Gd<Material>>,
}

struct Fall {
    height: f64,
    period: f64,
    phase: f64,
    duty: f64,
    curtain: Option<Gd<MeshInstance3D>>,
    drips: Option<Gd<MeshInstance3D>>,
    splash: Option<Gd<MeshInstance3D>>,
}

impl Tile {
    fn of(node: Gd<Node3D>) -> Self {
        let rest = node
            .get_meta("rest")
            .try_to::<Vector3>()
            .unwrap_or_else(|_| node.get_position());
        let mesh = node
            .get_children()
            .iter_shared()
            .find_map(|c| c.try_cast::<MeshInstance3D>().ok());
        Self {
            body: body_of(&node),
            node,
            rest,
            mesh,
            material: None,
            warned: false,
        }
    }

    fn show(&mut self, down: bool, warning: f64, t: f64, hazard: Option<&Gd<Material>>) {
        if !self.node.is_instance_valid() {
            return;
        }
        let mut at = self.node.get_transform();
        at.origin = self.rest - Vector3::new(0.0, if down { DROPPED } else { 0.0 }, 0.0);
        self.node.set_transform(at);
        tell_server(&self.node, self.body);

        let Some(mesh) = self.mesh.as_mut().filter(|m| m.is_instance_valid()) else {
            return;
        };
        if warning <= 0.0 {
            mesh.set_position(Vector3::ZERO);
            if self.warned {
                mesh.set_material_override(self.material.as_ref());
                self.warned = false;
            }
            return;
        }
        let shake = 0.04 + 0.06 * warning;
        mesh.set_position(Vector3::new(
            ((t * 61.0).sin() * shake) as f32,
            0.0,
            ((t * 53.0).cos() * shake) as f32,
        ));
        if !self.warned {
            self.material = mesh.get_material_override();
            mesh.set_material_override(hazard);
            self.warned = true;
        }
    }
}

impl Fall {
    fn of(node: &Gd<Node3D>, height: f64, period: f64, phase: f64, duty: f64) -> Self {
        let part = |name: &str| node.try_get_node_as::<MeshInstance3D>(name);
        Self {
            height,
            period,
            phase,
            duty: duty.clamp(0.05, 0.95),
            curtain: part("Curtain"),
            drips: part("Drips"),
            splash: part("Splash"),
        }
    }

    /// The top and bottom of the sheet that are missing, as shares of its height: `(0, 1)` is all of it.
    fn sheet(&self, cycle: f64) -> (f64, f64) {
        if cycle < self.duty {
            let fallen = (cycle * self.period / SHEET_SECONDS).clamp(0.0, 1.0);
            return (1.0 - fallen, 1.0);
        }
        let gone = ((cycle - self.duty) * self.period / SHEET_SECONDS).clamp(0.0, 1.0);
        if gone < 1.0 {
            (0.0, 1.0 - gone)
        } else {
            (0.0, 0.0)
        }
    }

    fn show(&mut self, t: f64) {
        let cycle = (t / self.period + self.phase).rem_euclid(1.0);
        let left = (1.0 - cycle) * self.period;
        let warning = if cycle >= self.duty && left < DRIP_SECONDS {
            (1.0 - left / DRIP_SECONDS).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let (low, high) = self.sheet(cycle);
        let shown = high - low;

        if let Some(curtain) = self.curtain.as_mut().filter(|n| n.is_instance_valid()) {
            curtain.set_visible(shown > 0.01);
            if shown > 0.01 {
                curtain.set_scale(Vector3::new(1.0, shown as f32, 1.0));
                let middle = self.height * (low + high) * 0.5;
                curtain.set_position(Vector3::new(0.0, middle as f32, 0.0));
                scroll(curtain, -t * 2.4, None);
            }
        }
        if let Some(drips) = self.drips.as_mut().filter(|n| n.is_instance_valid()) {
            drips.set_visible(warning > 0.0);
            if warning > 0.0 {
                scroll(drips, -t * 1.6, Some(0.15 + 0.35 * warning));
            }
        }
        if let Some(splash) = self.splash.as_mut().filter(|n| n.is_instance_valid()) {
            splash.set_visible(low < 0.05 && shown > 0.01);
        }
    }
}

/// Runs the water's texture down `mesh`, and sets how thick it looks.
fn scroll(mesh: &Gd<MeshInstance3D>, along: f64, alpha: Option<f64>) {
    let Some(mut water) = mesh
        .get_material_override()
        .and_then(|m| m.try_cast::<StandardMaterial3D>().ok())
    else {
        return;
    };
    water.set_uv1_offset(Vector3::new(0.0, along.rem_euclid(1.0) as f32, 0.0));
    if let Some(alpha) = alpha {
        let mut albedo = water.get_albedo();
        albedo.a = alpha as f32;
        water.set_albedo(albedo);
    }
}

fn body_of(node: &Gd<Node3D>) -> Option<Rid> {
    node.clone()
        .try_cast::<CollisionObject3D>()
        .ok()
        .map(|b| b.get_rid())
}

/// A static body the engine moves a frame late would be swept where it was, so the server is told now.
fn tell_server(node: &Gd<Node3D>, body: Option<Rid>) {
    if let Some(rid) = body.filter(|_| node.is_inside_tree()) {
        let global = node.get_global_transform().to_variant();
        PhysicsServer3D::singleton().body_set_state(rid, BodyState::TRANSFORM, &global);
    }
}

struct Driven {
    node: Gd<Node3D>,
    /// Set for a body.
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
    /// Where the tiles that began to shake between two times are, those within `earshot` metres of `ears`.
    pub fn tiles_warned(
        &self,
        deck: &Deck,
        before: f64,
        now: f64,
        ears: Vec3,
        earshot: f64,
    ) -> Vec<Vec3> {
        let mut out = Vec::new();
        for driven in &self.driven {
            let Drive::Grid(grid) = &driven.drive else {
                continue;
            };
            let Some(frame) = deck.transform_at(grid.piece, now) else {
                continue;
            };
            // A grid's own size: its origin may be past earshot while its near tiles are not.
            if f64::from(frame.origin.distance_to(ears)) > earshot + 10.0 {
                continue;
            }
            for (i, tile) in grid.tiles.iter().enumerate() {
                if !deck.tile_began_warning(grid.piece, i as i64, before, now) {
                    continue;
                }
                let at = frame.xform(Vec3::new(tile.rest.x, tile.rest.y, tile.rest.z));
                if f64::from(at.distance_to(ears)) <= earshot {
                    out.push(at);
                }
            }
        }
        out
    }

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
            ("fall", &[height, period, phase, duty]) => {
                Some(Drive::Fall(Fall::of(&node, height, period, phase, duty)))
            }
            _ => motion_of(kind, n).map(Drive::Part),
        };
        let Some(drive) = drive else {
            return false;
        };
        let body = body_of(&node);
        self.driven.push(Driven { node, body, drive });
        true
    }

    /// Keeps the tiles under `node`, the grid that is the deck's piece `index`, in the order they are numbered.
    pub fn add_tiles(
        &mut self,
        deck: &Deck,
        index: i64,
        node: Gd<Node3D>,
        hazard: Option<Gd<Material>>,
    ) -> bool {
        let Some(piece) = usize::try_from(index).ok().filter(|i| *i < deck.count()) else {
            return false;
        };
        let tiles = node
            .get_children()
            .iter_shared()
            .filter_map(|c| c.try_cast::<Node3D>().ok())
            .map(Tile::of)
            .collect();
        self.driven.push(Driven {
            node,
            body: None,
            drive: Drive::Grid(Grid {
                piece,
                tiles,
                hazard,
            }),
        });
        true
    }

    /// Puts every node where it is at `t` seconds, a body in the physics server too.
    pub fn pose(&mut self, deck: &mut Deck, t: f64) {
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
                    tell_server(&d.node, d.body);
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
                Drive::Grid(grid) => {
                    for change in deck.tiles_changed(grid.piece, t) {
                        if let Some(tile) = grid.tiles.get_mut(change.tile as usize) {
                            tile.show(change.down, change.warning, t, grid.hazard.as_ref());
                        }
                    }
                }
                Drive::Fall(fall) => fall.show(t),
            }
        }
    }
}
