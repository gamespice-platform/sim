//! The rest of `GSSimFpsNetPack`: gs-player-controller's `GSFpsNetSync` on the state object itself. Each call
//! reads the state's columns and side fields once, packs or restores all of what a snapshot carries, and
//! writes back once; `pull_state` and `push_state` also read and write the carrier's `net_*` properties.

use crate::names::{names, read, write};
use crate::net_pack::GSSimFpsNetPack;
use godot::prelude::*;
use gs_sim_motor::net_pack as wire;
use gs_sim_motor::stamina::Stamina;
use std::rc::Rc;

/// The crouch fraction's and the held crouch key's columns.
const CROUCH: usize = 30;
const CROUCH_HELD: usize = 31;
/// Modifiers a snapshot has room for (`GSFpsNetSync.MODIFIER_BITS`).
const MODIFIER_BITS: i32 = 48;

names!(Keys {
    cols = "_f",
    pitch,
    stamina,
    stamina_exhausted,
    stamina_delay_left,
    modifiers,
    batch_dirty,
    net_position,
    net_velocity,
    net_yaw,
    net_pitch,
    net_crouch,
    net_flags,
    net_modifiers,
    net_timers,
    net_timers2,
    net_stamina,
});

thread_local! {
    static KEYS: Rc<Keys> = Rc::new(Keys::default());
}

fn keys() -> Rc<Keys> {
    KEYS.with(Rc::clone)
}

/// The state's columns, or `None` for an object that has none.
fn cols_of(state: &Gd<Object>, k: &Keys) -> Option<PackedFloat64Array> {
    let cols: PackedFloat64Array = read(state, &k.cols);
    (cols.len() > CROUCH_HELD).then_some(cols)
}

/// Writes the columns back and tells the batch that holds a copy of them.
fn keep(state: &mut Gd<Object>, k: &Keys, cols: PackedFloat64Array) {
    write(state, &k.cols, cols);
    if !read::<bool>(state, &k.batch_dirty) {
        #[cfg(feature = "motor")]
        crate::map_warp::stale(state);
        #[cfg(not(feature = "motor"))]
        state.call("mark_dirty", &[]);
    }
}

/// One edit of the columns.
fn edit(state: &mut Gd<Object>, k: &Keys, change: impl FnOnce(&mut [f64])) {
    if let Some(mut cols) = cols_of(state, k) {
        change(cols.as_mut_slice());
        keep(state, k, cols);
    }
}

pub(crate) fn snap_stamina(state: &mut Gd<Object>) {
    let k = keys();
    let code = wire::pack_stamina_of(stamina_of(state, &k));
    put_stamina(state, &k, wire::unpack_stamina(code));
}

fn stamina_of(state: &Gd<Object>, k: &Keys) -> Stamina {
    Stamina {
        left: read(state, &k.stamina),
        exhausted: read(state, &k.stamina_exhausted),
        delay_left: read(state, &k.stamina_delay_left),
    }
}

fn put_stamina(state: &mut Gd<Object>, k: &Keys, s: Stamina) {
    write(state, &k.stamina, s.left);
    write(state, &k.stamina_exhausted, s.exhausted);
    write(state, &k.stamina_delay_left, s.delay_left);
}

/// The flags read only the columns, the held crouch key and the scale.
fn flags_of(cols: &[f64], timer_scale: f64) -> i64 {
    wire::pack_flags(
        cols,
        &wire::Extra {
            crouch_held: cols[CROUCH_HELD] != 0.0,
            timer_scale,
            stamina: 0.0,
            stamina_exhausted: false,
            stamina_delay_left: 0.0,
        },
    )
}

fn put_flags(cols: &mut [f64], flags: i64, timer_scale: f64) {
    let held = wire::unpack_flags(cols, flags, timer_scale);
    cols[CROUCH_HELD] = f64::from(u8::from(held));
}

fn mask_of(state: &Gd<Object>, k: &Keys) -> i64 {
    read::<Array<Vector2i>>(state, &k.modifiers)
        .iter_shared()
        .filter(|entry| (0..MODIFIER_BITS).contains(&entry.x))
        .fold(0, |mask, entry| mask | 1 << entry.x)
}

/// Clears the active set and refills it in ascending order, each "until removed". The array is edited in
/// place: it is the state's own.
fn put_mask(state: &Gd<Object>, k: &Keys, mask: i64) {
    let mut active: Array<Vector2i> = read(state, &k.modifiers);
    if mask == 0 && active.is_empty() {
        return;
    }
    active.clear();
    for index in (0..MODIFIER_BITS).filter(|i| mask & (1 << i) != 0) {
        active.push(Vector2i::new(index, -1));
    }
}

