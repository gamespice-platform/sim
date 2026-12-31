//! `GSSimRigIdle`: the idle and cooling tick of every weapon rig a server carries, one call for all of them.

use super::arsenal;
use super::picture::GSSimRigPicture;
use crate::names::{held, names, read, write};
use crate::stock::Stock;
use godot::builtin::AnyDictionary;
use godot::classes::Script;
use godot::prelude::*;

/// `Role.SERVER`, `GSWeaponDef.Fire.CHARGE`, `GSWeaponCommand.BUTTON_ATTACK`.
pub(super) const SERVER: i64 = 2;
const CHARGE: i64 = 3;
pub(super) const ATTACK: i64 = 1;
/// Nine posture floats and the still flag.
const ROW: usize = 10;
/// What a rig's own class may still replace; the bits of `Rig::own`.
const HOOKS: &[&str] = &[
    "_notice_holster",
    "_notice_switch_end",
    "_advance_charge",
    "_update_presentation",
    "_keep_previous",
    "_show_sprint",
    "_sprint_rotation",
    "_record_use",
    "_context_for",
];
const NOTICE_HOLSTER: u32 = 1;
const NOTICE_SWITCH_END: u32 = 2;
const ADVANCE_CHARGE: u32 = 4;
const UPDATE_PRESENTATION: u32 = 8;
const KEEP_PREVIOUS: u32 = 16;
const SHOW_SPRINT: u32 = 32;
const SPRINT_ROTATION: u32 = 64;
const RECORD_USE: u32 = 128;
const CONTEXT_FOR: u32 = 256;
const CONTEXT: &str = "res://addons/gs_weapon/core/gs_weapon_context.gd";
pub(super) static AW: Stock = Stock::new("aw_weapon_rig.gd", HOOKS);
pub(super) static ZEE: Stock = Stock::new("zee_weapon_rig.gd", HOOKS);

names!(Keys {
    arsenal,
    role,
    _view,
    _last_tick,
    _was_switching,
    _switch_started,
    _ads_move,
    _ads_progress,
    _aim_ticks,
    _charge_started,
    _trigger_down,
    _previous_command,
    ads_rules,
    _def_row_from,
    _def_src,
    set_def_row,
    _notice_holster,
    _notice_switch_end,
    _advance_charge,
    _update_presentation,
    _keep_previous,
    _show_sprint,
    _record_use,
    _context_for,
    _player,
    _switch_deploying,
    _switch_ticks,
    holster_ticks,
    authored_tick_rate,
    tick_rate,
    authority,
    tick,
    new,
    _replaying,
    _picture,
    _switch_done_tick,
    id,
    params,
    fire_mode,
    buttons,
    slot,
    yaw,
    pitch,
    weapons,
    controller,
    state,
    _f,
    sprinting,
    simulate_idle_row,
});

