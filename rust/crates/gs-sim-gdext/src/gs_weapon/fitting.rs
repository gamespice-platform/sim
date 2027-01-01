//! Attachment wire order and the definition a weapon keeps after a refit.
use super::arsenal::GSSimArsenalTurn;
use super::inventory;
mod choices;
use crate::stock::Stock;
pub(crate) use choices::{choices, error, toggle, validate};
use godot::classes::Script;
use godot::prelude::*;
use godot::tools::try_load;
type Obj = Gd<Object>;

static CATALOGUE: Stock = Stock::new(
    "gs_weapon_attachments.gd",
    &[
        "code_bits",
        "encode",
        "decode",
        "choices_for",
        "ids",
        "apply",
        "validate_fitting",
        "fit_fresh",
        "conform",
        "_clashes",
        "toggle",
    ],
);
static ATTACHMENT: Stock = Stock::new(
    "gs_weapon_attachment.gd",
    &["fits", "apply_to", "_owner_of", "_apply_param"],
);
static FIT: Stock = Stock::new(
    "gs_weapon_fitting.gd",
    &[
        "attachment_on",
        "mounts",
        "key",
        "duplicate_fitting",
        "is_empty",
        "fit",
    ],
);
static ARSENAL: Stock = Stock::new(
    "gs_weapon_arsenal.gd",
    &["fit", "_apply_fitting", "fitting_at"],
);
static FACTORY: &str = "res://addons/gs_weapon/core/gs_weapon_fitting.gd";

fn fits(att: &mut Obj, def: &Obj) -> bool {
    if !ATTACHMENT.extends(att) || ATTACHMENT.own(att) & 1 != 0 {
        return att.call("fits", vslice![*def]).booleanize();
    }
    let mounts = def.get("mounts").to::<Array<StringName>>();
    if !mounts.contains(&att.get("mount").to::<StringName>()) {
        return false;
    }
    let slots = att.get("fits_slots").to::<Array<i64>>();
    if !slots.is_empty() && !slots.contains(def.get("slot").to::<i64>()) {
        return false;
    }
    let tags = def.get("tags").to::<Array<StringName>>();
    if att
        .get("excludes_tags")
        .to::<Array<StringName>>()
        .iter_shared()
        .any(|t| tags.contains(&t))
    {
        return false;
    }
    let wanted = att.get("fits_tags").to::<Array<StringName>>();
    let weapons = att.get("fits_weapons").to::<Array<StringName>>();
    (wanted.is_empty() && weapons.is_empty())
        || weapons.contains(&def.get("id").to::<StringName>())
        || wanted.iter_shared().any(|t| tags.contains(&t))
}

struct Layout {
    mounts: Array<StringName>,
    choices: VarArray,
    widths: PackedInt32Array,
}

fn layout(catalogue: &mut Obj, def: &Obj) -> Layout {
    let mut layouts = catalogue.get("_layouts").to::<VarDictionary>();
    let mut key: VarArray = varray![
        &def.get("id"),
        &def.get("slot"),
        &def.get("mounts"),
        &def.get("tags")
    ];
    let row = if let Some(hit) = layouts.get(&key) {
        hit.to::<VarArray>()
    } else {
        // Own both arrays in the key so that editing a definition cannot invalidate the hash.
        let mut mounts = def
            .get("mounts")
            .to::<Array<StringName>>()
            .duplicate_shallow();
        key.set(2, &mounts.to_variant());
        key.set(
            3,
            &def.get("tags")
                .to::<Array<StringName>>()
                .duplicate_shallow()
                .to_variant(),
        );
        let mut ordered: Vec<_> = mounts.iter_shared().collect();
        ordered.sort_by_key(|m| m.to_string());
        mounts = Array::from(ordered.as_slice());
        let by_id = catalogue.get("_by_id").to::<VarDictionary>();
        let mut choices = VarArray::new();
        let mut widths = PackedInt32Array::new();
        let mut accepted = Vec::new();
        let provided = if CATALOGUE.own(catalogue) & 8 != 0 {
            Some(
                catalogue
                    .call("choices_for", vslice![*def])
                    .to::<VarDictionary>(),
            )
        } else {
            let ids = if CATALOGUE.own(catalogue) & 16 != 0 {
                catalogue.call("ids", &[]).to::<Array<StringName>>()
            } else {
                let mut ids: Vec<_> = by_id
                    .keys_array()
                    .iter_shared()
                    .map(|id| id.to::<StringName>())
                    .collect();
                ids.sort_by_key(|id| id.to_string());
                Array::from(ids.as_slice())
            };
            for id in ids.iter_shared() {
                let mut att = by_id.get(&id).unwrap().to::<Obj>();
                if fits(&mut att, def) {
                    accepted.push((id, att.get("mount").to::<StringName>()))
                }
            }
            None
        };
        for mount in mounts.iter_shared() {
            let mut ids = Array::<StringName>::new();
            if let Some(table) = &provided {
                ids = table.get(&mount).unwrap().to();
            } else {
                for (id, at) in &accepted {
                    if at == &mount {
                        ids.push(id)
                    }
                }
            }
            widths.push((usize::BITS - ids.len().leading_zeros()) as i32);
            choices.push(&ids.to_variant());
        }
        let row = varray![&mounts, &choices, &widths];
        layouts.set(&key, &row);
        row
    };
    Layout {
        mounts: row.at(0).to(),
        choices: row.at(1).to(),
        widths: row.at(2).to(),
    }
}

