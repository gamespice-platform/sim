//! `GSSimBotMind`'s memory and its senses: one call a think that notices pain, scans, takes,
//! keeps or loses the target and hears, on the state the mind keeps (`gs_sim_brain::memory`).

use crate::bots::{GSSimBotSenses, Packed};
use crate::brain::{GSSimBotMind, v3};
use godot::prelude::*;
use gs_sim_brain::Stream;
use gs_sim_brain::hear::{HearIn, hear};
use gs_sim_brain::memory::{Look, Memory, Rules, Seen, Sighting};
use std::sync::Arc;

/// `flags` of [`GSSimBotMind::sense`] beyond perceive's (1 is ignored: the memory knows it).
const SKIP_SCAN: i64 = 8;

#[godot_api(secondary)]
impl GSSimBotMind {
    /// Replaces the memory (`Memory::to_row`'s order). False, unchanged, for a short row.
    #[func]
    fn memory_load(&mut self, row: PackedFloat64Array) -> bool {
        crate::calls::hit("GSSimBotMind.memory_load");
        match Memory::from_row(row.as_slice()) {
            Some(m) => {
                self.memory = m;
                true
            }
            None => false,
        }
    }

    /// The memory, in [`Self::memory_load`]'s order.
    #[func]
    fn memory_state(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotMind.memory_state");
        PackedFloat64Array::from(&self.memory.to_row()[..])
    }

    /// Who this mind thinks for and the profile and style values it senses with
    /// (`Rules::from_row`'s order). False, unchanged, for a short row.
    #[func]
    pub(crate) fn set_rules(&mut self, me_id: i64, me_team: i64, row: PackedFloat64Array) -> bool {
        crate::calls::hit("GSSimBotMind.set_rules");
        match Rules::from_row(row.as_slice()) {
            Some(r) => {
                self.rules = r;
                self.me = (me_id, me_team);
                true
            }
            None => false,
        }
    }

    /// `GSBotBrain`'s `_notice_hurt`, `_perceive` and `_hear` in one call on the mind's memory.
    /// The bodies come from `senses`, or when null from [`Self::hold_senses`] (worker-safe).
    /// `flags`: perceive's 2 and 4, and 8 to skip this think's scan. `answer`: the threaded
    /// pass's [row, dead], else empty. `sounds` are heard up to `newest`; `counter` is the brain
    /// stream's. Returns the target's row (-1 none), the event bits (`memory::event`), counter,
    /// react_at, hesitate_until and the heard x, y, z; empty, nothing changed, without packed
    /// eyes and positions (the script then senses).
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn sense(
        &mut self,
        senses: Option<Gd<GSSimBotSenses>>,
        eye: Vector3,
        here: Vector3,
        yaw: f64,
        pitch: f64,
        flags: i64,
        now: f64,
        stamp: i64,
        los: Callable,
        answer: PackedInt32Array,
        sounds: PackedFloat64Array,
        newest: i64,
        counter: i64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotMind.sense");
        let held = match senses {
            Some(s) => s.bind().share(),
            None => match &self.held {
                Some(h) => Arc::clone(h),
                None => return PackedFloat64Array::new(),
            },
        };
        match self.sense_core(
            &held,
            eye,
            here,
            yaw,
            pitch,
            flags,
            now,
            stamp,
            &los,
            answer.as_slice(),
            sounds.as_slice(),
            newest,
            counter,
        ) {
            Some(r) => PackedFloat64Array::from(&r[..]),
            None => PackedFloat64Array::new(),
        }
    }
}

impl GSSimBotMind {
    /// [`Self::sense`] on plain data, for the batched think (`think_all`): `given` is the
    /// threaded pass's [row, dead] or empty; `None`, nothing changed, where `sense` is empty.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn sense_core(
        &mut self,
        held: &Arc<Packed>,
        eye: Vector3,
        here: Vector3,
        yaw: f64,
        pitch: f64,
        flags: i64,
        now: f64,
        stamp: i64,
        los: &Callable,
        given: &[i32],
        sounds: &[f64],
        newest: i64,
        counter: i64,
    ) -> Option<[f64; 8]> {
        let table = &held.table;
        if held.eyes.len() != table.len() || held.positions.len() != table.len() {
            return None;
        }
        let r = self.rules;
        let (me_id, me_team) = self.me;
        let mut rng = Stream::new(self.brain_key, counter);
        let mut events = self.memory.notice_hurt(now);
        let mut row = -1;
        let mut seen = Seen::default();
        let blind = now < self.memory.blind_until;
        if !blind && flags & SKIP_SCAN == 0 {
            let (chosen, dead) = if given.len() == 2 {
                (given[0], given[1])
            } else {
                let flags = (flags & 6) | self.memory.visible as i64;
                let got = self.perceive_in(
                    held,
                    me_id,
                    me_team,
                    eye,
                    yaw,
                    pitch,
                    r.half_fov,
                    r.sight,
                    self.memory.target_id,
                    flags,
                    now,
                    stamp,
                    los.clone(),
                );
                let got = got.as_slice();
                (got[0], got[1])
            };
            if dead != 0 {
                events |= self.memory.target_down(&mut self.aim);
            }
            if chosen >= 0 && (chosen as usize) < table.len() {
                row = chosen;
                let i = chosen as usize;
                let s = Sighting {
                    id: table.ids[i],
                    pos: held.positions[i],
                    point: table.points[i],
                };
                let look = Look {
                    eye: v3(eye),
                    yaw,
                    pitch,
                };
                seen = self.memory.see(&r, &s, &look, now, &mut self.aim, &mut rng);
                events |= seen.events;
                self.body.saw(&seen, now);
            }
        }
        // A skipped scan keeps the target; a blind or empty one loses it.
        if row < 0 && (blind || flags & SKIP_SCAN == 0) {
            events |= self.memory.lose(&r, now, &mut self.aim, &mut rng);
        }
        if newest != self.memory.heard_seq {
            let inp = HearIn {
                after_seq: self.memory.heard_seq,
                now,
                here: v3(here),
                reach: r.hearing,
                my_id: me_id,
                my_team: me_team,
                eager: r.aggression,
            };
            let team_of = |id: i64| held.row_of(id).map(|i| table.teams[i] as i64);
            let heard = hear(sounds, &inp, team_of, &mut rng);
            events |= self.memory.heard(newest, heard, now);
        }
        let at = self.memory.heard_pos;
        Some([
            row as f64,
            events as f64,
            rng.counter as f64,
            seen.react_at,
            seen.hesitate_until,
            at.x as f64,
            at.y as f64,
            at.z as f64,
        ])
    }
}
