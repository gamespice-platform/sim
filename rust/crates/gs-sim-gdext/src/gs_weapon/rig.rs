//! `GSSimRigIdle`: the idle and cooling tick of every weapon rig a server carries, one call for all of them.

use super::arsenal;
use super::picture::GSSimRigPicture;
use crate::names::{held, names, read, write};
use crate::stock::Stock;
use godot::builtin::AnyDictionary;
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
];
const NOTICE_HOLSTER: u32 = 1;
const NOTICE_SWITCH_END: u32 = 2;
const ADVANCE_CHARGE: u32 = 4;
const UPDATE_PRESENTATION: u32 = 8;
const KEEP_PREVIOUS: u32 = 16;
pub(super) static AW: Stock = Stock::new("aw_weapon_rig.gd", HOOKS);
pub(super) static ZEE: Stock = Stock::new("zee_weapon_rig.gd", HOOKS);

names!(Keys {
    arsenal, role, _view, _last_tick, _was_switching, _switch_started, _ads_move, _ads_progress, _aim_ticks,
    _charge_started, _trigger_down, _previous_command, ads_rules, _def_row_from, _def_src, set_def_row,
    _notice_holster, _notice_switch_end, _advance_charge, _update_presentation, _keep_previous, _show_sprint, _record_use, _replaying,
    _picture, _switch_done_tick, id, params, fire_mode, buttons, slot, yaw, pitch,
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
                    step(rig, command, *ticks.get(i)?, *cooling.get(i)? != 0, row, gate, k)
                })();
                outs.push(&out.map_or(Variant::nil(), |o| o.to_variant()));
            }
        });
        outs
    }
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

    /// The bookkeeping of a tick that cannot aim, before the arsenal's step.
    pub(super) fn before(&mut self, tick: i64) {
        if held::<Object>(&self.me, &self.k._view).is_some() {
            self.me.call(&self.k._show_sprint, &[tick.to_variant()]);
        }
        self.holster(tick);
        write(&mut self.me, &self.k._ads_move, 1.0_f64);
        write(&mut self.me, &self.k._ads_progress, 0.0_f64);
        write(&mut self.me, &self.k._aim_ticks, 0_i64);
    }

    /// The charge, the trigger and the picture after the arsenal's step.
    pub(super) fn settle(&mut self, command: &Gd<Object>, def: Option<&Gd<Object>>, tick: i64, lane: Lane) {
        let down = read::<i64>(command, &self.k.buttons) & ATTACK != 0;
        self.charge(command, def, down, tick);
        if self.aw {
            write(&mut self.me, &self.k._trigger_down, lane == Lane::Cooling || down);
        }
        let drawn = read::<i64>(&self.me, &self.k.role) != SERVER && !read::<bool>(&self.me, &self.k._replaying);
        if self.own & UPDATE_PRESENTATION != 0 {
            self.me.call(&self.k._update_presentation, &[tick.to_variant()]);
        } else if drawn && let Some(picture) = held::<GSSimRigPicture>(&self.me, &self.k._picture) {
            picture.bind().show(&self.me, &self.a, self.aw, tick);
        }
    }

    /// What a use or a bash leaves behind for the picture and the reload clock.
    pub(super) fn record(&mut self, outcome: &Gd<Object>) {
        self.me.call(&self.k._record_use, &[outcome.to_variant()]);
    }

    /// `_notice_holster`: the script starts the animation, every other tick only the flag can change.
    pub(super) fn holster(&mut self, tick: i64) {
        let now = read::<i64>(&self.a, &self.k._switch_done_tick) >= 0;
        let was = read::<bool>(&self.me, &self.k._was_switching);
        if self.own & NOTICE_HOLSTER != 0 || (now && !was) {
            self.me.call(&self.k._notice_holster, &[tick.to_variant()]);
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
            self.me.call(&k._advance_charge, &[command.to_variant(), tick.to_variant()]);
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
        let (buttons, slot) = (read::<i64>(command, &k.buttons), read::<i64>(command, &k.slot));
        let mut previous = match previous {
            Some(p)
                if lane == Lane::Idle
                    && read::<i64>(&p, &k.buttons) == if self.aw { buttons } else { 0 }
                    && read::<i64>(&p, &k.slot) == slot =>
            {
                return;
            }
            Some(p) if self.own & KEEP_PREVIOUS == 0 => p,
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
        rules.call(&k.set_def_row, &[id, ads]);
    }
}

/// The value of [param key] in the dictionary property [param name].
pub(super) fn entry(of: &Gd<Object>, name: &StringName, key: &Variant) -> Option<Variant> {
    of.get(name).try_to::<AnyDictionary>().ok()?.get(key)
}