fn put_vector(cols: &mut [f64], at: usize, v: Vector3) {
    cols[at] = f64::from(v.x);
    cols[at + 1] = f64::from(v.y);
    cols[at + 2] = f64::from(v.z);
}

/// The record's values outside the ones [`wire::unpack_exact`] writes.
fn put_exact(state: &mut Gd<Object>, k: &Keys, cols: &mut [f64], exact: &[f32]) -> bool {
    if !wire::unpack_exact(cols, exact) {
        return false;
    }
    cols[CROUCH] = f64::from(exact[6]);
    let stamina = Stamina {
        left: f64::from(exact[11]),
        exhausted: exact[12] > 0.5,
        delay_left: f64::from(exact[13]),
    };
    put_stamina(state, k, stamina);
    true
}

/// A carrier's value, `None` when it does not declare it (or holds null).
fn carried<T: FromGodot>(carrier: &Gd<Object>, name: &StringName) -> Option<T> {
    let value = carrier.get(name);
    if value.is_nil() {
        return None;
    }
    value.try_to_relaxed().ok()
}

#[godot_api(secondary)]
impl GSSimFpsNetPack {
    #[func]
    fn flags(&self, state: Gd<Object>, timer_scale: f64) -> i64 {
        crate::calls::hit("GSSimFpsNetPack.flags");
        cols_of(&state, &keys()).map_or(0, |cols| flags_of(cols.as_slice(), timer_scale))
    }

    #[func]
    fn set_flags(&self, mut state: Gd<Object>, flags: i64, timer_scale: f64) {
        crate::calls::hit("GSSimFpsNetPack.set_flags");
        edit(&mut state, &keys(), |cols| {
            put_flags(cols, flags, timer_scale)
        });
    }

    #[func]
    fn modifiers(&self, state: Gd<Object>) -> i64 {
        crate::calls::hit("GSSimFpsNetPack.modifiers");
        mask_of(&state, &keys())
    }

    #[func]
    fn set_modifiers(&self, state: Gd<Object>, mask: i64) {
        crate::calls::hit("GSSimFpsNetPack.set_modifiers");
        put_mask(&state, &keys(), mask);
    }

    #[func]
    fn timers(&self, state: Gd<Object>) -> i64 {
        crate::calls::hit("GSSimFpsNetPack.timers");
        cols_of(&state, &keys()).map_or(0, |cols| wire::pack_timers(cols.as_slice()))
    }

    #[func]
    fn set_timers(&self, mut state: Gd<Object>, code: i64) {
        crate::calls::hit("GSSimFpsNetPack.set_timers");
        edit(&mut state, &keys(), |cols| wire::unpack_timers(cols, code));
    }

    #[func]
    fn timers2(&self, state: Gd<Object>) -> i64 {
        crate::calls::hit("GSSimFpsNetPack.timers2");
        cols_of(&state, &keys()).map_or(0, |cols| wire::pack_timers2(cols.as_slice()))
    }

    #[func]
    fn set_timers2(&self, mut state: Gd<Object>, code: i64) {
        crate::calls::hit("GSSimFpsNetPack.set_timers2");
        edit(&mut state, &keys(), |cols| wire::unpack_timers2(cols, code));
    }

    /// Puts the stamina on the wire's grid, so a state rewound from it is the same to the bit.
    #[func]
    fn snap_stamina(&self, mut state: Gd<Object>) {
        crate::calls::hit("GSSimFpsNetPack.snap_stamina");
        snap_stamina(&mut state);
    }

    /// An exact movement record of the state, empty for an object without columns.
    #[func]
    fn exact(&self, state: Gd<Object>) -> PackedFloat32Array {
        crate::calls::hit("GSSimFpsNetPack.exact");
        let k = keys();
        let Some(cols) = cols_of(&state, &k) else {
            return PackedFloat32Array::new();
        };
        let cols = cols.as_slice();
        let record = wire::pack_exact(cols, cols[CROUCH], stamina_of(&state, &k));
        PackedFloat32Array::from(&record[..])
    }

    /// Writes an exact movement record over the state; false, writing nothing, for one of another length.
    #[func]
    fn set_exact(&self, mut state: Gd<Object>, exact: PackedFloat32Array) -> bool {
        crate::calls::hit("GSSimFpsNetPack.set_exact");
        let k = keys();
        let Some(mut cols) = cols_of(&state, &k) else {
            return false;
        };
        let written = put_exact(&mut state, &k, cols.as_mut_slice(), exact.as_slice());
        if written {
            keep(&mut state, &k, cols);
        }
        written
    }

