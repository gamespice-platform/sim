//! The numbers a bot's next recoil is worked from, read off its weapon as Fatal Contact's `FcBots.recoil_row` reads them,
//! in `gs_sim_bots`' `recoil_preview` row order.

use crate::roster_tick::field;
use godot::builtin::{AnyDictionary, VarDictionary};
use godot::prelude::*;
use std::collections::HashMap;

/// Values of one row.
pub(crate) const ROW: usize = 18;
/// `recoil_tick` of a weapon that never kicked.
const NEVER: i64 = -1_000_000;

macro_rules! names {
    ($($n:ident),* $(,)?) => {
        /// The script names read here, made once.
        struct Names { $($n: StringName),* }
        impl Names {
            fn new() -> Self {
                Self { $($n: StringName::from(stringify!($n))),* }
            }
        }
    };
}

names! {
    // The player's weapon.
    arsenal, recoil_rules, current, behaviour, def, tuning, id, state,
    // The rules.
    enabled, reset, recovery, build, vertical, horizontal, punch, follow,
    // The weapon's ballistics.
    recoil_recovery, recoil_build, recoil_build_max, recoil_pitch, recoil_yaw, recoil_camera, recoil_seed,
    // The behaviour's state.
    recoil_tick, recoil_n, recoil_ax, recoil_ay,
    // The bot's difficulty.
    brain, settings, profile, preset_name,
}

/// Reads recoil rows. Weapon id seeds are kept, as they are worked from the id's bytes.
pub(crate) struct BotRecoil {
    k: Names,
    seeds: HashMap<StringName, i64>,
    shares: VarDictionary,
    preset: Variant,
}

impl BotRecoil {
    pub(crate) fn new() -> Self {
        Self {
            k: Names::new(),
            seeds: HashMap::new(),
            shares: VarDictionary::new(),
            preset: Variant::nil(),
        }
    }

    /// The share kept of the recoil by preset name, and the preset of a bot without one.
    pub(crate) fn set_shares(&mut self, shares: AnyDictionary, preset: Variant) {
        self.shares = crate::any_dict::read(shares);
        self.preset = preset;
    }

    /// `bot`'s row, or `None` with recoil patterns off or a weapon without any. `control` below 0 takes the share of the
    /// bot's preset.
    pub(crate) fn row(
        &mut self,
        bot: &Gd<Object>,
        mind: &Gd<Object>,
        control: f64,
    ) -> Option<[f64; ROW]> {
        let k = &self.k;
        let mut arsenal: Gd<Object> = field(bot, &k.arsenal)?;
        let rules: Gd<Object> = field(&arsenal, &k.recoil_rules)?;
        if !field::<bool>(&rules, &k.enabled)? {
            return None;
        }
        let slot: Gd<Object> = arsenal.call(&k.current, &[]).try_to().ok()?;
        let behaviour: Gd<Object> = field(&slot, &k.behaviour)?;
        let def: Gd<Object> = field(&behaviour, &k.def)?;
        let b: Gd<Object> = field(&def, &k.tuning)?;
        let camera: f64 = field(&b, &k.recoil_camera)?;
        let state: AnyDictionary = field(&behaviour, &k.state)?;
        let seed = match field::<i64>(&b, &k.recoil_seed)? {
            0 => {
                let id: StringName = field(&def, &k.id)?;
                *self
                    .seeds
                    .entry(id)
                    .or_insert_with_key(|id| seed_of(&id.to_string()))
            }
            own => own,
        };
        Some([
            field(&rules, &k.reset)?,
            field(&b, &k.recoil_recovery)?,
            field(&rules, &k.recovery)?,
            field(&b, &k.recoil_build)?,
            field(&rules, &k.build)?,
            field(&b, &k.recoil_build_max)?,
            field(&b, &k.recoil_pitch)?,
            field(&rules, &k.vertical)?,
            field(&b, &k.recoil_yaw)?,
            field(&rules, &k.horizontal)?,
            if camera >= 0.0 {
                camera
            } else {
                field(&rules, &k.punch)?
            },
            field(&rules, &k.follow)?,
            seed as f64,
            number(&state, &k.recoil_tick, NEVER as f64).trunc(),
            number(&state, &k.recoil_n, 0.0).trunc(),
            number(&state, &k.recoil_ax, 0.0),
            number(&state, &k.recoil_ay, 0.0),
            self.share(mind, control),
        ])
    }

    fn share(&self, mind: &Gd<Object>, control: f64) -> f64 {
        if control >= 0.0 {
            return control.min(1.0);
        }
        self.preset_of(mind)
            .and_then(|name| self.shares.get(&name))
            .or_else(|| self.shares.get(&self.preset))
            .and_then(|v| float(&v))
            .unwrap_or(1.0)
    }

    fn preset_of(&self, mind: &Gd<Object>) -> Option<Variant> {
        let k = &self.k;
        let brain: Gd<Object> = field(mind, &k.brain)?;
        let settings: Gd<Object> = field(&brain, &k.settings)?;
        let profile: Gd<Object> = field(&settings, &k.profile)?;
        Some(profile.get(&k.preset_name))
    }
}

/// `GSWeaponRecoilRules.seed_for` of a weapon without a seed of its own.
fn seed_of(id: &str) -> i64 {
    id.bytes()
        .fold(17, |h, c| (h * 31 + i64::from(c)) & 0x7fff_ffff)
}

fn float(v: &Variant) -> Option<f64> {
    v.try_to::<f64>()
        .ok()
        .or_else(|| v.try_to::<i64>().ok().map(|i| i as f64))
}

fn number(state: &AnyDictionary, key: &StringName, or: f64) -> f64 {
    state.get(key).and_then(|v| float(&v)).unwrap_or(or)
}
