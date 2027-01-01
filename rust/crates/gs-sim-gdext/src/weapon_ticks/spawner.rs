//! Timers, weighted draws and hand-offs for a stock GSWeaponSpawner.
use super::{GSSimWeaponTicks, Obj};
use crate::{random, stock::Stock};
use godot::builtin::AnyArray;
use godot::prelude::*;

static SPAWNER: Stock = Stock::new(
    "gs_weapon_spawner.gd",
    &[
        "_try_spawn",
        "_remove",
        "_schedule",
        "_group_alive",
        "roll",
        "_stream",
        "_note_due",
        "_spawn_event",
    ],
);
static CONFIG: Stock = Stock::new(
    "gs_weapon_spawner_config.gd",
    &["max_scale", "respawn_scale", "pool_override"],
);
static POOL: Stock = Stock::new("gs_weapon_spawn_pool.gd", &["pick", "candidates"]);
static STREAM: Stock = Stock::new("gs_random_stream.gd", &["stream", "stream_for", "unit_at"]);

fn custom(spawner: &Obj, mask: u32) -> bool {
    !SPAWNER.extends(spawner) || SPAWNER.own(spawner) & mask != 0
}

fn setting(spawner: &Obj, key: &str, method: &str, mask: u32) -> Variant {
    let mut config = spawner.get("config").to::<Obj>();
    if !CONFIG.extends(&config) || CONFIG.own(&config) & mask != 0 {
        return config.call(method, &[]);
    }
    config.get("_settings").to::<VarDictionary>().at(key)
}

fn stream(spawner: &Obj, key: &StringName, index: i64) -> f64 {
    let mut root = spawner.get("_root").to::<Obj>();
    let round = spawner.get("round_number").to::<i64>();
    if custom(spawner, 32) {
        let mut own = spawner.clone().call("_stream", vslice![*key]).to::<Obj>();
        return own.call("unit_at", vslice![index]).to();
    }
    if !STREAM.extends(&root) || STREAM.own(&root) != 0 {
        let mut child = root.call("stream", vslice![*key]).to::<Obj>();
        let mut draw = child
            .call("stream_for", vslice![StringName::from("round"), round])
            .to::<Obj>();
        return draw.call("unit_at", vslice![index]).to();
    }
    let parent = root.get("_key").to::<i64>() as u64;
    let site = random::child(parent, &key.to_string());
    let child = random::child(site, "round");
    random::unit_at(random::mix(child ^ random::mix(round as u64)), index)
}

fn strings(filter: &VarDictionary, key: &str) -> Vec<GString> {
    let Some(value) = filter.get(key) else {
        return Vec::new();
    };
    match value.get_type() {
        VariantType::STRING | VariantType::STRING_NAME => value
            .stringify()
            .to_string()
            .split(',')
            .filter(|s| !s.is_empty())
            .map(|s| GString::from(s.trim()))
            .collect(),
        VariantType::PACKED_STRING_ARRAY => value
            .to::<PackedStringArray>()
            .as_slice()
            .iter()
            .map(|s| GString::from(s.to_string().trim()))
            .collect(),
        VariantType::ARRAY => value
            .to::<AnyArray>()
            .iter_shared()
            .map(|s| GString::from(s.stringify().to_string().trim()))
            .collect(),
        _ => Vec::new(),
    }
}

fn pick(pool: &mut Obj, filter: &VarDictionary, unit: f64) -> VarDictionary {
    if !POOL.extends(pool) || POOL.own(pool) & 1 != 0 {
        return pool.call("pick", vslice![*filter, unit]).to();
    }
    let entries = if POOL.own(pool) & 2 != 0 {
        pool.call("candidates", vslice![*filter]).to::<AnyArray>()
    } else {
        pool.get("entries").to::<AnyArray>()
    };
    let mut allowed = allowed(&entries, filter);
    let total: f64 = allowed.iter().map(|(weight, _)| weight).sum();
    if total <= 0.0 {
        return VarDictionary::new();
    }
    let mut target = unit.clamp(0.0, 0.9999999) * total;
    for (weight, row) in &allowed {
        target -= weight;
        if target < 0.0 {
            return row.clone();
        }
    }
    allowed
        .pop()
        .map_or_else(VarDictionary::new, |(_, row)| row)
}

