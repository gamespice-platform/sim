//! `GSSimWeaponPose`: fc-weapons' `AwWeaponPose` for one held weapon. It keeps the tuning and the authored keys;
//! the script keeps the state and sends it with the posture, one row a call (`gs_sim_hold::weapon_pose_row`).

use godot::prelude::*;
use gs_sim_hold::keys_from_rows;
use gs_sim_hold::weapon_pose::{Motion, WeaponPose, reticle_offset};
use gs_sim_hold::weapon_pose_row::{Tunables, from_row};

use crate::world_hold::gt;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimWeaponPose {
    pub(crate) pose: WeaponPose,
}

#[godot_api]
impl GSSimWeaponPose {
    /// The tuning, 51 floats in the order of `gs_sim_hold::weapon_pose_row::Tunables`; false when the row is another length.
    #[func]
    pub(crate) fn set_tunables(&mut self, row: PackedFloat64Array) -> bool {
        crate::calls::hit("GSSimWeaponPose.set_tunables");
        match Tunables::from_row(row.as_slice()) {
            Some(tunables) => {
                self.pose.tunables = tunables;
                true
            }
            None => false,
        }
    }

    /// One key table, 7 floats a key; [param table] is 0 draw, 1 holster, 2 inspect, 3 reload, 4 windup, 5 action.
    #[func]
    pub(crate) fn set_keys(&mut self, table: i64, rows: PackedFloat64Array) {
        crate::calls::hit("GSSimWeaponPose.set_keys");
        let keys = keys_from_rows(rows.as_slice());
        match table {
            0 => self.pose.draw = keys,
            1 => self.pose.holster = keys,
            2 => self.pose.inspect = keys,
            3 => self.pose.reload = keys,
            4 => self.pose.windup = keys,
            5 => self.pose.action = keys,
            _ => {
                godot_error!("GSSimWeaponPose.set_keys: no key table {table}");
            }
        }
    }

    /// Where the eye is along the view's z, so aimed motion shrinks with a sight held close to it.
    #[func]
    pub(crate) fn set_sight_eye(&mut self, z: f64) {
        crate::calls::hit("GSSimWeaponPose.set_sight_eye");
        self.pose.sight_eye = z;
    }

    /// How far off the command's aim a scoped or optic reticle points, (pitch, yaw) degrees: [param reticle] its
    /// direction in camera space, [param extra] the camera-only (pitch, yaw) turn, [param camera_pitch] degrees.
    /// `gs_sim_hold::weapon_pose::reticle_offset`.
    #[func]
    fn reticle_offset(&self, reticle: Vector3, extra: Vector2, camera_pitch: f64) -> Vector2 {
        crate::calls::hit("GSSimWeaponPose.reticle_offset");
        let [pitch, yaw] = reticle_offset(
            [reticle.x, reticle.y, reticle.z].map(f64::from),
            [extra.x, extra.y].map(f64::from),
            camera_pitch,
        );
        Vector2::new(pitch as f32, yaw as f32)
    }

    /// `AwWeaponPose.advance`: the row's state (its first 30 floats) one frame on; empty when the row is another length.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn advance(
        &self,
        row: PackedFloat64Array,
        delta: f64,
        look: Vector2,
        speed: f64,
        on_floor: bool,
        crouched: bool,
        strafe: f64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimWeaponPose.advance");
        let Some((mut state, posture)) = from_row(row.as_slice()) else {
            return PackedFloat64Array::new();
        };
        let motion = Motion {
            look_x: look.x,
            look_y: look.y,
            speed,
            on_floor,
            crouched,
            strafe,
            feet: crate::gait::now(),
        };
        self.pose.advance(&mut state, &posture, delta, &motion);
        PackedFloat64Array::from(state.row())
    }

    /// `AwWeaponPose.offset`.
    #[func]
    fn offset(&self, row: PackedFloat64Array, kicked: bool) -> Transform3D {
        crate::calls::hit("GSSimWeaponPose.offset");
        match from_row(row.as_slice()) {
            Some((state, posture)) => gt(self.pose.offset(&state, &posture, kicked)),
            None => Transform3D::IDENTITY,
        }
    }

    /// `AwWeaponPose.kick_carry`.
    #[func]
    fn kick_carry(&self, row: PackedFloat64Array) -> Transform3D {
        crate::calls::hit("GSSimWeaponPose.kick_carry");
        match from_row(row.as_slice()) {
            Some((state, posture)) => gt(self.pose.kick_carry(&state, &posture)),
            None => Transform3D::IDENTITY,
        }
    }

    /// `AwWeaponPose.scope_offset`.
    #[func]
    fn scope_offset(&self, row: PackedFloat64Array) -> Vector2 {
        crate::calls::hit("GSSimWeaponPose.scope_offset");
        match from_row(row.as_slice()) {
            Some((state, posture)) => {
                let (x, y) = self.pose.scope_offset(&state, &posture);
                Vector2::new(x, y)
            }
            None => Vector2::ZERO,
        }
    }
}
