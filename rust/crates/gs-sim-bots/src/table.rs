//! The resident bot table: what every bot of a match carries from one tick to the next, owned here rather than by the
//! game's script objects: its beat (the ticks its last think covers), the view it turns through, the command it holds
//! and the recoil its aim was last turned against. The script hands a decision over once, when a brain thinks
//! ([`BotTable::finish`]); the ticks in between are worked from here ([`BotTable::begin`], [`BotTable::coast`]). The
//! arithmetic is FC's `FcBots._schedule_beat`, `_coast` and `recoil_turn`, in the same precision.

use crate::Vec3;
use crate::coast::{coast_view, turn};
use crate::decide::{Presses, Rules, Throw, Want, presses};
use crate::tier::Tier;
use std::collections::HashMap;

/// How often the bots of a [`BotTable::decide`] think.
pub enum Beats<'a> {
    /// By distance and view, see [`Tier`].
    Tiers(&'a mut Tier),
    /// Every `every` ticks where `far`, every tick elsewhere, see [`BotTable::flat`].
    Flat { every: i64, far: &'a [bool] },
}

/// The decision starts a coast: its turn is spread over the beat.
pub const COASTS: i64 = 1;
/// A think after skipped ticks is held to one tick's turn.
pub const LIMITS: i64 = 2;
/// The aim is held for a throw: the trigger's view follows a limited turn.
pub const THROWS: i64 = 4;
/// The held command keeps only the buttons of the masks given to [`BotTable::finish`].
pub const MASKED: i64 = 8;
/// The held command keeps no button at all (a dead bot).
pub const RELEASED: i64 = 16;
/// The decision takes one of the recoil offsets, in order.
pub const RECOILS: i64 = 32;
/// The row's beat comes from the think tier ([`BotTable::tiers`]), with these inputs.
pub const TIERED: i64 = 64;
pub const ENGAGED: i64 = 128;
pub const IDLE: i64 = 256;
/// A ride or a throw in hand: the bot does not coast.
pub const ROOTED: i64 = 512;

/// Values per bot in [`BotTable::export`] and [`BotTable::import`].
pub const STATE_LEN: usize = 17;
/// Integers per decision: row, flags, every, buttons, slot, fire buttons.
pub const DECISION_INTS: usize = 6;
/// Floats per decision: move x and y, yaw, pitch, fire yaw, fire pitch, body yaw, body pitch, turn limit.
pub const DECISION_FLOATS: usize = 9;

/// One bot between ticks.
#[derive(Clone, Debug, PartialEq)]
pub struct Bot {
    /// Ticks the last think covers; 0 or 1 when the bot thinks every tick.
    pub every: i64,
    /// Tick of the last think, negative for none.
    pub last_think: i64,
    pub from: (f32, f32),
    pub to: (f32, f32),
    pub stick: (f32, f32),
    pub yaw: f64,
    pub pitch: f64,
    pub buttons: i64,
    pub slot: i64,
    pub fire_buttons: i64,
    pub fire_yaw: f64,
    pub fire_pitch: f64,
    /// Yaw and pitch the last command was turned back by against recoil.
    pub comp: (f32, f32),
    /// The held command has not been handed out since it was made.
    pub fresh: bool,
    /// The grenade throw under way ([`BotTable::decide`] moves it on).
    pub throw: Throw,
}

impl Default for Bot {
    fn default() -> Self {
        Bot {
            every: 0,
            last_think: -1,
            from: (0.0, 0.0),
            to: (0.0, 0.0),
            stick: (0.0, 0.0),
            yaw: 0.0,
            pitch: 0.0,
            buttons: 0,
            slot: 0,
            fire_buttons: 0,
            fire_yaw: 0.0,
            fire_pitch: 0.0,
            comp: (0.0, 0.0),
            fresh: true,
            throw: Throw::default(),
        }
    }
}

/// One bot's think as [`BotTable::decide`] takes it.
#[derive(Clone, Copy, Debug)]
pub struct Decision {
    pub row: usize,
    pub want: Want,
    /// The flags above, without [`COASTS`], [`THROWS`] and what a throw decides ([`ROOTED`]).
    pub flags: i64,
    pub at: Vec3,
    pub seed: i64,
    pub body: (f64, f64),
    pub rate: f64,
    /// The (pitch, yaw) recoil turn if the trigger is down.
    pub recoil: Option<(f32, f32)>,
}

/// What [`BotTable::decide`] made of one think.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Decided {
    /// The command to hand out, its view turned for this tick.
    pub presses: Presses,
    pub every: i64,
    pub coasts: bool,
    pub body_every: i64,
    /// The throw, when one was or is under way.
    pub throw: Option<Throw>,
}

