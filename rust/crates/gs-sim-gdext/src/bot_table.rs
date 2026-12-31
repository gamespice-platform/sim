//! `GSSimBotTable`: the state every bot of a match carries between ticks (its beat, the view it turns through, the
//! command it holds, its recoil turn), kept in the library. The game pushes a decision once, when a brain thinks, and
//! reads commands back; nothing is packed from script objects per tick. See gs-sim-bots' `table`.

use crate::tier::{GSSimThinkTier, v3};
use godot::prelude::*;
use gs_sim_bots::decide::{Rules, Throw, Want};
use gs_sim_bots::table::{Beats, BotTable, Decided, Decision, RECOILS, STATE_LEN, Tick};
use gs_sim_weapon::shot::{PREVIEW_LEN, recoil_preview};

/// The contact table's columns, for a bot's nearest enemy.
struct Crowd<'a> {
    ids: &'a [i64],
    at: &'a [Vector3],
    flags: &'a [i32],
    teams: &'a [i32],
}

impl Crowd<'_> {
    /// Whether a live enemy of player `id` is nearer than `reach_sq` to `at`.
    fn enemy_near(&self, id: i64, at: Vector3, reach_sq: f64) -> bool {
        let own = self.ids.iter().position(|&i| i == id);
        let team = own.and_then(|i| self.teams.get(i)).copied().unwrap_or(0);
        self.ids
            .iter()
            .zip(self.at)
            .zip(self.flags.iter().zip(self.teams))
            .any(|((&other, &p), (&flags, &side))| {
                flags & 1 != 0
                    && other != id
                    && (team == 0 || side == 0 || side != team)
                    && f64::from((at - p).length_squared()) < reach_sq
            })
    }
}

/// The resident bot table, one per match.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimBotTable {
    table: BotTable,
    rules: Rules,
    /// Who is told each command made, see [`Self::tell_to`].
    #[cfg(all(feature = "motor", feature = "players", feature = "events"))]
    told: Option<Gd<crate::player_state::GSSimPlayerState>>,
}

impl GSSimBotTable {
    /// The body of `act` and `act_flat`; `clock` is the tick and the tick rate.
    #[allow(clippy::too_many_arguments)]
    fn pressed(
        &mut self,
        clock: (i64, f64),
        ints: &PackedInt64Array,
        floats: &PackedFloat64Array,
        at: &PackedVector3Array,
        recoil: &PackedFloat64Array,
        beats: Beats,
        shared: &PackedInt64Array,
    ) -> PackedFloat64Array {
        let (tick, tick_rate) = clock;
        let rows = decisions(
            ints.as_slice(),
            floats.as_slice(),
            at.as_slice(),
            recoil.as_slice(),
            tick,
            tick_rate,
        );
        let made = match (rows, shared.as_slice()) {
            (Some(rows), &[floor, floor_engaged, thrown]) => {
                let t = Tick {
                    tick,
                    rate: tick_rate,
                    rules: &self.rules,
                    thrown,
                    floors: (floor, floor_engaged),
                };
                self.table.decide(&t, beats, &rows)
            }
            _ => None,
        };
        let Some(made) = made else {
            godot_error!(
                "GSSimBotTable: {} ints, {} floats, {} positions, {} recoil and {} shared values do not line up",
                ints.len(),
                floats.len(),
                at.len(),
                recoil.len(),
                shared.len()
            );
            return PackedFloat64Array::new();
        };
        #[cfg(all(feature = "motor", feature = "players", feature = "events"))]
        self.tell(
            ints.as_slice()
                .as_chunks::<ACT_INTS>()
                .0
                .iter()
                .zip(&made)
                .map(|(i, d)| (i[0] as usize, d.presses.fire_buttons, d.presses.slot)),
        );
        answer(&made)
    }

    /// Hands the player table the `(row, fire buttons, wanted slot)` of every command just made.
    #[cfg(all(feature = "motor", feature = "players", feature = "events"))]
    fn tell(&mut self, made: impl Iterator<Item = (usize, i64, i64)>) {
        let Some(told) = &mut self.told else {
            return;
        };
        let mut told = told.bind_mut();
        for (row, buttons, wanted) in made {
            if let Some(id) = self.table.id(row) {
                told.tell(id, buttons, wanted);
            }
        }
    }
}

