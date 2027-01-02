//! `GSSimZzHands`: Zombie Zone's per-tick and per-sample rules on what is in a player's hands: an armed grenade keeps
//! the hand and goes off at the end of its fuse, a held bot taps shove, Use over a dropped grenade stacks it, and the
//! action bits of a medkit or pills. One per game (or client), since it remembers triggers and held keys. The game's
//! objects are GDScript and read by name; the arsenal, drops and use key stay gs-weapon's.

use godot::builtin::AnyDictionary;
use godot::prelude::*;
use gs_sim_zombie::hands::{self, Latch};
use std::cell::RefCell;
use std::collections::HashSet;

const ATTACK: i64 = 1;

/// What the game's scripts name, read once from the dictionary [`GSSimZzHands::configure`] is given.
#[derive(Default)]
struct Rules {
    charge: i64,
    slot: i64,
    most: i64,
    carry: Option<Gd<Object>>,
    medkit: StringName,
    acts: [i64; 4],
    hold_kind: StringName,
    grab_kind: StringName,
}

struct Fuse {
    slot: i64,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzHands {
    rules: Rules,
    // Cells, so a signal fired under one call may reach another.
    latch: RefCell<Latch>,
    holding: RefCell<HashSet<i64>>,
}

static KEY: crate::stock::Stock = crate::stock::Stock::new("gs_weapon_use_key.gd", &["step"]);
static RIG: crate::stock::Stock = crate::stock::Stock::new("zee_weapon_rig.gd", &["simulate_tick"]);
static ARSENAL: crate::stock::Stock =
    crate::stock::Stock::new("gs_weapon_arsenal.gd", &["charging_since"]);

/// `ZzWeapons.resolve`, by the `ZzWeapons` the script of `of` names.
pub(crate) fn resolve_for(of: &Gd<Object>, id: StringName) -> StringName {
    match crate::stock::constant(of, "ZzWeapons")
        .and_then(|v| v.try_to::<Gd<godot::classes::Script>>().ok())
    {
        Some(weapons) => resolve(&weapons, id),
        None => id,
    }
}

pub(crate) fn resolve(weapons: &Gd<godot::classes::Script>, id: StringName) -> StringName {
    let constants = weapons.get_script_constant_map();
    let Some(legacy) = constants
        .get("LEGACY")
        .and_then(|value| value.try_to::<VarDictionary>().ok())
    else {
        return id;
    };
    let rows = weapons.get("_by_id").to::<VarDictionary>();
    if let Some(next) = legacy.get(&id)
        && rows.contains_key(&next)
        && let Some(packs) = constants
            .get("ZzPackList")
            .and_then(|v| v.try_to::<Gd<godot::classes::Script>>().ok())
    {
        let installed = packs
            .get("providers")
            .to::<VarDictionary>()
            .contains_key("zz_modern_weapons");
        let allow = packs
            .get("config")
            .to::<VarDictionary>()
            .get("weapons")
            .and_then(|v| v.to::<VarDictionary>().get("legacy"))
            .is_some_and(|value| value.booleanize());
        if installed && !allow {
            return next.to();
        }
    }
    if !rows.contains_key(&id) {
        for (old, next) in legacy.iter_shared() {
            if next == id.to_variant() && rows.contains_key(&old) {
                return old.to();
            }
        }
    }
    id
}

/// `default_id` is already resolved.
pub(crate) fn downed_slot(
    arsenal: &mut Gd<Object>,
    rules: &mut Gd<Object>,
    default_id: StringName,
) -> i64 {
    use crate::gs_weapon::{carry, inventory};
    let current = crate::held_slot::current_slot(arsenal).to::<i64>();
    let default = inventory::definition(arsenal, &default_id);
    let mut primary = 0;
    let mut secondary = 0;
    let mut held = Vec::new();
    carry::visit(arsenal, |number, slot| held.push((number, slot)));
    held.sort_by_key(|(number, _)| *number);
    for (number, slot) in held {
        let Some(def) = get_object(&slot, "def") else {
            continue;
        };
        let id = def.get("id").to::<StringName>();
        let base = inventory::definition(arsenal, &id).unwrap_or(def);
        let tags = base.get("tags").to::<Array<StringName>>();
        if tags.contains(&StringName::from("sidearm")) {
            if secondary == 0 && (default.is_none() || id != default_id) {
                secondary = number
            }
        } else if (tags.contains(&StringName::from("primary"))
            || tags.contains(&StringName::from("heavy")))
            && (primary == 0 || number == current)
        {
            primary = number
        }
    }
    let choice = if crate::zz_own::says_again(rules, &["choose_weapon"]) {
        rules
            .call("choose_weapon", vslice![secondary != 0, primary != 0])
            .to::<StringName>()
    } else {
        let mode = rules.get("weapon_mode").to::<StringName>();
        if mode == "primary_in_place" && primary != 0 {
            "primary".into()
        } else if mode != "pistol_only" && secondary != 0 {
            "secondary".into()
        } else {
            "pistol".into()
        }
    };
    if choice == "primary" {
        return primary;
    }
    if choice == "secondary" {
        return secondary;
    }
    let Some(default) = default else {
        return current;
    };
    let number = default.get("slot").to::<i64>();
    if !inventory::carries(arsenal, &default_id) && !crate::held_slot::has_slot(arsenal, number) {
        inventory::give(arsenal, &default_id, true);
    }
    number
}

pub(crate) fn cycle(arsenal: &mut Gd<Object>, tick: i64) -> bool {
    use crate::gs_weapon::carry;
    let slot = crate::held_slot::current_slot(arsenal).to::<i64>();
    let mut moved = false;
    for _ in 0..carry::behind(arsenal, slot) {
        if !carry::cycle_slot(arsenal, tick) {
            break;
        }
        moved = true;
        if slot != 5 {
            break;
        }
        let Ok(def) = crate::held_slot::current_def(arsenal).try_to::<Gd<Object>>() else {
            break;
        };
        let pool = def.get("ammo_type").to::<StringName>();
        if pool.is_empty() || carry::counts(arsenal, &pool).0 > 0 {
            break;
        }
    }
    moved
}

fn simulate_rig(rig: &mut Gd<Object>, command: Gd<Object>, tick: i64) -> Variant {
    if RIG.extends(rig)
        && RIG.own(rig) == 0
        && rig.get("_ready_for_use").booleanize()
        && !rig.get("_turn").is_nil()
        && let Some(arsenal) = get_object(rig, "arsenal")
    {
        let out = crate::gs_weapon::rig_turn::GSSimRigTurn {}.tick(
            rig.clone(),
            command,
            tick,
            None,
            crate::gs_weapon::lanes::gate(&arsenal),
            true,
            false,
        );
        return out.to_variant();
    }
    rig.call("simulate_tick", vslice![command, tick])
}

fn get_int(of: &Gd<Object>, name: &str) -> i64 {
    of.get(name).try_to().unwrap_or_default()
}

fn get_object(of: &Gd<Object>, name: &str) -> Option<Gd<Object>> {
    of.get(name).try_to().ok()
}

fn get_bool(of: &Gd<Object>, name: &str) -> bool {
    of.get(name).booleanize()
}

fn read(d: &AnyDictionary, key: &str) -> Variant {
    d.get(&StringName::from(key)).unwrap_or_default()
}

#[godot_api]
impl GSSimZzHands {
    #[constant]
    const API: i64 = 1;

