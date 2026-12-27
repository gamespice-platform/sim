//! `GSSimKillViewBatch.take`: the kill view's samples of every settled player due, in one call over the players' own
//! objects. Fatal Contact's `fc_killview_server.gd` `record` and `fc_killview_native.gd` `add`, `Row.is_for`, `Row.sync`
//! and `_cone` are the specification: a player any of them would treat otherwise is left, by id, for that script.

use crate::killview_batch::{GSSimKillViewBatch, told_view};
use crate::roster_tick::{field, is};
use godot::prelude::*;

/// The cone of a weapon whose state is lent to gs-sim.
const LENT: f64 = -1.0;

macro_rules! names {
    ($($n:ident),* $(,)?) => {
        /// The script names read here, made once.
        pub(crate) struct Names { $($n: StringName),* }
        impl Names {
            pub(crate) fn new() -> Self { Self { $($n: StringName::from(stringify!($n))),* } }
        }
    };
}
pub(crate) use names;

names! {
    // A player.
    health, controller, state_row, weapons, arsenal, mirrored, camera, aim_held, _view_owed, _posture_tick,
    spread_degrees,
    // Its health, controller and row.
    alive, state, motor, tunables, batch_dirty, yaw, pitch, slot, _table,
    // Its rig, arsenal, marks and sizes.
    fire_seq, fire_kind, _revision_box, _current, spread_rules, enabled, idle_lent, cooling_lent, rev, stand_height,
    crouch_height, radius,
}

thread_local! {
    static NAMES: Names = Names::new();
}

/// The objects a handle was tracked for ([method GSSimKillViewBatch.watch]).
pub(crate) struct Watched {
    player: Gd<Object>,
    weapons: Gd<Object>,
    arsenal: Gd<Object>,
    tunables: Gd<Object>,
    player_marks: Gd<Object>,
    rig_marks: Gd<Object>,
    /// What the row was last written from, and whether a weapon is held; `None` until settled.
    settled: Option<(Values, bool)>,
}

/// What `Row.sync` compares.
#[derive(PartialEq)]
struct Values {
    revision: i64,
    held: i64,
    aim: bool,
    fire_seq: i64,
    fire_kind: i64,
    revs: [i64; 2],
    sizes: [f64; 3],
}

/// One sample to store.
struct Sample {
    id: i64,
    handle: i64,
    cone: f64,
    /// `None`: the view told for the tick.
    view: Option<[f64; 2]>,
}

#[godot_api(secondary)]
impl GSSimKillViewBatch {
    /// Lets [method take] record [param handle] from these objects while they stay the player's own, once
    /// [method settle] was called.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn watch(
        &mut self,
        handle: i64,
        player: Gd<Object>,
        weapons: Gd<Object>,
        arsenal: Gd<Object>,
        tunables: Gd<Object>,
        player_marks: Gd<Object>,
        rig_marks: Gd<Object>,
    ) {
        crate::calls::hit("GSSimKillViewBatch.watch");
        if let Some(eye) = self.eye_mut(handle) {
            eye.watched = Some(Watched {
                player,
                weapons,
                arsenal,
                tunables,
                player_marks,
                rig_marks,
                settled: None,
            });
        }
    }

    /// [param handle]'s row was just written from its objects as they are; [param armed] says a weapon is held.
    #[func]
    fn settle(&mut self, handle: i64, armed: bool) {
        crate::calls::hit("GSSimKillViewBatch.settle");
        if let Some(w) = self.eye_mut(handle).and_then(|e| e.watched.as_mut()) {
            w.settled = NAMES.with(|k| w.values(k)).map(|values| (values, armed));
        }
    }

    /// Stores a sample at [param time] of every living player whose turn it is ([method due]) and whose newest sample
    /// is [param gap] seconds old, and notes it in [param newest]. [param tracks] and [param newest] are the ring's own,
    /// by player id. [param told_tick] is the tick whose views were told, or -1; [param loans] allows a lent cone.
    /// Returns the ids left for the script; [method took] counts the others.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn take(
        &mut self,
        turns: i64,
        turn: i64,
        time: f64,
        gap: f64,
        cursor: Vector2,
        told_tick: i64,
        loans: bool,
        tracks: VarDictionary,
        mut newest: VarDictionary,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimKillViewBatch.take");
        self.took = Vector2i::ZERO;
        let mut left = PackedInt64Array::new();
        let Some(table) = self.table_id() else {
            return left;
        };
        // The scripts asked below may call gs-sim's state: nothing of it stays bound over the reads.
        let mut samples = Vec::new();
        for (id, slot) in self.living(turns, turn) {
            if let Some(last) = newest.get(id).filter(|v| !v.is_nil()) {
                match seconds(&last) {
                    Some(last) if time - last < gap => continue,
                    Some(_) => {}
                    None => {
                        left.push(id);
                        continue;
                    }
                }
            }
            let seen = tracks
                .get(id)
                .and_then(|track| self.watched_at(slot, &track))
                .and_then(|(handle, w)| {
                    let (cone, view) = NAMES.with(|k| w.look(k, table, slot, told_tick, loans))?;
                    Some(Sample {
                        id,
                        handle,
                        cone,
                        view,
                    })
                });
            match seen {
                Some(sample) => samples.push(sample),
                None => left.push(id),
            }
        }
        let rows = samples.iter().map(|s| (s.handle, s.cone));
        let declined = self.store(time, cursor, rows, |i, state, slot, cols| {
            samples[i]
                .view
                .or_else(|| told_view(state, slot, told_tick, cols))
        });
        let mut declined = declined.as_slice().iter().peekable();
        for (i, sample) in samples.iter().enumerate() {
            if declined.next_if(|&&d| d as usize == i).is_some() {
                left.push(sample.id);
                continue;
            }
            newest.set(sample.id, time);
            self.took.x += 1;
            self.took.y += i32::from(sample.view.is_none());
        }
        left
    }

    /// The samples the last [method take] stored, and how many of them were seen along a told view.
    #[func]
    fn took(&self) -> Vector2i {
        crate::calls::hit("GSSimKillViewBatch.took");
        self.took
    }
}

