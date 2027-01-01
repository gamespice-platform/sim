//! The two optional sections of a JOIN use the same bit position as the name.
use super::{Obj, obj, whole};
use crate::net_bits::stream::write_text;
use godot::{builtin::AnyArray, prelude::*};
use gs_sim_snapshot::{Reader, Writer};
fn slots(schema: &Obj) -> Vec<Obj> {
    let mut rows = schema
        .get("slots")
        .to::<AnyArray>()
        .iter_shared()
        .filter_map(|s| s.try_to::<Obj>().ok())
        .collect::<Vec<_>>();
    rows.sort_by_key(|slot| (whole(slot, "layer"), slot.get("id").stringify().to_string()));
    rows
}
fn names(entries: &VarDictionary) -> Vec<StringName> {
    let mut keys = entries
        .keys_array()
        .iter_shared()
        .map(|key| StringName::from(&key.stringify()))
        .collect::<Vec<_>>();
    keys.sort_by_key(|key| key.to_string());
    keys
}
fn index(rows: impl Iterator<Item = (usize, Obj)>) -> VarDictionary {
    let mut ids = VarDictionary::new();
    for (i, row) in rows {
        ids.set(&row.get("id"), i as i64);
    }
    ids
}
pub(super) fn write_avatar(w: &mut Writer, schema: &Obj, avatar: &Obj) {
    let slots = index(slots(schema).into_iter().enumerate());
    let parts = index(
        schema
            .get("parts")
            .to::<AnyArray>()
            .iter_shared()
            .enumerate()
            .filter_map(|(i, v)| Some((i, v.try_to().ok()?))),
    );
    let worn = avatar.get("parts").to::<VarDictionary>();
    let colours = avatar.get("colours").to::<VarDictionary>();
    let rows = names(&worn)
        .into_iter()
        .filter_map(|key| {
            let slot = slots.get(&key)?.to::<i64>();
            let part = parts.get(&worn.get(&key)?)?.to::<i64>();
            Some((key, slot, part))
        })
        .collect::<Vec<_>>();
    if rows.len() >= 32 {
        return;
    }
    w.write_bits(rows.len() as i64, 5);
    for (key, slot, part) in rows {
        w.write_bits(slot, 12);
        w.write_bits(part, 12);
        let rgb = colours.get(&key).and_then(|v| v.try_to::<AnyArray>().ok());
        w.write_bits(rgb.as_ref().map_or(0, |v| v.len() as i64), 2);
        if let Some(rgb) = rgb {
            for value in rgb.iter_shared() {
                let color = value.to::<Color>();
                for c in [color.r, color.g, color.b] {
                    w.write_bits((c * 255.).round() as i64, 8);
                }
            }
        }
    }
}
pub(super) fn read_avatar(bridge: &Obj, r: &mut Reader) -> Option<Obj> {
    let schema = obj(bridge, "avatar_schema")?;
    let slots = slots(&schema);
    let parts = schema.get("parts").to::<AnyArray>();
    let mut avatar = obj(bridge, "_avatar_type")?
        .call("new", &[])
        .try_to::<Obj>()
        .ok()?;
    avatar.set("schema_id", &schema.get("id"));
    let count = r.read_bits(5);
    if count > 24 {
        return None;
    }
    let mut worn = avatar.get("parts").to::<VarDictionary>();
    let mut colours = avatar.get("colours").to::<VarDictionary>();
    for _ in 0..count {
        let slot = r.read_bits(12) as usize;
        let part = r.read_bits(12) as usize;
        let key = slots.get(slot)?.get("id");
        if part >= parts.len() {
            return None;
        }
        let part = parts.at(part).try_to::<Obj>().ok()?;
        worn.set(&key, &part.get("id"));
        let count = r.read_bits(2);
        let mut rgb = colours
            .get(&key)
            .and_then(|value| value.try_to::<VarArray>().ok())
            .unwrap_or_default();
        for channel in 0..count {
            let color = Color::from_rgb(
                r.read_bits(8) as f32 / 255.,
                r.read_bits(8) as f32 / 255.,
                r.read_bits(8) as f32 / 255.,
            );
            if channel as usize >= rgb.len() {
                rgb.push(&color.to_variant());
            } else {
                rgb.set(channel as usize, &color.to_variant());
            }
        }
        if count > 0 {
            colours.set(&key, &rgb);
        }
    }
    (!r.exhausted).then_some(avatar)
}
pub(super) fn write_loadout(w: &mut Writer, loadout: &Obj) {
    let entries = loadout.get("entries").to::<VarDictionary>();
    let counts = loadout.get("counts").to::<VarDictionary>();
    let names = names(&entries);
    let count = names.len().min(32);
    write_text(w, &loadout.get("schema_id").stringify().to_string(), 48);
    w.write_bits(whole(loadout, "catalogue_version").clamp(0, 65535), 16);
    w.write_bits(count as i64, 6);
    for slot in names.iter().take(count) {
        write_text(w, &slot.to_string(), 48);
        write_text(w, &entries.at(slot).stringify().to_string(), 48);
        w.write_bits(
            counts.get(slot).map_or(0, |v| v.to::<i64>()).clamp(0, 1023),
            10,
        );
    }
}
fn name(r: &mut Reader) -> StringName {
    StringName::from(&PackedByteArray::from(r.read_bytes(48)).get_string_from_utf8())
}
pub(super) fn read_loadout(bridge: &Obj, r: &mut Reader) -> Option<Obj> {
    let mut loadout = obj(bridge, "_loadout_type")?
        .call("new", &[])
        .try_to::<Obj>()
        .ok()?;
    loadout.set("schema_id", &name(r).to_variant());
    loadout.set("catalogue_version", &r.read_bits(16).to_variant());
    let count = r.read_bits(6);
    if r.exhausted || count > 32 {
        return None;
    }
    let mut entries = loadout.get("entries").to::<VarDictionary>();
    let mut counts = loadout.get("counts").to::<VarDictionary>();
    for _ in 0..count {
        let slot = name(r);
        let item = name(r);
        let amount = r.read_bits(10);
        if r.exhausted {
            return None;
        }
        if slot.is_empty() || item.is_empty() {
            continue;
        }
        entries.set(&slot, &item);
        if amount > 0 {
            counts.set(&slot, amount);
        }
    }
    Some(loadout)
}
pub(super) fn wear(monster: &mut Obj, loadout: Obj) {
    static WEAR: crate::stock::Stock =
        crate::stock::Stock::new("hungry_monster.gd", &["wear_loadout"]);
    if WEAR.own(monster) != 0 {
        monster.call("wear_loadout", vslice![loadout]);
        return;
    }
    let trait_id = loadout
        .get("entries")
        .to::<VarDictionary>()
        .get(&StringName::from("trait"))
        .and_then(|v| v.try_to_relaxed::<StringName>().ok())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| StringName::from("nimble"));
    monster.set("loadout", &loadout.to_variant());
    monster.set("trait_id", &trait_id.to_variant());
}
