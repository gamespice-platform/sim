//! `GSSimPlayerState.run_walk`: every roster player's weapon lane and how much of its turn is quiet
//! (`gs_sim_players::walk`), from resident rows alone. `GSSimServerTick.walk_rows` asks the same again as it walks.

use crate::batch::GSSimMotorBatch;
use crate::player_state::GSSimPlayerState;
use crate::volumes::GSSimVolumes;
use godot::prelude::*;
use gs_sim_motor::cols::YAW;
use gs_sim_players::settled;
use gs_sim_players::state::ALIVE;
use gs_sim_players::walk::{Gate, Guard, Hold, Turn, Walk, Weapon, judge};
use gs_sim_weapon::{aim, lanes};

/// What [`GSSimPlayerState::set_walk_rules`] sets.
#[derive(Default)]
pub(crate) struct Rules {
    slack: f64,
    margin: f64,
    light: i64,
    below: Vector3,
    above: Vector3,
}

#[godot_api(secondary)]
impl GSSimPlayerState {
    /// [method write_gate]'s flags: nothing on the body needs its whole turn; it may shoot while it sprints; the light
    /// button was down on its last turn.
    #[constant]
    pub(crate) const GATE_OPEN: i64 = 1;
    #[constant]
    pub(crate) const GATE_SHOOTS_SPRINTING: i64 = 2;
    #[constant]
    pub(crate) const GATE_LIGHT_HELD: i64 = 4;
    /// [method run_walk]'s flags: take settled turns, quiet turns, and cooling weapons in settled turns.
    #[constant]
    const WALK_SETTLES: i64 = 1;
    #[constant]
    const WALK_QUIETS: i64 = 2;
    #[constant]
    const WALK_COOLING: i64 = 4;
    /// `GSSimServerTick.walk_rows` queues the lent spread of each settled turn it takes for [method run_due_spreads],
    /// but for a player holding sprint (API 11).
    #[constant]
    const WALK_SPREADS: i64 = 8;
    /// Every weapon ticks after the walk (`GSSimWorld.turns`), so each body whose half of the turn is quiet is answered 1
    /// and taken whatever its weapon does, and none is settled (API 20).
    #[constant]
    const WALK_TURNS: i64 = 16;

    /// [method walk_aims]' flags.
    #[constant]
    const AIM_AIRBORNE: i64 = aim::AIRBORNE;
    #[constant]
    const AIM_CROUCHED: i64 = aim::CROUCHES;
    #[constant]
    const AIM_SLIDING: i64 = aim::SLIDES;
    #[constant]
    const AIM_WALL_RUNNING: i64 = aim::WALL_RUNS;

    /// For [method run_walk]: the metres a turn may move and stay quiet, the metres above the fall-out height its feet
    /// must end, the light's button, and how far under and over a map volume counts as near it.
    #[func]
    pub(crate) fn set_walk_rules(
        &mut self,
        slack: f64,
        margin: f64,
        light: i64,
        below: Vector3,
        above: Vector3,
    ) {
        crate::calls::hit("GSSimPlayerState.set_walk_rules");
        self.walk_rules = Rules {
            slack,
            margin,
            light,
            below,
            above,
        };
    }

    /// What of player slot's body decides its turn, when it changed: the GATE flags, its hitboxes' crouch height ratio,
    /// the metres under the map it falls out at, its hull slot and its map as the caller numbers it.
    #[func]
    pub(crate) fn write_gate(
        &mut self,
        slot: i64,
        flags: i64,
        ratio: f64,
        depth: f64,
        hull: i64,
        map: i64,
    ) -> bool {
        crate::calls::hit("GSSimPlayerState.write_gate");
        let held = self.held(slot);
        if let Some(s) = held {
            let gate = Gate {
                open: flags & Self::GATE_OPEN != 0,
                shoots_sprinting: flags & Self::GATE_SHOOTS_SPRINTING != 0,
                light_held: flags & Self::GATE_LIGHT_HELD != 0,
                ratio,
                depth,
                hull,
                map,
            };
            if !gate.open {
                self.hands.forget_command(s);
            }
            self.gates.set_gate(s, gate);
        }
        held.is_some()
    }

