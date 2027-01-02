//! [method GSSimBotContacts.arm]: FC's `_arm_row` and `FcBotArms.loadout_of` for the weapon rows the last
//! [method GSSimBotContacts.gather] found moved: what each player carries, rated, onto its contact's `loadout`, then
//! every weapon in hand as [method GSSimBotContacts.fill_arms] writes it. Stock scripts are read by their members.

use super::GSSimBotContacts;
use super::gather::{Names, num, object};
use godot::builtin::{AnyDictionary, VarArray, VarDictionary};
use godot::classes::Script;
use godot::prelude::*;
use gs_sim_contacts::Arms;
use std::collections::HashMap;

/// `GSBotArms.loadout_of`'s slots, first and last.
const SLOTS: std::ops::RangeInclusive<i64> = 1..=9;

/// The members and methods read here, named once.
struct Words {
    slot_at: StringName,
    ammo: StringName,
    ammo_member: StringName,
    pools: StringName,
    count: StringName,
    def: StringName,
    magazine: StringName,
    infinite_reserve: StringName,
    ammo_type: StringName,
    reserve: StringName,
    reserve_max: StringName,
    reserve_cap: StringName,
    loadout: StringName,
}

impl Words {
    fn new() -> Self {
        Self {
            slot_at: "slot_at".into(),
            ammo: "ammo".into(),
            ammo_member: "_ammo".into(),
            pools: "_pools".into(),
            count: "count".into(),
            def: "def".into(),
            magazine: "magazine".into(),
            infinite_reserve: "infinite_reserve".into(),
            ammo_type: "ammo_type".into(),
            reserve: "reserve".into(),
            reserve_max: "reserve_max".into(),
            reserve_cap: "reserve_cap".into(),
            loadout: "loadout".into(),
        }
    }
}

/// One weapon row: the loadout, the arsenal and revision it was rated at, and the weapon in hand.
#[derive(Clone)]
struct Row {
    at: Option<(i64, i64)>,
    loadout: VarDictionary,
    arms: Arms,
}

/// What [method GSSimBotContacts.arm] keeps between calls.
#[derive(Default)]
pub(super) struct Armed {
    words: Option<Words>,
    rows: Vec<Row>,
    /// Each definition's interned style class; the object is held so its id is never another's.
    classes: HashMap<InstanceId, (Gd<Object>, i32)>,
}

/// An arsenal as one row reads it: the stock one's slots and ammunition, or its methods.
struct Carried {
    arsenal: Gd<Object>,
    slots: Option<AnyDictionary>,
    ammo: Option<Gd<Object>>,
}

impl Carried {
    fn of(mut arsenal: Gd<Object>, plain: bool, k: &Names, w: &Words) -> Self {
        let slots = if plain {
            arsenal.get(&k.slots).try_to::<AnyDictionary>().ok()
        } else {
            None
        };
        let ammo = match slots {
            Some(_) => arsenal.get(&w.ammo_member),
            None => arsenal.call(&w.ammo, &[]),
        };
        Self {
            ammo: object(&ammo),
            arsenal,
            slots,
        }
    }

    fn slot(&mut self, slot: i64, w: &Words) -> Option<Gd<Object>> {
        let key = slot.to_variant();
        match &self.slots {
            Some(slots) => object(&slots.get(&key)?),
            None => object(&self.arsenal.call(&w.slot_at, &[key])),
        }
    }

    fn in_hand(&mut self, k: &Names) -> Option<Gd<Object>> {
        match &self.slots {
            Some(slots) => object(&slots.get(&self.arsenal.get(&k.current_slot))?),
            None => object(&crate::held_slot::current(&self.arsenal)),
        }
    }

    /// The rounds in reserve for `kind`; the stock arsenal's ammunition is read from its pools.
    fn reserve(&mut self, kind: &Variant, w: &Words) -> i64 {
        if kind
            .try_to_relaxed::<StringName>()
            .is_ok_and(|s| s.is_empty())
        {
            return 0;
        }
        let Some(ammo) = &mut self.ammo else {
            return 0;
        };
        if self.slots.is_some()
            && let Ok(pools) = ammo.get(&w.pools).try_to::<AnyDictionary>()
        {
            return pools.get(kind).map_or(0, |v| int(&v));
        }
        int(&ammo.call(&w.count, std::slice::from_ref(kind)))
    }
}

fn int(v: &Variant) -> i64 {
    num(v).map_or(0, |f| f as i64)
}

/// `{slot: {value, ammo}}` of what `held` carries, as `GSBotArms.loadout_of` builds it. `rated` holds this call's ratings.
fn loadout_of(
    held: &mut Carried,
    def_script: Option<InstanceId>,
    rate: &Callable,
    rated: &mut HashMap<InstanceId, Variant>,
    w: &Words,
) -> VarDictionary {
    let mut out = VarDictionary::new();
    for slot in SLOTS {
        let Some(row) = held.slot(slot, w) else {
            continue;
        };
        let Some(mut def) = object(&row.get(&w.def)) else {
            continue;
        };
        let value = rated
            .entry(def.instance_id())
            .or_insert_with(|| rate.call(&[def.to_variant()]))
            .clone();
        let mut left = 1.0;
        if !def.get(&w.infinite_reserve).booleanize() {
            let reserve = held.reserve(&def.get(&w.ammo_type), w);
            let stock =
                def_script.is_some() && def.get_script().map(|s| s.instance_id()) == def_script;
            let cap = if stock {
                match int(&def.get(&w.reserve_max)) {
                    max if max > 0 => max,
                    _ => int(&def.get(&w.reserve)),
                }
            } else {
                int(&def.call(&w.reserve_cap, &[]))
            };
            let full = (int(&def.get(&w.magazine)) + cap).max(1);
            left = ((int(&row.get(&w.magazine)) + reserve) as f64 / full as f64).clamp(0.0, 1.0);
        }
        let mut entry = VarDictionary::new();
        entry.set("value", &value);
        entry.set("ammo", left);
        out.set(slot, &entry);
    }
    out
}