    /// `charge` (`GSWeaponDef.Fire.CHARGE`), `slot` (the grenade slot), `most` (grenades carried), `carry` (the
    /// `GSWeaponCarry` script), `medkit`, `acts` (heal, pills, give kit, give pills), `hold` and `grab` (pin kinds).
    #[func]
    fn configure(&mut self, names: AnyDictionary) {
        crate::calls::hit("GSSimZzHands.configure");
        let acts: PackedInt64Array = read(&names, "acts").try_to().unwrap_or_default();
        let mut bits = [0; 4];
        for (to, from) in bits.iter_mut().zip(acts.as_slice()) {
            *to = *from;
        }
        self.rules = Rules {
            charge: read(&names, "charge").try_to().unwrap_or_default(),
            slot: read(&names, "slot").try_to().unwrap_or_default(),
            most: read(&names, "most").try_to().unwrap_or_default(),
            carry: read(&names, "carry").try_to().ok(),
            medkit: read(&names, "medkit").try_to_relaxed().unwrap_or_default(),
            acts: bits,
            hold_kind: read(&names, "hold").try_to_relaxed().unwrap_or_default(),
            grab_kind: read(&names, "grab").try_to_relaxed().unwrap_or_default(),
        };
    }

    /// The player's weapon tick under the grenade rules, telling the game when one is armed or put away. Returns
    /// what the rig's `simulate_tick` did.
    #[func]
    pub(crate) fn simulate(
        &self,
        game: Gd<Object>,
        mut player: Gd<Object>,
        command: Gd<Object>,
        tick: i64,
    ) -> Variant {
        crate::calls::hit("GSSimZzHands.simulate");
        let Some(mut rig) = get_object(&player, "weapons") else {
            return Variant::nil();
        };
        let Some(mut arsenal) = get_object(&rig, "arsenal") else {
            return Variant::nil();
        };
        let cooking = get_bool(&player, "cooking");
        let attack = self.rule(
            player.instance_id().to_i64(),
            command.clone(),
            &mut arsenal,
            tick,
            cooking,
        );
        let out = simulate_rig(&mut rig, command, tick);
        if !attack && !cooking {
            return out;
        }
        let now = self.cooking(&mut arsenal);
        if now != cooking {
            player.set("cooking", &now.to_variant());
            let mut game = game;
            game.emit_signal(
                "grenade_armed",
                &[player.get("player_id"), now.to_variant()],
            );
        }
        out
    }

