//! `GSSimPlayerState`'s use and switch clocks (`gs_sim_weapon::spend`): what a use leaves in the weapon and when the next
//! may come, and the clocks after a switch. The arsenal keeps the mirror, the behaviour's callbacks and the signals.

use crate::player_state::GSSimPlayerState;
use godot::prelude::*;
use gs_sim_weapon::spend::{Use, switched};

#[godot_api(secondary)]
impl GSSimPlayerState {
    /// A use on [param row]'s first number, a tick; then where its rounds come from (0 free, 1 the magazine, 2 an endless
    /// reserve, 3 the reserve), the magazine, the reserve, its cost, the next use's and the ticks to that. Answers the
    /// magazine, the reserve, the tick of the next use and whether it can be paid (0 or 1); empty for any other row.
    #[func]
    fn spend_use(&self, row: PackedInt64Array) -> PackedInt64Array {
        crate::calls::hit("GSSimPlayerState.spend_use");
        Use::read(row.as_slice())
            .map(|u| u.spend())
            .map(|l| {
                PackedInt64Array::from([l.magazine, l.reserve, l.next_use, i64::from(l.can_pay)])
            })
            .unwrap_or_default()
    }

    /// The clock of a switch ends on [param tick]: the tick it is next due (-1: over) and the tick of the next use.
    /// [param deploy]: the ticks the weapon now in hand takes to come up, -1 when it just has; [param held]: whether there
    /// is one; [param next_use]: the tick of the next use so far.
    #[func]
    fn finish_switch(&self, tick: i64, deploy: i64, held: bool, next_use: i64) -> Vector2i {
        crate::calls::hit("GSSimPlayerState.finish_switch");
        let deploy = (deploy >= 0).then_some(deploy);
        let (due, next) = switched(tick, deploy, held, next_use);
        Vector2i::new(due as i32, next as i32)
    }
}
