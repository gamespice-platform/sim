//! What a survivor does with their hands in one tick, from the keys their command holds: `ZzGame._advance_hands`.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;

use super::{KEYS, Scene, held_use};
mod consume;
mod ground;
use crate::drop_clock::GSSimDropClock;
use crate::names::{alive, read, write};
use crate::zz_survivor::{is_alive, is_pinned, object, read as say, stand};

// `ZzNetCommand`'s action bits.
pub(super) const USE: i64 = 1;
pub(super) const HEAL: i64 = 1 << 1;
pub(super) const PILLS: i64 = 1 << 2;
pub(super) const DEPLOY: i64 = 1 << 3;
const BOX: i64 = 1 << 4;
const FLASHLIGHT: i64 = 1 << 6;
const CYCLE: i64 = 1 << 7;
const FIRE_MODE: i64 = 1 << 8;
const DROP: i64 = 1 << 9;
const GIVE_PILLS: i64 = 1 << 10;
const GIVE_KIT: i64 = 1 << 11;

/// `ZzPlayer.Life.DOWN`.
const DOWN: i64 = 1;
/// What `GSWeaponDrops` adds to the reach a drop is taken from.
const REACH_PAD: f64 = 0.001;

fn carried(player: &Gd<Object>) -> Option<AnyArray> {
    KEYS.with(|k| player.get(&k.carried).try_to().ok())
}

/// Whether the survivor carries a box.
pub(super) fn carries(player: &Gd<Object>) -> bool {
    carried(player).is_some_and(|list| !list.is_empty())
}

fn busy(player: &Gd<Object>) -> bool {
    KEYS.with(|k| !player.get(&k.using).to_string().is_empty())
}

/// `ZzGame._sync_carry`: how many boxes the hands hold and which one is on top (not which when `box_labels` is off).
pub(super) fn sync_carry(scene: &Scene, player: &mut Gd<Object>) {
    KEYS.with(|k| {
        let list = carried(player);
        let had: i64 = read(player, &k.carried_count);
        let now = list.as_ref().map_or(0, |list| list.len() as i64);
        if had != now {
            write(player, &k.carried_count, now);
        }
        if had == 0 && now > 0 {
            write(player, &k.box_out, true);
            let slot = player.get(&k.wanted_slot);
            player.set(&k.box_slot, &slot);
        }
        let mut index = 0i64;
        if now > 0
            && let Some(boxes) = alive::<Object>(&scene.game, &k.boxes)
            && scene
                .config
                .as_ref()
                .is_some_and(|config| say::<bool>(config, "box_labels"))
            && let (Some(top), Ok(order)) = (
                list.and_then(|list| list.back()),
                boxes.get("order").try_to::<AnyArray>(),
            )
        {
            index = order
                .iter_shared()
                .position(|id| id == top)
                .map_or(0, |at| at as i64 + 1);
        }
        if read::<i64>(player, &k.carried_index) != index {
            write(player, &k.carried_index, index);
        }
    });
}

/// The weapons on the ground, as one survivor's hands meet them.
struct Ground {
    layer: Gd<Object>,
    drops: Option<Gd<Object>>,
    entity: i64,
}

impl Ground {
    /// `ZzWeaponLayer._free`, for a survivor who is up and not pinned.
    fn free(&self, player: &Gd<Object>) -> bool {
        self.drops
            .as_ref()
            .is_some_and(|drops| say::<bool>(drops, "is_authority"))
            && is_alive(player)
            && say::<i64>(player, "life") != DOWN
            && KEYS.with(|k| {
                object(player.get(&k.weapons)).is_some_and(|w| object(w.get("arsenal")).is_some())
                    && !busy(player)
                    && !(read::<bool>(player, &k.box_out)
                        && read::<i64>(player, &k.carried_count) > 0)
            })
    }

    fn lying(&self) -> usize {
        self.drops
            .as_ref()
            .and_then(|drops| drops.get("_entries").try_to::<AnyDictionary>().ok())
            .map_or(0, |entries| entries.len())
    }

    /// The drop key: the script holds its rules, and is asked while it is down and once when it is up again.
    fn drop_key(&self, scene: &mut Scene, player: &Gd<Object>, pressed: bool) -> bool {
        let mut layer = self.layer.clone();
        if !self.free(player) {
            if scene.memory.borrow_mut().reset.insert(self.entity) {
                if ground::stock(&layer, 1) {
                    ground::reset(&layer, player);
                } else {
                    layer.call("reset_key", &[player.to_variant()]);
                }
            }
            return false;
        }
        scene.memory.borrow_mut().reset.remove(&self.entity);
        pressed
            || !layer
                .get("_drop_up")
                .try_to::<AnyDictionary>()
                .is_ok_and(|up| up.contains_key(self.entity))
    }