pub(crate) fn bits(catalogue: &mut Obj, def: &Obj) -> i64 {
    if !CATALOGUE.extends(catalogue) || CATALOGUE.own(catalogue) & 1 != 0 {
        return catalogue.call("code_bits", vslice![*def]).to();
    }
    stock_bits(catalogue, def)
}

pub(super) fn stock_bits(catalogue: &mut Obj, def: &Obj) -> i64 {
    layout(catalogue, def)
        .widths
        .as_slice()
        .iter()
        .map(|bits| i64::from(*bits))
        .sum()
}

pub(crate) fn encode(catalogue: &mut Obj, def: &Obj, fit: &mut Obj) -> i64 {
    if !CATALOGUE.extends(catalogue) || CATALOGUE.own(catalogue) & 2 != 0 {
        return catalogue.call("encode", vslice![*def, *fit]).to();
    }
    stock_encode(catalogue, def, fit)
}

pub(super) fn stock_encode(catalogue: &mut Obj, def: &Obj, fit: &mut Obj) -> i64 {
    let layout = layout(catalogue, def);
    let fitted = fit.get("_fitted").to::<VarDictionary>();
    let mut shift = 0;
    let mut code = 0i64;
    for (i, mount) in layout.mounts.iter_shared().enumerate() {
        let id = if !FIT.extends(fit) || FIT.own(fit) & 1 != 0 {
            Some(fit.call("attachment_on", vslice![mount]))
        } else {
            fitted.get(&mount)
        };
        if let Some(id) = id {
            let ids = layout.choices.at(i).to::<Array<StringName>>();
            if let Some(index) = ids.find(&id.to::<StringName>(), None) {
                code |= (index as i64 + 1).wrapping_shl(shift);
            }
        }
        shift += layout.widths[i] as u32;
    }
    code
}

pub(crate) fn key(fit: &Obj) -> GString {
    if !FIT.extends(fit) || FIT.own(fit) & 6 != 0 {
        return fit.clone().call("key", &[]).to();
    }
    let mounted = fit.get("_fitted").to::<VarDictionary>();
    let mut pairs: Vec<_> = mounted
        .iter_shared()
        .map(|(m, id)| (m.stringify().to_string(), id.stringify().to_string()))
        .collect();
    pairs.sort_by(|a, b| a.0.cmp(&b.0));
    let parts: Vec<_> = pairs
        .into_iter()
        .map(|(mount, id)| format!("{mount}={id}"))
        .collect();
    GString::from(parts.join(",").as_str())
}

pub(super) fn fitting(class: &mut Obj, id: &Variant) -> Obj {
    let mut fit = class.call("new", &[]).to::<Obj>();
    fit.set("weapon_id", id);
    fit
}

pub(crate) fn decode(catalogue: &mut Obj, def: &Obj, code: i64) -> Option<Obj> {
    if !CATALOGUE.extends(catalogue) || CATALOGUE.own(catalogue) & 4 != 0 {
        return catalogue.call("decode", vslice![*def, code]).try_to().ok();
    }
    stock_decode(catalogue, def, code)
}

