//! `GSSimBodyTurns`: how the bodies under a resolver's hit box sets stand, read in one call.
//!
//! What gs-combat's `GSCombatNativeBodies` asks of every target on a tick with a shot: is the body
//! upright and unscaled, and did one whose boxes sit beside its axis face elsewhere since its rig was
//! sent. The nodes are read live, so a script that turns a body is heard.

use godot::classes::Node3D;
use godot::prelude::*;
use gs_sim_math::{Vec3, Xform};

/// Numbers in one hit box set's row, and where its transform starts.
const SET_ROW: usize = 20;
const TURN_AT: usize = 7;
/// The engine's `CMP_EPSILON`.
const EPSILON: f32 = 0.00001;

struct Body {
    set_node: Gd<Node3D>,
    /// Its boxes all stand on the body's axis: a turn changes nothing.
    upright: bool,
    /// The turn the rigs were last sent with.
    sent: Basis,
    /// The last turn found standing.
    stood: Option<Basis>,
}

fn near(a: f32, b: f32) -> bool {
    a == b || (a - b).abs() < (EPSILON * a.abs()).max(EPSILON)
}

/// `basis.y.is_equal_approx(Vector3.UP) and basis.is_conformal()`.
fn stands(b: &Basis) -> bool {
    let [x, y, z] = [b.col_a(), b.col_b(), b.col_c()];
    let sq = |v: Vector3| v.x * v.x + v.y * v.y + v.z * v.z;
    let square = |a: Vector3, b: Vector3| (a.x * b.x + a.y * b.y + a.z * b.z).abs() < EPSILON;
    near(y.x, 0.0)
        && near(y.y, 1.0)
        && near(y.z, 0.0)
        && near(sq(x), sq(y))
        && near(sq(x), sq(z))
        && square(x, y)
        && square(x, z)
        && square(y, z)
}

fn xform(b: &Basis, origin: Vector3) -> Xform {
    Xform {
        rows: b.rows.map(|r| Vec3::new(r.x, r.y, r.z)),
        origin: Vec3::new(origin.x, origin.y, origin.z),
    }
}

fn put(row: &mut [f64], t: &Xform) {
    for (i, r) in t.rows.iter().enumerate() {
        row[i * 3] = f64::from(r.x);
        row[i * 3 + 1] = f64::from(r.y);
        row[i * 3 + 2] = f64::from(r.z);
    }
    row[9] = f64::from(t.origin.x);
    row[10] = f64::from(t.origin.y);
    row[11] = f64::from(t.origin.z);
}

impl Body {
    /// The turn of the body the set hangs from.
    fn turn(&self) -> Option<Basis> {
        if !self.set_node.is_instance_valid() {
            return None;
        }
        let root = self.set_node.get_parent()?.try_cast::<Node3D>().ok()?;
        Some(root.get_global_basis())
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimBodyTurns {
    bodies: Vec<Option<Body>>,
}

#[godot_api]
impl GSSimBodyTurns {
    /// The hit box sets asked about from here on, one per rig row; null for a row that is not asked.
    /// [param upright] is 1 where no turn of the body changes the rig. False, with nothing kept, when
    /// the two do not match. The rigs count as sent unturned.
    #[func]
    fn set_bodies(&mut self, set_nodes: VarArray, upright: PackedByteArray) -> bool {
        crate::calls::hit("GSSimBodyTurns.set_bodies");
        self.bodies.clear();
        if set_nodes.len() != upright.len() {
            return false;
        }
        let rows = set_nodes.iter_shared().zip(upright.as_slice());
        self.bodies.extend(rows.map(|(v, &up)| {
            let set_node = v.try_to::<Option<Gd<Node3D>>>().ok().flatten()?;
            Some(Body {
                set_node,
                upright: up != 0,
                sent: Basis::IDENTITY,
                stood: None,
            })
        }));
        true
    }

    /// The first row whose body is missing, leans or is scaled; -1 when all stand.
    #[func]
    fn check(&mut self) -> i64 {
        crate::calls::hit("GSSimBodyTurns.check");
        for (i, body) in self.bodies.iter_mut().enumerate() {
            let Some(body) = body else { continue };
            let Some(turn) = body.turn() else {
                return i as i64;
            };
            if body.stood != Some(turn) {
                if !stands(&turn) {
                    return i as i64;
                }
                body.stood = Some(turn);
            }
        }
        -1
    }

    /// [param sets] with the transform of every rig whose body faces elsewhere than it was sent with;
    /// empty when none does.
    #[func]
    fn turned(&mut self, mut sets: PackedFloat64Array) -> PackedFloat64Array {
        crate::calls::hit("GSSimBodyTurns.turned");
        let mut any = false;
        for (i, body) in self.bodies.iter_mut().enumerate() {
            let Some(body) = body.as_mut().filter(|b| !b.upright) else {
                continue;
            };
            let Some(turn) = body.turn().filter(|t| *t != body.sent) else {
                continue;
            };
            let at = i * SET_ROW + TURN_AT;
            if at + 12 > sets.len() {
                break;
            }
            body.sent = turn;
            let own = body.set_node.get_transform();
            let t = xform(&turn, Vector3::ZERO).mul(&xform(&own.basis, own.origin));
            put(&mut sets.as_mut_slice()[at..at + 12], &t);
            any = true;
        }
        if any { sets } else { PackedFloat64Array::new() }
    }
}