thread_local! {
    pub(super) static KEYS: Keys = Keys::default();
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimRigIdle {}

#[godot_api]
impl GSSimRigIdle {
    /// Steps every rig of [param rigs] with its command and tick from its posture row in [param rows] ([param stride]
    /// floats each, at least ten). A row of [param cooling] that is not 0 is on its trigger's cooldown. Returns the
    /// arsenal outcome per rig; null means nothing was touched and the rig has to tick itself.
    #[allow(clippy::too_many_arguments)]
    #[func]
    fn run(
        &self,
        rigs: VarArray,
        commands: VarArray,
        ticks: PackedInt64Array,
        cooling: PackedByteArray,
        rows: PackedFloat64Array,
        stride: i64,
        gate: bool,
    ) -> VarArray {
        crate::calls::hit("GSSimRigIdle.run");
        let mut outs = VarArray::new();
        let (rows, ticks, cooling) = (rows.as_slice(), ticks.as_slice(), cooling.as_slice());
        let stride = stride.max(ROW as i64) as usize;
        KEYS.with(|k| {
            for (i, (rig, command)) in rigs.iter_shared().zip(commands.iter_shared()).enumerate() {
                let out = (|| {
                    let rig = rig.try_to::<Gd<Object>>().ok()?;
                    let command = command.try_to::<Gd<Object>>().ok()?;
                    let row = rows.get(i * stride..i * stride + ROW)?;
                    step(
                        rig,
                        command,
                        *ticks.get(i)?,
                        *cooling.get(i)? != 0,
                        row,
                        gate,
                        k,
                    )
                })();
                outs.push(&out.map_or(Variant::nil(), |o| o.to_variant()));
            }
        });
        outs
    }

    /// Steps the idle weapon of every player of [param players] (their `weapons` rig) with its command, from the
    /// posture its `controller.state` is in. A rig whose own script replaces part of the tick runs
    /// `simulate_idle_row` instead. Returns how many were stepped here.
    #[func]
    pub(crate) fn run_players(
        &self,
        players: VarArray,
        commands: VarArray,
        tick: i64,
        gate: bool,
    ) -> i64 {
        crate::calls::hit("GSSimRigIdle.run_players");
        let mut joined = 0;
        KEYS.with(|k| {
            for (player, command) in players.iter_shared().zip(commands.iter_shared()) {
                let (Ok(player), Ok(command)) = (
                    player.try_to::<Gd<Object>>(),
                    command.try_to::<Gd<Object>>(),
                ) else {
                    continue;
                };
                let Some(mut rig) = object(&player, &k.weapons) else {
                    continue;
                };
                let row = posture_row(&player, tick, k);
                if step(rig.clone(), command.clone(), tick, false, &row, gate, k).is_some() {
                    joined += 1;
                    continue;
                }
                let posture = PackedFloat64Array::from(&row[..ROW - 1]);
                rig.call(
                    &k.simulate_idle_row,
                    &[
                        command.to_variant(),
                        tick.to_variant(),
                        posture.to_variant(),
                        (row[ROW - 1] > 0.5).to_variant(),
                    ],
                );
            }
        });
        joined
    }

    /// The posture row [method run_players] steps [param player]'s weapon from: nine floats and the still flag.
    #[func]
    fn posture(player: Gd<Object>, tick: i64) -> PackedFloat64Array {
        crate::calls::hit("GSSimRigIdle.posture");
        KEYS.with(|k| PackedFloat64Array::from(&posture_row(&player, tick, k)[..]))
    }
}

/// The live object held in [param name], if any.
fn object(gd: &Gd<Object>, name: &StringName) -> Option<Gd<Object>> {
    gd.get(name).try_to::<Option<Gd<Object>>>().ok().flatten()
}

fn posture_row(player: &Gd<Object>, tick: i64, k: &Keys) -> [f64; ROW] {
    let state = object(player, &k.controller).and_then(|c| object(&c, &k.state));
    let Some(state) = state else {
        return posture(None, false, tick);
    };
    let columns = state.get(&k._f).try_to::<PackedFloat64Array>().ok();
    let sprinting = state.get(&k.sprinting).try_to::<bool>().unwrap_or(false);
    posture(columns.as_ref().map(|c| c.as_slice()), sprinting, tick)
}

/// The posture row of a first person state's columns ([param f], `GSFpsStateColumns`' layout). Without them the player
/// stands still in the row, but the still flag is off, so the tick is not skipped.
fn posture(f: Option<&[f64]>, sprinting: bool, tick: i64) -> [f64; ROW] {
    /// Where the columns hold the velocity's x and z, the mode (0 is on the ground), the slide's time and the crouch.
    const VX: usize = 3;
    const VZ: usize = 5;
    const MODE: usize = 9;
    const SLIDE: usize = 17;
    const CROUCH: usize = 30;
    let mut row = [0.0; ROW];
    row[7] = tick as f64;
    row[8] = -1.0;
    let Some(f) = f.filter(|f| f.len() > CROUCH) else {
        return row;
    };
    let flag = |on: bool| if on { 1.0 } else { 0.0 };
    let (x, z) = (f[VX] as f32, f[VZ] as f32);
    let (airborne, crouched, sliding) = (f[MODE] as i64 != 0, f[CROUCH] > 0.5, f[SLIDE] >= 0.0);
    row[0] = f64::from((x * x + z * z).sqrt());
    row[1] = flag(airborne);
    row[2] = flag(crouched);
    row[4] = flag(sliding);
    row[5] = flag(sprinting);
    row[9] = flag(x == 0.0 && z == 0.0 && !airborne && !crouched && !sprinting && !sliding);
    row
}

/// One rig while its tick runs.
pub(super) struct Rig<'a> {
    pub(super) me: Gd<Object>,
    pub(super) a: Gd<Object>,
    /// Whether it is an `AwWeaponRig`; the other pack tracks a charge from the trigger itself.
    pub(super) aw: bool,
    own: u32,
    k: &'a Keys,
}

