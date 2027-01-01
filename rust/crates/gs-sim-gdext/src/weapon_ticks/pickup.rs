//! Stock drop targeting, prompts and use-key transfers.
use super::{GSSimWeaponTicks, Obj, drops};
use crate::drop_reach::{may_reach, radius_for};
use crate::gs_weapon::{
    carry,
    inventory::{self, definition, slot_id},
};
use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::prelude::*;

static DROPS: Stock = Stock::new(
    "gs_weapon_drops.gd",
    &[
        "prompt_for",
        "take_for",
        "use",
        "_take_near",
        "_team",
        "_touch",
        "_put_out",
        "throw",
        "spawn",
    ],
);
static ARSENAL: Stock = Stock::new(
    "gs_weapon_arsenal.gd",
    &[
        "has_slot",
        "carries",
        "weapons_in",
        "slot_capacity",
        "current_slot",
    ],
);
static RULES: Stock = Stock::new("gs_weapon_drop_rules.gd", &["resolve"]);

fn custom(drops: &Obj, mask: u32) -> bool {
    !DROPS.extends(drops) || DROPS.own(drops) & mask != 0
}

fn has_slot(arsenal: &Obj, number: i64) -> bool {
    if !ARSENAL.extends(arsenal) || ARSENAL.own(arsenal) & 1 != 0 {
        return arsenal
            .clone()
            .call("has_slot", vslice![number])
            .booleanize();
    }
    arsenal
        .get("_slots")
        .to::<VarDictionary>()
        .contains_key(number)
}

struct Inventory {
    front: Option<Obj>,
    full: bool,
    carries: bool,
}

impl Inventory {
    fn of(arsenal: &Obj, number: i64, weapon: &StringName) -> Self {
        let stock = ARSENAL.extends(arsenal);
        let hooks = ARSENAL.own(arsenal);
        let mut front = None;
        let mut count = 0;
        let mut carries = false;
        if stock && hooks & 4 == 0 {
            carry::visit(arsenal, |slot, item| {
                if slot_id(&item) == *weapon {
                    carries = true
                }
                if slot == number {
                    count += 1;
                    if front.is_none() {
                        front = Some(item)
                    }
                }
            });
        } else {
            let items = arsenal
                .clone()
                .call("weapons_in", vslice![number])
                .to::<AnyArray>();
            count = items.len() as i64;
            front = items.get(0).and_then(|value| value.try_to().ok());
        }
        if !stock || hooks & 6 != 0 {
            carries = arsenal
                .clone()
                .call("carries", vslice![*weapon])
                .booleanize();
        }
        let capacity = if !stock || hooks & 8 != 0 {
            arsenal.clone().call("slot_capacity", &[]).to()
        } else {
            arsenal
                .get("carry")
                .try_to::<Obj>()
                .map_or(1, |carry| carry.get("slot_capacity").to())
        };
        Self {
            front,
            full: count >= capacity,
            carries,
        }
    }

    fn matches(&self, pool: &StringName) -> bool {
        self.front.as_ref().is_some_and(|slot| {
            slot.get("def")
                .to::<Obj>()
                .get("ammo_type")
                .to::<StringName>()
                == *pool
        })
    }
}

pub(super) fn team(drops: &mut Obj, player: i64) -> i64 {
    if custom(drops, 16) {
        return drops.call("_team", vslice![player]).to();
    }
    let team = drops.get("team_of").to::<Callable>();
    if team.is_valid() {
        team.callv(&varray![player]).to()
    } else {
        0
    }
}

fn state(row: &VarDictionary) -> VarDictionary {
    row.at("state").to()
}
fn weapon(state: &VarDictionary) -> StringName {
    StringName::from(&state.at("id").stringify())
}
fn rounds(state: &VarDictionary, key: &str) -> i64 {
    state.get(key).map_or(0, |v| v.to())
}

