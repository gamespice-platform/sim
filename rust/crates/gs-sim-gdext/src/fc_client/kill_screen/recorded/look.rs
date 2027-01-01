//! Rebuild the recorded player's first-person appearance from their avatar and the side's dress.
use super::{GSSimFcKillViewNode, Script, obj};
use crate::fc_client::views::voice;
use crate::view_follow::dress;
use godot::builtin::AnyArray;
use godot::classes::Script as Class;
use godot::prelude::*;
const LOOK: &str = "res://addons/gs_player_char/core/gs_humanoid_look.gd";
const SIDES: &str = "res://game/fc_team_bodies.gd";
const AVATARS: &str = "res://game/fc_avatars.gd";

/// One of the game's own scripts.
fn class(path: &'static str) -> Option<Gd<Class>> {
    crate::fc_tick::global(path)?.try_cast().ok()
}

fn part(avatar: &Script, slot: &str) -> String {
    let name = voice::part(avatar, slot).to_string();
    name.strip_prefix("arena_")
        .map_or_else(|| name.clone(), |suffix| format!("fc_{suffix}"))
}

fn look(key: &GString, avatar: Option<&Script>) -> Option<Script> {
    let seed = godot::global::hash(&key.to_variant()).unsigned_abs() as u32;
    let mut look = dress::stock(i64::from(voice::mix(seed)))?;
    let Some(avatar) = avatar.filter(|v| v.get("schema_id").to::<StringName>() == "arena_stock")
    else {
        return Some(look);
    };
    let constants = try_load::<Class>(LOOK).ok()?.get_script_constant_map();
    let skins = constants.get("SITE_SKINS")?.to::<VarDictionary>();
    let paint = |slot: &str| {
        let id = part(avatar, slot);
        let letter = id.split_once("_kenney_")?.1;
        let group = skins.get(letter)?.try_to::<AnyArray>().ok()?;
        Some((letter.to_owned(), group))
    };
    if let Some((_, palette)) = paint("body") {
        for (name, i) in [("top", 2), ("bottom", 3)] {
            if let Some(color) = Color::from_html(&palette.at(i).stringify()) {
                look.set(name, &color.to_variant());
            }
        }
    } else if !voice::part(avatar, "body").is_empty() {
        look.set("top", &voice::colour(avatar, "body").to_variant());
    }
    if let Some((letter, palette)) = paint("head") {
        for (name, i) in [("skin", 0), ("hair", 1)] {
            if let Some(color) = Color::from_html(&palette.at(i).stringify()) {
                look.set(name, &color.to_variant());
            }
        }
        let bodies = constants.get("BODIES")?.to::<AnyArray>();
        if let Some(i) = "abcdefghijklmnopqr".find(&letter)
            && !bodies.is_empty()
        {
            look.set("body", &bodies.at(i % bodies.len()));
        }
    }
    Some(look)
}
fn ffa(sides: &Class, id: i64, avatar: Option<&Script>) -> Option<StringName> {
    if let Some(avatar) = avatar {
        let mut seen = sides.get("_explicit").to::<VarDictionary>();
        let instance = avatar.instance_id().to_i64();
        let explicit = if let Some(entry) = seen
            .get(id)
            .and_then(|v| v.try_to::<VarArray>().ok())
            .filter(|v| v.at(0).to::<i64>() == instance)
        {
            entry.at(1).booleanize()
        } else {
            let constants = class(AVATARS)?.get_script_constant_map();
            let active = !voice::stock_avatar(&constants, id, avatar)?;
            seen.set(id, &varray![instance, active]);
            active
        };
        if explicit {
            return None;
        }
    }
    let bodies = sides
        .get("_bodies")
        .to::<Array<StringName>>()
        .iter_shared()
        .filter(|name| !name.is_empty())
        .collect::<Vec<_>>();
    if bodies.is_empty() {
        return None;
    }
    Some(bodies[id.unsigned_abs() as usize % bodies.len()].clone())
}
fn wear(id: i64, team: i64, avatar: Option<&Script>) -> Option<(StringName, Color, String)> {
    let sides = class(SIDES)?;
    if !sides.get("forced").booleanize() {
        return None;
    }
    if sides.get("_ffa").booleanize() {
        let body = ffa(&sides, id, avatar)?;
        return Some((body.clone(), Color::WHITE, format!("{body}|ffa")));
    }
    let side = sides
        .get("_sides")
        .to::<VarDictionary>()
        .get(team)?
        .try_to::<AnyArray>()
        .ok()?;
    let body = side.at(0).to::<StringName>();
    if body.is_empty() {
        return None;
    }
    let tint = sides.get("_tint").to::<f64>();
    let colour = side.at(1).to::<Color>();
    let key = format!("{body}|{}|{tint:.3}", colour.to_html());
    Some((body, colour, key))
}

pub(super) fn player(game: Option<Script>, id: i64) -> Option<(GString, Script)> {
    let mut key = GString::from(&format!("arena-player-{id:08}"));
    #[cfg(feature = "motor")]
    let player = game
        .filter(|g| id != 0 && g.has_method("player_for"))
        .and_then(|mut game| crate::fc_tick::who::player_of(&mut game, id));
    #[cfg(not(feature = "motor"))]
    let player: Option<Script> = None;
    let avatar = player.as_ref().and_then(|player| obj(player, "avatar"));
    let team = player
        .as_ref()
        .map_or(-1, |player| player.get("team").to::<i64>());
    let mut look = look(&key, avatar.as_ref())?;
    if let Some((body, colour, wear)) = wear(id, team, avatar.as_ref()) {
        key = GString::from(&format!("{key}|{wear}"));
        if try_load::<Class>(LOOK).is_ok_and(|script| {
            script
                .get("registered")
                .to::<VarDictionary>()
                .contains_key(&body)
        }) {
            look.set("body", &body.to_variant());
            look.set("top", &colour.to_variant());
        }
    }
    Some((key, look))
}
pub(super) fn killer(screen: &mut Script) -> Option<(GString, Script)> {
    let custom = screen.get("killer_look_fn").to::<Callable>();
    if custom.is_valid()
        && let Ok(pair) = custom.call(&[]).try_to::<VarArray>()
        && pair.len() == 2
        && let Ok(look) = pair.at(1).try_to::<Script>()
    {
        return Some((pair.at(0).to(), look));
    }
    if let Some(game) = obj(screen, "_replay_game") {
        return player(Some(game), screen.get("_replay_killer").to());
    }
    Some((GString::new(), dress::stock(1)?))
}

#[godot_api(secondary)]
impl GSSimFcKillViewNode {
    #[func]
    fn look_for(game: Option<Script>, id: i64) -> VarArray {
        player(game, id).map_or_else(VarArray::new, |(key, look)| varray![&key, &look])
    }
}
