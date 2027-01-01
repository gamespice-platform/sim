//! The idle tick of the weapon in a script arsenal's hand (gs-weapon's `GSWeaponArsenal.idle_tick`) from inside a native
//! loop: whether the stock hitscan's twin still has the numbers the script gave it is read here, the twin ticks the spread,
//! and the behaviour's fields are written back. `GSWeaponHitscan.idle_native` and `idle_native_took` are the specification.

use crate::course_tick::names;
use crate::roster_tick::{field, put};
use crate::stock::Stock;
use crate::weapon::GSSimWeaponSpread;
use godot::builtin::AnyDictionary;
use godot::prelude::*;

names! {
    // An arsenal and its slot.
    idle_tick, idle_native_took, spread_rules, crosshair_cone, tick_rate, _held_ticks, behaviour,
    // A hitscan behaviour, and what its twin was last given.
    idle_gate, state, def, _gate_revision, accuracy_revision, revision, _native, _native_def,
    _native_rate, _native_b, _native_b_rev, _native_rules, _native_rules_rev, _native_cone, _gate_ok, _gate_def_rev,
    _gate_class_gen, _class_gen, _plain, _steady, _shown, _shown_stale,
}

type Obj = Gd<Object>;

/// The arsenal, whose own class may tick an idle weapon its own way.
static ARSENAL: Stock = Stock::new("gs_weapon_arsenal.gd", &["idle_tick"]);

/// `GSWeaponHitscan.idle_native_took`'s answer for a tick that computed no cone, and the twin's for one it declined.
const RESTED: f64 = -2.0;
const DECLINED: f64 = -1.0;

pub(crate) struct Resting {
    k: Names,
}

impl Resting {
    pub(crate) fn new() -> Self {
        Self { k: Names::new() }
    }

    /// Ticks the weapon in [param slot] of [param arsenal], held as the nine values of [param posture] say (never
    /// settled, so the cone is always computed). False when its behaviour is no stock hitscan, or its twin is not up to
    /// date: that one ran the arsenal's whole `idle_tick`.
    pub(crate) fn tick(&self, arsenal: &mut Obj, slot: Obj, posture: &[f64; 9]) -> bool {
        let here = self.native(arsenal, &slot, posture).is_some();
        if !here {
            if ARSENAL.extends(arsenal) && ARSENAL.own(arsenal) == 0 {
                crate::gs_weapon::arsenal::idle(arsenal.clone());
            } else {
                arsenal.call(&self.k.idle_tick, &[]);
            }
        }
        here
    }

    fn native(&self, arsenal: &mut Obj, slot: &Obj, posture: &[f64; 9]) -> Option<()> {
        let k = &self.k;
        let mut b: Obj = field(slot, &k.behaviour)?;
        let twin = self.twin(arsenal, &mut b)?;
        let state: AnyDictionary = field(&b, &k.state)?;
        let shown = crate::any_dict::edit(state, |s| twin.bind().idle_on(s, posture, false));
        if shown == DECLINED {
            return None;
        }
        put(arsenal, &k._held_ticks, 0i64);
        put(&mut b, &k._shown_stale, shown == RESTED);
        if shown != RESTED {
            put(&mut b, &k._steady, false);
            put(&mut b, &k._shown, shown);
        }
        Some(())
    }

    /// Runs [param twin] on [param b]'s state for a posture row and writes the behaviour back; false when it declined
    /// (nothing changed).
    pub(crate) fn step(
        &self,
        twin: &Gd<GSSimWeaponSpread>,
        b: &mut Obj,
        row: &[f64],
        rest: bool,
    ) -> bool {
        let k = &self.k;
        let Some(state) = field::<AnyDictionary>(b, &k.state) else {
            return false;
        };
        let shown = crate::any_dict::edit(state, |s| twin.bind().idle_on(s, &row[..9], rest));
        if shown == DECLINED {
            return false;
        }
        if field::<i64>(b, &k._plain) == Some(1) {
            put(b, &k._shown_stale, shown == RESTED);
            if shown != RESTED {
                put(b, &k._steady, false);
                put(b, &k._shown, shown);
            }
        } else {
            b.call(&k.idle_native_took, &[shown.to_variant()]);
        }
        true
    }

    /// The twin of [param b] while it holds what the script would send it now. `_native_idle` is not asked: it only says
    /// whether the library has an idle tick, and stays unknown in a game that never calls `idle_row`.
    pub(crate) fn twin(&self, arsenal: &Obj, b: &mut Obj) -> Option<Gd<GSSimWeaponSpread>> {
        let k = &self.k;
        let int = |o: &Obj, name: &StringName| field::<i64>(o, name);
        let on = |o: &Obj, name: &StringName| field::<bool>(o, name);
        let revision = |o: &Obj, name: &StringName| field::<PackedInt64Array>(o, name)?.get(0);
        if int(b, &k.idle_gate)? != 1
            || !on(b, &k._gate_ok)?
            || int(b, &k._native_rate)? != int(arsenal, &k.tick_rate)?
            || int(b, &k._class_gen)? != int(b, &k._gate_class_gen)?
        {
            return None;
        }
        let def: Obj = field(b, &k.def)?;
        let sent: Obj = field(b, &k._native_def)?;
        let ballistics: Obj = field(b, &k._native_b)?;
        if def != sent
            || int(&def, &k._gate_revision)? != int(b, &k._gate_def_rev)?
            || revision(&ballistics, &k.accuracy_revision)? != int(b, &k._native_b_rev)?
        {
            return None;
        }
        let rules: Option<Obj> = field(arsenal, &k.spread_rules)?;
        let framed: Option<Obj> = field(b, &k._native_rules)?;
        let cone = rules.is_some() && on(arsenal, &k.crosshair_cone)?;
        if rules != framed || cone != on(b, &k._native_cone)? || (cone && on(b, &k._steady)?) {
            return None;
        }
        if let Some(rules) = &rules
            && revision(rules, &k.revision)? != int(b, &k._native_rules_rev)?
        {
            return None;
        }
        // Not known yet for a new weapon: asked once, and kept by the behaviour.
        let stock = match int(b, &k._plain)? {
            1 => true,
            n if n < 0 => {
                let plain = b.get_script().is_some_and(|script| {
                    script
                        .get_path()
                        .to_string()
                        .ends_with("/gs_weapon_hitscan.gd")
                });
                put(b, &k._plain, i64::from(plain));
                plain
            }
            _ => false,
        };
        if stock { field(b, &k._native) } else { None }
    }
}