/// What every decision of a tick shares.
pub struct Tick<'a> {
    pub tick: i64,
    pub rate: f64,
    pub rules: &'a Rules,
    /// The slot throwables are in.
    pub thrown: i64,
    /// Think floors: idle, engaged.
    pub floors: (i64, i64),
}

/// One tick's split of the table: rows that coast, those of them holding the trigger, and rows that think.
#[derive(Default, Debug, PartialEq)]
pub struct Split {
    pub coast: Vec<usize>,
    pub firing: Vec<usize>,
    pub think: Vec<usize>,
}

/// What a decision comes out as: the view to command, that view before recoil, and whether the turn was limited.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Made {
    pub yaw: f64,
    pub pitch: f64,
    pub view: (f64, f64),
    pub limited: bool,
}

/// Every bot of a match, a row each, in the order of the last [`BotTable::roster`].
#[derive(Default)]
pub struct BotTable {
    ids: Vec<i64>,
    row_of: HashMap<i64, usize>,
    bots: Vec<Bot>,
    coasting: Vec<usize>,
}

#[inline]
fn clampf(v: f64, lo: f64, hi: f64) -> f64 {
    if v < lo {
        lo
    } else if v > hi {
        hi
    } else {
        v
    }
}

impl BotTable {
    pub fn len(&self) -> usize {
        self.bots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bots.is_empty()
    }

    /// The bot of row `row`, if there is one.
    pub fn id(&self, row: usize) -> Option<i64> {
        self.ids.get(row).copied().filter(|&id| id >= 0)
    }

    /// The rows are `ids` from now on. A bot already here keeps its state; one that is not listed is forgotten; a
    /// negative id is a row with no bot, which never coasts.
    pub fn roster(&mut self, ids: &[i64]) {
        let mut bots = Vec::with_capacity(ids.len());
        for id in ids {
            let kept = if *id < 0 {
                None
            } else {
                self.row_of
                    .remove(id)
                    .map(|r| std::mem::take(&mut self.bots[r]))
            };
            bots.push(kept.unwrap_or_default());
        }
        self.bots = bots;
        self.ids = ids.to_vec();
        self.row_of.clear();
        for (r, id) in ids.iter().enumerate() {
            if *id >= 0 {
                self.row_of.insert(*id, r);
            }
        }
        self.coasting.clear();
    }

    pub fn bot(&self, id: i64) -> Option<&Bot> {
        self.row_of.get(&id).map(|r| &self.bots[*r])
    }

    /// Row `row` as `v` says (see [`BotTable::export`]); false when the row or the length is wrong.
    pub fn import(&mut self, row: usize, v: &[f64]) -> bool {
        if row >= self.bots.len() || v.len() != STATE_LEN {
            return false;
        }
        self.bots[row] = Bot {
            every: v[0] as i64,
            last_think: v[1] as i64,
            from: (v[2] as f32, v[3] as f32),
            to: (v[4] as f32, v[5] as f32),
            stick: (v[6] as f32, v[7] as f32),
            yaw: v[8],
            pitch: v[9],
            buttons: v[10] as i64,
            slot: v[11] as i64,
            fire_buttons: v[12] as i64,
            fire_yaw: v[13],
            fire_pitch: v[14],
            comp: (v[15] as f32, v[16] as f32),
            fresh: true,
            throw: Throw::default(),
        };
        true
    }

    /// Row `row` is in the middle of `throw`; false when there is no such row.
    pub fn import_throw(&mut self, row: usize, throw: Throw) -> bool {
        self.bots.get_mut(row).map(|b| b.throw = throw).is_some()
    }

    /// Bot `id` as [`STATE_LEN`] values: every, last think, from, to, stick, yaw, pitch, buttons, slot, fire buttons,
    /// fire yaw, fire pitch, recoil yaw, recoil pitch.
    pub fn export(&self, id: i64) -> Option<[f64; STATE_LEN]> {
        let b = self.bot(id)?;
        Some([
            b.every as f64,
            b.last_think as f64,
            b.from.0 as f64,
            b.from.1 as f64,
            b.to.0 as f64,
            b.to.1 as f64,
            b.stick.0 as f64,
            b.stick.1 as f64,
            b.yaw,
            b.pitch,
            b.buttons as f64,
            b.slot as f64,
            b.fire_buttons as f64,
            b.fire_yaw,
            b.fire_pitch,
            b.comp.0 as f64,
            b.comp.1 as f64,
        ])
    }