    /// The same rule for a client's drawn rig, so its grenade leaves the hand when the server's does.
    #[func]
    pub(crate) fn drive(&self, mut rig: Gd<Object>, command: Gd<Object>, tick: i64) -> Variant {
        crate::calls::hit("GSSimZzHands.drive");
        if let Some(mut arsenal) = get_object(&rig, "arsenal") {
            let who = rig.instance_id().to_i64();
            self.rule(who, command.clone(), &mut arsenal, tick, false);
        }
        simulate_rig(&mut rig, command, tick)
    }

    /// A held bot taps shove until it is free. True when a shove is all it can do.
    #[func]
    fn downed_slot(
        mut arsenal: Option<Gd<Object>>,
        mut rules: Gd<Object>,
        default_id: StringName,
    ) -> i64 {
        crate::calls::hit("GSSimZzHands.downed_slot");
        arsenal
            .as_mut()
            .map_or(0, |arsenal| downed_slot(arsenal, &mut rules, default_id))
    }
    #[func]
    fn cycle_slot(mut arsenal: Gd<Object>, tick: i64) -> bool {
        crate::calls::hit("GSSimZzHands.cycle_slot");
        cycle(&mut arsenal, tick)
    }
    #[func]
    pub(crate) fn bot_hold(&self, game: Gd<Object>, mut player: Gd<Object>) -> bool {
        crate::calls::hit("GSSimZzHands.bot_hold");
        let kind: StringName = player.get("pin_kind").try_to_relaxed().unwrap_or_default();
        let held = kind == self.rules.hold_kind;
        if !held && kind != self.rules.grab_kind {
            return false;
        }
        let tap = get_int(&game, "_tick") % 8 < 2;
        player.set("shove_held", &tap.to_variant());
        held
    }

