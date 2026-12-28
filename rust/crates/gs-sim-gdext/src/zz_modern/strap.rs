//! The slung gun's strap (`ZzSlingStrap`): its path over the figure and one frame of its links.

use godot::classes::{MeshInstance3D, Node3D};
use godot::prelude::*;
use gs_sim_hold::pack_pose::{Strap, StrapIn};
use gs_sim_math::{Vec3, Xform};

use crate::names::{names, read};
use crate::world_hold::gt;

/// The strap's path between the swivels, in the figure's frame for a figure `PATH_HEIGHT` tall (scaled to the figure's
/// height): behind the gun-side shoulder, over it, down across the chest, under the off arm, up the back.
/// The first two hug the shoulder top (at chin height the strap ended in the air beside the jaw, judged zz_m4 r21).
/// The first lies on the bedroll: straight from the swivel to the shoulder the strap stood out in the air behind the
/// pack (judged zz_m4 holster).
const PATH: [[f32; 3]; 7] = [
    [0.30, 1.00, 0.62],
    [0.28, 1.02, 0.40],
    [0.27, 1.02, 0.15],
    [0.25, 0.98, -0.10],
    [0.02, 0.76, -0.10],
    [-0.25, 0.55, -0.07],
    [-0.33, 0.50, 0.20],
];
/// The same strap while the gun is in the hands: from the front swivel to the chest, over the off shoulder, across the
/// back (under the pack), under the gun arm and to the rear swivel at the chest. Laid on `PATH` in hand, it ran straight
/// from the bedroll behind the gun-side shoulder to the gun in front, a rigid band in the air (judged zz_m4 r6 inspect D4).
const PATH_HELD: [[f32; 3]; 7] = [
    [0.02, 0.80, -0.15],
    [-0.16, 0.93, -0.12],
    [-0.24, 1.02, 0.0],
    [-0.20, 1.00, 0.17],
    [0.05, 0.85, 0.20],
    [0.28, 0.74, 0.08],
    [0.22, 0.84, -0.13],
];
const PATH_HEIGHT: f64 = 1.8;
/// Webbing width and thickness (m, at `PATH_HEIGHT`).
const WIDTH: f64 = 0.032;
const THICKNESS: f64 = 0.006;

names!(StrapNames { links = "_links" });

thread_local! {
    static KEYS: StrapNames = StrapNames::default();
    static STRAP: Strap = strap();
}

fn strap() -> Strap {
    let path = |points: [[f32; 3]; 7]| points.map(|[x, y, z]| Vec3::new(x, y, z)).to_vec();
    Strap {
        held: path(PATH_HELD),
        back: path(PATH),
        path_height: PATH_HEIGHT,
        width: WIDTH,
        thickness: THICKNESS,
    }
}

fn v(p: Vector3) -> Vec3 {
    Vec3::new(p.x, p.y, p.z)
}

/// Lays the strap from the gun's `front` swivel to its `rear` one over the figure at `fig`; `slung` is 0 with the gun in
/// the hands and 1 on the back.
pub(super) fn place(
    strap: &mut Gd<Node3D>,
    fig: Transform3D,
    height: f64,
    front: Vector3,
    rear: Vector3,
    slung: f64,
) {
    strap.set_visible(true);
    let placed = STRAP.with(|s| {
        s.links(&StrapIn {
            fig: Xform {
                rows: fig.basis.rows.map(v),
                origin: v(fig.origin),
            },
            height,
            front: v(front),
            rear: v(rear),
            amount: 1.0,
            slung,
        })
    });
    let links: Array<Gd<MeshInstance3D>> = KEYS.with(|k| read(strap, &k.links));
    for (mut link, at) in links.iter_shared().zip(placed) {
        link.set_visible(at.is_some());
        if let Some(at) = at {
            link.set_global_transform(gt(at));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slung_strap_has_a_link_for_every_leg_of_its_path() {
        let identity = Xform {
            rows: [
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
                Vec3::new(0.0, 0.0, 1.0),
            ],
            origin: Vec3::default(),
        };
        let links = strap().links(&StrapIn {
            fig: identity,
            height: 1.8,
            front: Vec3::new(0.3, 0.9, 0.7),
            rear: Vec3::new(-0.3, 0.6, 0.5),
            amount: 1.0,
            slung: 1.0,
        });
        assert_eq!(links.len(), PATH.len() + 1);
        assert!(links.iter().all(Option::is_some));
    }
}