    /// The think tiers of this tick's decisions, before [`BotTable::finish`]: each row with [`TIERED`] takes its
    /// period from `tier` (engaged floor when [`ENGAGED`]) into its `every`, and [`COASTS`] when the period is above 1
    /// and it is not [`ROOTED`]; without that, [`MASKED`] and [`RELEASED`] go. `at`, `seeds` and the (idle, engaged)
    /// `floors` are the tier's inputs. Returns (every, body period) per decision, (0, 0) for a row without the flag;
    /// `None`, with `ints` as they were, when the arrays do not line up.
    pub fn tiers(
        &self,
        tier: &mut Tier,
        tick: i64,
        ints: &mut [i64],
        at: &[Vec3],
        seeds: &[i64],
        floors: (i64, i64),
    ) -> Option<Vec<(i64, i64)>> {
        let n = ints.len() / DECISION_INTS;
        if ints.len() != n * DECISION_INTS
            || at.len() != n
            || seeds.len() != n
            || ints
                .as_chunks::<DECISION_INTS>()
                .0
                .iter()
                .any(|i| i[0] < 0 || i[0] as usize >= self.ids.len())
        {
            return None;
        }
        let rows = ints.as_chunks_mut::<DECISION_INTS>().0;
        let mut out = Vec::with_capacity(n);
        for (k, i) in rows.iter_mut().enumerate() {
            let flags = i[1];
            if flags & TIERED == 0 {
                out.push((0, 0));
                continue;
            }
            let engaged = flags & ENGAGED != 0;
            let coastable = flags & ROOTED == 0;
            let s = tier.schedule(
                self.ids[i[0] as usize],
                at[k],
                engaged,
                flags & IDLE != 0,
                tick,
                seeds[k],
                if engaged { floors.1 } else { floors.0 },
                coastable,
            );
            i[2] = s.every;
            i[1] = if s.every > 1 && coastable {
                flags | COASTS
            } else {
                flags & !(COASTS | MASKED | RELEASED)
            };
            out.push((s.every, s.body));
        }
        Some(out)
    }

    /// The beat of each decision with no tiers: every `every` ticks for a bot with nobody near (`far`), every tick for
    /// the rest. Only an idle one that holds nothing and is on its own beat may coast. `None` as [`BotTable::tiers`].
    pub fn flat(
        &self,
        every: i64,
        far: &[bool],
        tick: i64,
        ints: &mut [i64],
        seeds: &[i64],
    ) -> Option<Vec<(i64, i64)>> {
        let (rows, rest) = ints.as_chunks_mut::<DECISION_INTS>();
        if !rest.is_empty()
            || far.len() != rows.len()
            || seeds.len() != rows.len()
            || rows
                .iter()
                .any(|i| i[0] < 0 || i[0] as usize >= self.ids.len())
        {
            return None;
        }
        let mut out = Vec::with_capacity(rows.len());
        for ((i, &far), &seed) in rows.iter_mut().zip(far).zip(seeds) {
            let e = if far { every.max(1) } else { 1 };
            let free =
                i[1] & IDLE != 0 && i[1] & (ROOTED | RELEASED) == 0 && i[3] == 0 && i[5] == 0;
            let coasts = e > 1 && free && (tick + seed) % e == 0;
            i[1] &= !(COASTS | MASKED | RELEASED);
            if coasts {
                i[1] |= COASTS;
            }
            i[2] = e;
            out.push((e, 1));
        }
        Some(out)
    }

    /// Row `row` thinks every tick until its next decision.
    pub fn stop(&mut self, row: usize) -> bool {
        match self.bots.get_mut(row) {
            Some(b) => {
                b.every = 0;
                true
            }
            None => false,
        }
    }

