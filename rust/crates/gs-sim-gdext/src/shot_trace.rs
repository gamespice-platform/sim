//! `GSSimShotTrace`: the recoil burst of one drawn body's gun (Fatal Contact's `fc_shot_recoil_trace.gd`), kept here
//! from shot to shot. The gun's row crosses when it changes; a shot crosses its line and posture only.

use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_weapon::Posture;
use gs_sim_weapon::shot::{Recoil, RecoilState, offset_direction, recoil_rounds};

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimShotTrace {
    gun: Option<Recoil>,
    burst: RecoilState,
}

#[godot_api]
impl GSSimShotTrace {
    #[constant]
    const API: i64 = 1;

    /// Starts the burst over (another gun).
    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimShotTrace.clear");
        self.burst = RecoilState::default();
    }

    /// The gun's 18 numbers, as `GSSimWeaponSpread.recoil` takes them; the burst goes on. False for a short row,
    /// after which `turned` hands its line back.
    #[func]
    fn set_gun(&mut self, row: PackedFloat64Array) -> bool {
        crate::calls::hit("GSSimShotTrace.set_gun");
        self.gun = Recoil::from_row(row.as_slice());
        self.gun.is_some()
    }

    /// `aim` turned by the bullet offset of the last of `rounds` rounds, `interval` ticks apart and the last at `tick`.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn turned(
        &mut self,
        aim: Vector3,
        tick: i64,
        interval: i64,
        rounds: i64,
        speed: f64,
        airborne: bool,
        crouched: bool,
    ) -> Vector3 {
        crate::calls::hit("GSSimShotTrace.turned");
        let Some(gun) = &self.gun else {
            return aim;
        };
        let posture = Posture {
            speed,
            airborne,
            crouched,
            tick,
            ..Posture::SETTLED
        };
        let (x, y) = recoil_rounds(gun, &posture, rounds, interval, &mut self.burst);
        let d = offset_direction(Vec3::new(aim.x, aim.y, aim.z), x, y);
        Vector3::new(d.x, d.y, d.z)
    }
}
