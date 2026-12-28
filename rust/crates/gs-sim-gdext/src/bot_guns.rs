//! What a bot's arsenal says about its throw and the gun it should hold, read from the script's own objects. Fatal
//! Contact's `fc_bot_guns.gd` (`gun_wanted`, `_has_throwable`) and `fc_bot_commands.gd` (`_push`) are the specification.
//! An object whose script is not the stock one [GunRules] names may override any of it, so it is never read here.

use crate::roster_tick::field;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;

/// Flags of a `GSSimBotTable.act` row that only an arsenal sets.
const ABLE: i64 = 1024;
const ARMED: i64 = 2048;
const SWITCHING: i64 = 4096;
const HAS_BACK: i64 = 8192;

macro_rules! names {
    ($($n:ident),* $(,)?) => {
        struct Names { $($n: StringName),* }
        impl Names {
            fn new() -> Self { Self { $($n: StringName::from(stringify!($n))),* } }
        }
    };
}

names! {
    script, _slots, _current, _switch_done_tick, _ammo, _pools, def, magazine, ammo_type, cost_per_use, infinite_reserve,
    tags, params, max_range, bot_min_range, contact, position,
}

/// The game's part of the choice, as data.
pub(crate) struct GunRules {
    k: Names,
    /// The stock scripts of an arsenal, a weapon slot, an ammo store and a weapon definition.
    stock: [InstanceId; 4],
    /// Per slot: 1 a primary or heavy, 2 a sidearm, 0 no gun.
    kinds: Vec<i32>,
    thrown: i64,
    /// Inside this many metres a gun tagged `scoped` does not suit.
    close: f64,
    scoped: StringName,
}

/// The parts of a weapon the choice reads.
struct Gun {
    pays: bool,
    range: f64,
    /// Inside this many metres the shot would catch the shooter (`params.bot_min_range`), 0 without one.
    min: f64,
    scoped: bool,
}

impl GunRules {
    pub(crate) fn new(
        stock: &AnyArray,
        kinds: &PackedInt32Array,
        thrown: i64,
        close: f64,
        scoped: StringName,
    ) -> Option<Self> {
        let id = |i: usize| stock.get(i)?.object_id_unchecked();
        Some(Self {
            k: Names::new(),
            stock: [id(0)?, id(1)?, id(2)?, id(3)?],
            kinds: kinds.to_vec(),
            thrown,
            close,
            scoped,
        })
    }

    fn stock(&self, obj: Gd<Object>, which: usize) -> Option<Gd<Object>> {
        (obj.get(&self.k.script).object_id_unchecked() == Some(self.stock[which])).then_some(obj)
    }

    /// `arsenal` with its slots, or `None` when the script has to read it.
    pub(crate) fn open(&self, arsenal: &Variant) -> Option<Carried<'_>> {
        let held = self.stock(arsenal.try_to().ok()?, 0)?;
        let ammo = self.stock(field(&held, &self.k._ammo)?, 2)?;
        Some(Carried {
            slots: field(&held, &self.k._slots)?,
            current: field(&held, &self.k._current)?,
            switching: field::<i64>(&held, &self.k._switch_done_tick)? >= 0,
            pools: field(&ammo, &self.k._pools)?,
            rules: self,
        })
    }

    fn kind(&self, slot: i64) -> Option<i32> {
        self.kinds.get(usize::try_from(slot).ok()?).copied()
    }

    /// Metres from `me` to the contact `target` of the bots' world, -1 without one.
    pub(crate) fn dist(&self, world: &mut Gd<Object>, target: i64, me: Vector3) -> Option<f64> {
        if target < 0 {
            return Some(-1.0);
        }
        let seen = world.call(&self.k.contact, &[target.to_variant()]);
        if seen.is_nil() {
            return Some(-1.0);
        }
        let at: Vector3 = field(&seen.try_to().ok()?, &self.k.position)?;
        Some(f64::from(at.distance_to(me)))
    }
}

/// `GSWeaponDef.ticks_at`: a count written at `authored` ticks a second, at the `running` rate.
pub(crate) fn ticks_at(ticks: i64, running: i64, authored: i64) -> i64 {
    if ticks <= 0 || running <= 0 || authored <= 0 || running == authored {
        return ticks;
    }
    ((ticks as f64 * running as f64 / authored as f64).round() as i64).max(1)
}

/// One stock arsenal.
pub(crate) struct Carried<'a> {
    rules: &'a GunRules,
    slots: AnyDictionary,
    pools: AnyDictionary,
    pub(crate) current: i64,
    pub(crate) switching: bool,
}

