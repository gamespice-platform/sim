//! What the weapons and the hit sounds of Zombie Zone ask about a survivor: whether an idle gun may rest, what is in
//! hand, and whether that is a blade; the gear a step rattles; and where a map's ground ends.

use std::cell::OnceCell;

use godot::{classes::Script, prelude::*};

use crate::{
    game_frame::{num, obj},
    stock::Stock,
    zz_asks::dict,
    zz_tick::{GSSimZzTick, Obj, flag, int},
};

static PLAYER: Stock = Stock::new("zz_player.gd", &["weapon_still"]);

/// `GSFpsState.Mode.GROUND`.
const GROUND: i64 = 0;

/// `ZzWeaponSounds.BLADES`.
const BLADES: [&str; 8] = [
    "zz_axe",
    "zz_machete",
    "zz_knife",
    "longsword",
    "dagger",
    "battle_axe",
    "war_axe",
    "double_axe",
];

thread_local! {
    /// `GSAudioStock._WEAPON_GEAR` in its own order: a gear class and the words that name it.
    static GEAR: OnceCell<Vec<(StringName, Vec<String>)>> = const { OnceCell::new() };
}

fn gear_words() -> Option<Vec<(StringName, Vec<String>)>> {
    let stock = try_load::<Script>("res://addons/gs_audio/core/gs_audio_stock.gd").ok()?;
    let table = stock
        .get_script_constant_map()
        .get("_WEAPON_GEAR")?
        .try_to::<VarDictionary>()
        .ok()?;
    let words = |words: Variant| {
        let words = words.stringify().to_string();
        words.split(' ').map(str::to_owned).collect()
    };
    Some(
        table
            .iter_shared()
            .map(|(kind, known)| (StringName::from(&kind.stringify()), words(known)))
            .collect(),
    )
}

/// `GSAudioStock.gear_of_weapon`: the first class one of the id's words names, empty for none.
fn gear_of_weapon(id: &str) -> StringName {
    let id = id.to_lowercase();
    GEAR.with(|gear| {
        gear.get_or_init(|| gear_words().unwrap_or_default())
            .iter()
            .find(|(_, known)| {
                id.split('_')
                    .any(|word| !word.is_empty() && known.iter().any(|k| k == word))
            })
            .map(|(kind, _)| kind.clone())
            .unwrap_or_default()
    })
}

/// `ZzPlayer.held_id`: the weapon in the hands of the world's rig, empty with none.
pub(crate) fn held_id(player: &mut Obj) -> StringName {
    let rig = if crate::zz_own::says_again(player, &["held_id", "_rig"]) {
        None
    } else {
        obj(player, "weapons")
    };
    let Some(rig) = rig else {
        return StringName::from(&player.call("held_id", &[]).stringify());
    };
    obj(&rig, "arsenal")
        .and_then(|arsenal| crate::held_slot::current_def(&arsenal).try_to::<Obj>().ok())
        .map_or_else(StringName::default, |def| {
            StringName::from(&def.get("id").stringify())
        })
}

/// `ZzWeaponSounds.is_melee`. The script answers only for a weapon its class table does not hold.
pub(crate) fn is_melee(sounds: &mut Obj, id: &StringName) -> bool {
    let name = id.to_string();
    if name == "bow" {
        return false;
    }
    if BLADES.contains(&name.as_str()) {
        return true;
    }
    match dict(sounds, "_classes").get(&id.to_variant()) {
        Some(kind) => matches!(kind.stringify().to_string().as_str(), "swing" | "bash"),
        None => sounds.call("is_melee", vslice![*id]).booleanize(),
    }
}

fn settled(player: &Obj) -> bool {
    let Some(state) = obj(player, "controller").and_then(|c| obj(&c, "state")) else {
        return false;
    };
    let velocity: Vector3 = state.get("velocity").try_to().unwrap_or_default();
    velocity.x == 0.0
        && velocity.z == 0.0
        && int(&state, "mode") == GROUND
        && num(&state, "crouch_fraction") <= 0.5
        && !flag(&state, "sprinting")
        && num(&state, "slide_time") < 0.0
}

#[godot_api(secondary)]
impl GSSimZzTick {
    /// Whether `player` stands settled, so an idle weapon at rest skips its tick (`GSWeaponArsenal.idle_still`).
    #[func]
    fn weapon_still(player: Obj) -> bool {
        crate::calls::hit("GSSimZzTick.weapon_still");
        settled(&player)
    }

    /// Whether a mod's survivor script answers `weapon_still` itself. Asked once, when a rig is built.
    #[func]
    fn own_weapon_still(player: Obj) -> bool {
        crate::calls::hit("GSSimZzTick.own_weapon_still");
        !PLAYER.extends(&player) || PLAYER.own(&player) != 0
    }

    /// The gear class that rattles as `body` steps (`GSFootsteps.gear_of`): by what a survivor has in hand.
    #[func]
    fn step_gear(body: Variant) -> StringName {
        crate::calls::hit("GSSimZzTick.step_gear");
        match body.try_to::<Obj>() {
            Ok(mut body) if PLAYER.extends(&body) => {
                gear_of_weapon(&held_id(&mut body).to_string())
            }
            _ => StringName::default(),
        }
    }

    /// `GSWeaponKnives.player_for`: the survivor an entity id names, null for anybody else. `game` is bound.
    #[func]
    fn knife_player(entity: i64, mut game: Obj) -> Option<Obj> {
        crate::calls::hit("GSSimZzTick.knife_player");
        crate::zz_asks::player_for_entity(&mut game, entity)
    }

    /// `GSWeaponKnives.player_ids`: the entity id of everybody in the game. `game` is bound.
    #[func]
    fn knife_seats(game: Obj) -> PackedInt64Array {
        crate::calls::hit("GSSimZzTick.knife_seats");
        dict(&game, "players")
            .iter_shared()
            .filter_map(|(_, player)| player.try_to::<Obj>().ok())
            .map(|player| int(&player, "entity_id"))
            .collect()
    }

    /// The height under which nobody of `map` stands on anything the map meant; the footing net's own.
    #[func]
    fn floor_plane(map: Obj) -> f64 {
        crate::zz_asks::floor_plane(&map)
    }

    /// Under the floor plane, but above the kill height: below that the map's own death applies.
    #[func]
    fn out_of_map(map: Obj, feet: Vector3) -> bool {
        let y = f64::from(feet.y);
        y < crate::zz_asks::floor_plane(&map) && y >= crate::zz_asks::kill_height(&map)
    }
}