fn nearest(
    drops: &Obj,
    arsenal: Option<&Obj>,
    at: Vector3,
    aim: Vector3,
    radius: f64,
    team: i64,
    empty_only: bool,
) -> i64 {
    let rules = drops.get("rules").to::<Obj>();
    if !rules.get("allow_pickup").booleanize() {
        return 0;
    }
    let Some(rows) = drops::rows(drops) else {
        return 0;
    };
    let found = rows.bind().nearest(at, aim, radius);
    let restricted = rules.get("team_only").booleanize() && team != 0;
    let entries = drops::entries(drops);
    for &id in found.as_slice() {
        let Some(row) = entries
            .get(id)
            .and_then(|v| v.try_to::<VarDictionary>().ok())
        else {
            continue;
        };
        if restricted {
            let owner = row.at("team").to::<i64>();
            if owner != 0 && owner != team {
                continue;
            }
        }
        if let Some(arsenal) = arsenal {
            let Some(def) = definition(arsenal, &weapon(&state(&row))) else {
                continue;
            };
            if empty_only && has_slot(arsenal, def.get("slot").to()) {
                continue;
            }
        }
        return id;
    }
    0
}

pub(super) fn resolved(rules: &Obj, source: &Variant) -> Obj {
    if !RULES.extends(rules) || RULES.own(rules) != 0 {
        return rules
            .clone()
            .call("resolve", std::slice::from_ref(source))
            .to();
    }
    let Ok(class) = source.try_to::<Obj>() else {
        return rules.clone();
    };
    let mut result = rules
        .get("_rules_type")
        .to::<Obj>()
        .call("new", &[])
        .to::<Obj>();
    for spec in rules.get("_specs").to::<VarArray>().iter_shared() {
        let key = StringName::from(&spec.to::<VarArray>().at(1).stringify());
        result.set(&key, &rules.get(&key));
    }
    for (name, key) in [
        ("drop_allowed", "key_enabled"),
        ("drop_on_death", "on_death"),
        ("drop_lifetime", "lifetime"),
        ("drop_key_hold", "key_hold"),
        ("drop_throw_force", "throw_force"),
        ("drop_throw_up", "throw_up"),
        ("drop_pickup_radius", "pickup_radius"),
        ("drop_use_radius", "use_radius"),
    ] {
        let value = class.get(name);
        if matches!(value.get_type(), VariantType::NIL | VariantType::BOOL) {
            continue;
        }
        let number = crate::game_frame::float(&value);
        if number < 0.0 {
            continue;
        }
        if matches!(key, "key_enabled" | "on_death") {
            result.set(key, &(number > 0.0).to_variant())
        } else {
            result.set(key, &number.to_variant())
        }
    }
    result
}

fn swap_hold(rules: &Obj, source: &Variant) -> bool {
    let rules = if !RULES.extends(rules) || RULES.own(rules) != 0 {
        resolved(rules, source)
    } else {
        rules.clone()
    };
    rules.get("swap_hold").booleanize()
}

pub(crate) fn prompt(
    drops: &mut Obj,
    arsenal: Option<Obj>,
    at: Vector3,
    aim: Vector3,
    source: &Variant,
    team: i64,
) -> VarDictionary {
    if custom(drops, 1) {
        return drops
            .call("prompt_for", vslice![arsenal, at, aim, *source, team])
            .to();
    }
    let mut answer = VarDictionary::new();
    if !may_reach(drops, at, source, false) {
        return answer;
    }
    let rules = drops.get("rules").to::<Obj>();
    let id = nearest(
        drops,
        None,
        at,
        aim,
        radius_for(&rules, source, false),
        team,
        false,
    );
    let Some((entry, body)) = drops::entry(drops, id) else {
        return answer;
    };
    let state = state(&entry);
    let weapon = weapon(&state);
    let reserve = rounds(&state, "reserve");
    let magazine = rounds(&state, "magazine");
    let mut can = true;
    let mut mode = "take";
    let mut hold = false;
    let mut ammo_ok = false;
    if let Some(arsenal) = arsenal
        && !arsenal.get("catalogue").is_nil()
    {
        let def = definition(&arsenal, &weapon);
        can = def.is_some();
        if let Some(def) = def {
            let number = def.get("slot").to();
            let inventory = Inventory::of(&arsenal, number, &weapon);
            if inventory.carries {
                mode = "ammo";
                hold = true;
            } else if has_slot(&arsenal, number) && inventory.full {
                mode = "swap";
                hold = swap_hold(&rules, source);
            }
            if mode != "take" && reserve + magazine > 0 {
                let pool = def.get("ammo_type").to::<StringName>();
                if !pool.is_empty() && inventory.matches(&pool) {
                    let (have, cap) = carry::counts(&arsenal, &pool);
                    ammo_ok = cap <= 0 || have < cap;
                }
            }
        }
    }
    answer.set("id", id);
    answer.set("weapon", &weapon);
    answer.set("magazine", magazine);
    answer.set("reserve", reserve);
    answer.set("can_take", can);
    answer.set("mode", mode);
    answer.set("hold", hold);
    answer.set("ammo_ok", ammo_ok);
    answer.set("at", body.get_global_position());
    answer.set("fitted", state.contains_key("fit"));
    answer
}