    /// Player slot's protection, when it changed: always, or up to and on tick [param until].
    #[func]
    pub(crate) fn write_guard(&mut self, slot: i64, always: bool, until: i64) -> bool {
        crate::calls::hit("GSSimPlayerState.write_guard");
        let held = self.held(slot);
        if let Some(s) = held {
            self.gates.set_guard(s, Guard { always, until });
        }
        held.is_some()
    }

    /// The roster players whose body skips its motor on [param tick]: the yaw, in the unit the motor's rows have
    /// it, that their command turned them to; NaN for all others. [method run_walk] then answers them from their resident
    /// row, so tell none whose script state changed without being pushed. False, nothing taken, when it is not one per roster row.
    #[func]
    pub(crate) fn tell_rests(&mut self, tick: i64, yaws: PackedFloat64Array) -> bool {
        crate::calls::hit("GSSimPlayerState.tell_rests");
        let roster = self.states.roster();
        if roster.len() != yaws.len() {
            return false;
        }
        for (&slot, &yaw) in roster.iter().zip(yaws.as_slice()) {
            self.rests.tell(slot, tick, yaw);
        }
        true
    }

    /// Each roster player's turn on [param tick], in `run_turns`' floats: 2 settled, 1 quiet up to its weapon, 0 neither,
    /// then the hitbox height scale and the end feet. [param how]: the WALK flags; [param map]: the only map whose players
    /// are answered, [param bottom] its lowest height and [param volumes] its boxes (null: none).
    /// [method walk_lanes] has the lanes. The rows stay for `GSSimServerTick.walk_rows`.
    #[func]
    pub(crate) fn run_walk(
        &mut self,
        tick: i64,
        how: i64,
        map: i64,
        bottom: f64,
        volumes: Option<Gd<GSSimVolumes>>,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimPlayerState.run_walk");
        let walk = Walk {
            tick,
            settles: how & Self::WALK_SETTLES != 0,
            quiets: how & Self::WALK_QUIETS != 0,
            cooling: how & Self::WALK_COOLING != 0,
            turns: how & Self::WALK_TURNS != 0,
            map,
            bottom,
        };
        self.due.begin(how & Self::WALK_SPREADS != 0);
        let volumes = volumes.as_ref().map(|v| v.bind());
        let mut asks = std::mem::take(&mut self.asks);
        asks.clear();
        let motor = self.motor.as_ref().map(|m| m.bind());
        let (below, above) = (self.walk_rules.below, self.walk_rules.above);
        let clear = |at: &[f64]| {
            let at = [at[0] as f32, at[1] as f32, at[2] as f32];
            (volumes.as_ref()).is_none_or(|v| v.is_clear(at, below, above))
        };
        let roster = self.states.roster();
        let mut out = vec![0.0; roster.len() * settled::OUT];
        let (answers, _) = out.as_chunks_mut::<{ settled::OUT }>();
        for (&slot, answer) in roster.iter().zip(answers) {
            let turn = self.turn(slot, &walk);
            let ran = (motor.as_ref().filter(|_| turn != Turn::Whole))
                .and_then(|m| self.stood(m, slot, tick))
                .map(|stood| (stood.before, stood.new))
                .filter(|(before, _)| clear(before));
            let gate = self.gates.gate(slot);
            let floor = bottom - gate.depth + self.walk_rules.margin;
            let slack = settled::reach(self.walk_rules.slack, ran, clear);
            settled::row(gate.ratio, floor, slack, ran, answer);
            let whole = turn == Turn::Settled && answer[0] != 0.0;
            asks.push(Some(slot), whole, answer);
            if whole {
                answer[0] = 2.0;
            }
        }
        drop(motor);
        self.asks = asks;
        self.walk = Some(walk);
        PackedFloat64Array::from(out)
    }

