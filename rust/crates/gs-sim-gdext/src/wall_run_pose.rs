//! A figure's wall run pose ([`gs_sim_figure::wall_run`]), in one call per figure per step while it
//! is on a wall, and one more to give back what it wrote.

use godot::classes::Skeleton3D;
use godot::prelude::*;
use gs_sim_figure::Wall;
use gs_sim_figure::wall_run::{WallRun, apply, side_of, wall_through};

use crate::figure::{v3, xf};
use crate::moves::Laid;

#[derive(GodotClass)]
#[class(init, base=RefCounted)]
pub struct GSSimWallRun {
    laid: Laid,
    /// Degrees the chest leans to the wall off upright beside it, whatever the body's own roll.
    #[var]
    #[init(val = 20.0)]
    lean: f64,
    /// How far off the wall the hips' middle is carried to, in leg lengths; 0 leaves it.
    #[var]
    #[init(val = 0.52)]
    hips: f64,
    /// Degrees each sole turns to the wall; 0 leaves the feet to the clip.
    #[var]
    #[init(val = 50.0)]
    sole: f64,
    /// How far out the free wall-side hand reaches, in arm lengths; 0 leaves it to the clip.
    #[var]
    #[init(val = 0.9)]
    reach: f64,
}

#[godot_api]
impl GSSimWallRun {
    /// Gives back what the last call wrote (where nothing has written over it since), then poses
    /// `skeleton` running on `wall` (a world plane facing the runner) at `weight`; `to_figure` is
    /// skeleton space to the figure's frame, `side` the last side returned. Returns the side: 1 with
    /// the wall on the right, -1 on the left. A weight of 0 only gives back.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn apply(
        &mut self,
        skeleton: Option<Gd<Skeleton3D>>,
        to_figure: Transform3D,
        wall: Plane,
        weight: f64,
        side: f64,
        free_right: bool,
        free_left: bool,
    ) -> f64 {
        crate::calls::hit("GSSimWallRun.apply");
        let Some(mut skeleton) = skeleton else {
            return side;
        };
        self.laid.give_back(&mut skeleton);
        if weight <= 0.0 || wall.normal == Vector3::ZERO {
            return side;
        }
        let to_figure = xf(&to_figure);
        let world = Wall {
            normal: v3(wall.normal),
            d: wall.d,
        };
        let to_skeleton = xf(&skeleton.get_global_transform()).affine_inverse();
        let wall = wall_through(&to_figure, &wall_through(&to_skeleton, &world));
        let run = WallRun {
            wall,
            side: side_of(&wall, side),
            weight,
            lean: self.lean,
            hips: self.hips,
            sole: self.sole,
            reach: self.reach,
            free_right,
            free_left,
        };
        self.laid.lay(&mut skeleton, |pose, bones| {
            apply(pose, bones, &to_figure, &run);
        });
        run.side
    }
}