impl Carried<'_> {
    /// The flags of a bot that throws: `back` is the slot it returns to while a throw is under way.
    pub(crate) fn throw_flags(&self, back: Option<i64>) -> Option<i64> {
        let mut flags = ABLE;
        if self.switching {
            flags |= SWITCHING;
        }
        match back {
            Some(slot) if self.slots.contains_key(&slot.to_variant()) => flags |= HAS_BACK,
            Some(_) => {}
            None if self.has_throwable()? => flags |= ARMED,
            None => {}
        }
        Some(flags)
    }

    /// The weapon in `slot` and its definition; the inner `None` is an empty slot.
    #[allow(clippy::type_complexity)]
    fn weapon(&self, slot: i64) -> Option<Option<(Gd<Object>, Gd<Object>)>> {
        let k = &self.rules.k;
        let Some(held) = self.slots.get(&slot.to_variant()).filter(|v| !v.is_nil()) else {
            return Some(None);
        };
        let held = self.rules.stock(held.try_to().ok()?, 1)?;
        let def = held.get(&k.def);
        if def.is_nil() {
            return Some(None);
        }
        let def = self.rules.stock(def.try_to().ok()?, 3)?;
        Some(Some((held, def)))
    }

    fn reserve_pays(&self, def: &Gd<Object>, cost: i64) -> Option<bool> {
        let pool = def.get(&self.rules.k.ammo_type);
        let have = match self.pools.get(&pool) {
            Some(v) => v.try_to::<i64>().ok()?,
            None => 0,
        };
        Some(have >= cost)
    }

    fn uses_ammo(&self, def: &Gd<Object>, cost: i64) -> Option<bool> {
        Some(cost > 0 && !field::<StringName>(def, &self.rules.k.ammo_type)?.is_empty())
    }

    fn has_throwable(&self) -> Option<bool> {
        let k = &self.rules.k;
        let Some((held, def)) = self.weapon(self.rules.thrown)? else {
            return Some(false);
        };
        let cost: i64 = field(&def, &k.cost_per_use)?;
        if !self.uses_ammo(&def, cost)? {
            return Some(true);
        }
        if field::<i64>(&def, &k.magazine)? > 0 {
            return Some(field::<i64>(&held, &k.magazine)? >= cost);
        }
        Some(field::<bool>(&def, &k.infinite_reserve)? || self.reserve_pays(&def, cost)?)
    }

    fn gun(&self, slot: i64) -> Option<Gun> {
        let k = &self.rules.k;
        let Some((held, def)) = self.weapon(slot)? else {
            return Some(Gun {
                pays: false,
                range: 0.0,
                min: 0.0,
                scoped: false,
            });
        };
        let cost: i64 = field(&def, &k.cost_per_use)?;
        let pays = !self.uses_ammo(&def, cost)?
            || field::<bool>(&def, &k.infinite_reserve)?
            || (field::<i64>(&def, &k.magazine)? > 0 && field::<i64>(&held, &k.magazine)? >= cost)
            || self.reserve_pays(&def, cost)?;
        let params = field::<AnyDictionary>(&def, &k.params)?;
        let metres = |name: &StringName, without: f64| match params.get(&name.to_variant()) {
            None => Some(without),
            Some(v) => v
                .try_to::<f64>()
                .or_else(|_| v.try_to::<i64>().map(|whole| whole as f64))
                .ok(),
        };
        let range = metres(&k.max_range, f64::INFINITY)?;
        let min = metres(&k.bot_min_range, 0.0)?;
        Some(Gun {
            pays,
            range,
            min,
            scoped: field::<AnyArray>(&def, &k.tags)?.contains(&self.rules.scoped.to_variant()),
        })
    }

    fn suits(&self, kind: i32, gun: &Gun, dist: f64) -> bool {
        kind != 0
            && gun.pays
            && (dist < 0.0
                || (dist <= gun.range
                    && dist >= gun.min
                    && (dist >= self.rules.close || !gun.scoped)))
    }

    /// The slot to draw against a target `dist` metres off (-1 for none), 0 for no change.
    pub(crate) fn wanted(&self, dist: f64) -> Option<i64> {
        let held = self.current;
        let kind = self.rules.kind(held)?;
        if kind != 0 && (dist >= 0.0 || kind != 2) && self.suits(kind, &self.gun(held)?, dist) {
            return Some(0);
        }
        let mut slots = Vec::with_capacity(self.slots.len());
        for key in self.slots.keys_array().iter_shared() {
            slots.push(key.try_to::<i64>().ok()?);
        }
        slots.sort_unstable();
        let mut best: Option<(i64, i32)> = None;
        let mut longest: Option<(i64, f64)> = None;
        for slot in slots {
            let kind = self.rules.kind(slot)?;
            if kind == 0 {
                continue;
            }
            let gun = self.gun(slot)?;
            if !gun.pays {
                continue;
            }
            if self.suits(kind, &gun, dist) && best.is_none_or(|(_, of)| kind < of) {
                best = Some((slot, kind));
            }
            let safe = dist < 0.0 || dist >= gun.min;
            if safe && longest.is_none_or(|(_, far)| gun.range > far) {
                longest = Some((slot, gun.range));
            }
        }
        // Nothing reaches: the longest gun at least gets the bot into the fight.
        let want = best.map(|b| b.0).or(longest.map(|l| l.0)).unwrap_or(0);
        Some(if want == held { 0 } else { want })
    }
}
