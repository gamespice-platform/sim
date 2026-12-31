//! What a script reads out of [`GSSimWorld`] and puts into it whole: a player's arsenal clocks, carried weapons, pools
//! and health. It seeds the world from script objects, writes them back when the script path takes over, and serves
//! saves and migrations. Nothing here announces anything; the calls that do are the world's own.

use crate::world::GSSimWorld;
use crate::world_read as read;
use godot::prelude::*;

use crate::any_dict;
use gs_sim_arsenal::CLOCKS;
use gs_sim_damage::Vitals;
use gs_sim_world::Extras;

/// Values of [method GSSimWorld.vitals].
const VITALS: usize = 14;
/// Values of [method GSSimWorld.clocks].
const CLOCK_ROW: usize = CLOCKS + Extras::LEN;

fn vitals_row(v: &Vitals) -> [f64; VITALS] {
    let flag = |on: bool| f64::from(u8::from(on));
    [
        v.health,
        v.max_health,
        v.overheal_cap,
        v.armour,
        v.max_armour,
        flag(v.alive),
        flag(v.invulnerable),
        v.invulnerable_until as f64,
        flag(v.cannot_die),
        v.last_stand,
        v.spawn_protection_ticks as f64,
        v.regen_delay_ticks as f64,
        v.last_damage_tick as f64,
        v.damage_taken,
    ]
}

fn vitals_from(row: &[f64]) -> Option<Vitals> {
    if row.len() != VITALS || row.iter().any(|v| v.is_nan()) {
        return None;
    }
    Some(Vitals {
        health: row[0],
        max_health: row[1],
        overheal_cap: row[2],
        armour: row[3],
        max_armour: row[4],
        alive: row[5] != 0.0,
        invulnerable: row[6] != 0.0,
        invulnerable_until: row[7] as i64,
        cannot_die: row[8] != 0.0,
        last_stand: row[9],
        spawn_protection_ticks: row[10] as i64,
        regen_delay_ticks: row[11] as i64,
        last_damage_tick: row[12] as i64,
        damage_taken: row[13],
    })
}

#[godot_api(secondary)]
impl GSSimWorld {
    /// Adds weapons (rows as [method set_weapons] takes them) behind the known ones, while players carry some: a weapon
    /// fitted during a match is one. Returns the number of the first, -1 (and nothing added) when one was not
    /// understood.
    #[func]
    pub(crate) fn append_weapons(&mut self, weapons: AnyArray) -> i64 {
        crate::calls::hit("GSSimWorld.append_weapons");
        let first = self.world.defs.len();
        let read: Option<Vec<_>> = weapons
            .iter_shared()
            .enumerate()
            .map(|(i, w)| read::weapon(&any_dict::element(&w), first + i))
            .collect();
        let Some(read) = read else {
            return -1;
        };
        for (name, def, handling) in read {
            self.world.combat.resolver.weapons.push(name);
            self.world.defs.push(def);
            self.world.handling.push(handling);
        }
        first as i64
    }

    /// Replaces the numbers of weapon [param weapon] in place, for everyone who carries it: a tuning edit.
    #[func]
    pub(crate) fn replace_weapon(&mut self, weapon: i64, row: AnyDictionary) -> bool {
        crate::calls::hit("GSSimWorld.replace_weapon");
        let row = any_dict::read(row);
        let Some(at) = usize::try_from(weapon)
            .ok()
            .filter(|w| *w < self.world.defs.len())
        else {
            return false;
        };
        let Some((name, def, handling)) = read::weapon(&row, at) else {
            return false;
        };
        self.world.combat.resolver.weapons[at] = name;
        self.world.defs[at] = def;
        self.world.handling[at] = handling;
        true
    }

    /// The players whose clocks, magazine or pools the last [method turns] moved: the ones a script copy is stale for.
    /// The count of ticks a trigger was held, the spread and the sights move without being listed.
    #[func]
    fn changed(&self) -> PackedInt64Array {
        crate::calls::hit("GSSimWorld.changed");
        let ids = self.world.changed.iter().map(|s| self.id_of(*s));
        PackedInt64Array::from(ids.collect::<Vec<i64>>())
    }