/// Integers per bot in [`GSSimBotTable::act`]: row, flags, intent bits, slot in hand, gun wanted, seed.
const ACT_INTS: usize = 6;
/// Floats per bot: yaw, pitch, stick x and y, body yaw, body pitch, turn limit.
const ACT_FLOATS: usize = 7;
/// Integers of a [`Rules`]: move map (8), fire map (8), attack, held moves, held fires.
const RULE_INTS: usize = 19;

/// The decisions in [`GSSimBotTable::act`]'s rows; `None` when they do not line up.
fn decisions(
    ints: &[i64],
    floats: &[f64],
    at: &[Vector3],
    recoil: &[f64],
    tick: i64,
    rate: f64,
) -> Option<Vec<Decision>> {
    let (rows, rest) = ints.as_chunks::<ACT_INTS>();
    let (vals, left) = floats.as_chunks::<ACT_FLOATS>();
    let rolled = rows.iter().filter(|i| i[1] & RECOILS != 0).count();
    if !rest.is_empty()
        || !left.is_empty()
        || vals.len() != rows.len()
        || at.len() != rows.len()
        || recoil.len() != rolled * PREVIEW_LEN
    {
        return None;
    }
    let mut turns = offsets(recoil, tick, rate);
    rows.iter()
        .zip(vals)
        .zip(at)
        .map(|((i, v), at)| {
            Some(Decision {
                row: usize::try_from(i[0]).ok()?,
                want: Want {
                    yaw: v[0],
                    pitch: v[1],
                    stick: (v[2] as f32, v[3] as f32),
                    bits: i[2],
                    flags: i[1],
                    slot: i[3],
                    gun: i[4],
                },
                flags: i[1] & !RECOILS,
                at: v3(at),
                seed: i[5],
                body: (v[4], v[5]),
                rate: v[6],
                recoil: if i[1] & RECOILS != 0 {
                    turns.next()
                } else {
                    None
                },
            })
        })
        .collect()
}

fn answer(made: &[Decided]) -> PackedFloat64Array {
    let mut out = Vec::with_capacity(made.len() * 12);
    for d in made {
        let p = &d.presses;
        out.extend([p.stick.0 as f64, p.stick.1 as f64, p.yaw, p.pitch]);
        out.extend([p.buttons as f64, p.slot as f64, p.fire_buttons as f64]);
        out.extend([p.fire_yaw, p.fire_pitch, d.every as f64]);
        out.extend([d.body_every as f64, if d.coasts { 1.0 } else { 0.0 }]);
    }
    for (k, d) in made.iter().enumerate() {
        if let Some(t) = &d.throw {
            out.extend([k as f64, t.stage as f64, t.view.0 as f64, t.view.1 as f64]);
            out.extend([t.back as f64, t.at as f64, t.cook_from as f64]);
        }
    }
    PackedFloat64Array::from(out.as_slice())
}

fn wide(ids: &PackedInt32Array) -> Vec<i64> {
    ids.as_slice().iter().map(|&i| i as i64).collect()
}

fn offsets(recoil: &[f64], tick: i64, tick_rate: f64) -> impl Iterator<Item = (f32, f32)> + '_ {
    let rows = recoil.as_chunks::<PREVIEW_LEN>().0;
    rows.iter()
        .map(move |row| recoil_preview(row, tick, tick_rate).unwrap_or((0.0, 0.0)))
}

#[godot_api]
impl GSSimBotTable {
    /// The rows are [param ids] from now on: a bot already here keeps its state, one not listed is forgotten. -1 is a
    /// row with no bot.
    #[func]
    pub(crate) fn roster(&mut self, ids: PackedInt32Array) {
        crate::calls::hit("GSSimBotTable.roster");
        self.table.roster(&wide(&ids));
    }

    /// From now on [method act] and [method coast] also tell [param players] the weapon command of each bot they answer,
    /// by player id (`GSSimPlayerState` API 16); null stops it.
    #[cfg(all(feature = "motor", feature = "players", feature = "events"))]
    #[func]
    pub(crate) fn tell_to(&mut self, players: Option<Gd<crate::player_state::GSSimPlayerState>>) {
        crate::calls::hit("GSSimBotTable.tell_to");
        self.told = players;
    }

