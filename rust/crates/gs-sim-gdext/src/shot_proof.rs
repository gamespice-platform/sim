//! `GSSimShotProof`: whether the shot rows a game kept still name the combat manager's hitbox sets, their boxes and their
//! entities, asked once a frame of every set. Fatal Contact's `fc_native_shots.gd` `_cache_current` is the specification and
//! the fallback, over GameSpice Combat's `GSHitboxSet.hitboxes`, `entity_owner` and `GSHitbox.resolve_owner`.

use crate::roster_tick::field;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;
use std::collections::HashMap;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimShotProof {
    #[init(val = Callable::invalid())]
    is_plain: Callable,
    plain: HashMap<InstanceId, bool>,
    #[init(val = ["_hitboxes", "_owner"].map(StringName::from))]
    k: [StringName; 2],
}

const HITBOXES: usize = 0;
const OWNER: usize = 1;

const STALE: i64 = 0;
const CURRENT: i64 = 1;
/// A set or box answers in script, or has something to collect again: the script proves it.
const ASK: i64 = -1;

#[godot_api]
impl GSSimShotProof {
    #[constant]
    const API: i64 = 1;

    /// [param is_plain] answers whether a hitbox set or a hitbox (asked once per script) keeps the stock methods read here.
    #[func]
    fn setup(&mut self, is_plain: Callable) {
        crate::calls::hit("GSSimShotProof.setup");
        self.is_plain = is_plain;
        self.plain.clear();
    }

    /// 1 when the rows still name [param sets], 0 when not, -1 when the script has to look. [param kept] is the sets of the
    /// rows, [param base] each one's first box and the count of all, [param entities] and [param owners] each one's entity
    /// and owner instance id, [param entity_of] the manager's entity by owner instance id.
    #[func]
    fn current(
        &mut self,
        sets: AnyArray,
        kept: AnyArray,
        base: PackedInt32Array,
        entities: PackedInt64Array,
        owners: PackedInt64Array,
        entity_of: AnyDictionary,
    ) -> i64 {
        crate::calls::hit("GSSimShotProof.current");
        let n = sets.len();
        let (base, entities, owners) = (base.as_slice(), entities.as_slice(), owners.as_slice());
        if n != kept.len() {
            return STALE;
        }
        if base.len() != n + 1 || entities.len() != n || owners.len() != n {
            return ASK;
        }
        for (i, (set, was)) in sets.iter_shared().zip(kept.iter_shared()).enumerate() {
            if set != was {
                return STALE;
            }
            // Null or freed: no rows of its own to prove.
            let Ok(set) = set.try_to::<Gd<Object>>() else {
                continue;
            };
            if !self.plain(&set) {
                return ASK;
            }
            let Some(boxes) = field::<AnyArray>(&set, &self.k[HITBOXES]) else {
                return ASK;
            };
            let mut first = None;
            for (at, hitbox) in boxes.iter_shared().enumerate() {
                let Ok(hitbox) = hitbox.try_to::<Gd<Object>>() else {
                    return ASK;
                };
                if at == 0 {
                    first = Some(hitbox);
                }
            }
            if boxes.len() as i64 != i64::from(base[i + 1]) - i64::from(base[i]) {
                return STALE;
            }
            let Some(owner) = self.owner(&set) else {
                return ASK;
            };
            let holder = match &first {
                None => owner,
                Some(hitbox) => {
                    if !self.plain(hitbox) {
                        return ASK;
                    }
                    let Some(holder) = self.owner(hitbox) else {
                        return ASK;
                    };
                    holder
                }
            };
            let entity = entity_of
                .get(holder)
                .and_then(|e| e.try_to::<i64>().ok())
                .unwrap_or(0);
            if entity != entities[i] || owner != owners[i] {
                return STALE;
            }
        }
        CURRENT
    }
}

impl GSSimShotProof {
    /// The instance id of the living owner [param node] remembers.
    fn owner(&self, node: &Gd<Object>) -> Option<i64> {
        field::<Gd<Object>>(node, &self.k[OWNER]).map(|o| o.instance_id().to_i64())
    }

    fn plain(&mut self, node: &Gd<Object>) -> bool {
        let Some(script) = node.get_script() else {
            return false;
        };
        let id = script.instance_id();
        if let Some(&known) = self.plain.get(&id) {
            return known;
        }
        let known = self.is_plain.call(&[node.to_variant()]).booleanize();
        self.plain.insert(id, known);
        known
    }
}