    /// Ids of the players who let go of a beam in the last [method turns].
    #[func]
    pub(crate) fn stopped(&self) -> PackedInt64Array {
        crate::calls::hit("GSSimWorld.stopped");
        let ids = self.world.stopped.iter().map(|s| self.id_of(*s));
        PackedInt64Array::from(ids.collect::<Vec<i64>>())
    }

    /// The sights that moved in the last [method turns], rows of four: `[player, ticks aimed, how far up from 0 to 1,
    /// share of the walking speed they leave]`. Sights at rest are not listed.
    #[func]
    pub(crate) fn sights(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimWorld.sights");
        let mut rows = Vec::with_capacity(self.world.sighted.len() * 4);
        for &slot in &self.world.sighted {
            if let Some(p) = self.world.player(slot) {
                rows.extend_from_slice(&[
                    self.id_of(slot) as f64,
                    p.aim_ticks as f64,
                    p.ads_progress,
                    p.ads_move,
                ]);
            }
        }
        PackedFloat64Array::from(rows)
    }

    /// Who healed on their own in the last [method turns], rows of two: `[player, health now]`. The bound state already
    /// has it; a script health node has to be told.
    #[func]
    pub(crate) fn healed(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimWorld.healed");
        let mut rows = Vec::with_capacity(self.world.healed.len() * 2);
        for &(slot, health) in &self.world.healed {
            rows.extend_from_slice(&[self.id_of(slot) as f64, health]);
        }
        PackedFloat64Array::from(rows)
    }

    /// The clocks of player [param id]: `[slot in hand, slot before it, next use, use index, slot switched to, switch
    /// ends, holstering, reloading, reload ends, burst left, charge began, charge announced, ticks held, buffer ends]`,
    /// then the turn's own `[buttons held last tick, ticks aimed, melee ready, uses so far, kind of the last, sights,
    /// sights' speed factor, tick the switch was seen, slot it left]`. Empty for nobody.
    #[func]
    fn clocks(&self, id: i64) -> PackedFloat64Array {
        crate::calls::hit("GSSimWorld.clocks");
        let Some(p) = self.slot_of(id).and_then(|s| self.world.player(s)) else {
            return PackedFloat64Array::new();
        };
        let mut row = p.arsenal.clocks().to_vec();
        row.extend(p.extras().0);
        PackedFloat64Array::from(row)
    }

    /// Takes a row of [method clocks]. Whether it was one; a bad row changes nothing.
    #[func]
    pub(crate) fn set_clocks(&mut self, id: i64, row: PackedFloat64Array) -> bool {
        crate::calls::hit("GSSimWorld.set_clocks");
        let row = row.as_slice();
        if row.len() != CLOCK_ROW {
            return false;
        }
        let Some(extras) = Extras::from_row(&row[CLOCKS..]) else {
            return false;
        };
        let Some(p) = self.slot_of(id).and_then(|s| self.world.player_mut(s)) else {
            return false;
        };
        if !p.arsenal.set_clocks(&row[..CLOCKS]) {
            return false;
        }
        p.set_extras(&extras);
        true
    }

    /// Every weapon player [param id] carries, 14 values each: `[slot, 1 on the shelf behind it, weapon, magazine, fire
    /// mode, spread since, bloom, motion, factor, now, recoil n, tick, ax, ay]`; `NAN` is a key the script's state does
    /// not have.
    #[func]
    fn held(&self, id: i64) -> PackedFloat64Array {
        crate::calls::hit("GSSimWorld.held");
        let player = self.slot_of(id).and_then(|s| self.world.player(s));
        let rows = player.map(|p| p.arsenal.held()).unwrap_or_default();
        PackedFloat64Array::from(rows.into_iter().flatten().collect::<Vec<f64>>())
    }

    /// Player [param id] carries exactly these rows of [method held] from now on. Whether they were all weapons this
    /// world knows, one per slot; otherwise nothing changes.
    #[func]
    pub(crate) fn set_held(&mut self, id: i64, rows: PackedFloat64Array) -> bool {
        crate::calls::hit("GSSimWorld.set_held");
        let known = self.world.defs.len();
        let player = self.slot_of(id).and_then(|s| self.world.player_mut(s));
        player.is_some_and(|p| p.arsenal.set_held(rows.as_slice(), known))
    }

