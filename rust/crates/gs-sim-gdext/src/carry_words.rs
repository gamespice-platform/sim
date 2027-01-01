//! `GSSimCarryWords`: a gs-weapon arsenal's carried set as the two net carry words, one bit per wire id, and the
//! arsenal made to match them. The arsenal's `_slots`, `_shelf` and each slot's `def.id` are read as properties, so a
//! scan makes no script call; only a take, a give or the catalogue lookup of a changed weapon does.

use godot::builtin::{AnyArray, VarDictionary, Variant};
use godot::classes::Object;
use godot::prelude::*;

use crate::any_dict;

/// Weapons one carry word names; word 1 holds the wire ids past the first.
const BITS: i64 = 63;

/// The bits of word `word` that name one of `count` wire ids.
fn bits(count: i64, word: i64) -> i64 {
    (count - word * BITS).clamp(0, BITS)
}

fn full(count: i64, word: i64) -> i64 {
    match bits(count, word) {
        BITS => i64::MAX,
        n => (1 << n) - 1,
    }
}

fn dictionary(of: &Gd<Object>, name: &str) -> VarDictionary {
    any_dict::element(&of.get(name))
}

/// `GSWeaponSlot.id()` of a slot held in a Variant; empty without a definition.
fn id_of(slot: &Variant) -> StringName {
    slot.try_to::<Gd<Object>>()
        .ok()
        .and_then(|s| s.get("def").try_to::<Gd<Object>>().ok())
        .and_then(|d| d.get("id").try_to_relaxed::<StringName>().ok())
        .unwrap_or_default()
}

/// The ids in hand, one per slot.
fn held(arsenal: &Gd<Object>) -> Vec<StringName> {
    dictionary(arsenal, "_slots")
        .iter_shared()
        .map(|(_, slot)| id_of(&slot))
        .collect()
}

/// Every id carried: in hand, and stowed behind it in the same slot.
fn carried(arsenal: &Gd<Object>) -> Vec<StringName> {
    let shelf = dictionary(arsenal, "_shelf");
    let mut out = Vec::new();
    for (key, slot) in dictionary(arsenal, "_slots").iter_shared() {
        out.push(id_of(&slot));
        let stowed = shelf.get(&key).and_then(|v| v.try_to::<AnyArray>().ok());
        if let Some(stowed) = stowed {
            out.extend(any_dict::array(stowed).iter_shared().map(|s| id_of(&s)));
        }
    }
    out
}

pub(crate) fn words_of(arsenal: &Gd<Object>, ids: &Array<StringName>) -> [i64; 2] {
    let count = ids.len() as i64;
    let mut out = [0_i64; 2];
    for id in carried(arsenal) {
        let Some(index) = ids.find(&id, None) else {
            continue;
        };
        let (word, bit) = (index as i64 / BITS, index as i64 % BITS);
        if word < 2 && bit < bits(count, word) {
            out[word as usize] |= 1 << bit;
        }
    }
    out
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimCarryWords {}

#[godot_api]
impl GSSimCarryWords {
    /// Both carry words of `arsenal` over the wire table `ids`.
    #[func]
    fn words(arsenal: Gd<Object>, ids: Array<StringName>) -> PackedInt64Array {
        crate::calls::hit("GSSimCarryWords.words");
        PackedInt64Array::from(&words_of(&arsenal, &ids)[..])
    }

    /// Whether `arsenal` carries exactly `mask` and `mask_hi`, bits past the table ignored.
    #[func]
    fn holds(arsenal: Gd<Object>, ids: Array<StringName>, mask: i64, mask_hi: i64) -> bool {
        crate::calls::hit("GSSimCarryWords.holds");
        let count = ids.len() as i64;
        words_of(&arsenal, &ids) == [mask & full(count, 0), mask_hi & full(count, 1)]
    }

    /// Takes what the words do not name and gives what they do, every take before the first give. Answers how many
    /// changed. A weapon the arsenal's catalogue does not define is left alone.
    #[func]
    fn apply(mut arsenal: Gd<Object>, ids: Array<StringName>, mask: i64, mask_hi: i64) -> i64 {
        crate::calls::hit("GSSimCarryWords.apply");
        let Ok(mut catalogue) = arsenal.get("catalogue").try_to::<Gd<Object>>() else {
            return 0;
        };
        let wanted = |i: i64| {
            let word = if i < BITS { mask } else { mask_hi };
            word & (1 << (i % BITS)) != 0
        };
        let count = (ids.len() as i64).min(2 * BITS);
        let mut changed = 0;
        let mut in_hand = held(&arsenal);
        for i in 0..count {
            let id = ids.at(i as usize);
            if wanted(i) || !in_hand.contains(&id) {
                continue;
            }
            let Ok(def) = catalogue
                .call("get_def", &[id.to_variant()])
                .try_to::<Gd<Object>>()
            else {
                continue;
            };
            let slot = def.get("slot");
            let in_slot = dictionary(&arsenal, "_slots").get(&slot).map(|s| id_of(&s));
            if in_slot.as_ref() == Some(&id) {
                arsenal.call("take", &[slot]);
                changed += 1;
                // A stowed weapon comes to hand when the one before it is taken.
                in_hand = held(&arsenal);
            }
        }

        let mut has = carried(&arsenal);
        for i in 0..count {
            let id = ids.at(i as usize);
            if !wanted(i) || has.contains(&id) {
                continue;
            }
            if catalogue
                .call("get_def", &[id.to_variant()])
                .try_to::<Gd<Object>>()
                .is_err()
            {
                continue;
            }
            let given = arsenal.call("give", &[id.to_variant()]);
            let ok = given
                .try_to::<Gd<Object>>()
                .is_ok_and(|r| r.get("ok").booleanize());
            if ok {
                changed += 1;
                has = carried(&arsenal);
            }
        }
        changed
    }
}
