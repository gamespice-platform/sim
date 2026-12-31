//! What the weapons and the hit sounds of Zombie Zone ask about a survivor: whether an idle gun may rest, what is in
//! hand, and whether that is a blade.

use godot::prelude::*;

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
        None => sounds.call("is_melee", vslice![id]).booleanize(),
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
}