pub(super) fn stock_decode(catalogue: &mut Obj, def: &Obj, code: i64) -> Option<Obj> {
    let mut script = try_load::<Script>(FACTORY).ok()?.upcast::<Object>();
    let fit = fitting(&mut script, &def.get("id"));
    let mut fitted = fit.get("_fitted").to::<VarDictionary>();
    let layout = layout(catalogue, def);
    let mut shift = 0;
    for (i, mount) in layout.mounts.iter_shared().enumerate() {
        let width = layout.widths[i] as u32;
        let index = code.wrapping_shr(shift) & ((1i64 << width) - 1);
        shift += width;
        if index == 0 {
            continue;
        }
        let ids = layout.choices.at(i).to::<Array<StringName>>();
        if let Some(id) = ids.get(index as usize - 1) {
            fitted.set(&mount, &id)
        }
    }
    Some(fit)
}

pub(crate) fn from_state(class: &mut Obj, data: &VarDictionary) -> Option<Obj> {
    let id = data
        .get("weapon")
        .unwrap_or_else(|| GString::new().to_variant())
        .try_to_relaxed::<GString>()
        .ok()?;
    let mounts = data
        .get("mounts")
        .unwrap_or_else(|| VarDictionary::new().to_variant())
        .try_to::<VarDictionary>()
        .ok()?;
    let fit = fitting(class, &StringName::from(&id).to_variant());
    let mut fitted = fit.get("_fitted").to::<VarDictionary>();
    for (key, value) in mounts.iter_shared() {
        let key = StringName::from(&key.try_to_relaxed::<GString>().ok()?);
        let value = StringName::from(&value.try_to_relaxed::<GString>().ok()?);
        fitted.set(&key, &value);
    }
    Some(fit)
}

pub(crate) fn duplicate(fit: &Obj, table: &VarDictionary) -> Option<Obj> {
    let mut class = fit.get_script()?.upcast::<Object>();
    let mut copy = fitting(&mut class, &fit.get("weapon_id"));
    copy.set("_fitted", &table.duplicate_shallow().to_variant());
    Some(copy)
}

pub(crate) fn fitted(catalogue: &Obj, def: &Obj, mounted: &VarDictionary) -> Option<Obj> {
    if mounted.is_empty() {
        return Some(def.clone());
    }
    let mut entries: Vec<_> = mounted
        .iter_shared()
        .map(|(m, id)| (m.stringify().to_string(), id.stringify().to_string()))
        .collect();
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    let mut key = String::new();
    let mut attachments = Vec::new();
    let by_id = catalogue.get("_by_id").to::<VarDictionary>();
    for (mount, id) in entries {
        let mut att = by_id
            .get(&StringName::from(id.as_str()))?
            .try_to::<Obj>()
            .ok()?;
        if att.get("mount").stringify().to_string() != mount
            || !fits(&mut att, def)
            || att
                .get("blocks")
                .to::<Array<StringName>>()
                .iter_shared()
                .any(|block| {
                    mounted
                        .get(&block)
                        .is_some_and(|v| !v.to::<StringName>().is_empty())
                })
        {
            return None;
        }
        if !key.is_empty() {
            key.push(',')
        }
        key.push_str(&mount);
        key.push('=');
        key.push_str(&id);
        attachments.push(att);
    }
    let mut cache = catalogue.get("_fitted").to::<VarDictionary>();
    let key = varray![def, &def.get("revision"), &GString::from(key.as_str())];
    if let Some(hit) = cache.get(&key) {
        return hit.try_to().ok();
    }
    let mut copy = def
        .clone()
        .call("duplicate_deep", vslice![2i64])
        .try_to::<Obj>()
        .ok()?;
    for mut attachment in attachments {
        if !ATTACHMENT.extends(&attachment) || ATTACHMENT.own(&attachment) & 14 != 0 {
            let result = attachment
                .call("apply_to", vslice![copy])
                .try_to::<Obj>()
                .ok()?;
            if !result.get("ok").booleanize() {
                return None;
            }
        } else {
            change(&attachment, &mut copy)?
        }
    }
    cache.set(&key, &copy);
    Some(copy)
}

fn number(value: &Variant) -> Option<f64> {
    value
        .try_to::<f64>()
        .ok()
        .or_else(|| value.try_to::<i64>().ok().map(|n| n as f64))
}