    /// `GSWeaponUseKey.step` for `player`, a grenade picked up joining the ones carried instead of swapping one out.
    /// Remembers who has Use down, so the tap that lands on release is widened too.
    #[func]
    pub(crate) fn use_drop(
        &self,
        mut drops: Gd<Object>,
        mut key: Gd<Object>,
        player: Gd<Object>,
        held: bool,
        delta: f64,
    ) -> bool {
        crate::calls::hit("GSSimZzHands.use_drop");
        let Some(mut arsenal) =
            get_object(&player, "weapons").and_then(|r| get_object(&r, "arsenal"))
        else {
            return false;
        };
        let id = get_int(&player, "entity_id");
        let team = player.get("class_def");
        let eye =
            crate::zz_survivor::stand(&player).map_or_else(Variant::nil, |s| s.1.to_variant());
        let aim = crate::zz_survivor::aim(&player).map_or_else(Variant::nil, |a| a.to_variant());
        let mut before = None;
        let down = if held {
            self.holding.borrow_mut().insert(id);
            true
        } else {
            self.holding.borrow_mut().remove(&id)
        };
        let near = |eye: &Variant| {
            let at = eye.try_to().unwrap_or(Vector3::ZERO);
            crate::drop_reach::may_reach(&drops, at, &team, false)
        };
        if down && near(&eye) {
            #[cfg(feature = "weapon")]
            let found = crate::weapon_ticks::pickup::prompt(
                &mut drops,
                Some(arsenal.clone()),
                eye.to(),
                aim.to(),
                &team,
                0,
            );
            #[cfg(not(feature = "weapon"))]
            let found: VarDictionary = drops
                .call("prompt_for", vslice![arsenal, eye, aim, team])
                .try_to()
                .unwrap_or_default();
            if let Some(weapon) = found.get("weapon") {
                let catalogue = get_object(&arsenal, "catalogue");
                let def: Option<Gd<Object>> = catalogue.and_then(|mut c| {
                    let name = StringName::from(&weapon.stringify());
                    crate::gs_weapon::inventory::catalogue_def(&mut c, &name)
                });
                if def.is_some_and(|d| get_int(&d, "slot") == self.rules.slot) {
                    before = self.widen(&mut arsenal);
                }
            }
        }
        let used = if KEY.extends(&key) && KEY.own(&key) == 0 {
            crate::gs_weapon::keys::GSSimWeaponKeys {}.use_key(
                key,
                drops,
                Some(arsenal),
                eye.to(),
                aim.to(),
                Vector2i::new(id as i32, 0),
                held,
                delta,
                team.try_to().ok(),
            )
        } else {
            key.call(
                "step",
                vslice![drops, arsenal, eye, aim, id, held, delta, team],
            )
            .booleanize()
        };
        if let Some((mut carry, was)) = before {
            carry.set("slot_capacity", &was.to_variant());
        }
        used
    }

    /// The action bits of the supply in the client's hand (`client._items.held`): the trigger uses it, aim hands one
    /// to the friend looked at. The last one gone puts the gun back with the trigger let go of.
    #[func]
    pub(crate) fn supply_bits(&self, mut client: Gd<Object>, fire: bool) -> i64 {
        crate::calls::hit("GSSimZzHands.supply_bits");
        let Some(mut items) = get_object(&client, "_items") else {
            return 0;
        };
        let item: StringName = items.get("held").try_to_relaxed().unwrap_or_default();
        if item.is_empty() {
            return 0;
        }
        let kit = item == self.rules.medkit;
        if let Some(player) = get_object(&client, "player")
            && get_int(&player, if kit { "medkits" } else { "pills" }) <= 0
        {
            items.set("held", &StringName::default().to_variant());
            client.set("_firing", &false.to_variant());
            return 0;
        }
        hands::supply_bits(kit, fire, get_bool(&client, "_aiming"), self.rules.acts)
    }
}

impl GSSimZzHands {
    /// Applies the grenade rules to `command` before the arsenal reads it: an armed grenade keeps the hand, and one
    /// held to the end of its fuse (`zz_overcook_sec`) reads as let go of. Returns whether the trigger is down.
    fn rule(
        &self,
        who: i64,
        mut command: Gd<Object>,
        arsenal: &mut Gd<Object>,
        tick: i64,
        cooking: bool,
    ) -> bool {
        let buttons = get_int(&command, "buttons");
        let attack = buttons & ATTACK != 0;
        let mut charged_for = None;
        let mut hold = 0;
        if (cooking || attack)
            && let Some(since) = self.charged_since(arsenal)
            && let Some(fuse) = self.fused(arsenal)
        {
            command.set("slot", &fuse.slot.to_variant());
            charged_for = Some(tick - since);
            hold = self.hold_of(arsenal);
        }
        let mut latch = self.latch.borrow_mut();
        if (attack || !latch.is_empty()) && latch.let_go(who, tick, attack, charged_for, hold) {
            command.set("buttons", &(buttons & !ATTACK).to_variant());
        }
        attack
    }