/// The entries a filter lets through, with their weights, in pool order.
fn allowed(entries: &AnyArray, filter: &VarDictionary) -> Vec<(f64, VarDictionary)> {
    let any = strings(filter, "tags_any");
    let all = strings(filter, "tags_all");
    let none = strings(filter, "tags_none");
    let ids = strings(filter, "ids");
    let mut out = Vec::new();
    for entry in entries.iter_shared() {
        let row = entry.to::<VarDictionary>();
        let weight = row.at("weight").to::<f64>();
        if weight <= 0.0 || (!ids.is_empty() && !ids.contains(&row.at("id").stringify())) {
            continue;
        }
        let tags = row.at("tags").to::<PackedStringArray>();
        let includes = |s: &GString| tags.as_slice().contains(s);
        if (!any.is_empty() && !any.iter().any(includes))
            || !all.iter().all(includes)
            || none.iter().any(includes)
        {
            continue;
        }
        out.push((weight, row));
    }
    out
}

fn roll(spawner: &mut Obj, site: &Obj, index: i64) -> VarDictionary {
    let id = site.get("id").to::<StringName>();
    if custom(spawner, 16) {
        return spawner.call("roll", vslice![id, index]).to();
    }
    let item = site.get("item").to::<StringName>();
    if !item.is_empty() {
        let mut entry = VarDictionary::new();
        entry.set("id", &item);
        entry.set("kind", &site.get("kind"));
        entry.set(
            "data",
            &site.get("data").to::<VarDictionary>().duplicate_deep(),
        );
        return entry;
    }
    let pool = StringName::from(&setting(spawner, "spawner_pool", "pool_override", 4).stringify());
    let pool = if pool.is_empty() {
        site.get("pool").to::<StringName>()
    } else {
        pool
    };
    let pools = spawner
        .get("_structure")
        .to::<VarDictionary>()
        .get("pools")
        .and_then(|v| v.try_to::<VarDictionary>().ok());
    let Some(mut pool) = pools
        .and_then(|p| p.get(&pool))
        .and_then(|v| v.try_to::<Obj>().ok())
    else {
        return VarDictionary::new();
    };
    pick(
        &mut pool,
        &site.get("filter").to(),
        stream(spawner, &id, index.wrapping_mul(2)),
    )
}

fn group_full(spawner: &mut Obj, site: &Obj) -> bool {
    let group = site.get("group").to::<StringName>();
    if group.is_empty() {
        return false;
    }
    let groups = spawner
        .get("_structure")
        .to::<VarDictionary>()
        .get("groups")
        .and_then(|v| v.try_to::<VarDictionary>().ok());
    let Some(cap) = groups.and_then(|g| g.get(&group)) else {
        return false;
    };
    let cap = crate::game_frame::float(&cap);
    let scale =
        crate::game_frame::float(&setting(spawner, "spawner_max_scale", "max_scale", 1)).max(0.0);
    let max = ((cap * scale).round() as i64).max(i64::from(cap > 0.0));
    let count = if custom(spawner, 8) {
        spawner.call("_group_alive", vslice![group]).to::<i64>()
    } else {
        let sites = spawner.get("_sites").to::<VarDictionary>();
        spawner
            .get("_live")
            .to::<VarDictionary>()
            .iter_shared()
            .filter(|(_, row)| {
                let site = sites.at(&row.to::<VarDictionary>().at("site")).to::<Obj>();
                site.get("group").to::<StringName>() == group
            })
            .count() as i64
    };
    count >= max
}