    /// Splits the rows at `tick`. Bots in `woken` think whatever their beat says (an id not here is ignored), and
    /// nobody coasts unless `coasting`. A coasting row's recoil turn is cleared for [`BotTable::coast`]; `firing` are
    /// the coasting rows whose held trigger has a bit of `attack`.
    pub fn begin(&mut self, tick: i64, coasting: bool, woken: &[i64], attack: i64) -> Split {
        let mut held = vec![!coasting; self.bots.len()];
        for id in woken {
            if let Some(&r) = self.row_of.get(id) {
                held[r] = true;
            }
        }
        let mut out = Split::default();
        for (r, b) in self.bots.iter_mut().enumerate() {
            let gap = tick - b.last_think;
            if held[r] || b.every <= 1 || b.last_think < 0 || gap <= 0 || gap >= b.every {
                out.think.push(r);
                continue;
            }
            b.comp = (0.0, 0.0);
            out.coast.push(r);
            if b.fire_buttons & attack != 0 {
                out.firing.push(r);
            }
        }
        self.coasting.clone_from(&out.coast);
        out
    }

    /// The commands of the bots the last [`BotTable::begin`] let coast at `tick`, in its order: the view carried on
    /// along the turn, then turned back by the `recoil` (row, pitch, yaw) given for it. A bot whose command has not
    /// been handed out since its think has `fresh` set, once. `None`, with nothing changed, when a recoil row is not
    /// one of them.
    pub fn coast(&mut self, tick: i64, recoil: &[(usize, f32, f32)]) -> Option<Vec<(Bot, usize)>> {
        if recoil
            .iter()
            .any(|(r, _, _)| self.coasting.binary_search(r).is_err())
        {
            return None;
        }
        for &(r, pitch, yaw) in recoil {
            self.bots[r].comp = (yaw, pitch);
        }
        let mut out = Vec::with_capacity(self.coasting.len());
        for &r in &self.coasting {
            let b = &mut self.bots[r];
            (b.yaw, b.pitch) = coast_view(b.from, b.to, tick - b.last_think, b.every);
            let mut made = b.clone();
            made.yaw -= b.comp.0 as f64;
            made.pitch -= b.comp.1 as f64;
            b.fresh = false;
            out.push((made, r));
        }
        Some(out)
    }

    /// Takes the decisions of the bots that thought at `tick` ([`DECISION_INTS`] and [`DECISION_FLOATS`] values each,
    /// see the flags above): the beat, the command to hold, and the view for this tick. `offsets` holds a (pitch, yaw)
    /// per decision with [`RECOILS`]. `None`, with nothing changed, when the arrays do not line up.
    pub fn finish(
        &mut self,
        tick: i64,
        ints: &[i64],
        floats: &[f64],
        masks: (i64, i64),
        offsets: &[(f32, f32)],
    ) -> Option<Vec<Made>> {
        let n = ints.len() / DECISION_INTS;
        let (rows, _) = ints.as_chunks::<DECISION_INTS>();
        let (vals, _) = floats.as_chunks::<DECISION_FLOATS>();
        if ints.len() != n * DECISION_INTS
            || floats.len() != n * DECISION_FLOATS
            || rows
                .iter()
                .any(|i| i[0] < 0 || i[0] as usize >= self.bots.len())
            || rows.iter().filter(|i| i[1] & RECOILS != 0).count() != offsets.len()
        {
            return None;
        }
        let mut offsets = offsets.iter();
        let mut out = Vec::with_capacity(n);
        for (i, v) in rows.iter().zip(vals) {
            let b = &mut self.bots[i[0] as usize];
            let (flags, every) = (i[1], i[2].max(1));
            let (mut yaw, mut pitch) = (v[2], v[3]);
            let (mut fire_yaw, mut fire_pitch) = (v[4], v[5]);
            let body = (v[6] as f32, v[7] as f32);
            let (bx, by) = (body.0 as f64, body.1 as f64);
            let mut limited = false;
            if flags & COASTS != 0 {
                b.to = (yaw as f32, pitch as f32);
                b.from = body;
                yaw = bx + turn(bx, b.to.0 as f64) / every as f64;
                pitch = by + (b.to.1 as f64 - by) / every as f64;
            } else if flags & LIMITS != 0 && b.last_think >= 0 && tick - b.last_think > 1 {
                let rate = v[8];
                yaw = bx + clampf(turn(bx, yaw), -rate, rate);
                pitch = by + clampf(pitch - by, -rate, rate);
                limited = true;
                if flags & THROWS != 0 {
                    // The script keeps the held view as a Vector2.
                    fire_yaw = yaw;
                    fire_pitch = pitch;
                }
            }
            let (move_mask, fire_mask) = if flags & RELEASED != 0 {
                (0, 0)
            } else if flags & MASKED != 0 {
                masks
            } else {
                (-1, -1)
            };
            b.every = if flags & COASTS != 0 { every } else { 0 };
            b.last_think = tick;
            b.stick = (v[0] as f32, v[1] as f32);
            (b.yaw, b.pitch) = (yaw, pitch);
            b.buttons = i[3] & move_mask;
            b.slot = i[4];
            b.fire_buttons = i[5] & fire_mask;
            (b.fire_yaw, b.fire_pitch) = (fire_yaw, fire_pitch);
            b.fresh = true;
            b.comp = (0.0, 0.0);
            if flags & RECOILS != 0
                && let Some(&(up, left)) = offsets.next()
            {
                b.comp = (left, up);
            }
            out.push(Made {
                yaw: yaw - b.comp.0 as f64,
                pitch: pitch - b.comp.1 as f64,
                view: (yaw, pitch),
                limited,
            });
        }
        Some(out)
    }

