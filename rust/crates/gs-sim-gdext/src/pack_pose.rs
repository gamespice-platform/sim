//! `GSSimPackPose`: the zz weapon packs' held-weapon steps. One instance is one pose, its key tables kept between frames.

use godot::prelude::*;
use gs_sim_hold::pack_pose::{MedievalIn, MedievalPose, ModernIn, ModernPose, Swing};
use gs_sim_hold::{Key, keys_from_rows};
use gs_sim_math::Vec3;

use crate::world_hold::gt;

/// The most swing styles a table may number.
const STYLES: usize = 64;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPackPose {
    pub(crate) modern: ModernPose,
    /// The slide's ride back over a reload, loaded and empty.
    pub(crate) slide: [Vec<Key>; 2],
    pub(crate) medieval: MedievalPose,
}

fn v(p: Vector3) -> Vec3 {
    Vec3::new(p.x, p.y, p.z)
}

fn g(p: Vec3) -> Vector3 {
    Vector3::new(p.x, p.y, p.z)
}

#[godot_api]
impl GSSimPackPose {
    /// The modern pack's key table 0 draw, 1 reload, 2 action, 3 slide, 4 slide on empty: rows of time, position, turn (degrees).
    #[func]
    pub(crate) fn set_keys(&mut self, table: i64, rows: PackedFloat64Array) {
        crate::calls::hit("GSSimPackPose.set_keys");
        let keys = keys_from_rows(rows.as_slice());
        match table {
            0 => self.modern.draw = keys,
            1 => self.modern.reload = keys,
            2 => self.modern.action = keys,
            3 => self.slide[0] = keys,
            4 => self.slide[1] = keys,
            _ => {
                godot_error!("GSSimPackPose.set_keys: no key table {table}");
            }
        }
    }

    /// `ZzModernWeaponPose.offset`. A draw that does not play is NAN, a reload or an action below zero.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn offset(
        &self,
        clock: f64,
        walk: f64,
        aim: f64,
        aimed: f64,
        draw: f64,
        reload: f64,
        action: f64,
        kick_pitch: f64,
        kick_back: f64,
        kick_yaw: f64,
        scale: f64,
    ) -> Transform3D {
        crate::calls::hit("GSSimPackPose.offset");
        gt(self.modern.offset(&ModernIn {
            clock,
            walk,
            aim,
            aimed,
            draw,
            reload,
            action,
            kick_pitch,
            kick_back,
            kick_yaw,
            scale,
        }))
    }

    /// The medieval pack's keys for swing `style`; `mirror` is the left slash.
    #[func]
    fn set_swing(&mut self, style: i64, rows: PackedFloat64Array, mirror: bool) {
        crate::calls::hit("GSSimPackPose.set_swing");
        let Some(at) = usize::try_from(style).ok().filter(|s| *s < STYLES) else {
            godot_error!("GSSimPackPose.set_swing: no style {style}");
            return;
        };
        if self.medieval.swings.len() <= at {
            self.medieval.swings.resize_with(at + 1, Swing::default);
        }
        self.medieval.swings[at] = Swing {
            keys: keys_from_rows(rows.as_slice()),
            mirror,
        };
    }

    /// The held weapon's raised (bow) and guarding poses.
    #[func]
    fn set_holds(
        &mut self,
        aim_pos: Vector3,
        aim_rot: Vector3,
        guard_pos: Vector3,
        guard_rot: Vector3,
    ) {
        crate::calls::hit("GSSimPackPose.set_holds");
        self.medieval.aim_pos = v(aim_pos);
        self.medieval.aim_rot = v(aim_rot);
        self.medieval.guard_pos = v(guard_pos);
        self.medieval.guard_rot = v(guard_rot);
    }

    /// `ZzWeaponAnim.pose`: the position and the turn (degrees). `style` 0, `load` and `inspect` below zero: not playing.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn pose(
        &self,
        style: i64,
        swing: f64,
        heft: f64,
        aim: f64,
        load: f64,
        block: f64,
        inspect: f64,
        holstered: f64,
        busy: bool,
        breath: f64,
        kick: f64,
    ) -> PackedVector3Array {
        crate::calls::hit("GSSimPackPose.pose");
        let (pos, rot) = self.medieval.pose(&MedievalIn {
            style: usize::try_from(style).unwrap_or(0),
            swing,
            heft,
            aim,
            load,
            block,
            inspect,
            holstered,
            busy,
            breath,
            kick,
        });
        PackedVector3Array::from([g(pos), g(rot)])
    }
}