    /// Each roster player's weapon lane on the tick [method run_walk] last answered, as [method run_lanes] says it.
    #[func]
    pub(crate) fn walk_lanes(&self) -> PackedInt32Array {
        crate::calls::hit("GSSimPlayerState.walk_lanes");
        let Some(walk) = &self.walk else {
            return PackedInt32Array::new();
        };
        (self.states.roster().iter())
            .map(|&slot| self.hands.lane(slot, walk.tick) as i32)
            .collect()
    }

    /// What a weapon tick's context reads off each of [param rows] (roster rows) as the motor's last run left it, three
    /// vectors each: the aim, the muzzle ([param eye] over the feet), then ground speed, sideways speed and the AIM flags.
    /// [param pitches]: their view pitch in degrees. Empty when a row has no motor answer in this loop.
    #[func]
    fn walk_aims(
        &self,
        rows: PackedInt32Array,
        pitches: PackedFloat64Array,
        eye: f64,
    ) -> PackedVector3Array {
        crate::calls::hit("GSSimPlayerState.walk_aims");
        let pitches = pitches.as_slice();
        self.aims_of(&rows, eye, |i, _| pitches.get(i).copied())
    }
}

/// A player's motor columns before and after his tick, and the yaw it left.
pub(crate) struct Stood<'a> {
    pub before: &'a [f64],
    pub new: &'a [f64],
    pub yaw: f64,
}

impl GSSimPlayerState {
    /// What player `slot`'s motor did on `tick`: its run in this loop, or its unchanged row when it was told to rest.
    pub(crate) fn stood<'a>(
        &self,
        motor: &'a GSSimMotorBatch,
        slot: usize,
        tick: i64,
    ) -> Option<Stood<'a>> {
        let key = motor.keyed_slot(slot);
        if let Some((before, new, _)) = motor.slot_tick(key) {
            let yaw = new[YAW];
            return Some(Stood { before, new, yaw });
        }
        let yaw = self.rests.yaw(slot, tick)?;
        let new = motor.resident_cols(key).filter(|_| motor.is_current(key))?;
        Some(Stood {
            before: new,
            new,
            yaw,
        })
    }

    /// [`Self::walk_aims`] with `pitch(index in rows, slot)`; empty too when a row has none.
    pub(crate) fn aims_of(
        &self,
        rows: &PackedInt32Array,
        eye: f64,
        pitch: impl Fn(usize, usize) -> Option<f64>,
    ) -> PackedVector3Array {
        let Some(motor) = self.motor.as_ref().map(|m| m.bind()) else {
            return PackedVector3Array::new();
        };
        let roster = self.states.roster();
        let mut out = Vec::with_capacity(rows.len() * 3);
        for (i, &row) in rows.as_slice().iter().enumerate() {
            let told = (usize::try_from(row).ok())
                .and_then(|r| roster.get(r))
                .and_then(|&slot| {
                    let (_, new, _) = motor.slot_tick(motor.keyed_slot(slot))?;
                    aim::aim(new, pitch(i, slot)?, eye)
                });
            let Some(a) = told else {
                return PackedVector3Array::new();
            };
            let at = |v: gs_sim_math::Vec3| Vector3::new(v.x, v.y, v.z);
            out.push(at(a.direction));
            out.push(at(a.muzzle));
            out.push(Vector3::new(a.speed, a.strafe, a.flags as f32));
        }
        PackedVector3Array::from(out)
    }

    /// [`judge`]'s word on a player as its rows stand now.
    pub(crate) fn turn(&self, slot: usize, walk: &Walk) -> Turn {
        if self.states.cols(slot).is_none_or(|own| own[ALIVE] == 0.0) {
            return Turn::Whole;
        }
        let lane = self.hands.lane(slot, walk.tick);
        let hold = Hold {
            light: self.hands.buttons(slot) & self.walk_rules.light != 0,
            weapon: match lane {
                lanes::IDLE => Weapon::Idle,
                lanes::COOL => Weapon::Cooling,
                _ => Weapon::Busy,
            },
            rests: self.hands.rests(slot, walk.tick, lane),
            lent: self.loans.held(slot),
            guarded: self.gates.guarded(slot, walk.tick),
        };
        judge(&self.gates.gate(slot), &hold, walk)
    }
}