fn warn(spawner: &Obj, site: &Obj) {
    let id = site.get("id").to::<StringName>();
    let mut warned = spawner.get("_warned").to::<VarDictionary>();
    if warned.contains_key(&id) {
        return;
    }
    warned.set(&id, true);
    let mut fields = VarDictionary::new();
    fields.set("site", &GString::from(&id));
    fields.set("pool", &site.get("pool").stringify());
    spawner.get("_log_type").to::<Obj>().call(
        "warn",
        vslice![
            "weapon.spawner",
            "a spawner site has nothing to draw",
            fields
        ],
    );
}

fn spawn_event(spawner: &mut Obj, instance: i64) -> VarArray {
    if custom(spawner, 128) {
        return spawner.call("_spawn_event", vslice![instance]).to();
    }
    let info = spawner
        .get("_live")
        .to::<VarDictionary>()
        .at(instance)
        .to::<VarDictionary>();
    let site = spawner
        .get("_sites")
        .to::<VarDictionary>()
        .at(&info.at("site"))
        .to::<Obj>();
    varray![
        &StringName::from("spawn"),
        instance,
        &info.at("site"),
        &info.at("item"),
        &info.at("kind"),
        &site.get("position"),
        &site.get("rotation_y"),
        &info.at("data")
    ]
}

pub(super) fn try_spawn(spawner: &mut Obj, site: &Variant, slot: &VarDictionary) -> bool {
    if custom(spawner, 1) {
        return spawner
            .call("_try_spawn", vslice![*site, *slot])
            .booleanize();
    }
    let Ok(site) = site.try_to::<Obj>() else {
        return false;
    };
    if group_full(spawner, &site) {
        return false;
    }
    let id = site.get("id").to::<StringName>();
    let mut draws = spawner.get("_draws").to::<VarDictionary>();
    let index = draws.get(&id).map_or(0, |v| v.to::<i64>());
    let entry = roll(spawner, &site, index);
    draws.set(&id, index + 1);
    let now = spawner.get("_now").to::<f64>();
    let mut slot = slot.clone();
    if entry.is_empty() {
        warn(spawner, &site);
        let tries = slot.get("retries").map_or(0, |v| v.to::<i64>());
        slot.set("retries", tries + 1);
        slot.set("ready", if tries < 5 { now + 5.0 } else { -1.0 });
        return true;
    }
    slot.set("retries", 0);
    let instance = spawner.get("_next_instance").to::<i64>();
    spawner.set("_next_instance", &(instance + 1).to_variant());
    let mut data = site.get("data").to::<VarDictionary>().duplicate_deep();
    if let Some(fields) = entry
        .get("data")
        .and_then(|v| v.try_to::<VarDictionary>().ok())
    {
        for (key, value) in fields.iter_shared() {
            data.set(&key, &value)
        }
    }
    let kind = site.get("kind").to::<StringName>();
    let kind = if kind.is_empty() {
        entry
            .get("kind")
            .unwrap_or_else(|| StringName::from("weapon").to_variant())
    } else {
        kind.to_variant()
    };
    let life = site.get("lifetime_seconds").to::<f64>();
    slot.set("inst", instance);
    slot.set("until", if life > 0.0 { now + life } else { 0.0 });
    let mut info = VarDictionary::new();
    info.set("site", &id);
    info.set("item", &entry.at("id"));
    info.set("kind", &kind);
    info.set("data", &data);
    info.set("slot", &slot);
    spawner
        .get("_live")
        .to::<VarDictionary>()
        .set(instance, &info);
    spawner.emit_signal(
        "spawned",
        vslice![instance, id, entry.at("id"), kind, site.get("position")],
    );
    let event = spawn_event(spawner, instance);
    spawner.emit_signal("changed", vslice![event]);
    true
}

pub(crate) fn take(spawner: &mut Obj, instance: i64, taker: &StringName) {
    if crate::zz_own::says_again(spawner, &["take"]) {
        spawner.call("take", vslice![instance, *taker]);
        return;
    }
    let Some(info) = spawner.get("_live").to::<VarDictionary>().get(instance) else {
        return;
    };
    let info = info.to::<VarDictionary>();
    let slot = info.at("slot").to::<VarDictionary>();
    remove(spawner, instance, taker);
    let site = spawner
        .get("_sites")
        .to::<VarDictionary>()
        .at(&info.at("site"));
    schedule(spawner, &site, &slot);
}

