//! `GSSimKillViewBatch.take`: the kill view's samples of every settled player due, in one call over the players' own
//! objects, whose rows are written here when anything they hold moved. A player this cannot record (not watched yet, a
//! mirror, a camera of his own, a state a script wrote) is left, by id: Fatal Contact's `fc_killview_native.gd` watches
//! him and asks again, and its `fc_killview_server.gd` builds the sample of the ones left after that.

use crate::killview::AUX;
use crate::killview_batch::{GSSimKillViewBatch, told_view};
use crate::roster_tick::{field, is};
use godot::builtin::AnyDictionary;
use godot::prelude::*;

/// `fc_kill_pov.gd`'s aux layout, its signed-recoil flag and the field of view of a client that reported none.
const WEAPON: usize = 0;
const ADS: usize = 1;
const FIRE_SEQ: usize = 2;
const FIRE_KIND: usize = 3;
const MAG: usize = 4;
const RESERVE: usize = 5;
const HITS: usize = 7;
const KICK_PITCH: usize = 8;
const KICK_YAW: usize = 9;
const FLAGS: usize = 10;
const SIGNED: f32 = 4.0;
const DEFAULT_FOV: f64 = 83.6;
/// Counts in an aux float wrap here, where a float still holds them.
const COUNTS: i64 = 4096;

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
    // Its health, controller and row.
    alive, state, motor, tunables, batch_dirty, yaw, pitch, slot, _table,
    // Its rig, arsenal, marks and sizes.
    fire_seq, fire_kind, _revision_box, _current, spread_rules, enabled, idle_lent, cooling_lent, rev, stand_height,
    crouch_height, radius,
    // The held weapon, its def, the ammunition and the marks.
    _slots, def, id, magazine, ammo_type, _ammo, _pools, hits, kick, fov,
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
    /// What the row was last written from, and whether a weapon is held; `None` until written.
    settled: Option<(Values, bool)>,
}

/// What a row is written from: it is written again when any of them moved. The arsenal's revision covers the def, the
/// magazine and the ammunition.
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
    /// Lets [method take] record [param handle] from these objects while they stay the player's own.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn watch(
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

    /// Stores a sample at [param time] of every living player whose turn it is and whose newest sample
    /// is [param gap] seconds old, and notes it in [param newest]. [param tracks] and [param newest] are the ring's own,
    /// by player id. [param told_tick] is the tick whose views were told, or -1; [param loans] allows a lent cone.
    /// Returns the ids left for the script; [method took] counts the others.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn take(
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
            let track = tracks.get(id);
            if let Some(track) = &track {
                NAMES.with(|k| self.refresh(k, slot, track));
            }
            let seen = track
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
    pub(crate) fn took(&self) -> Vector2i {
        crate::calls::hit("GSSimKillViewBatch.took");
        self.took
    }
}

impl GSSimKillViewBatch {
    /// Writes the row of the player recorded into `track` when anything it is written from moved.
    fn refresh(&mut self, k: &Names, slot: usize, track: &Variant) {
        let Some((handle, w)) = self.watched_at(slot, track) else {
            return;
        };
        let Some(values) = w.values(k) else {
            return;
        };
        if w.settled.as_ref().is_some_and(|(was, _)| *was == values) {
            return;
        }
        let row = w.row(k, &values);
        let Some(eye) = self.eye_mut(handle) else {
            return;
        };
        let Some(w) = eye.watched.as_mut() else {
            return;
        };
        match row {
            Some(row) => {
                w.settled = Some((values, row.armed));
                eye.aux = row.aux;
                eye.body = Some(row.body);
            }
            None => w.settled = None,
        }
    }
}

/// A row's values: the aux floats, then fov, stand height, crouch height and radius, and whether a weapon is held.
struct Row {
    aux: [f32; AUX],
    body: [f64; 4],
    armed: bool,
}

impl Watched {
    /// `KillPov.fill_aux` and `KillPov.fov_of` of a player who is no mirror and has no camera, but for what the motor row says.
    fn row(&self, k: &Names, values: &Values) -> Option<Row> {
        let mut aux = [0.0; AUX];
        let slots: AnyDictionary = field(&self.arsenal, &k._slots)?;
        let held: Option<Gd<Object>> = slots
            .get(&values.held.to_variant())
            .and_then(|slot| slot.try_to().ok());
        if let Some(held) = &held {
            let def: Gd<Object> = field(held, &k.def)?;
            aux[WEAPON] = weapon_hash(&field(&def, &k.id)?);
            if field::<i64>(&def, &k.magazine)? > 0 {
                aux[MAG] = field::<i64>(held, &k.magazine)? as f32;
            }
            let kind: StringName = field(&def, &k.ammo_type)?;
            if !kind.is_empty() {
                let pools: AnyDictionary =
                    field(&field::<Gd<Object>>(&self.arsenal, &k._ammo)?, &k._pools)?;
                let rounds = pools
                    .get(&kind.to_variant())
                    .and_then(|n| n.try_to::<i64>().ok());
                aux[RESERVE] = rounds.unwrap_or(0) as f32;
            }
        }
        aux[ADS] = f32::from(u8::from(values.aim));
        aux[FIRE_SEQ] = (values.fire_seq % COUNTS) as f32;
        aux[FIRE_KIND] = values.fire_kind as f32;
        aux[HITS] = (field::<i64>(&self.player_marks, &k.hits)? % COUNTS) as f32;
        let kick: Vector3 = field(&self.rig_marks, &k.kick)?;
        aux[KICK_PITCH] = kick.x;
        aux[KICK_YAW] = kick.y;
        aux[FLAGS] = if kick.z > 0.0 { SIGNED } else { 0.0 };
        let told: f64 = field(&self.player_marks, &k.fov)?;
        let [stand, crouch, radius] = values.sizes;
        let fov = if told > 0.0 { told } else { DEFAULT_FOV };
        Some(Row {
            aux,
            body: [fov, stand, crouch, radius],
            armed: held.is_some(),
        })
    }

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
        let view = if told_tick >= 0 && field::<bool>(p, &k._view_owed)? {
            if field::<i64>(p, &k._posture_tick)? != told_tick {
                return None;
            }
            None
        } else {
            Some([
                crate::fps_state::field(&state, "yaw")?,
                field(&state, &k.pitch)?,
            ])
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
        Some(crate::script_answers::spread_degrees(&self.player))
    }
}

/// `float(String(id).hash() & 0xFFFFFF)`, the engine's own hash.
pub(crate) fn weapon_hash(id: &StringName) -> f32 {
    let hash = id.to_string().to_variant().call("hash", &[]);
    (hash.try_to_relaxed::<i64>().unwrap_or(0) & 0xFF_FFFF) as f32
}

/// A ring's stored time, which a script may have given as an int.
fn seconds(v: &Variant) -> Option<f64> {
    let whole = || v.try_to::<i64>().ok().map(|t| t as f64);
    v.try_to::<f64>().ok().or_else(whole)
}