    /// Row [param row] from the values [method export_bot] gives; false when they do not fit.
    #[func]
    pub(crate) fn import_row(&mut self, row: i64, state: PackedFloat64Array) -> bool {
        crate::calls::hit("GSSimBotTable.import_row");
        usize::try_from(row).is_ok_and(|r| self.table.import(r, state.as_slice()))
    }

    /// Row [param row] is in the middle of a throw: its stage, the view it holds, the slot to draw again, and the ticks
    /// it began and was cooked from. [method import_row] clears it, so call this after.
    #[func]
    pub(crate) fn import_throw(
        &mut self,
        row: i64,
        stage: i64,
        view: Vector2,
        back: i64,
        at: i64,
        cook_from: i64,
    ) -> bool {
        crate::calls::hit("GSSimBotTable.import_throw");
        let throw = Throw {
            stage,
            view: (view.x, view.y),
            back,
            at,
            cook_from,
        };
        usize::try_from(row).is_ok_and(|r| self.table.import_throw(r, throw))
    }

    /// What [method act] presses for an intent: [param ints] are the move button of each of the 8 intent bits, the
    /// fire button of each, the attack button, and the move and fire buttons a coast repeats; a throw is cooked for
    /// [param cook_sec] and given up after [param give_up_sec].
    #[func]
    pub(crate) fn set_rules(
        &mut self,
        ints: PackedInt64Array,
        cook_sec: f64,
        give_up_sec: f64,
    ) -> bool {
        crate::calls::hit("GSSimBotTable.set_rules");
        let v = ints.as_slice();
        if v.len() != RULE_INTS {
            return false;
        }
        self.rules = Rules {
            move_map: std::array::from_fn(|k| v[k] as i32),
            fire_map: std::array::from_fn(|k| v[8 + k] as i32),
            attack: v[16],
            held: (v[17], v[18]),
            sprint: self.rules.sprint,
            cook_sec,
            give_up_sec,
        };
        true
    }

    /// The move button [method act] adds for a bot that moves with nothing else to do: not shooting, walking or
    /// throwing, and with no person engaged (API 159). 0, the default, adds none; put it in the coast's move buttons
    /// too.
    #[func]
    pub(crate) fn set_sprint(&mut self, button: i64) {
        crate::calls::hit("GSSimBotTable.set_sprint");
        self.rules.sprint = button;
    }