fn change(att: &Obj, def: &mut Obj) -> Option<()> {
    let scale = att.get("scale").to::<VarDictionary>();
    let add = att.get("add").to::<VarDictionary>();
    let mut fields = Vec::new();
    for table in [&scale, &add] {
        fields.extend(
            table
                .keys_array()
                .iter_shared()
                .map(|v| v.stringify().to_string()),
        );
    }
    fields.sort();
    fields.dedup();
    let mut params = def.get("params").to::<VarDictionary>();
    for field in fields {
        let key = GString::from(field.as_str());
        let factor = scale.get(&key).and_then(|v| number(&v)).unwrap_or(1.0);
        let extra = add.get(&key).and_then(|v| number(&v)).unwrap_or(0.0);
        if let Some(name) = field.strip_prefix("params.") {
            if let Some(value) = params.get(name) {
                let changed = number(&value)? * factor + extra;
                if value.try_to::<i64>().is_ok() {
                    params.set(name, (changed.round() as i64).max(0))
                } else {
                    params.set(name, changed)
                }
            }
            continue;
        }
        let name = StringName::from(field.as_str());
        let mut target = def.clone();
        if !numeric_field(&target, &name) {
            target = def.get("tuning").try_to::<Obj>().ok()?;
            if !numeric_field(&target, &name) {
                return None;
            }
        }
        let before = target.get(&name);
        let changed = number(&before)? * factor + extra;
        if let Ok(whole) = before.try_to::<i64>() {
            let minimum = i64::from(field == "magazine" && target == *def && whole > 0);
            target.set(&name, &(changed.round() as i64).max(minimum).to_variant());
        } else {
            target.set(&name, &changed.to_variant());
        }
    }
    let mut tags = def.get("tags").to::<Array<StringName>>();
    for tag in att
        .get("tags_added")
        .to::<Array<StringName>>()
        .iter_shared()
    {
        if !tags.contains(&tag) {
            tags.push(&tag)
        }
    }
    for (key, value) in att.get("params_set").to::<VarDictionary>().iter_shared() {
        params.set(&key, &value)
    }
    Some(())
}

fn numeric_field(target: &Obj, name: &StringName) -> bool {
    target.get_property_list().iter_shared().any(|prop| {
        prop.get("name")
            .is_some_and(|key| key.to::<StringName>() == *name)
            && prop
                .get("usage")
                .is_some_and(|flags| flags.to::<i64>() & 4096 != 0)
            && number(&target.get(name)).is_some()
    })
}

fn conform(catalogue: &mut Obj, def: &Obj, requested: &Obj) -> Option<Obj> {
    if !CATALOGUE.extends(catalogue)
        || CATALOGUE.own(catalogue) & 0x300 != 0
        || !FIT.extends(requested)
        || FIT.own(requested) != 0
    {
        return catalogue
            .call("conform", vslice![*def, *requested])
            .try_to()
            .ok();
    }
    let by_id = catalogue.get("_by_id").to::<VarDictionary>();
    let raw = requested.get("_fitted").to::<VarDictionary>();
    let mut mounts = raw
        .keys_array()
        .iter_shared()
        .filter_map(|m| m.try_to_relaxed::<StringName>().ok())
        .collect::<Vec<_>>();
    mounts.sort_by_key(|m| m.to_string());
    let mut accepted: Vec<(StringName, Array<StringName>)> = Vec::new();
    let mut mounted = VarDictionary::new();
    for mount in mounts {
        let id = raw.at(&mount);
        let Some(mut att) = by_id.get(&id).and_then(|v| v.try_to::<Obj>().ok()) else {
            continue;
        };
        if att.get("mount").to::<StringName>() != mount || !fits(&mut att, def) {
            continue;
        }
        let blocks = att.get("blocks").to::<Array<StringName>>();
        if accepted
            .iter()
            .any(|(other, blocked)| blocks.contains(other) || blocked.contains(&mount))
        {
            continue;
        }
        mounted.set(&mount, &id);
        accepted.push((mount, blocks));
    }
    let mut class = try_load::<Script>(FACTORY).ok()?.upcast::<Object>();
    let mut result = fitting(&mut class, &def.get("id"));
    result.set("_fitted", &mounted.to_variant());
    Some(result)
}