/// Which tick the closing bookkeeping belongs to.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Lane {
    Idle,
    Cooling,
    Full,
}

impl<'a> Rig<'a> {
    pub(super) fn new(me: Gd<Object>, k: &'a Keys) -> Option<Self> {
        let a = held::<Object>(&me, &k.arsenal)?;
        let aw = AW.extends(&me);
        // A rig of neither pack answers every hook itself.
        let own = if aw {
            AW.own(&me)
        } else if ZEE.extends(&me) {
            ZEE.own(&me)
        } else {
            u32::MAX
        };
        Some(Self { me, a, aw, own, k })
    }

    /// Whether the sprint carry's turn is the stock table's, so the tick needs no script call for it.
    pub(super) fn stock_sprint_rotation(&self) -> bool {
        self.aw && self.own & SPRINT_ROTATION == 0
    }

    /// The bookkeeping of a tick that cannot aim, before the arsenal's step.
    pub(super) fn before(&mut self, tick: i64) {
        if held::<Object>(&self.me, &self.k._view).is_some() {
            if self.own & SHOW_SPRINT == 0 {
                super::rig_hooks::sprint(&self.me);
            } else {
                self.me.call(&self.k._show_sprint, &[tick.to_variant()]);
            }
        }
        self.holster(tick);
        write(&mut self.me, &self.k._ads_move, 1.0_f64);
        write(&mut self.me, &self.k._ads_progress, 0.0_f64);
        write(&mut self.me, &self.k._aim_ticks, 0_i64);
    }

    /// The charge, the trigger and the picture after the arsenal's step.
    pub(super) fn settle(
        &mut self,
        command: &Gd<Object>,
        def: Option<&Gd<Object>>,
        tick: i64,
        lane: Lane,
    ) {
        let down = read::<i64>(command, &self.k.buttons) & ATTACK != 0;
        self.charge(command, def, down, tick);
        if self.aw {
            write(
                &mut self.me,
                &self.k._trigger_down,
                lane == Lane::Cooling || down,
            );
        }
        let drawn = read::<i64>(&self.me, &self.k.role) != SERVER
            && !read::<bool>(&self.me, &self.k._replaying);
        if self.own & UPDATE_PRESENTATION != 0 {
            self.me
                .call(&self.k._update_presentation, &[tick.to_variant()]);
        } else if drawn && let Some(picture) = held::<GSSimRigPicture>(&self.me, &self.k._picture) {
            picture.bind().show(&self.me, &self.a, self.aw, tick);
        }
    }

    /// What a use or a bash leaves behind for the picture and the reload clock.
    pub(super) fn record(&mut self, outcome: &Gd<Object>) {
        if self.aw && self.own & RECORD_USE == 0 {
            super::record::record(&mut self.me, &self.a, outcome);
        } else {
            self.me.call(&self.k._record_use, &[outcome.to_variant()]);
        }
    }

    /// `_context_for`: a new context for [param tick], from the carrier when the rig has one.
    pub(super) fn context(&mut self, tick: i64) -> Option<Gd<Object>> {
        let k = self.k;
        if !self.aw || self.own & CONTEXT_FOR != 0 {
            let made = self.me.call(&k._context_for, &[tick.to_variant()]);
            return made.try_to().ok();
        }
        let mut class = try_load::<Script>(CONTEXT).ok()?.upcast::<Object>();
        let mut ctx = class.call(&k.new, &[]).try_to::<Gd<Object>>().ok()?;
        if let Some(player) = held::<Object>(&self.me, &k._player) {
            super::bridge::carrier(ctx.clone(), player);
        }
        write(&mut ctx, &k.tick, tick);
        write(&mut ctx, &k.authority, read::<bool>(&self.me, &k.authority));
        Some(ctx)
    }

