//! `GSSimNetPullRoster`'s owned nets: the unquantised copy a player's own client rewinds from, and his carry mask.
//! `fc_player_net.gd`'s `_pull_exact` with gs-player-controller's `GSFpsNetSync.push_exact` is the specification.

use crate::batch::GSSimMotorBatch;
use crate::carry_words::words_of;
use crate::roster_tick::{field, is, put, vec3};
use godot::prelude::*;

macro_rules! names {
    ($($n:ident),* $(,)?) => {
        /// The script names read and written here, made once.
        pub(crate) struct ExactNames { $($n: StringName),* }
        impl ExactNames {
            pub(crate) fn new() -> Self { Self { $($n: StringName::from(stringify!($n))),* } }
        }
    };
}

names! {
    player, controller, state, motor, arsenal, net_exact, net_carry, net_carry_hi, _carry, mask, hi, _f,
    batch_slot, batch_slot_owner, batch_slot_state, batch_slot_position, batch_slot_velocity,
    stamina, stamina_exhausted, stamina_delay_left, batch_dirty, batch_sink, mark_dirty,
    _revision_box,
}

/// Floats of the copy (`GSFpsNetSync.EXACT_FLOATS`), the only layout written here.
pub(crate) const FLOATS: usize = 14;
/// The state column of each of the copy's first values; the last three are the stamina's.
const COLUMNS: [usize; FLOATS - 3] = [0, 1, 2, 3, 4, 5, 30, 15, 14, 16, 21];

/// The copy of a player whose columns are `f` and whose `stamina` is `[left, exhausted, delay]`, and `f` as that copy leaves it.
pub(crate) fn rounded(f: &[f64], stamina: [f32; 3]) -> Option<([f32; FLOATS], Vec<f64>)> {
    let mut exact = [0.0; FLOATS];
    let mut after = f.to_vec();
    for (value, at) in exact.iter_mut().zip(COLUMNS) {
        *value = *f.get(at)? as f32;
        after[at] = f64::from(*value);
    }
    exact[FLOATS - 3..].copy_from_slice(&stamina);
    Some((exact, after))
}

/// The arsenal and revision a player's carry words were last built from, and the words.
pub(crate) type Carried = Option<((InstanceId, i64), [i64; 2])>;

/// Writes `net`'s carry words, over the wire table `ids`; the script's `_carry` is asked where a game gave no table.
pub(crate) fn write_carry(
    k: &ExactNames,
    net: &mut Gd<Object>,
    player: &Gd<Object>,
    ids: Option<&Array<StringName>>,
    kept: &mut Carried,
) -> Option<()> {
    let arsenal = player.get(&k.arsenal);
    let Some(ids) = ids else {
        let mut carry: Gd<Object> = field(net, &k._carry)?;
        let mask: i64 = carry.call(&k.mask, &[arsenal]).try_to().ok()?;
        put(net, &k.net_carry, mask);
        // A game with one word has neither property.
        let word = carry.get(&k.hi);
        if !word.is_nil() {
            net.set(&k.net_carry_hi, &word);
        }
        return Some(());
    };
    let words = match arsenal.try_to::<Gd<Object>>() {
        Err(_) => [0; 2],
        Ok(a) => {
            // A gs-weapon arsenal without a revision is walked every time.
            let revision = field::<VarArray>(&a, &k._revision_box)
                .and_then(|b| b.get(0)?.try_to::<i64>().ok())
                .map(|r| (a.instance_id(), r));
            match *kept {
                Some((from, words)) if Some(from) == revision => words,
                _ => {
                    let words = words_of(&a, ids);
                    *kept = revision.map(|r| (r, words));
                    words
                }
            }
        }
    };
    put(net, &k.net_carry, words[0]);
    put(net, &k.net_carry_hi, words[1]);
    Some(())
}

/// Fills `net`'s copy and mask from its player, and has the state and its motor row go on from the copy. False where a
/// part it reads is not there: the script's to do.
pub(crate) fn own_copy(
    k: &ExactNames,
    net: &mut Gd<Object>,
    ids: Option<&Array<StringName>>,
    kept: &mut Carried,
) -> bool {
    copy(k, net, ids, kept).is_some()
}