pub(super) fn remove(spawner: &mut Obj, instance: i64, taker: &StringName) {
    if custom(spawner, 2) {
        spawner.call("_remove", vslice![instance, *taker]);
        return;
    }
    let Some(info) = spawner.get("_live").to::<VarDictionary>().remove(instance) else {
        return;
    };
    let info = info.to::<VarDictionary>();
    spawner.emit_signal(
        "taken",
        vslice![instance, info.at("site"), info.at("item"), *taker],
    );
    spawner.emit_signal(
        "changed",
        vslice![varray![&StringName::from("take"), instance, taker]],
    );
}

pub(super) fn schedule(spawner: &mut Obj, site: &Variant, slot: &VarDictionary) {
    if custom(spawner, 4) {
        spawner.call("_schedule", vslice![*site, *slot]);
        return;
    }
    let Ok(site) = site.try_to::<Obj>() else {
        return;
    };
    let mut slot = slot.clone();
    slot.set("inst", 0);
    if site.get("one_shot").booleanize() {
        slot.set("ready", -1.0);
        return;
    }
    let id = site.get("id").to::<StringName>();
    let index = spawner
        .get("_draws")
        .to::<VarDictionary>()
        .get(&id)
        .map_or(0, |v| v.to::<i64>());
    let jitter = stream(spawner, &id, index.wrapping_mul(2).wrapping_add(1))
        * site.get("respawn_jitter").to::<f64>();
    let scale = crate::game_frame::float(&setting(
        spawner,
        "spawner_respawn_scale",
        "respawn_scale",
        2,
    ))
    .max(0.05);
    let ready = spawner.get("_now").to::<f64>()
        + site.get("respawn_seconds").to::<f64>() * scale * (1.0 + jitter);
    slot.set("ready", ready);
    if custom(spawner, 64) {
        spawner.call("_note_due", vslice![slot]);
    } else if ready >= 0.0 {
        let due = spawner.get("_due").to::<f64>().min(ready);
        spawner.set("_due", &due.to_variant());
    }
}

#[godot_api(secondary)]
impl GSSimWeaponTicks {
    #[func]
    pub(crate) fn spawner_roll(mut spawner: Obj, id: StringName, index: i64) -> VarDictionary {
        let _entered = crate::stock::entered(&spawner, "roll");
        let Some(site) = spawner
            .get("_sites")
            .to::<VarDictionary>()
            .get(&id)
            .and_then(|v| v.try_to::<Obj>().ok())
        else {
            return VarDictionary::new();
        };
        roll(&mut spawner, &site, index)
    }
    /// One weighted draw from a spawn pool, `unit` in 0..1; empty when nothing fits.
    #[func]
    fn pool_pick(mut pool: Obj, filter: VarDictionary, unit: f64) -> VarDictionary {
        pick(&mut pool, &filter, unit)
    }
    /// The entries of a spawn pool that `filter` lets through.
    #[func]
    fn pool_candidates(pool: Obj, filter: VarDictionary) -> Array<VarDictionary> {
        allowed(&pool.get("entries").to::<AnyArray>(), &filter)
            .into_iter()
            .map(|(_, row)| row)
            .collect()
    }
    #[func]
    fn spawner_remove(mut spawner: Obj, instance: i64, taker: StringName) {
        let _entered = crate::stock::entered(&spawner, "_remove");
        remove(&mut spawner, instance, &taker)
    }
    #[func]
    fn spawner_schedule(mut spawner: Obj, site: Obj, slot: VarDictionary) {
        let _entered = crate::stock::entered(&spawner, "_schedule");
        schedule(&mut spawner, &site.to_variant(), &slot)
    }
    #[func]
    fn spawner_event(mut spawner: Obj, instance: i64) -> VarArray {
        let _entered = crate::stock::entered(&spawner, "_spawn_event");
        spawn_event(&mut spawner, instance)
    }
}
