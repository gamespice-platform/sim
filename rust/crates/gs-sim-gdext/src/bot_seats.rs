//! `GSSimBotSeats`: the driver loop of the resident bot rows (`bot_rows`). The script checks a
//! bot's row once and seats it; from then on the seat vouches for the row until something the row
//! was written from is written again, which the script's setters say with
//! [`GSSimBotSeat::row_touch`]. A tick then asks the script only about the bots whose seat no
//! longer holds ([`GSSimBotSeats::rows_due`]) and tells it only of the thinks it has a part in.

use crate::bot_rows::{PLAIN, Tick, think_minds};
use crate::bots::{GSSimBotSenses, Packed};
use crate::brain::GSSimBotMind;
use crate::think_all::ANSWER;
use godot::builtin::AnyArray;
use godot::obj::InstanceId;
use godot::prelude::*;
use std::cell::Cell;
use std::collections::HashMap;

/// The table's body flag for a living one.
const ALIVE: i32 = 1;
/// A bot's word when its think was plain (`GSBotThinkAll.PLAIN`).
const WORD_PLAIN: u8 = 2;

/// What every seat of a tick is held against.
#[derive(Clone, Copy, PartialEq, Default)]
struct Facts {
    /// Moves with any setting the rows were written from.
    stamp: i64,
    /// Moves with the drops lying about; negative without a drop table.
    floor: i64,
    world: i64,
    /// Whether the world has an objective, so that a job can fall due.
    jobs: bool,
}

/// One bot's seat, the brain's. Apart from the mind so that a setter may touch it during a think.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimBotSeat {
    sure: Cell<bool>,
    mind: Option<Gd<GSSimBotMind>>,
    me: Option<InstanceId>,
    facts: Facts,
    /// The body's id, team and last row in the table.
    id: i64,
    team: i32,
    hint: usize,
    /// When the bot's job is planned again.
    due: f64,
    /// Whether the bot looks over the drops.
    looks: bool,
}

#[godot_api]
impl GSSimBotSeat {
    /// Something the row was written from changed: the script checks it before the next think.
    #[func]
    fn row_touch(&self) {
        crate::calls::hit("GSSimBotSeat.row_touch");
        self.sure.set(false);
    }

    /// Whether the seat still vouches for the row, as far as the script's setters know.
    #[func]
    fn row_sure(&self) -> bool {
        crate::calls::hit("GSSimBotSeat.row_sure");
        self.sure.get()
    }
}

impl GSSimBotSeat {
    /// Whether the mind's row serves a think of `me` at `now` without asking the script.
    fn holds(
        &mut self,
        me: InstanceId,
        now: f64,
        facts: &Facts,
        held: &Packed,
        flags: &[i32],
    ) -> bool {
        if !self.sure.get()
            || self.me != Some(me)
            || self.facts.stamp != facts.stamp
            || self.facts.world != facts.world
            || (self.looks && (facts.floor < 0 || self.facts.floor != facts.floor))
            || (facts.jobs && now >= self.due)
        {
            return false;
        }
        if held.table.ids.get(self.hint) != Some(&self.id) {
            let Some(at) = held.row_of(self.id) else {
                return false;
            };
            self.hint = at;
        }
        flags.get(self.hint).is_some_and(|f| f & ALIVE != 0)
            && held.table.teams[self.hint] == self.team
    }
}

/// The seats by brain, and the tick's thinkers. One per caller.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimBotSeats {
    /// By id, so that a brain that is gone takes its seat with it.
    seats: HashMap<InstanceId, InstanceId>,
    /// This tick's brains, contacts and, for those that think here, minds.
    brains: Vec<Option<InstanceId>>,
    bodies: Vec<Variant>,
    minds: Vec<Option<Gd<GSSimBotMind>>>,
    facts: Facts,
}

#[godot_api]
impl GSSimBotSeats {
    /// Starts a tick for `brains` with their contacts `mes` on `senses`' bodies, whose table flags
    /// are `flags`. `facts`: the settings' stamp, the drops' stamp (negative without any), the
    /// world's instance id and whether it has an objective.
    ///
    /// Returns the places in `brains` whose row the script must make ready and hand to
    /// [`Self::row_seat`]; the others think in [`Self::think_due`] as they are.
    #[func]
    fn rows_due(
        &mut self,
        brains: AnyArray,
        mes: AnyArray,
        senses: Gd<GSSimBotSenses>,
        flags: PackedInt32Array,
        now: f64,
        facts: PackedInt64Array,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimBotSeats.rows_due");
        let n = brains.len();
        self.brains.clear();
        self.brains
            .extend(brains.iter_shared().map(|b| b.object_id()));
        self.bodies.clear();
        self.bodies.extend(mes.iter_shared());
        self.bodies.resize(n, Variant::nil());
        self.minds.clear();
        self.minds.resize(n, None);
        self.facts = match facts.as_slice() {
            &[stamp, floor, world, jobs] => Facts {
                stamp,
                floor,
                world,
                jobs: jobs != 0,
            },
            _ => return (0..n as i32).collect(),
        };
        if self.seats.len() > 2 * n + 64 {
            self.seats
                .retain(|_, seat| Gd::<GSSimBotSeat>::try_from_instance_id(*seat).is_ok());
        }
        let held = senses.bind().share();
        let mut due = Vec::new();
        for i in 0..n {
            self.minds[i] = self.seated(i, now, &held, flags.as_slice());
            if self.minds[i].is_none() {
                due.push(i as i32);
            }
        }
        PackedInt32Array::from(due)
    }