fn changed(drops: &mut Obj, id: i64, state: &VarDictionary) {
    if custom(drops, 32) {
        drops.call("_touch", vslice![id]);
    } else {
        let clock = drops.get("_clock").to::<f64>();
        drops::entries(drops)
            .at(id)
            .to::<VarDictionary>()
            .set("touched", clock);
        if let Some(mut rows) = drops::rows(drops) {
            rows.bind_mut().touched(id, clock)
        }
    }
    drops::bump(drops, "_revision");
    drops::bump(drops, "_contents_revision");
    drops.emit_signal("ammo_changed", vslice![id, *state]);
}

fn unload(
    drops: &mut Obj,
    arsenal: &mut Obj,
    id: i64,
    taker: i64,
    mut state: VarDictionary,
    def: &Obj,
) -> i64 {
    let pool = def.get("ammo_type").to::<StringName>();
    let reserve = rounds(&state, "reserve");
    let mag = rounds(&state, "magazine");
    if pool.is_empty() || reserve + mag <= 0 {
        return 0;
    }
    let added = carry::add_ammo(arsenal, &pool, reserve + mag);
    if added <= 0 {
        return 0;
    }
    if added >= reserve + mag {
        drops::remove(drops, id, taker, true)
    } else {
        let from_reserve = added.min(reserve);
        state.set("reserve", reserve - from_reserve);
        state.set("magazine", mag - (added - from_reserve));
        changed(drops, id, &state);
    }
    id
}

fn trade_fit(
    drops: &Obj,
    arsenal: &mut Obj,
    number: i64,
    state: &mut VarDictionary,
    def: &Obj,
) -> Option<bool> {
    if arsenal.get("attachments").is_nil() {
        return Some(false);
    }
    let held = crate::gs_weapon::inventory::front(arsenal, number)
        .and_then(|slot| crate::gs_weapon::inventory::fit_state(&slot))
        .unwrap_or_default();
    let incoming = state
        .get("fit")
        .and_then(|v| v.try_to::<VarDictionary>().ok())
        .unwrap_or_default();
    if held == incoming {
        return Some(false);
    }
    let mut script = drops.get("_fitting_type").to::<Obj>();
    let mut data = incoming;
    if data.is_empty() {
        data.set("weapon", &def.get("id").stringify())
    }
    let fit = crate::gs_weapon::fitting::from_state(&mut script, &data)?;
    if !crate::gs_weapon::fitting::apply(arsenal, number, &fit) {
        return None;
    }
    if held.is_empty() {
        state.remove("fit");
    } else {
        state.set("fit", &held)
    }
    Some(true)
}

