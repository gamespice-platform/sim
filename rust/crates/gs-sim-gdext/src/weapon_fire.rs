//! `GSSimWeaponSpread.fire`: a hitscan use's cone, recoil, pellets and bloom in one call (`gs_sim_weapon::fire`).

use crate::any_dict;
use crate::weapon::{GSSimWeaponSpread, vec3};
use godot::prelude::*;
use gs_sim_weapon::fire::fire;
use gs_sim_weapon::shot::{Recoil, Shot};

#[godot_api(secondary)]
impl GSSimWeaponSpread {
    /// `GSWeaponHitscan._use`'s arithmetic whole: [method spread], [method recoil] (with [param row], empty for no
    /// recoil rules: aim and `recoil_*` keys stay), [method scatter] appended to [param pellets], then the use's bloom
    /// and `since_use` in [param state] and the cone after it as `spread_now`. The use's tick is [param posture]'s.
    /// Returns `[spread, cone after, recoil.x, recoil.y, dir.x, dir.y, dir.z]`; empty, and nothing written, with no
    /// tuning or a short row.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn fire(
        &mut self,
        state: AnyDictionary,
        posture: PackedFloat64Array,
        row: PackedFloat64Array,
        direction: Vector3,
        entity: i64,
        index: i64,
        pellet_count: i64,
        fixed: bool,
        mut pellets: Array<Vector3>,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimWeaponSpread.fire");
        let rules = Recoil::from_row(row.as_slice());
        let (Some(t), Some(p)) = (self.tuning, Self::posture(&posture)) else {
            return PackedFloat64Array::new();
        };
        if rules.is_none() && !row.is_empty() {
            return PackedFloat64Array::new();
        }
        // Out of `self` while the edit reads the rest of it.
        let mut scattered = std::mem::take(&mut self.pellets);
        let f = any_dict::edit(state, |state| {
            let mut s = self.read(state);
            let mut rs = self.read_recoil(state);
            let mut shot = Shot {
                direction: vec3(direction),
                entity,
                tick: p.tick,
                index,
                pellet_count,
                fixed,
                ..Shot::default()
            };
            let f = fire(
                &t,
                &p,
                &self.frame,
                rules.as_ref(),
                &mut s,
                &mut rs,
                &mut shot,
                &mut scattered,
            );
            if rules.is_some() {
                self.write_recoil(&rs, state);
            }
            let k = &self.keys;
            if t.bloom > 0.0 {
                state.set(&k.bloom, s.bloom.unwrap_or(0.0));
            }
            state.set(&k.since, 0_i64);
            state.set(&k.now, f.shown);
            f
        });
        self.pellets = scattered;
        for v in &self.pellets {
            pellets.push(Vector3::new(v.x, v.y, v.z));
        }
        PackedFloat64Array::from(
            &[
                f.spread,
                f.shown,
                f.view.0 as f64,
                f.view.1 as f64,
                f.direction.x as f64,
                f.direction.y as f64,
                f.direction.z as f64,
            ][..],
        )
    }
}
