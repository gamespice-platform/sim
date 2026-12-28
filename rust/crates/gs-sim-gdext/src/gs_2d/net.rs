//! `GS2DNetSync`: a state to and from the fields that replicate it.

use godot::prelude::*;
use gs_sim_hunger::ADMIN_ALL;

use crate::motor2d;
use crate::names::{names, read, write};

/// `GS2DNetSync.MASS_BITS`, `FLAG_BITS` and `ADMIN_BITS`.
const MASS_MAX: i64 = (1 << 20) - 1;
const FLAGS: i64 = (1 << 16) - 1;
const ADMIN: i64 = (1 << 8) - 1;

names!(Keys {
    position,
    velocity,
    mass,
    flags,
    admin,
    radius,
    net_position,
    net_velocity,
    net_mass,
    net_flags,
    net_admin,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

pub(crate) fn pull(state: &Gd<Object>, mut target: Gd<Object>) {
    KEYS.with(|keys| {
        let mass = read::<f64>(state, &keys.mass).round() as i64;
        target.set(&keys.net_position, &state.get(&keys.position));
        target.set(&keys.net_velocity, &state.get(&keys.velocity));
        write(&mut target, &keys.net_mass, mass.clamp(0, MASS_MAX));
        write(
            &mut target,
            &keys.net_flags,
            read::<i64>(state, &keys.flags) & FLAGS,
        );
        write(
            &mut target,
            &keys.net_admin,
            read::<i64>(state, &keys.admin) & ADMIN,
        );
    });
}

pub(crate) fn push(source: &Gd<Object>, mut state: Gd<Object>, rules: Option<&Gd<Object>>) {
    KEYS.with(|keys| {
        let number = |name| source.get(name).try_to_relaxed::<f64>().unwrap_or_default();
        let mass = number(&keys.net_mass);
        state.set(&keys.position, &source.get(&keys.net_position));
        state.set(&keys.velocity, &source.get(&keys.net_velocity));
        write(&mut state, &keys.mass, mass);
        write(&mut state, &keys.flags, number(&keys.net_flags) as i64);
        // A behaviour from before the administrator's bits has none.
        if let Ok(admin) = source.get(&keys.net_admin).try_to::<i64>() {
            write(&mut state, &keys.admin, admin & ADMIN_ALL);
        }
        if let Some(radius) = rules.and_then(|rules| motor2d::radius_for(rules, mass)) {
            write(&mut state, &keys.radius, radius);
        }
    });
}
