//! Bodies outside the player table as targets for its shots, and whose vitals the script still owes.

use crate::any_dict;
use crate::world::{GSSimWorld, immunity};
use crate::world_read as read;
use godot::prelude::*;
use gs_sim_weapon::bullet::Xform;
use gs_sim_world::{Claim, Guest, Target};

/// Values per row of `pose_guests`.
const GUEST: usize = 19;

#[godot_api(secondary)]
impl GSSimWorld {
    /// Entity [param id], which is no player of the table (a monster, a dummy), can be hit from now on, once
    /// [method pose_guests] said where it stands. [param rig], [param guard] and [param immune] are as for
    /// [method set_target], [param team] 0 = none. False for a player.
    #[func]
    fn set_guest(
        &mut self,
        id: i64,
        rig: i64,
        team: i64,
        guard: AnyDictionary,
        immune: PackedInt64Array,
    ) -> bool {
        crate::calls::hit("GSSimWorld.set_guest");
        let Some(guard) = read::vitals(&any_dict::read(guard)) else {
            return false;
        };
        let rig = usize::try_from(rig).ok();
        let Some(rig) = rig.filter(|r| *r < self.world.combat.rigs.len()) else {
            return false;
        };
        if id == 0 || self.slot_of(id).is_some() {
            return false;
        }
        self.world.combat.put_guest(Guest {
            entity: id,
            team,
            enabled: false,
            global: Xform::IDENTITY,
            target: Target {
                rig,
                claim: Claim::default(),
                died: None,
                immunity: immunity(immune.as_slice()),
                guard,
                told: false,
            },
        });
        true
    }

    /// Guest [param id] is gone.
    #[func]
    pub(crate) fn remove_guest(&mut self, id: i64) -> bool {
        crate::calls::hit("GSSimWorld.remove_guest");
        let gone = self.world.combat.remove_guest(id);
        if gone {
            self.world.combat.game.forget(id);
        }
        gone
    }

    /// Where the guests are, before the shots of a tick. A row each: `[id, team, enabled, alive, health, armour,
    /// last_damage_tick, basis (its rows), origin]`, the transform being the hitbox set's in the world. Returns how
    /// many of them are guests; nothing is taken from rows that do not come out even.
    #[func]
    pub(crate) fn pose_guests(&mut self, rows: PackedFloat64Array) -> i64 {
        crate::calls::hit("GSSimWorld.pose_guests");
        let (rows, spare) = rows.as_slice().as_chunks::<GUEST>();
        if !spare.is_empty() {
            return 0;
        }
        let mut known = 0;
        for r in rows {
            let Some(guest) = self.world.combat.guest_mut(r[0] as i64) else {
                continue;
            };
            known += 1;
            guest.team = r[1] as i64;
            guest.enabled = r[2] != 0.0;
            guest.global = crate::shots::xform_at(&r[7..]);
            let guard = &mut guest.target.guard;
            guard.alive = r[3] != 0.0;
            guard.health = r[4];
            guard.armour = r[5];
            guard.last_damage_tick = r[6] as i64;
        }
        known
    }

    /// Who needs [method set_vitals] before the next shot: a player of the roster who is no target yet or whose target
    /// was made again since, and a guest as much. Everybody else's row still holds, whatever was rebuilt around it.
    #[func]
    pub(crate) fn stale_targets(&self) -> PackedInt64Array {
        crate::calls::hit("GSSimWorld.stale_targets");
        let Some(state) = self.state.as_ref() else {
            return PackedInt64Array::new();
        };
        PackedInt64Array::from(self.world.combat.stale(&state.bind().states))
    }
}