    /// Whether a drop lies where the survivor would take it by walking over it.
    fn in_reach(&self, scene: &mut Scene, player: &Gd<Object>) -> bool {
        let Some(mut drops) = self
            .drops
            .clone()
            .filter(|_| self.lying() > 0 && self.free(player))
        else {
            return false;
        };
        let Some(rules) = object(drops.get("rules")) else {
            return false;
        };
        if !say::<bool>(&rules, "auto_pickup") || !say::<bool>(&rules, "allow_pickup") {
            return false;
        }
        let own = KEYS
            .with(|k| alive::<Object>(player, &k.class_def))
            .map(|def| def.get("drop_pickup_radius"))
            .filter(|v| v.get_type() != VariantType::BOOL)
            .and_then(|v| v.try_to_relaxed::<f64>().ok())
            .filter(|radius| *radius >= 0.0);
        let radius = own.unwrap_or_else(|| say(&rules, "pickup_radius"));
        let (Some((feet, _)), Ok(mut clock)) = (
            stand(player),
            drops.get("_rows").try_to::<Gd<GSSimDropClock>>(),
        ) else {
            return true;
        };
        let revision = *scene
            .revision
            .get_or_insert_with(|| crate::drop_reach::current_revision(&mut drops, &clock));
        clock
            .bind_mut()
            .any_within(feet + Vector3::UP * 0.5, radius + REACH_PAD, revision)
    }

    /// The drops push what a shot hits: hung on the trace once.
    fn hook_shots(&self, scene: &mut Scene) {
        if std::mem::replace(&mut scene.hooked, true) || self.drops.is_none() {
            return;
        }
        let trace = KEYS
            .with(|k| alive::<Object>(&scene.game, &k.combat))
            .and_then(|combat| object(combat.get("trace")));
        if trace.as_ref().is_some_and(|trace| {
            trace
                .get("ray_observer")
                .try_to::<Callable>()
                .is_ok_and(|seen| !seen.is_valid())
        }) {
            #[cfg(feature = "spawn")]
            if ground::stock(&self.layer, 16)
                && let Some(trace) = trace
                && let Some(drops) = self.drops.as_ref()
            {
                crate::drop_shots::GSSimDropShots::hook(trace, drops.clone());
                return;
            }
            self.layer.clone().call("hook_shots", &[]);
        }
    }

    /// Whether Use belongs to a weapon on the ground: asked while it is down, and once more when it is let go.
    fn use_key(&self, scene: &mut Scene, player: &Gd<Object>, held: bool, delta: f64) -> bool {
        if KEYS.with(|k| read::<bool>(player, &k.cooking))
            || self.lying() == 0
            || !self.free(player)
        {
            return false;
        }
        let was = {
            let mut memory = scene.memory.borrow_mut();
            if held {
                !memory.using.insert(self.entity)
            } else {
                memory.using.remove(&self.entity)
            }
        };
        if !held && !was {
            return false;
        }
        if KEYS.with(|k| read::<i64>(player, &k.defibs)) > 0
            && crate::zz_prop_carry::actions::ready(&mut scene.game, player)
        {
            return false;
        }
        scene.revision = None;
        let took = if ground::stock(&self.layer, 8) {
            ground::use_key(&self.layer, player, held, delta)
        } else {
            self.layer
                .clone()
                .call("use_key", vslice![player, held, delta])
                .booleanize()
        };
        took && !busy(player)
    }
}

/// `ZzGame._box_in_hands`: the script is asked when the box may come out or go away.
fn box_in_hands(scene: &mut Scene, player: &mut Gd<Object>, pressed: i64) {
    let ask = scene.theirs.boxes
        || KEYS.with(|k| {
            let out: bool = read(player, &k.box_out);
            if !carries(player) {
                if out {
                    write(player, &k.box_out, false);
                }
                return false;
            }
            pressed & (BOX | DEPLOY) != 0
                || (out && player.get(&k.wanted_slot) != player.get(&k.box_slot))
        });
    if ask {
        scene.tell(
            "_box_in_hands",
            &[player.to_variant(), pressed.to_variant()],
        );
    }
}

/// `ZzConsumables.may_start`: a heal key let go unlocks the next heal.
fn may_heal(scene: &Scene, id: &Variant, held: bool) -> bool {
    let locked = KEYS
        .with(|k| alive::<Object>(&scene.game, &k.consumables))
        .and_then(|consumables| consumables.get("_locked").try_to::<VarDictionary>().ok());
    let Some(mut locked) = locked else {
        return false;
    };
    if !held {
        locked.remove(id);
        return false;
    }
    !locked.contains_key(id)
}

/// Keeps whether a key is down, and tells whether it went down this tick.
fn edge(player: &mut Gd<Object>, now: bool, previous: &StringName) -> bool {
    let was: bool = read(player, previous);
    if was != now {
        write(player, previous, now);
    }
    now && !was
}