    /// Closes the thinks of this tick from what the brains want: each intent into presses (see [`presses`]), its beat
    /// from `beats`, then [`BotTable::finish`]. `None`, with nothing changed, when a decision's row is not here.
    pub fn decide(
        &mut self,
        t: &Tick,
        beats: Beats,
        decisions: &[Decision],
    ) -> Option<Vec<Decided>> {
        if decisions.iter().any(|d| d.row >= self.bots.len()) {
            return None;
        }
        let n = decisions.len();
        let mut out = Vec::with_capacity(n);
        let mut ints = Vec::with_capacity(n * DECISION_INTS);
        let mut floats = Vec::with_capacity(n * DECISION_FLOATS);
        let mut offsets = Vec::new();
        for d in decisions {
            let b = &mut self.bots[d.row];
            let was = b.throw.stage;
            let p = presses(&d.want, &mut b.throw, t.rules, t.tick, t.rate, t.thrown);
            let mut flags = d.flags;
            if b.throw.stage != 0 {
                flags |= ROOTED;
            }
            if b.throw.holds_view() {
                flags |= THROWS;
            }
            if let Some(turn) = d.recoil
                && p.fire_buttons & t.rules.attack != 0
            {
                flags |= RECOILS;
                offsets.push(turn);
            }
            ints.extend([d.row as i64, flags, 0, p.buttons, p.slot, p.fire_buttons]);
            floats.extend([p.stick.0 as f64, p.stick.1 as f64, p.yaw, p.pitch]);
            floats.extend([p.fire_yaw, p.fire_pitch, d.body.0, d.body.1, d.rate]);
            out.push(Decided {
                presses: p,
                every: 0,
                coasts: false,
                body_every: 1,
                throw: (was != 0 || b.throw.stage != 0).then_some(b.throw),
            });
        }
        let at: Vec<Vec3> = decisions.iter().map(|d| d.at).collect();
        let seeds: Vec<i64> = decisions.iter().map(|d| d.seed).collect();
        let plans = match beats {
            Beats::Tiers(tier) => self.tiers(tier, t.tick, &mut ints, &at, &seeds, t.floors)?,
            Beats::Flat { every, far } => self.flat(every, far, t.tick, &mut ints, &seeds)?,
        };
        let made = self.finish(t.tick, &ints, &floats, t.rules.held, &offsets)?;
        for (k, o) in out.iter_mut().enumerate() {
            let (m, flags) = (&made[k], ints[k * DECISION_INTS + 1]);
            (o.presses.yaw, o.presses.pitch) = (m.yaw, m.pitch);
            (o.every, o.body_every) = plans[k];
            o.coasts = flags & COASTS != 0;
            if m.limited && flags & THROWS != 0 {
                // A throw that starts on a held-back turn keeps that view.
                let b = &mut self.bots[decisions[k].row];
                b.throw.view = (m.view.0 as f32, m.view.1 as f32);
                o.throw = Some(b.throw);
                (o.presses.fire_yaw, o.presses.fire_pitch) = m.view;
            }
        }
        Some(out)
    }