    /// Turns what the brains want into commands and closes their thinks, under [method set_rules]. [param ints] holds
    /// `row, flags, intent bits, slot in hand, gun wanted, seed` per bot and [param floats] `yaw, pitch, stick x, stick
    /// y, body yaw, body pitch, turn limit`; flags as in [method finish_tiered] (32: this bot has a row in [param
    /// recoil], used if its trigger is down; 4 is worked out here), plus 1024 alive with an arsenal, 2048 has a
    /// throwable, 4096 switching weapons, 8192 still has the slot from before its throw. [param shared] is the idle
    /// floor, the engaged floor and the throwables' slot. Returns `stick x, stick y, yaw, pitch, buttons, slot, fire
    /// buttons, fire yaw, fire pitch, every, body period, 1 when it coasts` per bot, then `index, stage, view yaw, view
    /// pitch, slot from before, began at, cooked from` per bot whose throw is or was under way; empty, with an error
    /// logged and nothing taken, when they do not line up.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn act(
        &mut self,
        tick: i64,
        tick_rate: f64,
        ints: PackedInt64Array,
        floats: PackedFloat64Array,
        at: PackedVector3Array,
        recoil: PackedFloat64Array,
        mut tier: Gd<GSSimThinkTier>,
        shared: PackedInt64Array,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotTable.act");
        let mut tier = tier.bind_mut();
        let beats = Beats::Tiers(tier.tier_mut());
        self.pressed(
            (tick, tick_rate),
            &ints,
            &floats,
            &at,
            &recoil,
            beats,
            &shared,
        )
    }

    /// [method act] with no tiers: a bot thinks every [param every] ticks while no live enemy is within [param reach]
    /// metres, else every tick. [param ids], [param positions], [param flags] and [param teams] are the contact table's
    /// columns (flag 1: alive; team 0 fights everybody).
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn act_flat(
        &mut self,
        tick: i64,
        tick_rate: f64,
        ints: PackedInt64Array,
        floats: PackedFloat64Array,
        at: PackedVector3Array,
        recoil: PackedFloat64Array,
        every: i64,
        reach: f64,
        shared: PackedInt64Array,
        ids: PackedInt64Array,
        positions: PackedVector3Array,
        flags: PackedInt32Array,
        teams: PackedInt32Array,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotTable.act_flat");
        let crowd = Crowd {
            ids: ids.as_slice(),
            at: positions.as_slice(),
            flags: flags.as_slice(),
            teams: teams.as_slice(),
        };
        let far: Vec<bool> = ints
            .as_slice()
            .as_chunks::<ACT_INTS>()
            .0
            .iter()
            .zip(at.as_slice())
            .map(|(i, &at)| {
                let id = usize::try_from(i[0]).ok().and_then(|r| self.table.id(r));
                every > 1 && id.is_some_and(|id| !crowd.enemy_near(id, at, reach * reach))
            })
            .collect();
        let beats = Beats::Flat { every, far: &far };
        self.pressed(
            (tick, tick_rate),
            &ints,
            &floats,
            &at,
            &recoil,
            beats,
            &shared,
        )
    }

    /// Bot [param id] as 17 values: every, last think tick, view from (2), view to (2), stick (2), yaw, pitch,
    /// buttons, slot, fire buttons, fire yaw, fire pitch, recoil yaw, recoil pitch; empty when it is not here.
    #[func]
    pub(crate) fn export_bot(&self, id: i64) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotTable.export_bot");
        self.table
            .export(id)
            .map_or_else(PackedFloat64Array::new, |s: [f64; STATE_LEN]| {
                PackedFloat64Array::from(s.as_slice())
            })
    }

    /// Row [param row] thinks every tick until its next decision (its brain went).
    #[func]
    pub(crate) fn stop(&mut self, row: i64) -> bool {
        crate::calls::hit("GSSimBotTable.stop");
        usize::try_from(row).is_ok_and(|r| self.table.stop(r))
    }

    /// Who coasts at [param tick] and who thinks: `[coasting count, firing count, coasting rows..., firing rows...,
    /// then row, recoil yaw, recoil pitch per thinking row]`. Bots in [param woken] always think; nobody coasts unless
    /// [param coasting]; a firing row coasts with a bit of [param attack] held.
    #[func]
    pub(crate) fn begin(
        &mut self,
        tick: i64,
        coasting: bool,
        woken: PackedInt32Array,
        attack: i64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotTable.begin");
        let split = self.table.begin(tick, coasting, &wide(&woken), attack);
        let mut out = Vec::with_capacity(2 + split.coast.len() * 2 + split.think.len() * 3);
        out.push(split.coast.len() as f64);
        out.push(split.firing.len() as f64);
        out.extend(split.coast.iter().chain(&split.firing).map(|&r| r as f64));
        for &r in &split.think {
            let comp = self.table.comp(r);
            out.extend([r as f64, comp.0 as f64, comp.1 as f64]);
        }
        PackedFloat64Array::from(out.as_slice())
    }

    /// The commands of the bots [method begin] let coast, in its order: `yaw, pitch, buttons, fire buttons` each, then
    /// `index, stick x, stick y, slot, fire yaw, fire pitch` for those whose held command is new since their think.
    /// [param recoil] holds an 18-value row (see gs-sim-weapon's `recoil_preview`) per row of [param firing]. Empty,
    /// with an error logged, when they do not line up.
    #[func]
    pub(crate) fn coast(
        &mut self,
        tick: i64,
        tick_rate: f64,
        firing: PackedInt32Array,
        recoil: PackedFloat64Array,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotTable.coast");
        let (f, r) = (firing.as_slice(), recoil.as_slice());
        let turns: Vec<(usize, f32, f32)> = f
            .iter()
            .zip(offsets(r, tick, tick_rate))
            .map(|(&row, (up, left))| (row as usize, up, left))
            .collect();
        let made = if r.len() == f.len() * PREVIEW_LEN {
            self.table.coast(tick, &turns)
        } else {
            None
        };
        let Some(made) = made else {
            godot_error!(
                "GSSimBotTable.coast: firing rows {:?} and {} recoil values do not line up",
                f,
                r.len()
            );
            return PackedFloat64Array::new();
        };
        #[cfg(all(feature = "motor", feature = "players", feature = "events"))]
        self.tell(made.iter().map(|(b, row)| (*row, b.fire_buttons, b.slot)));
        let mut out = Vec::with_capacity(made.len() * 10);
        for (b, _) in &made {
            out.extend([b.yaw, b.pitch, b.buttons as f64, b.fire_buttons as f64]);
        }
        for (k, (b, _)) in made.iter().enumerate().filter(|(_, (b, _))| b.fresh) {
            out.extend([
                k as f64,
                b.stick.0 as f64,
                b.stick.1 as f64,
                b.slot as f64,
                b.fire_yaw,
                b.fire_pitch,
            ]);
        }
        PackedFloat64Array::from(out.as_slice())
    }

    /// [method finish] for bots on [param tier]'s schedule: a row with flag 64 takes its period and whether it coasts
    /// from the tier (flags 128 engaged, 256 idle, 512 cannot coast), at [param at] with [param seeds] and the idle and
    /// engaged floors, one per decision. Returns [method finish]'s answer, then `every, body period` per bot.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn finish_tiered(
        &mut self,
        tick: i64,
        tick_rate: f64,
        ints: PackedInt64Array,
        floats: PackedFloat64Array,
        move_mask: i64,
        fire_mask: i64,
        recoil: PackedFloat64Array,
        mut tier: Gd<GSSimThinkTier>,
        at: PackedVector3Array,
        seeds: PackedInt64Array,
        floor: i64,
        floor_engaged: i64,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotTable.finish_tiered");
        let mut rows = ints.to_vec();
        let at: Vec<_> = at.as_slice().iter().map(v3).collect();
        let plans = self.table.tiers(
            tier.bind_mut().tier_mut(),
            tick,
            &mut rows,
            &at,
            seeds.as_slice(),
            (floor, floor_engaged),
        );
        let Some(plans) = plans else {
            godot_error!(
                "GSSimBotTable.finish_tiered: {} ints, {} positions and {} seeds do not line up",
                rows.len(),
                at.len(),
                seeds.len()
            );
            return PackedFloat64Array::new();
        };
        let rows = PackedInt64Array::from(rows.as_slice());
        let mut out = self.finish(tick, tick_rate, rows, floats, move_mask, fire_mask, recoil);
        if !out.is_empty() {
            for (every, body) in plans {
                out.push(every as f64);
                out.push(body as f64);
            }
        }
        out
    }

    /// Takes the decisions of the bots that thought. [param ints] holds `row, flags, every, buttons, slot, fire
    /// buttons` per bot and [param floats] `stick x, stick y, yaw, pitch, fire yaw, fire pitch, body yaw, body pitch,
    /// turn limit`; flags: 1 coasts, 2 limits the turn after a gap, 4 holds a throw's view, 8 keeps only the buttons in
    /// [param move_mask] and [param fire_mask], 16 keeps none, 32 takes the next 18-value row of [param recoil].
    /// Returns `yaw, pitch, yaw before recoil, pitch before recoil, 1 when the turn was limited` per bot; empty, with an
    /// error logged and nothing taken, when they do not line up.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn finish(
        &mut self,
        tick: i64,
        tick_rate: f64,
        ints: PackedInt64Array,
        floats: PackedFloat64Array,
        move_mask: i64,
        fire_mask: i64,
        recoil: PackedFloat64Array,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimBotTable.finish");
        let r = recoil.as_slice();
        let turns: Vec<(f32, f32)> = offsets(r, tick, tick_rate).collect();
        let made = if r.len().is_multiple_of(PREVIEW_LEN) {
            self.table.finish(
                tick,
                ints.as_slice(),
                floats.as_slice(),
                (move_mask, fire_mask),
                &turns,
            )
        } else {
            None
        };
        let Some(made) = made else {
            godot_error!(
                "GSSimBotTable.finish: {} ints, {} floats and {} recoil values do not line up",
                ints.len(),
                floats.len(),
                r.len()
            );
            return PackedFloat64Array::new();
        };
        let mut out = Vec::with_capacity(made.len() * 5);
        for m in &made {
            let limited = if m.limited { 1.0 } else { 0.0 };
            out.extend([m.yaw, m.pitch, m.view.0, m.view.1, limited]);
        }
        PackedFloat64Array::from(out.as_slice())
    }
}
