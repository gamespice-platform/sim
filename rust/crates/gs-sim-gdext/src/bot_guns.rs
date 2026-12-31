//! What a bot's arsenal says about its throw and the gun it should hold, read from the script's own objects.
//! An arsenal, ammo store or weapon whose script is not the stock one [GunRules] names may override any of it, so
//! that one is asked through its methods instead of its fields.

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
    tags, params, max_range, bot_min_range, contact, position, current_slot, is_switching, has_slot, slots, slot_at, ammo, has,
    uses_ammo, uses_magazine, has_tag,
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

    /// The slot throws come from, -1 for none.
    pub(crate) fn thrown(&self) -> i64 {
        self.thrown
    }

    fn is_stock(&self, obj: &Gd<Object>, which: usize) -> bool {
        obj.get(&self.k.script).object_id_unchecked() == Some(self.stock[which])
    }

    /// `arsenal` with its slots, or `None` when it is no arsenal.
    pub(crate) fn open(&self, arsenal: &Variant) -> Option<Carried<'_>> {
        let k = &self.k;
        let mut held: Gd<Object> = arsenal.try_to().ok()?;
        let plain = self.is_stock(&held, 0);
        let ammo: Gd<Object> = if plain {
            field(&held, &k._ammo)?
        } else {
            held.call(&k.ammo, &[]).try_to().ok()?
        };
        let pools = if self.is_stock(&ammo, 2) {
            Some(field(&ammo, &k._pools)?)
        } else {
            None
        };
        let (slots, current, switching) = if plain {
            let done: i64 = field(&held, &k._switch_done_tick)?;
            (
                Some(field(&held, &k._slots)?),
                field(&held, &k._current)?,
                done >= 0,
            )
        } else {
            (
                None,
                held.call(&k.current_slot, &[]).try_to().ok()?,
                held.call(&k.is_switching, &[]).try_to().ok()?,
            )
        };
        Some(Carried {
            rules: self,
            arsenal: held,
            ammo,
            slots,
            pools,
            current,
            switching,
        })
    }

    /// A slot past the table counts as a heavy one, as the game's ranks have it.
    fn kind(&self, slot: i64) -> i32 {
        usize::try_from(slot).map_or(0, |s| self.kinds.get(s).copied().unwrap_or(1))
    }

    /// Metres from `me` to the contact `target` of the bots' world, -1 without one.
    pub(crate) fn dist(&self, world: &mut Gd<Object>, target: i64, me: Vector3) -> Option<f64> {
        if target < 0 {
            return Some(-1.0);
        }
        #[cfg(feature = "motor")]
        let seen = if world
            .get_script()
            .is_some_and(|s| s.get_path().to_string().ends_with("/fc_bots_world.gd"))
            && let Ok(nav) = world
                .get("_ways")
                .try_to::<Gd<crate::fc_tick::bot_nav::GSSimFcBotNav>>()
        {
            nav.bind().contact(world.clone(), target)
        } else {
            world.call(&self.k.contact, &[target.to_variant()])
        };
        #[cfg(not(feature = "motor"))]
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

/// One arsenal. `slots` and `pools` are the stock objects' own tables; without them the object is asked.
pub(crate) struct Carried<'a> {
    rules: &'a GunRules,
    arsenal: Gd<Object>,
    ammo: Gd<Object>,
    slots: Option<AnyDictionary>,
    pools: Option<AnyDictionary>,
    pub(crate) current: i64,
    pub(crate) switching: bool,
}

impl Carried<'_> {
    fn has(&self, slot: i64) -> Option<bool> {
        match &self.slots {
            Some(slots) => Some(slots.contains_key(&slot.to_variant())),
            None => self
                .arsenal
                .clone()
                .call(&self.rules.k.has_slot, &[slot.to_variant()])
                .try_to()
                .ok(),
        }
    }

    /// The flags of a bot that throws: `back` is the slot it returns to while a throw is under way.
    pub(crate) fn throw_flags(&self, back: Option<i64>) -> Option<i64> {
        let mut flags = ABLE;
        if self.switching {
            flags |= SWITCHING;
        }
        match back {
            Some(slot) if self.has(slot)? => flags |= HAS_BACK,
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
        let slot = slot.to_variant();
        let held = match &self.slots {
            Some(slots) => slots.get(&slot).unwrap_or_default(),
            None => self.arsenal.clone().call(&k.slot_at, &[slot]),
        };
        if held.is_nil() {
            return Some(None);
        }
        let held: Gd<Object> = held.try_to().ok()?;
        let def = held.get(&k.def);
        if def.is_nil() {
            return Some(None);
        }
        Some(Some((held, def.try_to().ok()?)))
    }

    fn reserve_pays(&self, def: &Gd<Object>, cost: i64) -> Option<bool> {
        let k = &self.rules.k;
        let pool = def.get(&k.ammo_type);
        let Some(pools) = &self.pools else {
            let asked = [pool, cost.to_variant()];
            return self.ammo.clone().call(&k.has, &asked).try_to().ok();
        };
        let have = match pools.get(&pool) {
            Some(v) => v.try_to::<i64>().ok()?,
            None => 0,
        };
        Some(have >= cost)
    }

    fn uses_ammo(&self, def: &Gd<Object>, cost: i64) -> Option<bool> {
        let k = &self.rules.k;
        if !self.rules.is_stock(def, 3) {
            return def.clone().call(&k.uses_ammo, &[]).try_to().ok();
        }
        Some(cost > 0 && !field::<StringName>(def, &k.ammo_type)?.is_empty())
    }

    fn uses_magazine(&self, def: &Gd<Object>) -> Option<bool> {
        let k = &self.rules.k;
        if !self.rules.is_stock(def, 3) {
            return def.clone().call(&k.uses_magazine, &[]).try_to().ok();
        }
        Some(field::<i64>(def, &k.magazine)? > 0)
    }

    fn is_scoped(&self, def: &Gd<Object>) -> Option<bool> {
        let k = &self.rules.k;
        let tag = self.rules.scoped.to_variant();
        if !self.rules.is_stock(def, 3) {
            return def.clone().call(&k.has_tag, &[tag]).try_to().ok();
        }
        Some(field::<AnyArray>(def, &k.tags)?.contains(&tag))
    }

    /// The slots carried, in the arsenal's own order (ascending for a stock one).
    fn carried(&self) -> Option<Vec<i64>> {
        let keys = match &self.slots {
            Some(slots) => slots.keys_array(),
            None => self
                .arsenal
                .clone()
                .call(&self.rules.k.slots, &[])
                .try_to::<AnyArray>()
                .ok()?,
        };
        let mut out = Vec::with_capacity(keys.len());
        for key in keys.iter_shared() {
            out.push(key.try_to::<i64>().ok()?);
        }
        if self.slots.is_some() {
            out.sort_unstable();
        }
        Some(out)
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
        if self.uses_magazine(&def)? {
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
            || (self.uses_magazine(&def)? && field::<i64>(&held, &k.magazine)? >= cost)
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
            scoped: self.is_scoped(&def)?,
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
        let kind = self.rules.kind(held);
        if kind != 0 && (dist >= 0.0 || kind != 2) && self.suits(kind, &self.gun(held)?, dist) {
            return Some(0);
        }
        let mut best: Option<(i64, i32)> = None;
        let mut longest: Option<(i64, f64)> = None;
        for slot in self.carried()? {
            let kind = self.rules.kind(slot);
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