#[godot_api(secondary)]
impl GSSimBotContacts {
    /// The weapon rows the last [method gather] with arms found moved (every row without [param changed_only]), worked
    /// out and written: each of [param players]' loadout, rated, onto its contact in [param contacts], then the weapons
    /// in hand as [method fill_arms] does. [param rate] answers a definition's worth, asked once per definition a call,
    /// and [param class_of] its style class, asked once. [param def_script]: the weapon definition whose
    /// `reserve_cap()` is read from its members; one of another script is asked. False when the arrays do not match
    /// or hold something that is no object: nothing is kept then.
    #[func]
    pub(crate) fn arm(
        &mut self,
        players: VarArray,
        contacts: VarArray,
        def_script: Option<Gd<Script>>,
        rate: Callable,
        class_of: Callable,
        changed_only: bool,
    ) -> bool {
        crate::calls::hit("GSSimBotContacts.arm");
        let mut armed = std::mem::take(&mut self.armed);
        let def_script = def_script.map(|s| s.instance_id());
        let done = self
            .arm_rows(
                &mut armed,
                (&players, &contacts),
                def_script,
                (&rate, &class_of),
                changed_only,
            )
            .is_some();
        if done {
            let arms: Vec<Arms> = armed.rows.iter().map(|r| r.arms).collect();
            self.armed = armed;
            return self.write_arms(&contacts, &arms, changed_only);
        }
        armed.rows.clear();
        self.armed = armed;
        self.arms_kept.clear();
        false
    }
}

impl GSSimBotContacts {
    /// Works out [method arm]'s rows and writes their loadouts; `None` when the arrays are not whole.
    fn arm_rows(
        &mut self,
        armed: &mut Armed,
        (players, contacts): (&VarArray, &VarArray),
        def_script: Option<InstanceId>,
        (rate, class_of): (&Callable, &Callable),
        changed_only: bool,
    ) -> Option<()> {
        let n = players.len();
        if contacts.len() != n {
            return None;
        }
        let w = armed.words.get_or_insert_with(Words::new);
        let kept = changed_only && armed.rows.len() == n;
        armed.rows.resize_with(n, || Row {
            at: None,
            loadout: VarDictionary::new(),
            arms: NO_ARMS,
        });
        self.gather.known.resize_with(n, Default::default);
        let rows: Vec<usize> = if kept {
            let moved = self.gather.arms.changed().iter();
            moved.map(|&i| i as usize).filter(|&i| i < n).collect()
        } else {
            (0..n).collect()
        };
        let mut rated = HashMap::new();
        for i in rows {
            let player = object(&players.at(i))?;
            let mut contact = object(&contacts.at(i))?;
            let g = &mut self.gather;
            let k = g.names.get_or_insert_with(Names::new);
            let row = &mut armed.rows[i];
            row.arms = NO_ARMS;
            let Some(arsenal) = object(&player.get(&k.arsenal)) else {
                row.at = None;
                row.loadout = VarDictionary::new();
                contact.set(&w.loadout, &row.loadout.to_variant());
                continue;
            };
            let id = arsenal.instance_id().to_i64();
            let plain = g.known[i].arsenal.of(&arsenal, g.stock.arsenal);
            let mut held = Carried::of(arsenal, plain, k, w);
            // The gather's key of this row names the same arsenal, or the loadout is rated again.
            let at = g
                .arms
                .key(i)
                .filter(|key| key.arsenal == id && key.revision >= 0)
                .map(|key| (id, key.revision));
            if at.is_none() || row.at != at {
                row.loadout = loadout_of(&mut held, def_script, rate, &mut rated, w);
                row.at = at;
            }
            contact.set(&w.loadout, &row.loadout.to_variant());
            let Some(slot) = held.in_hand(k) else {
                continue;
            };
            let Some(def) = object(&slot.get(&w.def)) else {
                continue;
            };
            let def_id = def.instance_id();
            let class = match armed.classes.get(&def_id) {
                Some((_, class)) => *class,
                None => {
                    let said = class_of.call(&[def.to_variant()]);
                    let name = said.try_to_relaxed::<StringName>().unwrap_or_default();
                    let class = self.class_index(name) as i32;
                    armed.classes.insert(def_id, (def.clone(), class));
                    class
                }
            };
            armed.rows[i].arms = Arms {
                class,
                rounds: int(&slot.get(&w.magazine)),
                size: int(&def.get(&w.magazine)),
            };
        }
        Some(())
    }
}

/// A player with nothing in hand.
const NO_ARMS: Arms = Arms {
    class: -1,
    rounds: 0,
    size: 0,
};