    /// The script made the row of the bot at `at` ready in `mind`: it thinks this tick. `sure`:
    /// `seat` vouches for the row from now on, until `due` where the bot has a job, and until the
    /// drops change where it `looks` at them.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn row_seat(
        &mut self,
        at: i64,
        seat: Gd<GSSimBotSeat>,
        mind: Gd<GSSimBotMind>,
        id: i64,
        team: i64,
        sure: bool,
        due: f64,
        looks: bool,
    ) {
        crate::calls::hit("GSSimBotSeats.row_seat");
        let at = at.max(0) as usize;
        let Some(&Some(brain)) = self.brains.get(at) else {
            return;
        };
        self.minds[at] = Some(mind.clone());
        self.seats.insert(brain, seat.instance_id());
        let mut seat = seat;
        let mut s = seat.bind_mut();
        s.mind = Some(mind);
        s.me = self.bodies[at].object_id();
        s.facts = self.facts;
        s.id = id;
        s.team = team as i32;
        s.due = due;
        s.looks = looks;
        s.sure.set(sure);
    }

    /// One think of every bot of the tick that has its row ready, as `GSSimBotRows.think_rows`
    /// does it (`tick` is the same). Returns a word per brain (2 for a plain think, else 0), the
    /// places of the thinks the script has a part in, and their answers
    /// (`GSSimBotRows.ANSWER` values each); empty where the sizes do not match.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn think_due(
        &mut self,
        senses: Gd<GSSimBotSenses>,
        floats: PackedFloat64Array,
        flags: PackedInt32Array,
        velocities: PackedVector3Array,
        los: Callable,
        shot_speed: Callable,
        sounds: PackedFloat64Array,
        tick: PackedFloat64Array,
    ) -> VarArray {
        crate::calls::hit("GSSimBotSeats.think_due");
        let minds = std::mem::take(&mut self.minds);
        let bodies = std::mem::take(&mut self.bodies);
        let held = senses.bind().share();
        let Some(tick) = Tick::of(
            &held,
            tick.as_slice(),
            sounds.as_slice(),
            floats.as_slice(),
            flags.as_slice(),
            velocities.as_slice(),
        ) else {
            return VarArray::new();
        };
        let rounds = StringName::from("magazine");
        let magazine = |i: usize| {
            let me = bodies[i].try_to::<Gd<Object>>().ok()?;
            me.get(&rounds).try_to_relaxed::<f64>().ok()
        };
        let asked: Vec<bool> = minds.iter().map(Option::is_some).collect();
        let magazines: Vec<f64> = (0..minds.len())
            .map(|i| {
                if asked[i] {
                    magazine(i).unwrap_or(-1.0)
                } else {
                    -1.0
                }
            })
            .collect();
        let body = |i: usize| bodies[i].clone();
        let out = think_minds(&held, minds, &body, &magazines, &tick, &los, &shot_speed);
        let mut words = vec![0u8; asked.len()];
        let (mut told, mut answers) = (Vec::new(), Vec::new());
        for (i, answer) in out.as_chunks::<ANSWER>().0.iter().enumerate() {
            if !asked[i] {
                continue;
            }
            if answer[0] == PLAIN {
                words[i] = WORD_PLAIN;
            } else {
                told.push(i as i32);
                answers.extend_from_slice(answer);
            }
        }
        varray![
            &PackedByteArray::from(words),
            &PackedInt32Array::from(told),
            &PackedFloat64Array::from(answers),
        ]
    }
}

impl GSSimBotSeats {
    /// The mind of the tick's bot `i` when its seat holds.
    fn seated(&self, i: usize, now: f64, held: &Packed, flags: &[i32]) -> Option<Gd<GSSimBotMind>> {
        let seat = *self.seats.get(&self.brains[i]?)?;
        let mut seat = Gd::<GSSimBotSeat>::try_from_instance_id(seat).ok()?;
        let me = self.bodies[i].object_id()?;
        let mut seat = seat.bind_mut();
        if seat.holds(me, now, &self.facts, held, flags) {
            seat.mind.clone()
        } else {
            None
        }
    }
}
