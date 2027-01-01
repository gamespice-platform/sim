//! [`GSSimWorld`]'s capture the flag: the ticks in which nobody takes, returns, drops or scores a flag, run on the script's
//! own `GSObjectiveFlag`s against the players the world holds. Only the few fields such a tick needs are read.

use godot::builtin::AnyArray;
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_objective::flag_step::{FlagNow, Stander, quiet, step};
use gs_sim_objective::{Def, FlagState, Kind};
use gs_sim_players::state::{ALIVE, TEAM};
use gs_sim_world::Site;

use crate::objective::{definition, out3, vec3};
use crate::player_state::GSSimPlayerState;
use crate::world::{Bodies, GSSimWorld};

/// What [method GSSimWorld.step_flags] adds to the place it got to.
const PROGRESSED: i64 = 1 << 16;
const CARRIED: i64 = 1 << 17;
const DROPPED: i64 = 1 << 18;

/// `GSObjective.Phase` from which on a flag is over for the round.
const COMPLETE: i64 = 4;

/// The fields' names, made once.
struct Names {
    state: StringName,
    phase: StringName,
    tick: StringName,
    at: StringName,
    carrier: StringName,
    carrier_team: StringName,
    last_fraction: StringName,
    return_left: StringName,
    pickup_delay_left: StringName,
}

impl Default for Names {
    fn default() -> Self {
        Self {
            state: "state".into(),
            phase: "phase".into(),
            tick: "tick".into(),
            at: "at".into(),
            carrier: "carrier".into(),
            carrier_team: "_carrier_team".into(),
            last_fraction: "_last_fraction".into(),
            return_left: "return_left".into(),
            pickup_delay_left: "pickup_delay_left".into(),
        }
    }
}

#[derive(Default)]
pub(crate) struct Flags {
    names: Names,
    defs: Vec<Def>,
    /// Each flag's last carrier with their place in `ids`: it is mostly the same one.
    carriers: Vec<(GString, Option<usize>)>,
    ids: Vec<i64>,
    keys: Vec<GString>,
    now: Vec<FlagNow>,
    people: Vec<Stander>,
}

fn get<T: FromGodot>(from: &Gd<Object>, name: &StringName) -> Option<T> {
    from.get(name).try_to_relaxed::<T>().ok()
}

impl Flags {
    /// The flags' fields into `now`. None when one cannot be read, or is over for the round.
    fn read(&mut self, flags: &[Gd<Object>]) -> Option<()> {
        self.now.clear();
        let names = &self.names;
        for (flag, last) in flags.iter().zip(&mut self.carriers) {
            if get::<i64>(flag, &names.phase)? >= COMPLETE {
                return None;
            }
            let mut now = FlagNow {
                at: vec3(get(flag, &names.at)?),
                ..FlagNow::default()
            };
            match get::<i64>(flag, &names.state)? {
                0 => {}
                1 => {
                    now.state = FlagState::Carried;
                    let carrier: GString = get(flag, &names.carrier)?;
                    if last.0 != carrier || last.1.is_none() {
                        let place = self.keys.iter().position(|k| *k == carrier);
                        *last = (carrier, place);
                    }
                    now.carrier = last.1;
                    now.carrier_team = get(flag, &names.carrier_team)?;
                    now.last_fraction = get(flag, &names.last_fraction)?;
                }
                _ => {
                    now.state = FlagState::Dropped;
                    now.return_left = get(flag, &names.return_left)?;
                    now.pickup_delay_left = get(flag, &names.pickup_delay_left)?;
                }
            }
            self.now.push(now);
        }
        Some(())
    }

    /// Everybody's row into `people`; those without a current body are asked for afterwards. None without a row.
    fn place(&mut self, state: &Gd<GSSimPlayerState>, unplaced: &mut Vec<usize>) -> Option<()> {
        let state = state.bind();
        let motor = state.motor.clone()?;
        let bodies = Bodies(motor.bind());
        let table = state.states();
        self.people.clear();
        for (i, &id) in self.ids.iter().enumerate() {
            let slot = table.slot_of(id)?;
            let row = table.cols(slot)?;
            let mut who = Stander {
                at: Vec3::default(),
                team: row[TEAM] as i64,
                alive: row[ALIVE] != 0.0,
            };
            if who.alive {
                match bodies.cols(slot) {
                    Some(b) => who.at = Vec3::new(b[0] as f32, b[1] as f32, b[2] as f32),
                    None => unplaced.push(i),
                }
            }
            self.people.push(who);
        }
        Some(())
    }