    /// Position, velocity, yaw and flags into the columns, then `timers2` unless it is negative, then an
    /// exact record of a known length, each overriding the coarser values before it.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn push_columns(
        &self,
        mut state: Gd<Object>,
        position: Vector3,
        velocity: Vector3,
        yaw: f64,
        flags: i64,
        timers2: i64,
        timer_scale: f64,
        exact: PackedFloat32Array,
    ) {
        crate::calls::hit("GSSimFpsNetPack.push_columns");
        let k = keys();
        let Some(mut cols) = cols_of(&state, &k) else {
            return;
        };
        let c = cols.as_mut_slice();
        let held = wire::unpack(
            c,
            [position.x, position.y, position.z],
            [velocity.x, velocity.y, velocity.z],
            yaw,
            flags,
            (timers2 >= 0).then_some(timers2),
            timer_scale,
        );
        c[CROUCH_HELD] = f64::from(u8::from(held));
        put_exact(&mut state, &k, c, exact.as_slice());
        keep(&mut state, &k, cols);
    }

    /// Copies a state onto a carrier's `net_*` properties. The timers and the stamina only onto a carrier
    /// that declares them.
    #[func]
    fn pull_state(&self, state: Gd<Object>, mut target: Gd<Object>, timer_scale: f64) {
        crate::calls::hit("GSSimFpsNetPack.pull_state");
        let k = keys();
        let Some(cols) = cols_of(&state, &k) else {
            return;
        };
        let c = cols.as_slice();
        let vector = |at: usize| Vector3::new(c[at] as f32, c[at + 1] as f32, c[at + 2] as f32);
        write(&mut target, &k.net_position, vector(0));
        write(&mut target, &k.net_velocity, vector(3));
        write(&mut target, &k.net_yaw, c[12]);
        write(&mut target, &k.net_pitch, read::<f64>(&state, &k.pitch));
        write(&mut target, &k.net_crouch, c[CROUCH]);
        write(&mut target, &k.net_flags, flags_of(c, timer_scale));
        write(&mut target, &k.net_modifiers, mask_of(&state, &k));
        if !target.get(&k.net_timers).is_nil() {
            write(&mut target, &k.net_timers, wire::pack_timers(c));
        }
        if !target.get(&k.net_timers2).is_nil() {
            write(&mut target, &k.net_timers2, wire::pack_timers2(c));
        }
        if !target.get(&k.net_stamina).is_nil() {
            let code = wire::pack_stamina_of(stamina_of(&state, &k));
            write(&mut target, &k.net_stamina, code);
        }
    }

    /// Copies a carrier's received values back into a state: the rewind half of reconciliation. A value the
    /// carrier does not declare is left as it was.
    #[func]
    fn push_state(&self, source: Gd<Object>, mut state: Gd<Object>, timer_scale: f64) {
        crate::calls::hit("GSSimFpsNetPack.push_state");
        let k = keys();
        let Some(mut cols) = cols_of(&state, &k) else {
            return;
        };
        let c = cols.as_mut_slice();
        if let Some(position) = carried(&source, &k.net_position) {
            put_vector(c, 0, position);
        }
        if let Some(velocity) = carried(&source, &k.net_velocity) {
            put_vector(c, 3, velocity);
        }
        if let Some(yaw) = carried(&source, &k.net_yaw) {
            c[12] = yaw;
        }
        if let Some(crouch) = carried(&source, &k.net_crouch) {
            c[CROUCH] = crouch;
        }
        if let Some(flags) = carried(&source, &k.net_flags) {
            put_flags(c, flags, timer_scale);
        }
        if let Some(code) = carried(&source, &k.net_timers) {
            wire::unpack_timers(c, code);
        }
        if let Some(code) = carried(&source, &k.net_timers2) {
            wire::unpack_timers2(c, code);
        }
        keep(&mut state, &k, cols);
        if let Some(pitch) = carried::<f64>(&source, &k.net_pitch) {
            write(&mut state, &k.pitch, pitch);
        }
        if let Some(mask) = carried(&source, &k.net_modifiers) {
            put_mask(&state, &k, mask);
        }
        if let Some(code) = carried(&source, &k.net_stamina) {
            put_stamina(&mut state, &k, wire::unpack_stamina(code));
        }
    }
}