fn replace(
    drops: &mut Obj,
    arsenal: &mut Obj,
    id: i64,
    mut state: VarDictionary,
    def: &Obj,
    front: Option<Obj>,
) -> i64 {
    let Some(mut mine) = front else { return 0 };
    if slot_id(&mine) != def.get("id").to::<StringName>() {
        return 0;
    }
    let held_mag = mine.get("magazine").to::<i64>();
    let held_fm = mine.get("fire_mode_index").to::<i64>();
    let mag = rounds(&state, "magazine").clamp(0, def.get("magazine").to::<i64>().max(0));
    let mode = rounds(&state, "fm");
    let Some(traded) = trade_fit(drops, arsenal, def.get("slot").to(), &mut state, def) else {
        return 0;
    };
    if !traded && held_mag == mag && held_fm == mode {
        return 0;
    }
    mine.set("magazine", &mag.to_variant());
    let count = carry::modes_count(arsenal, &mine.get("def").to());
    mine.set(
        "fire_mode_index",
        &mode.clamp(0, count.saturating_sub(1) as i64).to_variant(),
    );
    state.set("magazine", held_mag);
    if held_fm == 0 {
        state.remove("fm");
    } else {
        state.set("fm", held_fm)
    }
    changed(drops, id, &state);
    id
}

struct Request<'a> {
    at: Vector3,
    aim: Vector3,
    taker: i64,
    source: &'a Variant,
    held: bool,
    keyed: bool,
    rules: Obj,
}

fn give(arsenal: &mut Obj, weapon: &StringName, state: &VarDictionary) -> bool {
    let given = inventory::give(arsenal, weapon, false);
    if !given.get("ok").booleanize() {
        return false;
    }
    inventory::apply_dropped(arsenal, state);
    true
}

fn take(drops: &mut Obj, mut arsenal: Obj, id: i64, request: Request) -> i64 {
    let Some((entry, body)) = drops::entry(drops, id) else {
        return 0;
    };
    let state = state(&entry);
    let weapon = weapon(&state);
    let mut swapped = VarDictionary::new();
    let mut restore = None;
    if let Some(def) = definition(&arsenal, &weapon) {
        let number = def.get("slot").to::<i64>();
        if has_slot(&arsenal, number) {
            let inventory = Inventory::of(&arsenal, number, &weapon);
            if inventory.carries {
                if request.held && request.keyed {
                    return replace(drops, &mut arsenal, id, state, &def, inventory.front);
                }
                return unload(drops, &mut arsenal, id, request.taker, state, &def);
            }
            if inventory.full {
                if request.keyed && !request.held && swap_hold(&request.rules, request.source) {
                    if !inventory.matches(&def.get("ammo_type").to()) {
                        return 0;
                    }
                    return unload(drops, &mut arsenal, id, request.taker, state, &def);
                }
                let current = if !ARSENAL.extends(&arsenal) || ARSENAL.own(&arsenal) & 16 != 0 {
                    arsenal.call("current_slot", &[]).to::<i64>()
                } else {
                    arsenal.get("_current").to()
                };
                if current == number {
                    restore = Some(number)
                }
                swapped = inventory::drop_slot(&mut arsenal, number, &drops.get("keep_slots").to());
                if swapped.is_empty() {
                    return 0;
                }
            }
        }
    }
    if !give(&mut arsenal, &weapon, &state) {
        if !swapped.is_empty() {
            let old = StringName::from(&swapped.at("id").stringify());
            inventory::give(&mut arsenal, &old, false);
            inventory::apply_dropped(&mut arsenal, &swapped);
        }
        return 0;
    }
    if let Some(number) = restore {
        inventory::bring_to_hand(&mut arsenal, number);
    }
    let lay = body.get_global_position();
    drops::remove(drops, id, request.taker, true);
    if !swapped.is_empty() {
        let rules = resolved(&request.rules, request.source);
        super::spawn::put_out(
            drops,
            swapped,
            lay,
            request.at,
            request.aim,
            request.taker,
            &rules,
        );
    }
    id
}