    fn write(&self, i: usize, flag: &mut Gd<Object>, tick: i64, told: bool) {
        let (names, now) = (&self.names, &self.now[i]);
        flag.set(&names.tick, &tick.to_variant());
        match now.state {
            FlagState::Home => {}
            FlagState::Carried => {
                flag.set(&names.at, &out3(now.at).to_variant());
                if told {
                    flag.set(&names.last_fraction, &now.last_fraction.to_variant());
                }
            }
            FlagState::Dropped => {
                flag.set(&names.return_left, &now.return_left.to_variant());
                flag.set(
                    &names.pickup_delay_left,
                    &now.pickup_delay_left.to_variant(),
                );
            }
        }
    }

    fn run(
        &mut self,
        state: &Gd<GSSimPlayerState>,
        flags: &AnyArray,
        from: usize,
        tick: i64,
        ask: &Callable,
    ) -> Option<i64> {
        let mut flags: Vec<Gd<Object>> = flags
            .iter_shared()
            .map(|f| f.try_to().ok())
            .collect::<Option<_>>()?;
        if flags.is_empty() || flags.len() != self.defs.len() || from > flags.len() {
            return None;
        }
        self.read(&flags)?;
        let mut unplaced = Vec::new();
        self.place(state, &mut unplaced)?;
        // Asked with nothing held: the script may read the motor to answer.
        for i in unplaced {
            let at = ask.call(&[self.ids[i].to_variant()]).try_to::<Vector3>();
            self.people[i].at = vec3(at.ok()?);
        }
        if !quiet(&self.defs, &self.now, from, &self.people) {
            return None;
        }
        let mut next = flags.len() as i64;
        for (i, flag) in flags.iter_mut().enumerate().skip(from) {
            let told = step(&self.defs[i], &mut self.now[i], &self.people);
            self.write(i, flag, tick, told);
            if told {
                next = (i as i64 + 1) | PROGRESSED;
                break;
            }
        }
        for flag in &self.now {
            match flag.state {
                FlagState::Home => {}
                FlagState::Carried => next |= CARRIED,
                FlagState::Dropped => next |= DROPPED,
            }
        }
        Some(next)
    }
}

#[godot_api(secondary)]
impl GSSimWorld {
    /// The `GSObjectiveFlag`s [method step_flags] will be given, and everybody who takes part: player ids and the keys the
    /// flags name them by. Again when the set or the roster changes. False for a set it cannot step.
    #[func]
    fn set_flags(
        &mut self,
        flags: AnyArray,
        ids: PackedInt64Array,
        keys: PackedStringArray,
    ) -> bool {
        crate::calls::hit("GSSimWorld.set_flags");
        self.flags.defs.clear();
        let mut wrong = Vec::new();
        let mut defs = Vec::new();
        for flag in flags.iter_shared() {
            let def = flag
                .try_to::<Gd<Object>>()
                .ok()
                .and_then(|f| f.get("def").try_to::<Gd<Object>>().ok());
            match def {
                Some(def) => defs.push(definition(&def, &[], &mut wrong)),
                None => wrong.push("a flag has no def".into()),
            }
        }
        if ids.len() != keys.len() {
            wrong.push("ids and keys do not match".into());
        }
        if !wrong.is_empty() {
            godot_error!("GSSimWorld: set_flags: {}", wrong.join(", "));
            return false;
        }
        if defs.is_empty() || defs.iter().any(|d| d.kind != Kind::Flag || d.wins_round) {
            return false;
        }
        self.flags.carriers = vec![Default::default(); defs.len()];
        self.flags.defs = defs;
        self.flags.ids = ids.to_vec();
        self.flags.keys = keys.to_vec();
        true
    }

    /// Advances [param flags] from the one at [param from] on, when nothing happens to them but time and their carriers'
    /// walk. -1, with nothing written, when a touch, a drop, a return or a capture is due, which are the script's. Else the
    /// place it got to in the low 16 bits, with 1 << 16 when the flag before that place has progress to tell (call again from
    /// there afterwards, also from the end), 1 << 17 while one is carried and 1 << 18 while one lies dropped. A living player
    /// whose body has no current row is asked for: `ask(id) -> Vector3`.
    #[func]
    fn step_flags(&mut self, flags: AnyArray, from: i64, tick: i64, ask: Callable) -> i64 {
        crate::calls::hit("GSSimWorld.step_flags");
        let Ok(from) = usize::try_from(from) else {
            return -1;
        };
        self.state
            .as_ref()
            .and_then(|state| self.flags.run(state, &flags, from, tick, &ask))
            .unwrap_or(-1)
    }
}
