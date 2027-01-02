//! `GSSimZzTurn`: Zombie Zone's per-tick weapon command (`ZzWeapons.command_for`) and, on the server, the whole
//! walk over its survivors that builds those commands and leaves out the idle bots. The game's script then only
//! runs the players it is handed: the arsenal, the hands and the knives stay where they are.

use crate::zz_survivor::{object, read};
use godot::builtin::{AnyDictionary, VarArray};
use godot::classes::Time;
use godot::prelude::*;

/// `GSWeaponCommand`'s bits.
const ATTACK: i64 = 1 << 0;
const RELOAD: i64 = 1 << 2;
const AIM: i64 = 1 << 8;

/// `ZzPlayer.Life`.
const DOWN: i64 = 1;
const DEAD: i64 = 2;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzTurn {
    /// The bits of the movement command and of the net actions, as the game names them.
    fire: i64,
    reload: i64,
    act_aim: i64,
    command_script: Option<Gd<Object>>,
}

fn has(bits: i64, flag: i64) -> bool {
    bits & flag != 0
}

fn alive(player: &Gd<Object>) -> bool {
    read::<i64>(player, "life") != DEAD
        && object(player.get("health")).is_none_or(|health| read::<bool>(&health, "alive"))
}

/// Down and crawling with a gun the rules put away (`ZzPlayer.is_holstered`).
pub(crate) fn holstered(player: &mut Gd<Object>) -> bool {
    if crate::zz_own::says_again(player, &["is_holstered", "is_crawling"]) {
        return player.call("is_crawling", &[]).booleanize()
            && player.call("is_holstered", &[]).booleanize();
    }
    if read::<i64>(player, "life") != DOWN {
        return false;
    }
    let Some(rules) = object(player.get("downed_rules")) else {
        return false;
    };
    let moving = read::<i64>(player, "_crawl_ticks") > 0
        || (Time::singleton().get_ticks_msec() as i64) < read::<i64>(player, "_seen_moving_until");
    // Whether this survivor's kind may crawl is the rules' own answer, asked only of a moving downed body.
    moving && read::<bool>(&rules, "holster_crawl") && crate::zz_own::can_crawl_now(player)
}

/// `ZzPlayer.is_held`: hands pinned, busy or full.
pub(crate) fn hands_held(player: &mut Gd<Object>) -> bool {
    holstered(player)
        || (read::<i64>(player, "pinned_by") != 0 && player.get("pin_kind").to_string() != "grab")
        || !player.get("using").to_string().is_empty()
        || (read::<bool>(player, "box_out") && read::<i64>(player, "carried_count") > 0)
}

fn held_slot(arsenal: &Gd<Object>) -> Option<Gd<Object>> {
    let slots: AnyDictionary = arsenal.get("_slots").try_to().ok()?;
    object(slots.get(&arsenal.get("_current"))?)
}

fn busy(arsenal: &Gd<Object>) -> bool {
    read::<i64>(arsenal, "_switch_done_tick") >= 0 || read::<bool>(arsenal, "_reloading")
}

/// Whether the gun in hand is empty, reloads by itself and has something to reload from.
fn wants_reload(arsenal: &Gd<Object>) -> bool {
    if busy(arsenal) {
        return false;
    }
    let Some(slot) = held_slot(arsenal) else {
        return false;
    };
    let Some(def) = object(slot.get("def")) else {
        return false;
    };
    if read::<i64>(&def, "magazine") <= 0 || !read::<bool>(&def, "auto_reload") {
        return false;
    }
    if read::<i64>(&slot, "magazine") >= read::<i64>(&def, "cost_per_use").max(1) {
        return false;
    }
    let pool = def.get("ammo_type");
    if pool.to_string().is_empty() || read::<bool>(&def, "infinite_reserve") {
        return true;
    }
    object(arsenal.get("_ammo"))
        .and_then(|ammo| ammo.get("_pools").try_to::<AnyDictionary>().ok())
        .and_then(|pools| pools.get(&pool))
        .and_then(|count| count.try_to::<i64>().ok())
        .is_some_and(|count| count >= 1)
}

/// The buttons of one tick: what the rig of the server and the drawn one of a client both simulate.
fn buttons(fire: bool, reload: bool, held: bool, aim: bool, arsenal: Option<&Gd<Object>>) -> i64 {
    if held {
        return 0;
    }
    let mut bits = if aim { AIM } else { 0 };
    if fire {
        bits |= ATTACK;
    }
    if reload || arsenal.is_some_and(wants_reload) {
        bits |= RELOAD;
    }
    bits
}

impl GSSimZzTurn {
    fn new_command(&self, bits: i64, yaw: f64, pitch: f64, slot: i64) -> Option<Gd<Object>> {
        let mut script = self.command_script.clone()?;
        let mut command = object(script.call("new", &[]))?;
        command.set("buttons", &bits.to_variant());
        command.set("yaw", &yaw.to_variant());
        command.set("pitch", &pitch.to_variant());
        command.set("slot", &slot.to_variant());
        Some(command)
    }