impl Watched {
    fn values(&self, k: &Names) -> Option<Values> {
        if !self.player.is_instance_valid() || !self.weapons.is_instance_valid() {
            return None;
        }
        let size = |name| field::<f64>(&self.tunables, name);
        let rev = |marks| field::<i64>(marks, &k.rev);
        let revision = field::<VarArray>(&self.arsenal, &k._revision_box)?.get(0)?;
        Some(Values {
            revision: revision.try_to().ok()?,
            held: field(&self.arsenal, &k._current)?,
            aim: field(&self.player, &k.aim_held)?,
            fire_seq: field(&self.weapons, &k.fire_seq)?,
            fire_kind: field(&self.weapons, &k.fire_kind)?,
            revs: [rev(&self.player_marks)?, rev(&self.rig_marks)?],
            sizes: [
                size(&k.stand_height)?,
                size(&k.crouch_height)?,
                size(&k.radius)?,
            ],
        })
    }

    /// The cone and the view (`None`: as told for `told_tick`) of a player still as settled; `None` leaves him.
    fn look(
        &self,
        k: &Names,
        table: InstanceId,
        slot: usize,
        told_tick: i64,
        loans: bool,
    ) -> Option<(f64, Option<[f64; 2]>)> {
        let (settled, armed) = self.settled.as_ref()?;
        if !self.player.is_instance_valid() || !self.weapons.is_instance_valid() {
            return None;
        }
        let p = &self.player;
        let object = |of: &Gd<Object>, name| field::<Gd<Object>>(of, name);
        if !is(&p.get(&k.weapons), self.weapons.instance_id())
            || !is(&p.get(&k.arsenal), self.arsenal.instance_id_unchecked())
            || field::<bool>(p, &k.mirrored)?
            || !p.get(&k.camera).is_nil()
            || !field::<bool>(&object(p, &k.health)?, &k.alive)?
        {
            return None;
        }
        let row = object(p, &k.state_row)?;
        if field::<i64>(&row, &k.slot)? != slot as i64 || !is(&row.get(&k._table), table) {
            return None;
        }
        let controller = object(p, &k.controller)?;
        let state = object(&controller, &k.state)?;
        let motor = object(&controller, &k.motor)?;
        if field::<bool>(&state, &k.batch_dirty)?
            || !is(
                &motor.get(&k.tunables),
                self.tunables.instance_id_unchecked(),
            )
            || self.values(k)? != *settled
        {
            return None;
        }
        let view = if field::<bool>(p, &k._view_owed)? {
            if told_tick < 0 || field::<i64>(p, &k._posture_tick)? != told_tick {
                return None;
            }
            None
        } else {
            Some([field(&state, &k.yaw)?, field(&state, &k.pitch)?])
        };
        let cone = if *armed && settled.held >= 0 {
            self.cone(k, loans)?
        } else {
            0.0
        };
        Some((cone, view))
    }

    /// Asked of the scripts, so a game's own override is honoured.
    fn cone(&self, k: &Names, loans: bool) -> Option<f64> {
        let mut arsenal = self.arsenal.clone();
        if loans
            && let Some(rules) = field::<Gd<Object>>(&arsenal, &k.spread_rules)
            && field::<bool>(&rules, &k.enabled)?
        {
            for lent in [&k.idle_lent, &k.cooling_lent] {
                if arsenal.call(lent, &[]).try_to::<bool>().ok()? {
                    return Some(LENT);
                }
            }
        }
        let cone = self.player.clone().call(&k.spread_degrees, &[]);
        cone.try_to::<f64>().ok()
    }
}

/// A ring's stored time, which a script may have given as an int.
fn seconds(v: &Variant) -> Option<f64> {
    let whole = || v.try_to::<i64>().ok().map(|t| t as f64);
    v.try_to::<f64>().ok().or_else(whole)
}