fn copy(
    k: &ExactNames,
    net: &mut Gd<Object>,
    ids: Option<&Array<StringName>>,
    kept: &mut Carried,
) -> Option<()> {
    let player: Gd<Object> = field(net, &k.player)?;
    let controller: Gd<Object> = field(&player, &k.controller)?;
    let mut state: Gd<Object> = field(&controller, &k.state)?;
    let motor: Gd<Object> = field(&controller, &k.motor)?;
    let left: f64 = field(&state, &k.stamina)?;
    let delay: f64 = field(&state, &k.stamina_delay_left)?;
    let exhausted: bool = field(&state, &k.stamina_exhausted)?;
    let stamina = [left as f32, f32::from(u8::from(exhausted)), delay as f32];
    let held: PackedFloat64Array = field(&state, &k._f)?;
    let (exact, after) = rounded(held.as_slice(), stamina)?;
    write_carry(k, net, &player, ids, kept)?;
    go_on(k, &mut state, motor, held.as_slice(), &after);
    for (name, was, to) in [
        (&k.stamina, left, stamina[0]),
        (&k.stamina_delay_left, delay, stamina[2]),
    ] {
        if was != f64::from(to) {
            put(&mut state, name, f64::from(to));
        }
    }
    put(net, &k.net_exact, PackedFloat32Array::from(&exact));
    Some(())
}

/// Leaves the state's columns as the copy has them (`GSFpsNetSync.push_exact`). Where the motor's resident row is this
/// state's and current it is written too and stays current; otherwise the state is marked changed, as its setters do.
pub(crate) fn go_on(
    k: &ExactNames,
    state: &mut Gd<Object>,
    mut motor: Gd<Object>,
    before: &[f64],
    after: &[f64],
) {
    if before == after {
        return;
    }
    put(state, &k._f, PackedFloat64Array::from(after));
    if field(state, &k.batch_dirty).unwrap_or(true) {
        return;
    }
    if rewritten(k, state, &motor, after) {
        put(&mut motor, &k.batch_slot_position, vec3(after, 0));
        put(&mut motor, &k.batch_slot_velocity, vec3(after, 3));
    } else {
        state.call(&k.mark_dirty, &[]);
    }
}

fn rewritten(k: &ExactNames, state: &Gd<Object>, motor: &Gd<Object>, after: &[f64]) -> bool {
    let Some(mut rows) = field::<Gd<GSSimMotorBatch>>(motor, &k.batch_slot_owner) else {
        return false;
    };
    let at: i64 = field(motor, &k.batch_slot).unwrap_or(-1);
    if !state.get(&k.batch_sink).is_nil() {
        return false;
    }
    let ours = is(&motor.get(&k.batch_slot_state), state.instance_id());
    let current = rows.bind().is_current(at);
    ours && current && rows.bind_mut().rewrite(at, after)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL_STAMINA: [f32; 3] = [1.0, 0.0, 0.0];

    #[test]
    fn the_copy_is_the_scripts_order_and_leaves_its_float32s() {
        let f: Vec<f64> = (0..32).map(|i| f64::from(i) + 0.1).collect();
        let (exact, after) = rounded(&f, FULL_STAMINA).unwrap();
        let from = [0, 1, 2, 3, 4, 5, 30, 15, 14, 16, 21];
        for (i, at) in from.into_iter().enumerate() {
            assert_eq!(exact[i], f[at] as f32);
            assert_eq!(after[at], f64::from(f[at] as f32));
        }
        assert_eq!(exact[11..], [1.0, 0.0, 0.0]);
        for at in (0..32).filter(|at| !from.contains(at)) {
            assert_eq!(after[at], f[at]);
        }
        assert_eq!(rounded(&after, FULL_STAMINA).unwrap().1, after);
        assert!(rounded(&f[..30], FULL_STAMINA).is_none());
    }
}