    pub(crate) fn cooking(&self, arsenal: &mut Gd<Object>) -> bool {
        self.charged_since(arsenal).is_some() && self.fused(arsenal).is_some()
    }

    fn charged_since(&self, arsenal: &mut Gd<Object>) -> Option<i64> {
        let since = if ARSENAL.extends(arsenal) && ARSENAL.own(arsenal) == 0 {
            get_int(arsenal, "_charge_started")
        } else {
            arsenal
                .call("charging_since", &[])
                .try_to_relaxed()
                .unwrap_or(-1)
        };
        (since >= 0).then_some(since)
    }

    /// The grenade armed while held that is in the hand: a charged thrown weapon with a fuse.
    fn fused(&self, arsenal: &mut Gd<Object>) -> Option<Fuse> {
        let def: Gd<Object> = crate::held_slot::current_def(&arsenal).try_to().ok()?;
        if get_int(&def, "fire_mode") != self.rules.charge {
            return None;
        }
        let tags: Array<StringName> = def.get("tags").try_to().ok()?;
        if !tags.contains(&StringName::from("thrown")) {
            return None;
        }
        let params: AnyDictionary = def.get("params").try_to().ok()?;
        let fuse: i64 = read(&params, "fuse_ticks").try_to().unwrap_or_default();
        (fuse > 0).then(|| Fuse {
            slot: crate::held_slot::current_slot(&arsenal)
                .try_to()
                .unwrap_or_default(),
        })
    }

    fn hold_of(&self, arsenal: &mut Gd<Object>) -> i64 {
        let Ok(def) = crate::held_slot::current_def(&arsenal).try_to::<Gd<Object>>() else {
            return 0;
        };
        let Ok(params) = def.get("params").try_to::<AnyDictionary>() else {
            return 0;
        };
        let seconds: f64 = read(&params, "zz_overcook_sec")
            .try_to()
            .unwrap_or_default();
        let min = get_bool(&def, "charge_requires_min")
            .then(|| def.get("min_charge").try_to().unwrap_or_default());
        let draw: i64 = if min.is_some() {
            crate::gs_weapon::carry::ticks_for(arsenal, &def, get_int(&def, "charge_ticks"))
        } else {
            0
        };
        hands::hold_ticks(seconds, get_int(arsenal, "tick_rate"), min, draw)
    }

    /// Opens the arsenal's slots to the grenade capacity; the carry and its old capacity to put back.
    pub(crate) fn widen(&self, arsenal: &mut Gd<Object>) -> Option<(Gd<Object>, i64)> {
        let mut carry = match get_object(arsenal, "carry") {
            Some(carry) => carry,
            None => {
                let mut script = self.rules.carry.clone()?;
                let mut made: Gd<Object> = script.call("new", &[]).try_to().ok()?;
                made.set("enabled", &false.to_variant());
                arsenal.set("carry", &made.to_variant());
                made
            }
        };
        let before = get_int(&carry, "slot_capacity");
        carry.set("slot_capacity", &before.max(self.rules.most).to_variant());
        Some((carry, before))
    }
}