    /// The first tick of a switch: the holster half of its animation starts.
    fn lower(&mut self, tick: i64) {
        let k = self.k;
        let carried = crate::held_slot::current_def(&self.a).try_to::<Option<Gd<Object>>>();
        let ticks = carried.ok().flatten().map_or(1, |def| {
            super::turn::scaled(
                read(&def, &k.holster_ticks),
                read(&def, &k.authored_tick_rate),
                read(&self.a, &k.tick_rate),
            )
        });
        write(&mut self.me, &k._switch_started, tick);
        write(&mut self.me, &k._switch_deploying, false);
        write(&mut self.me, &k._switch_ticks, ticks.max(1));
        write(&mut self.me, &k._was_switching, true);
    }

    /// `_notice_holster`: no signal announces a switch, so its first tick starts the animation.
    pub(super) fn holster(&mut self, tick: i64) {
        let now = read::<i64>(&self.a, &self.k._switch_done_tick) >= 0;
        let was = read::<bool>(&self.me, &self.k._was_switching);
        if self.own & NOTICE_HOLSTER != 0 || (now && !was && !self.aw) {
            self.me.call(&self.k._notice_holster, &[tick.to_variant()]);
        } else if now && !was {
            self.lower(tick);
        } else if now != was {
            write(&mut self.me, &self.k._was_switching, now);
        }
    }

    /// `_notice_switch_end`.
    pub(super) fn switch_over(&mut self) {
        if self.own & NOTICE_SWITCH_END != 0 {
            self.me.call(&self.k._notice_switch_end, &[]);
        } else if read::<i64>(&self.me, &self.k._switch_started) >= 0
            && read::<i64>(&self.a, &self.k._switch_done_tick) < 0
        {
            write(&mut self.me, &self.k._switch_started, -1_i64);
            write(&mut self.me, &self.k._was_switching, false);
        }
    }

    /// `_advance_charge`: when the weapon in hand began to charge, -1 for none.
    fn charge(&mut self, command: &Gd<Object>, def: Option<&Gd<Object>>, down: bool, tick: i64) {
        let k = self.k;
        if self.own & ADVANCE_CHARGE != 0 {
            self.me.call(
                &k._advance_charge,
                &[command.to_variant(), tick.to_variant()],
            );
            return;
        }
        let charged = def.is_some_and(|def| read::<i64>(def, &k.fire_mode) == CHARGE);
        let was = read::<i64>(&self.me, &k._charge_started);
        let now = match (charged, self.aw) {
            (false, _) => -1,
            (true, true) => read::<i64>(&self.a, &k._charge_started),
            (true, false) if !down => -1,
            (true, false) if was < 0 => tick,
            _ => was,
        };
        if now != was {
            write(&mut self.me, &k._charge_started, now);
        }
    }

    /// `_keep_previous`: the command the next tick compares its edges with. An idle tick is only read for its buttons
    /// and slot, so it copies when one of them differs (the other pack: when a button was down).
    pub(super) fn keep(&mut self, command: &Gd<Object>, lane: Lane) {
        let k = self.k;
        let previous = held::<Object>(&self.me, &k._previous_command).filter(|p| p != command);
        let (buttons, slot) = (
            read::<i64>(command, &k.buttons),
            read::<i64>(command, &k.slot),
        );
        let mut previous = match previous {
            Some(p)
                if lane == Lane::Idle
                    && read::<i64>(&p, &k.buttons) == if self.aw { buttons } else { 0 }
                    && read::<i64>(&p, &k.slot) == slot =>
            {
                return;
            }
            Some(p) if self.own & KEEP_PREVIOUS == 0 => p,
            None if self.aw && self.own & KEEP_PREVIOUS == 0 => {
                let copy = crate::command_copy::of(command);
                self.me.set(&k._previous_command, &copy);
                return;
            }
            _ => {
                self.me.call(&k._keep_previous, &[command.to_variant()]);
                return;
            }
        };
        write(&mut previous, &k.slot, slot);
        write(&mut previous, &k.buttons, buttons);
        write(&mut previous, &k.yaw, read::<f64>(command, &k.yaw));
        write(&mut previous, &k.pitch, read::<f64>(command, &k.pitch));
    }
}

