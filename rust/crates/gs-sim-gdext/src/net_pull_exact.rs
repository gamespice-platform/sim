//! `GSSimNetPullRoster`'s owned nets: the unquantised copy a player's own client rewinds from, and his carry mask.
//! `fc_player_net.gd`'s `_pull_exact` with gs-player-controller's `GSFpsNetSync.push_exact` is the specification.

use crate::player_state::GSSimPlayerState;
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
}

/// Floats of the copy (`GSFpsNetSync.EXACT_FLOATS`), the only layout written here.
pub(crate) const FLOATS: usize = 14;
/// Stamina, exhausted and the delay left of a player at full stamina.
const FULL_STAMINA: [f32; 3] = [1.0, 0.0, 0.0];
/// The state column of each of the copy's first values; the last three are the stamina's.
const COLUMNS: [usize; FLOATS - 3] = [0, 1, 2, 3, 4, 5, 30, 15, 14, 16, 21];

/// The copy of a player at full stamina whose columns are `f`, and `f` as that copy leaves it.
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

/// Fills `net`'s copy and mask from the player at full stamina in state row `slot`, and has the state and its motor row
/// go on from the copy. False, writing nothing, where the row is not that state's: the script's to do.
///
/// The script's write marks the state changed, so every person's next tick left the resident row; both sides are
/// written here and the row stays current.
pub(crate) fn own_copy(
    k: &ExactNames,
    net: &mut Gd<Object>,
    slot: i32,
    table: &Gd<GSSimPlayerState>,
) -> bool {
    copy(k, net, slot, table).is_some()
}

/// The carry's second word, which its `mask` call left in `hi`; a game with one word has neither property.
pub(crate) fn carry_hi(net: &mut Gd<Object>, carry: &Gd<Object>, to: &StringName, hi: &StringName) {
    let word = carry.get(hi);
    if !word.is_nil() {
        net.set(to, &word);
    }
}

fn copy(
    k: &ExactNames,
    net: &mut Gd<Object>,
    slot: i32,
    table: &Gd<GSSimPlayerState>,
) -> Option<()> {
    let player: Gd<Object> = field(net, &k.player)?;
    let controller: Gd<Object> = field(&player, &k.controller)?;
    let mut state: Gd<Object> = field(&controller, &k.state)?;
    let mut motor: Gd<Object> = field(&controller, &k.motor)?;
    let mut carry: Gd<Object> = field(net, &k._carry)?;
    let mut rows = table.bind().motor.clone()?;
    let at = rows.bind().keyed_slot(usize::try_from(slot).ok()?);
    if field::<i64>(&motor, &k.batch_slot)? != at
        || !is(&motor.get(&k.batch_slot_owner), rows.instance_id())
        || !is(&motor.get(&k.batch_slot_state), state.instance_id())
        || !rows.bind().is_current(at)
    {
        return None;
    }
    let held: PackedFloat64Array = field(&state, &k._f)?;
    let (exact, after) = rounded(held.as_slice(), FULL_STAMINA)?;
    let mask: i64 = carry
        .call(&k.mask, &[player.get(&k.arsenal)])
        .try_to()
        .ok()?;
    if after != held.as_slice() {
        if !rows.bind_mut().rewrite(at, &after) {
            return None;
        }
        put(&mut state, &k._f, PackedFloat64Array::from(&after[..]));
        put(&mut motor, &k.batch_slot_position, vec3(&after, 0));
        put(&mut motor, &k.batch_slot_velocity, vec3(&after, 3));
    }
    put(net, &k.net_exact, PackedFloat32Array::from(&exact));
    put(net, &k.net_carry, mask);
    carry_hi(net, &carry, &k.net_carry_hi, &k.hi);
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
