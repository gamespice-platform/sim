//! `ZzHandsSounds.watch`: who drew another weapon or began or ended a reload since the last frame.

use std::collections::HashMap;

use godot::builtin::AnyDictionary;
use godot::classes::Node;
use godot::prelude::*;

use super::object;
use crate::zz_own::says_again;

/// What `changed` says of a player.
const DREW: i64 = 0;
const RELOAD_BEGAN: i64 = 1;
const RELOAD_ENDED: i64 = 2;

#[derive(Default)]
struct Seen {
    held: StringName,
    reloading: bool,
    /// The slot and the dealt weapons `by_slot` was asked for.
    asked: Option<(i64, u32)>,
    by_slot: StringName,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzHandsWatch {
    seen: HashMap<StringName, Seen>,
}

fn flag(of: &Gd<Object>, name: &str) -> bool {
    of.get(name).booleanize()
}

fn arsenal(rig: &Gd<Object>) -> Option<Gd<Object>> {
    object(rig.get("arsenal"))
}

/// `ZzPlayer.held_id`: the weapon in the hands of a player whose rig this machine has.
fn held_id(player: &Gd<Object>, weapons: Option<&Gd<Object>>) -> StringName {
    let ask = || {
        player
            .clone()
            .call("held_id", &[])
            .try_to::<StringName>()
            .unwrap_or_default()
    };
    if says_again(player, &["held_id", "_rig"]) {
        return ask();
    }
    let rig = weapons.cloned().or_else(|| {
        let node = player.clone().try_cast::<Node>().ok()?;
        node.get_node_or_null("Weapons").map(Gd::upcast)
    });
    let Some(arsenal) = rig.as_ref().and_then(arsenal) else {
        return StringName::default();
    };
    if says_again(&arsenal, &["current", "current_def"]) {
        return ask();
    }
    arsenal
        .get("_slots")
        .try_to::<AnyDictionary>()
        .ok()
        .and_then(|slots| slots.get(&arsenal.get("_current")))
        .and_then(object)
        .and_then(|slot| object(slot.get("def")))
        .and_then(|def| def.get("id").try_to::<StringName>().ok())
        .unwrap_or_default()
}

fn is_reloading(player: &Gd<Object>, weapons: Option<&Gd<Object>>) -> bool {
    match weapons.and_then(arsenal) {
        Some(mut arsenal) if says_again(&arsenal, &["is_reloading"]) => {
            arsenal.call("is_reloading", &[]).booleanize()
        }
        Some(arsenal) => flag(&arsenal, "_reloading"),
        None => flag(player, "mirrored") && flag(player, "mirror_reloading"),
    }
}

impl Seen {
    /// `ZzHandsSounds.held_of`: a mirrored player has no rig, only the slot it holds of what it was dealt.
    fn held_of(&mut self, player: &Gd<Object>, weapons: Option<&Gd<Object>>) -> StringName {
        let id = held_id(player, weapons);
        if !id.is_empty() || !flag(player, "mirrored") {
            return id;
        }
        let dealt = player.get("dealt");
        let slot = player.get("mirror_slot");
        let asked = Some((slot.try_to::<i64>().unwrap_or(0), dealt.hash_u32()));
        if self.asked != asked {
            self.asked = asked;
            self.by_slot = player
                .clone()
                .call("held_by_slot", &[dealt, slot])
                .try_to()
                .unwrap_or_default();
        }
        self.by_slot.clone()
    }
}

#[godot_api]
impl GSSimZzHandsWatch {
    /// What changed since the last call, three entries a player: the id, the weapon now held, and what happened (0 drew,
    /// 1 a reload began, 2 it ended). The first sight of somebody says nothing.
    #[func]
    fn changed(&mut self, players: AnyDictionary) -> VarArray {
        crate::calls::hit("GSSimZzHandsWatch.changed");
        let mut out = VarArray::new();
        let mut present = 0;
        for (id, player) in players.iter_shared() {
            let (Ok(key), Some(player)) = (id.try_to::<StringName>(), object(player)) else {
                continue;
            };
            present += 1;
            let known = self.seen.contains_key(&key);
            let seen = self.seen.entry(key).or_default();
            let weapons = object(player.get("weapons"));
            let held = seen.held_of(&player, weapons.as_ref());
            let reloading = is_reloading(&player, weapons.as_ref());
            let what = if !known {
                None
            } else if held != seen.held {
                Some(DREW)
            } else if reloading != seen.reloading {
                Some(if reloading {
                    RELOAD_BEGAN
                } else {
                    RELOAD_ENDED
                })
            } else {
                None
            };
            if let Some(what) = what {
                out.push(&id);
                out.push(&held.to_variant());
                out.push(&what.to_variant());
            }
            seen.held = held;
            seen.reloading = reloading;
        }
        if self.seen.len() > present {
            self.seen
                .retain(|id, _| players.contains_key(&id.to_variant()));
        }
        out
    }
}