    /// The server's command for one survivor, settling the weapon a downed one is made to hold.
    /// Returns it with its buttons and the slot it asks for.
    fn survivor_command(
        &self,
        player: &mut Gd<Object>,
        ui_held: &VarArray,
        arsenal: Option<&Gd<Object>>,
    ) -> (i64, f64, f64, i64) {
        let held = hands_held(player)
            || (!ui_held.is_empty() && ui_held.contains(&player.get("player_id")));
        let down = read::<i64>(player, "life") == DOWN;
        let downed_slot = read::<i64>(player, "downed_slot");
        if down && downed_slot > 0 {
            player.set("wanted_slot", &downed_slot.to_variant());
        } else if !down {
            player.set("downed_slot", &0.to_variant());
        }
        let slot = read::<i64>(player, "wanted_slot");
        let pending =
            object(player.get("controller")).and_then(|c| object(c.get("current_command")));
        let Some(pending) = pending else {
            return (buttons(false, false, held, false, arsenal), 0.0, 0.0, slot);
        };
        let pressed: i64 = read(&pending, "buttons");
        let bits = buttons(
            has(pressed, self.fire),
            has(pressed, self.reload),
            held,
            has(read::<i64>(player, "actions"), self.act_aim),
            arsenal,
        );
        let yaw = read(&pending, "yaw");
        let pitch = read(&pending, "pitch");
        (bits, yaw, pitch, slot)
    }
}

fn arsenal_of(player: &Gd<Object>) -> Option<Gd<Object>> {
    object(object(player.get("weapons"))?.get("arsenal"))
}

#[godot_api]
impl GSSimZzTurn {
    /// `command_script` is `GSWeaponCommand`; `fire` and `reload` the movement command's bits and `act_aim` the
    /// net command's aim action.
    #[func]
    fn configure(&mut self, command_script: Gd<Object>, fire: i64, reload: i64, act_aim: i64) {
        crate::calls::hit("GSSimZzTurn.configure");
        self.command_script = Some(command_script);
        self.fire = fire;
        self.reload = reload;
        self.act_aim = act_aim;
    }

    /// `ZzWeapons.command_for`: the command of one tick from what the player asks, nothing while the hands are held.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn command_for(
        &self,
        fire: bool,
        reload: bool,
        held: bool,
        yaw: f64,
        pitch: f64,
        slot: i64,
        arsenal: Option<Gd<Object>>,
        aim: bool,
    ) -> Option<Gd<Object>> {
        crate::calls::hit("GSSimZzTurn.command_for");
        let bits = buttons(fire, reload, held, aim, arsenal.as_ref());
        self.new_command(bits, yaw, pitch, slot)
    }

    /// The server's command for one survivor (`ZzGame.weapon_command_for`). `ui_held` holds the player ids a map's
    /// screen has the hands of.
    #[func]
    fn survivor(&self, mut player: Gd<Object>, ui_held: VarArray) -> Option<Gd<Object>> {
        crate::calls::hit("GSSimZzTurn.survivor");
        let arsenal = arsenal_of(&player);
        let (bits, yaw, pitch, slot) =
            self.survivor_command(&mut player, &ui_held, arsenal.as_ref());
        self.new_command(bits, yaw, pitch, slot)
    }

    /// The tick's weapon turns as `[player, command, player, command, ..]`. Left out: the dead, watchers, those with
    /// no weapons, and a bot whose idle weapon is only ticked every `every` ticks and this is not its tick.
    #[func]
    pub(crate) fn turns(
        &self,
        players: AnyDictionary,
        ui_held: VarArray,
        tick: i64,
        every: i64,
    ) -> VarArray {
        crate::calls::hit("GSSimZzTurn.turns");
        let mut out = VarArray::new();
        for (_, value) in players.iter_shared() {
            let Some(mut player) = object(value.clone()) else {
                continue;
            };
            let Some(weapons) = object(player.get("weapons")) else {
                continue;
            };
            if !alive(&player) || read::<bool>(&player, "watching") {
                continue;
            }
            let Some(mut arsenal) = object(weapons.get("arsenal")) else {
                continue;
            };
            let (bits, _, _, slot) = self.survivor_command(&mut player, &ui_held, Some(&arsenal));
            let bot = read::<bool>(&player, "is_bot");
            if bot {
                arsenal.set("crosshair_cone", &false.to_variant());
                if every > 1 && bits == 0 && !busy(&arsenal) {
                    let idle = held_slot(&arsenal)
                        .and_then(|held| object(held.get("def")))
                        .is_some_and(|def| slot <= 0 || slot == read::<i64>(&def, "slot"));
                    let id = player.get("entity_id").hash_u32();
                    if idle && (tick + i64::from(id)) % every != 0 {
                        continue;
                    }
                }
            }
            let state = object(player.get("controller")).and_then(|c| object(c.get("state")));
            let (yaw, pitch) = state.map_or((0.0, 0.0), |state| {
                (
                    crate::fps_state::value(&state, "yaw"),
                    read(&state, "pitch"),
                )
            });
            if let Some(command) = self.new_command(bits, yaw, pitch, slot) {
                out.push(&value);
                out.push(&command.to_variant());
            }
        }
        out
    }
}