/// Counts and shows a use of [param me]'s weapon as its own tick does.
pub(crate) fn record_use(me: Gd<Object>, outcome: &Gd<Object>) {
    KEYS.with(|k| {
        if let Some(mut rig) = Rig::new(me, k) {
            rig.record(outcome);
        }
    });
}

/// Leaves [param command] as the one [param me]'s next tick compares its edges with.
#[cfg(feature = "present")]
pub(crate) fn keep_command(me: Gd<Object>, command: &Gd<Object>) {
    KEYS.with(|k| {
        if let Some(mut rig) = Rig::new(me, k) {
            rig.keep(command, Lane::Full);
        }
    });
}

/// One rig's idle or cooling tick for a loop that already walks the players: its outcome, or `None` with the rig untouched.
#[cfg(all(feature = "motor", feature = "players", feature = "present"))]
pub(crate) fn idle_step(
    rig: Gd<Object>,
    command: Gd<Object>,
    tick: i64,
    cooling: bool,
    row: &[f64],
    gate: bool,
) -> Option<Gd<Object>> {
    KEYS.with(|k| step(rig, command, tick, cooling, row, gate, k))
}

fn step(
    me: Gd<Object>,
    command: Gd<Object>,
    tick: i64,
    cooling: bool,
    row: &[f64],
    gate: bool,
    k: &Keys,
) -> Option<Gd<Object>> {
    if read::<i64>(&me, &k.role) != SERVER {
        return None;
    }
    let mut rig = Rig::new(me, k)?;
    let (out, def) = arsenal::row_step(rig.a.clone(), cooling, tick, row, gate)?;
    write(&mut rig.me, &k._last_tick, tick);
    let lane = if cooling { Lane::Cooling } else { Lane::Idle };
    rig.before(tick);
    if rig.aw && cooling {
        aim_row(&rig.me, &def, true, k);
    }
    rig.switch_over();
    rig.settle(&command, Some(&def), tick, lane);
    rig.keep(&command, lane);
    Some(out)
}

/// Hands the aim rules the held weapon's own row when it is not the one they have.
pub(super) fn aim_row(rig: &Gd<Object>, def: &Gd<Object>, aw: bool, k: &Keys) {
    let Some(mut rules) = held::<Object>(rig, &k.ads_rules) else {
        return;
    };
    let id = def.get(&k.id);
    let ads = entry(def, &k.params, &"ads".to_variant()).unwrap_or_default();
    let from = if aw { &k._def_row_from } else { &k._def_src };
    let have = entry(&rules, from, &id.stringify().to_variant());
    if have.is_none_or(|h| h != ads) {
        if aw {
            super::ads::set_row(&rules, &id.to(), &ads)
        } else {
            rules.call(&k.set_def_row, &[id, ads]);
        }
    }
}

/// The value of [param key] in the dictionary property [param name].
pub(super) fn entry(of: &Gd<Object>, name: &StringName, key: &Variant) -> Option<Variant> {
    of.get(name).try_to::<AnyDictionary>().ok()?.get(key)
}

#[cfg(test)]
mod tests {
    use super::posture;

    #[test]
    fn a_posture_row_is_still_only_at_rest() {
        let mut f = [0.0; 40];
        f[17] = -1.0;
        assert_eq!(
            posture(Some(&f), false, 7),
            [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 7.0, -1.0, 1.0]
        );
        assert_eq!(posture(Some(&f), true, 7)[9], 0.0);
        f[3] = 3.0;
        f[5] = 4.0;
        f[9] = 1.0;
        assert_eq!(
            posture(Some(&f), false, 7),
            [5.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 7.0, -1.0, 0.0]
        );
        assert_eq!(posture(None, false, 7)[9], 0.0);
    }
}