/// Reads the keys against last tick's and keeps them: held, pressed now, shove pressed, fire down, fire pressed.
fn keys(player: &mut Gd<Object>, fire: i64) -> (i64, i64, bool, bool, bool) {
    KEYS.with(|k| {
        let held: i64 = read(player, &k.actions);
        let before: i64 = read(player, &k.previous_actions);
        if held != before {
            write(player, &k.previous_actions, held);
        }
        let shove_now: bool = read(player, &k.shove_held);
        let shove = edge(player, shove_now, &k.previous_shove);
        let fire_now = alive::<Object>(player, &k.controller)
            .and_then(|controller| alive::<Object>(&controller, &k.current_command))
            .is_some_and(|command| read::<i64>(&command, &k.buttons) & fire != 0);
        let fired = edge(player, fire_now, &k.previous_fire);
        (held, held & !before, shove, fire_now, fired)
    })
}

/// Everything a survivor does with their hands this tick.
pub(super) fn advance(scene: &mut Scene, player: &Gd<Object>, delta: f64) {
    let mut player = player.clone();
    let me = player.to_variant();
    let (held, pressed, shove, fire_now, fired) = keys(&mut player, scene.fire);
    if pressed & (CYCLE | FIRE_MODE) != 0 {
        consume::weapons(&mut scene.game, &mut player, pressed);
    }
    if scene.theirs.carry {
        scene.tell("_sync_carry", std::slice::from_ref(&me));
    } else {
        sync_carry(scene, &mut player);
    }
    if fired {
        scene.revision = None;
        crate::zz_prop_carry::actions::throw_prop(&mut scene.game, &player);
    }

    let (id, entity, watching, layer) = KEYS.with(|k| {
        (
            player.get(&k.player_id),
            read::<i64>(&player, &k.entity_id),
            read::<bool>(&player, &k.watching),
            alive::<Object>(&scene.game, &k.weapon_layer),
        )
    });
    let Some(layer) = layer else {
        return;
    };
    if !is_alive(&player) || say::<i64>(&player, "life") == DOWN || watching || is_pinned(&player) {
        let first = scene.memory.borrow_mut().reset.insert(entity);
        if first || busy(&player) || shove || fired {
            #[cfg(all(feature = "figure", feature = "present"))]
            if !crate::zz_own::says_again(&scene.game, &["_tied_hands"]) {
                scene.cancel(&player);
                ground::reset(&layer, &player);
                if crate::zz::shove::held(&scene.game, &mut player, shove, fired) {
                    crate::zz::shove::shove(&mut scene.game, &mut player);
                }
                return;
            }
            scene.tell("_tied_hands", &[me, shove.to_variant(), fired.to_variant()]);
        }
        return;
    }

    let drops = KEYS.with(|k| alive::<Object>(&layer, &k.drops));
    let mut ground = Ground {
        layer,
        drops,
        entity,
    };
    let dropping = held & DROP != 0 && !KEYS.with(|k| read::<bool>(&player, &k.cooking));
    if ground.drop_key(scene, &player, dropping) {
        scene.revision = None;
        let thrown = if ground::stock(&ground.layer, 2) {
            ground::drop(&ground.layer, &mut player, dropping, delta)
        } else {
            ground
                .layer
                .call("drop_key", vslice![player, dropping, delta])
                .booleanize()
        };
        if thrown {
            scene.cancel(&player);
        }
    }
    if ground.in_reach(scene, &player) {
        scene.revision = None;
        if ground::stock(&ground.layer, 4) {
            ground::take(&ground.layer, &player);
        } else {
            ground.layer.call("take", std::slice::from_ref(&me));
        }
    }
    ground.hook_shots(scene);
    // A body that can be shocked beats the weapon it dropped lying under the same aim.
    let weapon_aimed = ground.use_key(scene, &player, held & USE != 0, delta);

    box_in_hands(scene, &mut player, pressed);
    if scene.theirs.light
        || pressed & FLASHLIGHT != 0
        || !KEYS.with(|k| read::<bool>(&player, &k.flashlight_ready))
    {
        consume::light(&mut scene.game, &mut player, pressed);
    }
    if shove {
        #[cfg(all(feature = "figure", feature = "present"))]
        crate::zz::shove::shove(&mut scene.game, &mut player);
        #[cfg(not(all(feature = "figure", feature = "present")))]
        scene.tell("_shove", std::slice::from_ref(&me));
    }
    if pressed & (PILLS | GIVE_PILLS | GIVE_KIT) != 0 {
        consume::share(&mut scene.game, &mut player, pressed);
    }

    if busy(&player) {
        held_use::advance(scene, &player, held, fire_now);
        return;
    }
    let (boxes, out) = KEYS.with(|k| {
        (
            alive::<Object>(&scene.game, &k.boxes).is_some(),
            read::<bool>(&player, &k.box_out),
        )
    });
    if boxes && (pressed & DEPLOY != 0 || (fired && out && carries(&player))) {
        consume::deploy(&mut scene.game, &mut player);
    } else if may_heal(scene, &id, held & HEAL != 0)
        && KEYS.with(|k| read::<i64>(&player, &k.medkits)) > 0
    {
        consume::heal(&mut scene.game, &mut player);
    } else if !weapon_aimed && pressed & USE != 0 {
        scene.revision = None;
        crate::zz_prop_carry::actions::begin_use(&mut scene.game, &mut player);
    }
}