pub(crate) fn apply_saved(arsenal: &mut Obj, saved: &VarDictionary) -> i64 {
    if saved.is_empty() {
        return 0;
    }
    let Ok(mut catalogue) = arsenal.get("attachments").try_to::<Obj>() else {
        return 0;
    };
    let mut changed = 0;
    let custom = !ARSENAL.extends(arsenal) || ARSENAL.own(arsenal) & 4 != 0;
    for number in crate::held_slot::slots(arsenal) {
        let (id, now) = if custom {
            let Ok(now) = arsenal.call("fitting_at", vslice![number]).try_to::<Obj>() else {
                continue;
            };
            (now.get("weapon_id").to::<StringName>(), Some(now))
        } else {
            let Some(slot) = inventory::front(arsenal, number) else {
                continue;
            };
            (
                inventory::slot_id(&slot),
                slot.get("fitting").try_to::<Obj>().ok(),
            )
        };
        let Some(requested) = saved.get(&id).and_then(|v| v.try_to::<Obj>().ok()) else {
            continue;
        };
        let Some(base) = inventory::definition(arsenal, &id) else {
            continue;
        };
        let Some(legal) = conform(&mut catalogue, &base, &requested) else {
            continue;
        };
        let present = now.as_ref().map_or_else(GString::new, key);
        if key(&legal) != present && apply(arsenal, number, &legal) {
            changed += 1
        }
    }
    changed
}

#[godot_api(secondary)]
impl GSSimArsenalTurn {
    #[func]
    fn apply_saved_fittings(mut arsenal: Option<Obj>, saved: VarDictionary) -> i64 {
        arsenal
            .as_mut()
            .map_or(0, |arsenal| apply_saved(arsenal, &saved))
    }

    #[func(gd_self)]
    fn watch_fittings(this: Gd<Self>, mut arsenal: Obj, saved: VarDictionary) {
        let bind = vslice![arsenal, saved];
        arsenal.connect(
            "carried_changed",
            &this.callable("apply_fittings").bind(&bind),
        );
        arsenal.connect("switched", &this.callable("switched_fittings").bind(&bind));
    }

    #[func]
    fn apply_fittings(&self, mut arsenal: Obj, saved: VarDictionary) {
        apply_saved(&mut arsenal, &saved);
    }
    #[func]
    fn switched_fittings(&self, _from: i64, _to: i64, mut arsenal: Obj, saved: VarDictionary) {
        apply_saved(&mut arsenal, &saved);
    }
}

pub(crate) fn apply(arsenal: &mut Obj, number: i64, fit: &Obj) -> bool {
    let fallback = |arsenal: &mut Obj| {
        arsenal
            .call("fit", vslice![number, *fit])
            .try_to::<Obj>()
            .is_ok_and(|r| r.get("ok").booleanize())
    };
    let Some(mut slot) = inventory::front(arsenal, number) else {
        return false;
    };
    let Some(cat) = arsenal.get("attachments").try_to::<Obj>().ok() else {
        return false;
    };
    if !ARSENAL.extends(arsenal)
        || ARSENAL.own(arsenal) & 3 != 0
        || !CATALOGUE.extends(&cat)
        || CATALOGUE.own(&cat) & 0xe0 != 0
        || !FIT.extends(fit)
        || FIT.own(fit) != 0
    {
        return fallback(arsenal);
    }
    let id = inventory::slot_id(&slot);
    if fit.get("weapon_id").to::<StringName>() != id {
        return false;
    }
    let Some(base) = inventory::definition(arsenal, &id) else {
        return false;
    };
    let mounted = fit.get("_fitted").to::<VarDictionary>();
    let Some(def) = fitted(&cat, &base, &mounted) else {
        return false;
    };
    let mut behaviour = slot.get("behaviour").to::<Obj>();
    if slot.get("def").to::<Obj>().get("behaviour_path") != def.get("behaviour_path") {
        let result = inventory::instantiate(arsenal, &id, &def, None);
        if result.get("ok").booleanize() {
            behaviour = result.get("value").to();
            slot.set("behaviour", &behaviour.to_variant());
        }
    }
    slot.set("def", &def.to_variant());
    behaviour.set("def", &def.to_variant());
    let copy = if mounted.is_empty() {
        None
    } else {
        duplicate(fit, &mounted)
    };
    slot.set("fitting", &copy.to_variant());
    let amount = slot
        .get("magazine")
        .to::<i64>()
        .min(def.get("magazine").to::<i64>());
    slot.set("magazine", &amount.to_variant());
    arsenal.emit_signal("carried_changed", &[]);
    true
}