    /// Player [param id]'s ammo, `[count, cap]` per pool number; pools it never touched may be missing at the end.
    #[func]
    fn pools(&self, id: i64) -> PackedInt64Array {
        crate::calls::hit("GSSimWorld.pools");
        let player = self.slot_of(id).and_then(|s| self.world.player(s));
        let rows = player.map(|p| p.arsenal.pools.rows()).unwrap_or_default();
        PackedInt64Array::from(rows.iter().flat_map(|r| [r.0, r.1]).collect::<Vec<i64>>())
    }

    /// Replaces every pool of player [param id] with `[count, cap]` rows. Announces nothing.
    #[func]
    pub(crate) fn set_pools(&mut self, id: i64, rows: PackedInt64Array) -> bool {
        crate::calls::hit("GSSimWorld.set_pools");
        let rows = rows.as_slice();
        if !rows.len().is_multiple_of(2) {
            return false;
        }
        let Some(p) = self.slot_of(id).and_then(|s| self.world.player_mut(s)) else {
            return false;
        };
        let pairs = rows
            .as_chunks::<2>()
            .0
            .iter()
            .map(|r| (r[0], r[1]))
            .collect();
        p.arsenal.pools.set_rows(pairs);
        true
    }

    /// The weapon id player [param id]'s client says it fired, for the next [method turns] only; -1 = it says nothing.
    /// It ends a switch to that weapon that has all but run its time.
    #[func]
    pub(crate) fn set_fired_with(&mut self, id: i64, weapon: i64) -> bool {
        crate::calls::hit("GSSimWorld.set_fired_with");
        let Some(p) = self.slot_of(id).and_then(|s| self.world.player_mut(s)) else {
            return false;
        };
        p.fired_with = i32::try_from(weapon).ok().filter(|w| *w >= 0);
        true
    }

    /// Players who sent no command: they take no part in the next [method turns] (no repeat of their last order, no late
    /// shot, nothing owed) and only that one. Returns how many are known here.
    #[func]
    pub(crate) fn sit_out(&mut self, ids: PackedInt64Array) -> i64 {
        crate::calls::hit("GSSimWorld.sit_out");
        let mut known = 0;
        for &id in ids.as_slice() {
            if let Some(p) = self.slot_of(id).and_then(|s| self.world.player_mut(s)) {
                p.sits_out = true;
                p.late_aim = None;
                p.late_behind = 0;
                p.fired_with = None;
                known += 1;
            }
        }
        known
    }

    /// The health of player [param id] in the order of `world_read::vitals`: `[health, max_health, overheal_cap,
    /// armour, max_armour, alive, invulnerable, invulnerable_until, cannot_die, last_stand, spawn_protection_ticks,
    /// regen_delay_ticks, last_damage_tick, damage_taken]`. Empty for one that is no target.
    #[func]
    fn vitals(&self, id: i64) -> PackedFloat64Array {
        crate::calls::hit("GSSimWorld.vitals");
        let combat = &self.world.combat;
        let target = match self.slot_of(id) {
            Some(slot) => combat.targets.get(slot).and_then(Option::as_ref),
            None => combat.guest(id).map(|g| &g.target),
        };
        target.map_or_else(PackedFloat64Array::new, |t| {
            PackedFloat64Array::from(vitals_row(&t.guard))
        })
    }

    /// Takes a row of [method vitals] for a player [method set_target] made a target, or a guest ([method set_guest]).
    /// Unlike those, this keeps the claim, the immunity and the rig. The row holds until the target is made again
    /// ([method stale_targets]).
    #[func]
    pub(crate) fn set_vitals(&mut self, id: i64, row: PackedFloat64Array) -> bool {
        crate::calls::hit("GSSimWorld.set_vitals");
        let Some(guard) = vitals_from(row.as_slice()) else {
            return false;
        };
        let target = match self.slot_of(id) {
            Some(slot) => self.target_mut(slot).as_mut(),
            None => self.world.combat.guest_mut(id).map(|g| &mut g.target),
        };
        let Some(target) = target else {
            return false;
        };
        target.guard = guard;
        target.told = true;
        true
    }
}