    /// The recoil turn of row `row`'s last command (yaw, pitch).
    pub fn comp(&self, row: usize) -> (f32, f32) {
        self.bots.get(row).map_or((0.0, 0.0), |b| b.comp)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MASKS: (i64, i64) = (0b10, 0b01);

    fn decide(row: i64, flags: i64, every: i64, buttons: i64, fire: i64) -> [i64; 6] {
        [row, flags, every, buttons, 3, fire]
    }

    fn view(yaw: f64, pitch: f64, body: (f64, f64)) -> [f64; 9] {
        [0.5, -0.5, yaw, pitch, yaw, pitch, body.0, body.1, 2.0]
    }

    fn table(n: i64) -> BotTable {
        let mut t = BotTable::default();
        t.roster(&(0..n).map(|i| 100 + i).collect::<Vec<_>>());
        t
    }

    #[test]
    fn a_new_bot_thinks_and_a_coast_runs_its_beat() {
        let mut t = table(2);
        assert_eq!(t.begin(5, true, &[], 1).think, vec![0, 1]);
        let ints = decide(0, COASTS, 4, 0, 0);
        let made = t
            .finish(5, &ints, &view(10.0, 20.0, (350.0, 0.0)), MASKS, &[])
            .unwrap();
        assert_eq!((made[0].yaw, made[0].pitch), (355.0, 5.0));
        for (tick, yaw, pitch) in [(6, 360.0, 10.0), (7, 365.0, 15.0), (8, 370.0, 20.0)] {
            let s = t.begin(tick, true, &[], 1);
            assert_eq!((s.coast, s.think), (vec![0], vec![1]));
            let got = t.coast(tick, &[]).unwrap();
            assert_eq!((got[0].0.yaw, got[0].0.pitch), (yaw, pitch));
            assert_eq!(got[0].0.fresh, tick == 6);
            assert_eq!((got[0].0.slot, got[0].0.stick), (3, (0.5, -0.5)));
        }
        assert_eq!(t.begin(9, true, &[], 1).think, vec![0, 1]);
    }

    /// A coast of no beats would divide its turn by 0: it lands on the view at once and thinks next tick.
    #[test]
    fn a_coast_without_beats_lands_at_once() {
        for every in [0, -3, 1] {
            let mut t = table(1);
            let ints = decide(0, COASTS, every, 0, 0);
            for body in [(350.0, 0.0), (10.0, 20.0)] {
                let made = t
                    .finish(5, &ints, &view(10.0, 20.0, body), MASKS, &[])
                    .unwrap();
                assert_eq!((made[0].yaw.rem_euclid(360.0), made[0].pitch), (10.0, 20.0));
            }
            assert_eq!(t.begin(6, true, &[], 1).think, vec![0], "every {every}");
        }
    }

    #[test]
    fn woken_stopped_and_switched_off_bots_think() {
        let mut t = table(1);
        let ints = decide(0, COASTS, 8, 0, 0);
        t.finish(1, &ints, &view(1.0, 1.0, (0.0, 0.0)), MASKS, &[])
            .unwrap();
        assert_eq!(t.begin(2, true, &[7, 100], 1).think, vec![0]);
        assert_eq!(t.begin(2, false, &[], 1).think, vec![0]);
        assert_eq!(t.begin(2, true, &[7], 1).coast, vec![0]);
        assert!(t.stop(0) && !t.stop(1));
        assert_eq!(t.begin(3, true, &[], 1).think, vec![0]);
    }

    #[test]
    fn a_think_after_a_gap_is_limited_and_a_throw_holds_that_view() {
        let mut t = table(1);
        let ints = decide(0, LIMITS | THROWS, 1, 0, 0);
        let v = view(40.0, -30.0, (0.0, 0.0));
        let first = t.finish(1, &ints, &v, MASKS, &[]).unwrap()[0];
        assert_eq!((first.view, first.limited), ((40.0, -30.0), false));
        let next = t.finish(2, &ints, &v, MASKS, &[]).unwrap()[0];
        assert!(!next.limited);
        let late = t.finish(5, &ints, &v, MASKS, &[]).unwrap()[0];
        assert_eq!((late.view, late.limited), ((2.0, -2.0), true));
        assert_eq!(t.bot(100).unwrap().fire_yaw, 2.0);
    }

    #[test]
    fn held_buttons_are_masked_and_the_trigger_is_reported() {
        let mut t = table(3);
        let mut ints = decide(0, COASTS | MASKED, 4, 0b11, 0b11).to_vec();
        ints.extend(decide(1, COASTS | MASKED | RELEASED, 4, 0b11, 0b11));
        ints.extend(decide(2, COASTS, 4, 0b11, 0b10));
        let v = view(0.0, 0.0, (0.0, 0.0)).repeat(3);
        t.finish(1, &ints, &v, MASKS, &[]).unwrap();
        let s = t.begin(2, true, &[], 1);
        assert_eq!((s.coast, s.firing), (vec![0, 1, 2], vec![0]));
        let got = t.coast(2, &[]).unwrap();
        let held: Vec<_> = got
            .iter()
            .map(|(b, _)| (b.buttons, b.fire_buttons))
            .collect();
        assert_eq!(held, vec![(0b10, 0b01), (0, 0), (0b11, 0b10)]);
    }

    #[test]
    fn recoil_turns_the_command_but_not_the_held_view() {
        let mut t = table(1);
        let ints = decide(0, COASTS | RECOILS, 4, 0, 1);
        let v = view(8.0, 4.0, (0.0, 0.0));
        let made = t.finish(1, &ints, &v, MASKS, &[(0.5, 0.25)]).unwrap()[0];
        assert_eq!((made.yaw, made.pitch, made.view), (1.75, 0.5, (2.0, 1.0)));
        assert_eq!(t.comp(0), (0.25, 0.5));
        assert_eq!(t.begin(2, true, &[], 1).firing, vec![0]);
        assert_eq!(t.comp(0), (0.0, 0.0));
        let got = t.coast(2, &[(0, 1.0, 2.0)]).unwrap();
        assert_eq!((got[0].0.yaw, got[0].0.pitch), (2.0, 1.0));
        assert_eq!(t.bot(100).unwrap().yaw, 4.0);
        assert_eq!(t.comp(0), (2.0, 1.0));
        t.begin(3, true, &[], 1);
        assert_eq!(t.coast(3, &[]).unwrap()[0].0.yaw, 6.0);
    }

    #[test]
    fn the_roster_moves_state_with_its_bot() {
        let mut t = table(3);
        let ints = decide(2, COASTS, 6, 0, 0);
        t.finish(1, &ints, &view(6.0, 0.0, (0.0, 0.0)), MASKS, &[])
            .unwrap();
        let kept = t.bot(102).unwrap().clone();
        t.roster(&[102, -1, 100]);
        assert_eq!(t.bot(102), Some(&kept));
        assert_eq!((t.len(), t.bot(101)), (3, None));
        assert_eq!(t.begin(2, true, &[], 1).coast, vec![0]);
        t.roster(&[100]);
        t.roster(&[102]);
        assert_eq!(t.bot(102), Some(&Bot::default()));
    }

    #[test]
    fn export_and_import_round_trip() {
        let mut t = table(2);
        let ints = decide(0, COASTS | RECOILS, 6, 5, 9);
        t.finish(
            7,
            &ints,
            &view(33.3, -4.4, (1.1, 2.2)),
            MASKS,
            &[(0.1, 0.2)],
        )
        .unwrap();
        let state = t.export(100).unwrap();
        assert!(t.import(1, &state));
        assert_eq!(t.bot(101), t.bot(100));
        assert!(!t.import(2, &state) && !t.import(0, &state[1..]));
        assert!(t.export(5).is_none());
    }

    #[test]
    fn flat_beats_slow_the_far_and_coast_the_idle_only() {
        let t = table(4);
        let mut ints: Vec<i64> = [
            decide(0, IDLE, 0, 0, 0),
            decide(1, IDLE, 0, 0, 0),
            decide(2, IDLE | ROOTED, 0, 0, 0),
            decide(3, IDLE, 0, 1, 0),
        ]
        .concat();
        let far = [true, false, true, true];
        let plans = t.flat(2, &far, 4, &mut ints, &[0; 4]).unwrap();
        assert_eq!(plans, [(2, 1), (1, 1), (2, 1), (2, 1)]);
        let coasts: Vec<bool> = ints.chunks(6).map(|i| i[1] & COASTS != 0).collect();
        assert_eq!(coasts, [true, false, false, false]);
        assert_eq!(t.flat(2, &far[..3], 4, &mut ints, &[0; 4]), None);
    }

    #[test]
    fn tiers_set_the_beat_and_coasting_of_their_rows_only() {
        let mut t = table(3);
        let mut tier = Tier::default();
        let far = Vec3::new(500.0, 0.0, 0.0);
        tier.begin(
            32,
            &[Vec3::default()],
            &[Vec3::new(0.0, 0.0, -1.0)],
            &[],
            &[],
        );
        let mut ints = decide(0, TIERED | MASKED, 1, 0, 0).to_vec();
        ints.extend(decide(1, TIERED | ROOTED | MASKED | RELEASED, 1, 0, 0));
        ints.extend(decide(2, 0, 7, 0, 0));
        let got = t
            .tiers(&mut tier, 8, &mut ints, &[far; 3], &[0; 3], (1, 1))
            .unwrap();
        assert_eq!(got.iter().map(|g| g.0).collect::<Vec<_>>(), [4, 4, 0]);
        assert_eq!((ints[1], ints[2]), (TIERED | MASKED | COASTS, 4));
        assert_eq!((ints[7], ints[13], ints[14]), (TIERED | ROOTED, 0, 7));
        let v = view(0.0, 0.0, (0.0, 0.0)).repeat(3);
        t.finish(8, &ints, &v, MASKS, &[]).unwrap();
        assert_eq!(t.begin(9, true, &[], 1).coast, vec![0]);
        assert!(
            t.tiers(&mut tier, 9, &mut ints, &[far], &[0], (1, 1))
                .is_none()
        );
    }

    #[test]
    fn a_decision_becomes_a_held_command_and_a_throw_keeps_its_bot_from_coasting() {
        let rules = Rules {
            move_map: [0, 2, 1, 8, 32, 0, 0, 0],
            fire_map: [1, 0, 0, 0, 0, 0, 8, 0],
            attack: 1,
            held: (14, 1),
            sprint: 0,
            cook_sec: 0.3,
            give_up_sec: 2.5,
        };
        let tick = |tick| Tick {
            tick,
            rate: 60.0,
            rules: &rules,
            thrown: 4,
            floors: (4, 1),
        };
        let one = |bits| Decision {
            row: 0,
            want: Want {
                yaw: 10.0,
                stick: (0.0, -1.0),
                bits,
                flags: crate::decide::ABLE | crate::decide::ARMED,
                slot: 1,
                ..Want::default()
            },
            flags: LIMITS,
            at: Vec3::default(),
            seed: 0,
            body: (0.0, 0.0),
            rate: 2.0,
            recoil: Some((1.0, 0.5)),
        };
        let mut t = table(1);
        let mut tier = Tier::default();
        let d = t
            .decide(&tick(0), Beats::Tiers(&mut tier), &[one(1 | 2)])
            .unwrap()[0];
        assert_eq!((d.presses.buttons, d.presses.fire_buttons), (2, 1));
        assert_eq!((d.presses.yaw, d.presses.fire_yaw), (9.5, 10.0));
        assert_eq!(d.throw, None);
        // A throw after a gap: no recoil without the trigger, and it keeps the held-back view.
        let d = t
            .decide(&tick(3), Beats::Tiers(&mut tier), &[one(32)])
            .unwrap()[0];
        assert_eq!((d.presses.slot, d.presses.fire_buttons), (4, 0));
        assert_eq!(
            (d.presses.yaw, d.presses.fire_yaw, d.coasts),
            (2.0, 2.0, false)
        );
        assert_eq!(d.throw.map(|t| (t.stage, t.view)), Some((1, (2.0, 0.0))));
        // The command keeps the turn as worked; only the throw's own view is an f32.
        let mut fine = one(32);
        fine.rate = 2.1;
        let mut t = table(1);
        t.decide(&tick(0), Beats::Tiers(&mut tier), &[one(0)])
            .unwrap();
        let d = t
            .decide(&tick(3), Beats::Tiers(&mut tier), &[fine])
            .unwrap()[0];
        assert_eq!((d.presses.yaw, d.presses.fire_yaw), (2.1, 2.1));
        assert_eq!(d.throw.map(|t| t.view), Some((2.1, 0.0)));
        let mut stray = one(0);
        stray.row = 1;
        assert_eq!(t.decide(&tick(4), Beats::Tiers(&mut tier), &[stray]), None);
    }

    #[test]
    fn misaligned_input_changes_nothing() {
        let mut t = table(1);
        let v = view(1.0, 1.0, (0.0, 0.0));
        for bad in [decide(1, 0, 1, 0, 0), decide(-1, 0, 1, 0, 0)] {
            assert!(t.finish(1, &bad, &v, MASKS, &[]).is_none());
        }
        let ints = decide(0, RECOILS, 1, 0, 0);
        assert!(t.finish(1, &ints, &v, MASKS, &[]).is_none());
        assert!(t.finish(1, &ints, &v[1..], MASKS, &[(0.0, 0.0)]).is_none());
        assert!(t.finish(1, &ints[1..], &v, MASKS, &[]).is_none());
        t.begin(1, true, &[], 1);
        assert!(t.coast(1, &[(0, 0.0, 0.0)]).is_none());
        assert_eq!(t.bot(100), Some(&Bot::default()));
    }
}
