//! `GSSimRigIdle`: the idle and cooling tick of every weapon rig a server carries, one call for all of them.

use super::arsenal;
use crate::names::{held, names, read, write};
use crate::stock::Stock;
use godot::builtin::AnyDictionary;
use godot::prelude::*;

/// `Role.SERVER`, `GSWeaponDef.Fire.CHARGE`, `GSWeaponCommand.BUTTON_ATTACK`.
const SERVER: i64 = 2;
const CHARGE: i64 = 3;
const ATTACK: i64 = 1;
/// Nine posture floats and the still flag.
const ROW: usize = 10;
const HOOKS: &[&str] = &[
    "_idle_before",
    "_idle_after",
    "_cool_before",
    "_cool_after",
    "_notice_holster",
    "_notice_switch_end",
    "_advance_charge",
    "_update_presentation",
    "_keep_previous",
];
static AW: Stock = Stock::new("aw_weapon_rig.gd", HOOKS);
static ZEE: Stock = Stock::new("zee_weapon_rig.gd", HOOKS);

names!(Keys {
    arsenal, role, _view, _last_tick, _was_switching, _switch_started, _ads_move, _ads_progress, _aim_ticks,
    _charge_started, _trigger_down, _previous_command, ads_rules, _def_row_from, set_def_row,
    _idle_before, _idle_after, _cool_before, _cool_after, _notice_holster, _keep_previous,
    _switch_done_tick, id, params, fire_mode, buttons, slot, yaw, pitch,
});

thread_local! {
    static KEYS: Keys = Keys::default();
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

fn step(
    mut rig: Gd<Object>,
    command: Gd<Object>,
    tick: i64,
    cooling: bool,
    row: &[f64],
    gate: bool,
    k: &Keys,
) -> Option<Gd<Object>> {
    if read::<i64>(&rig, &k.role) != SERVER {
        return None;
    }
    let a = held::<Object>(&rig, &k.arsenal)?;
    let (out, def) = arsenal::row_step(a.clone(), cooling, tick, row, gate)?;
    write(&mut rig, &k._last_tick, tick);
    let aw = AW.extends(&rig);
    let stock = if aw { AW.own(&rig) == 0 } else { ZEE.extends(&rig) && ZEE.own(&rig) == 0 };
    if !stock || held::<Object>(&rig, &k._view).is_some() {
        let (before, after) = if cooling {
            (&k._cool_before, &k._cool_after)
        } else {
            (&k._idle_before, &k._idle_after)
        };
        rig.call(before, &[tick.to_variant()]);
        rig.call(after, &[command.to_variant(), tick.to_variant()]);
        return Some(out);
    }
    switching(&mut rig, &a, tick, k);
    write(&mut rig, &k._ads_move, 1.0_f64);
    write(&mut rig, &k._ads_progress, 0.0_f64);
    write(&mut rig, &k._aim_ticks, 0_i64);
    if aw && cooling {
        aim_row(&rig, &def, k);
    }
    let buttons = read::<i64>(&command, &k.buttons);
    let down = buttons & ATTACK != 0;
    charge(&mut rig, &a, &def, aw, down, tick, k);
    if aw {
        write(&mut rig, &k._trigger_down, cooling || down);
    }
    keep(&mut rig, &command, buttons, aw, cooling, k);
    Some(out)
}

/// `_notice_holster` on the tick a switch starts, `_notice_switch_end` on the one it is over.
fn switching(rig: &mut Gd<Object>, a: &Gd<Object>, tick: i64, k: &Keys) {
    let now = read::<i64>(a, &k._switch_done_tick) >= 0;
    let was = read::<bool>(rig, &k._was_switching);
    if now && !was {
        rig.call(&k._notice_holster, &[tick.to_variant()]);
    } else if now != was {
        write(rig, &k._was_switching, now);
    }
    if !now && read::<i64>(rig, &k._switch_started) >= 0 {
        write(rig, &k._switch_started, -1_i64);
    }
}

/// Hands the aim rules the held weapon's own row when it is not the one they have.
fn aim_row(rig: &Gd<Object>, def: &Gd<Object>, k: &Keys) {
    let Some(mut rules) = held::<Object>(rig, &k.ads_rules) else {
        return;
    };
    let id = def.get(&k.id);
    let ads = entry(def, &k.params, &"ads".to_variant()).unwrap_or_default();
    let have = entry(&rules, &k._def_row_from, &id.stringify().to_variant());
    if have.is_none_or(|h| h != ads) {
        rules.call(&k.set_def_row, &[id, ads]);
    }
}

/// The value of [param key] in the dictionary property [param name].
fn entry(of: &Gd<Object>, name: &StringName, key: &Variant) -> Option<Variant> {
    of.get(name).try_to::<AnyDictionary>().ok()?.get(key)
}

fn charge(rig: &mut Gd<Object>, a: &Gd<Object>, def: &Gd<Object>, aw: bool, down: bool, tick: i64, k: &Keys) {
    let charged = read::<i64>(def, &k.fire_mode) == CHARGE;
    let was = read::<i64>(rig, &k._charge_started);
    let now = match (charged, aw) {
        (false, _) => -1,
        (true, true) => read::<i64>(a, &k._charge_started),
        (true, false) if !down => -1,
        (true, false) if was < 0 => tick,
        _ => was,
    };
    if now != was {
        write(rig, &k._charge_started, now);
    }
}

/// `_keep_previous`: the command the next tick compares its edges with.
fn keep(rig: &mut Gd<Object>, command: &Gd<Object>, buttons: i64, aw: bool, cooling: bool, k: &Keys) {
    let previous = held::<Object>(rig, &k._previous_command);
    let slot = read::<i64>(command, &k.slot);
    let Some(mut previous) = previous.filter(|p| p != command) else {
        rig.call(&k._keep_previous, &[command.to_variant()]);
        return;
    };
    let (had, had_slot) = (read::<i64>(&previous, &k.buttons), read::<i64>(&previous, &k.slot));
    if !aw {
        if had != 0 || had_slot != slot {
            rig.call(&k._keep_previous, &[command.to_variant()]);
        }
        return;
    }
    if cooling || had != buttons || had_slot != slot {
        write(&mut previous, &k.slot, slot);
        write(&mut previous, &k.buttons, buttons);
        write(&mut previous, &k.yaw, read::<f64>(command, &k.yaw));
        write(&mut previous, &k.pitch, read::<f64>(command, &k.pitch));
    }
}