pub(crate) fn use_key(
    drops: &mut Obj,
    arsenal: Option<Obj>,
    at: Vector3,
    aim: Vector3,
    taker: i64,
    source: &Variant,
    held: bool,
) -> i64 {
    if custom(drops, 4) {
        return drops
            .call("use", vslice![arsenal, at, aim, taker, *source, held])
            .to();
    }
    let Some(arsenal) = arsenal else { return 0 };
    if !drops.get("is_authority").booleanize() {
        return 0;
    }
    let rules = drops.get("rules").to::<Obj>();
    let side = team(drops, taker);
    let radius = if RULES.extends(&rules) && RULES.own(&rules) == 0 {
        radius_for(&rules, source, false)
    } else {
        resolved(&rules, source).get("use_radius").to()
    };
    let id = nearest(drops, Some(&arsenal), at, aim, radius, side, false);
    take(
        drops,
        arsenal,
        id,
        Request {
            at,
            aim,
            taker,
            source,
            held,
            keyed: true,
            rules,
        },
    )
}

pub(super) fn walk(drops: &mut Obj, arsenal: Obj, at: Vector3, taker: i64, rules: Obj) -> i64 {
    if custom(drops, 8) {
        return drops
            .call("_take_near", vslice![arsenal, at, taker, rules])
            .to();
    }
    let side = team(drops, taker);
    let id = nearest(
        drops,
        Some(&arsenal),
        at,
        Vector3::ZERO,
        rules.get("pickup_radius").to(),
        side,
        true,
    );
    take(
        drops,
        arsenal,
        id,
        Request {
            at,
            aim: Vector3::ZERO,
            taker,
            source: &Variant::nil(),
            held: false,
            keyed: false,
            rules,
        },
    )
}

pub(crate) fn take_for(
    drops: &mut Obj,
    arsenal: Option<Obj>,
    at: Vector3,
    taker: i64,
    source: &Variant,
) -> i64 {
    if custom(drops, 2) {
        return drops
            .call("take_for", vslice![arsenal, at, taker, *source])
            .to();
    }
    let Some(arsenal) = arsenal else { return 0 };
    if !drops.get("is_authority").booleanize() {
        return 0;
    }
    let rules = drops.get("rules").to::<Obj>();
    if !rules.get("auto_pickup").booleanize() || !may_reach(drops, at, source, true) {
        return 0;
    }
    walk(drops, arsenal, at, taker, resolved(&rules, source))
}

#[godot_api(secondary)]
impl GSSimWeaponTicks {
    /// The best drop within [param radius] of [param at], 0 for none: nearest first, one that is aimed at before that.
    #[func]
    fn nearest_drop(drops: Obj, at: Vector3, aim: Vector3, radius: f64) -> i64 {
        nearest(&drops, None, at, aim, radius, 0, false)
    }
    #[func]
    fn prompt_for(
        mut drops: Obj,
        arsenal: Option<Obj>,
        at: Vector3,
        aim: Vector3,
        source: Option<Obj>,
        team: i64,
    ) -> VarDictionary {
        let _entered = crate::stock::entered(&drops, "prompt_for");
        prompt(&mut drops, arsenal, at, aim, &source.to_variant(), team)
    }
    #[func]
    fn use_drop(
        mut drops: Obj,
        arsenal: Option<Obj>,
        at: Vector3,
        aim: Vector3,
        taker: i64,
        source: Option<Obj>,
        held: bool,
    ) -> i64 {
        let _entered = crate::stock::entered(&drops, "use");
        use_key(
            &mut drops,
            arsenal,
            at,
            aim,
            taker,
            &source.to_variant(),
            held,
        )
    }
    #[func]
    fn take_for(
        mut drops: Obj,
        arsenal: Option<Obj>,
        at: Vector3,
        taker: i64,
        source: Option<Obj>,
    ) -> i64 {
        let _entered = crate::stock::entered(&drops, "take_for");
        take_for(&mut drops, arsenal, at, taker, &source.to_variant())
    }
    #[func]
    fn take_near(mut drops: Obj, arsenal: Option<Obj>, at: Vector3, taker: i64, rules: Obj) -> i64 {
        let _entered = crate::stock::entered(&drops, "_take_near");
        if !drops.get("is_authority").booleanize() {
            return 0;
        }
        arsenal.map_or(0, |arsenal| walk(&mut drops, arsenal, at, taker, rules))
    }
}
