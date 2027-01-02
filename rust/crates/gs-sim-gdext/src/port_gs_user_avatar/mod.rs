//! What gs-user-avatar's scripts did whenever a drawn player is dressed or resized: the document's sorted slots and digest.

use crate::stock::Stock;
use godot::builtin::AnyArray;
use godot::prelude::*;

type Obj = Gd<Object>;
static AVATAR: Stock = Stock::new("gs_avatar.gd", &["part_in", "filled_slots"]);

/// The part in `slot`, empty for none.
fn part_in(avatar: &mut Obj, parts: &VarDictionary, slot: &StringName, hooked: bool) -> GString {
    if hooked {
        return avatar.call("part_in", vslice![*slot]).stringify();
    }
    parts
        .get(slot)
        .map_or_else(GString::new, |part| part.stringify())
}

/// Every filled slot with its part, sorted by text (never by interning order, which differs between machines).
fn filled(avatar: &mut Obj) -> Vec<(StringName, GString)> {
    let hooked = AVATAR.own(avatar) & 1 != 0;
    let parts = avatar.get("parts").to::<VarDictionary>();
    let mut rows: Vec<(String, StringName, GString)> = Vec::with_capacity(parts.len());
    for slot in parts.keys_array().iter_shared() {
        let text = slot.stringify().to_string();
        let slot = StringName::from(text.as_str());
        let part = part_in(avatar, &parts, &slot, hooked);
        if !part.is_empty() {
            rows.push((text, slot, part));
        }
    }
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    rows.into_iter()
        .map(|(_, slot, part)| (slot, part))
        .collect()
}

/// The rows the digest hashes; a class with its own `filled_slots` picks and orders them itself.
fn digest_rows(avatar: &mut Obj) -> Vec<(StringName, GString)> {
    let hooks = AVATAR.own(avatar);
    if hooks & 2 == 0 {
        return filled(avatar);
    }
    let parts = avatar.get("parts").to::<VarDictionary>();
    let slots = avatar.call("filled_slots", &[]).to::<Array<StringName>>();
    slots
        .iter_shared()
        .map(|slot| {
            let part = part_in(avatar, &parts, &slot, hooks & 1 != 0);
            (slot, part)
        })
        .collect()
}

/// The native half of `GSAvatar`.
#[derive(GodotClass)]
#[class(base=RefCounted, no_init)]
pub struct GSSimAvatarDocument {}

#[godot_api]
impl GSSimAvatarDocument {
    #[func]
    fn filled_slots(avatar: Gd<Object>) -> Array<StringName> {
        let mut avatar = avatar;
        filled(&mut avatar)
            .into_iter()
            .map(|(slot, _)| slot)
            .collect()
    }

    /// The first 16 hex digits of the SHA-256 of `schema|version|slot=part:colour,colour;...`, as the site computes it.
    #[func]
    fn digest(avatar: Gd<Object>) -> GString {
        let mut avatar = avatar;
        let rows = digest_rows(&mut avatar);
        let colours = avatar.get("colours").to::<VarDictionary>();
        let mut text = format!(
            "{}|{}|",
            avatar.get("schema_id").stringify(),
            avatar.get("version").stringify()
        );
        for (i, (slot, part)) in rows.iter().enumerate() {
            if i > 0 {
                text.push(';');
            }
            text.push_str(&format!("{slot}={part}:"));
            let channels = colours
                .get(slot)
                .and_then(|list| list.try_to::<AnyArray>().ok());
            for (j, colour) in channels.iter().flat_map(|l| l.iter_shared()).enumerate() {
                if j > 0 {
                    text.push(',');
                }
                let colour = colour.try_to::<Color>().unwrap_or_default();
                text.push_str(&colour.to_html_without_alpha().to_string());
            }
        }
        let hex = text.to_variant().call("sha256_text", &[]).to::<GString>();
        GString::from(hex.to_string().get(..16).unwrap_or_default())
    }
}
