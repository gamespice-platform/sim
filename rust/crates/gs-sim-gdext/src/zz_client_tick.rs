//! `GSSimZzClientTick`: Zombie Zone's client physics tick and the drawn gun's own rig, one call each. The order is
//! `zz_client.gd`'s and `zz_player.gd`'s; the state stays the scripts' fields.

use godot::classes::Engine;
use godot::prelude::*;

use crate::game_frame::{float, num, obj};
use crate::zz_own::says_again;
use crate::zz_tick::{Obj, flag, int};

/// `ZzNetCommand`'s buttons in the motor's command.
const BUTTON_FIRE: i64 = 1 << 5;
const BUTTON_SHOVE: i64 = 1 << 6;
const BUTTON_RELOAD: i64 = 1 << 7;
/// `ZzNetCommand`'s hands' bits.
const ACT_USE: i64 = 1;
const ACT_HEAL: i64 = 2;
const ACT_PILLS: i64 = 4;
const ACT_BOX: i64 = 16;
const ACT_AIM: i64 = 32;
const ACT_FLASHLIGHT: i64 = 64;
const ACT_CYCLE: i64 = 128;
const ACT_FIRE_MODE: i64 = 256;
const ACT_DROP: i64 = 512;
const ACT_GIVE_PILLS: i64 = 1024;
const ACT_GIVE_KIT: i64 = 2048;
/// `GSWeaponCommand`'s attack and reload buttons.
const GUN_BUSY: i64 = 1 | 4;
/// `ZzPlayer.VIEW_RIG_SETTLE_SEC`: how long the drawn gun is quiet before the server's count is taken over.
const SETTLE_SEC: f64 = 0.6;
/// The room a round's ticks have in the drawn rig's tick number.
const ROUND_TICKS: i64 = 100_000;

fn said(of: &mut Obj, method: &str) -> bool {
    of.call(method, &[]).booleanize()
}

fn empty(value: &Variant) -> bool {
    value.is_nil() || value.stringify().is_empty()
}

/// Whether the fire button reaches the hands: not while watching, nor (unless `any`) while something else is carried.
fn fire_held(client: &mut Obj, any: bool) -> bool {
    if said(client, "is_spectating") {
        return false;
    }
    let carries = obj(client, "_items").is_some_and(|items| !empty(&items.get("held")));
    if carries && !any {
        return false;
    }
    flag(client, "_firing")
        || obj(client, "_touch").is_some_and(|mut touch| {
            let fire = StringName::from("fire").to_variant();
            touch.call("is_held", &[fire]).booleanize()
        })
}

/// What the command says of the sights: the view model's own state, so a toggle reaches the server too.
fn aim_sent(client: &mut Obj) -> bool {
    said(client, "_aim_allowed")
        && match obj(client, "view_model") {
            Some(mut hands) => said(&mut hands, "is_aim_held"),
            None => flag(client, "_aiming"),
        }
}

/// Spends one tick of a counted key press; its bit while it lasts.
fn spent(client: &mut Obj, count: &str, bit: i64) -> i64 {
    let left = int(client, count);
    if left <= 0 {
        return 0;
    }
    client.set(count, &(left - 1).to_variant());
    bit
}

/// The hands' bits for this tick, from the held keys.
fn actions(client: &mut Obj) -> i64 {
    let fire = fire_held(client, true);
    let mut out = obj(client, "_hands").map_or(0, |mut hands| {
        float(&hands.call("supply_bits", &[client.to_variant(), fire.to_variant()])) as i64
    });
    for (held, bit) in [
        ("_using", ACT_USE),
        ("_healing", ACT_HEAL),
        ("_pills", ACT_PILLS),
        ("_box_key", ACT_BOX),
    ] {
        if flag(client, held) {
            out |= bit;
        }
    }
    for (count, bit) in [
        ("_flash_ticks", ACT_FLASHLIGHT),
        ("_cycle_ticks", ACT_CYCLE),
        ("_fire_mode_ticks", ACT_FIRE_MODE),
        ("_drop_ticks", ACT_DROP),
        ("_give_pills_ticks", ACT_GIVE_PILLS),
        ("_give_kit_ticks", ACT_GIVE_KIT),
    ] {
        out |= spent(client, count, bit);
    }
    if flag(client, "_drop_down") {
        out |= ACT_DROP;
    }
    let empty_handed = obj(client, "_items").is_some_and(|items| empty(&items.get("held")));
    if empty_handed && aim_sent(client) {
        out |= ACT_AIM;
    }
    out
}

/// The game's own buttons in the motor's command.
fn stamp(client: &mut Obj, command: &mut Obj) {
    let mut buttons = int(command, "buttons");
    for (bit, held) in [
        (BUTTON_FIRE, fire_held(client, false)),
        (BUTTON_SHOVE, flag(client, "_shoving")),
        (BUTTON_RELOAD, flag(client, "_reloading")),
    ] {
        buttons = if held { buttons | bit } else { buttons & !bit };
    }
    command.set("buttons", &buttons.to_variant());
}

/// One tick of the gun you see, from the same buttons the server's gun is given this tick.
fn view_model(client: &mut Obj) {
    let (Some(_), Some(mut player), Some(game)) = (
        obj(client, "weapons"),
        obj(client, "player"),
        obj(client, "game"),
    ) else {
        return;
    };
    let engine = Engine::singleton();
    let frame = engine.get_physics_frames() as i64;
    let turn = Turn {
        fire: fire_held(client, false),
        reload: flag(client, "_reloading"),
        slot: int(client, "_slot"),
        tick: int(&game, "round_number") * ROUND_TICKS + frame,
        delta: 1.0 / f64::from(engine.get_physics_ticks_per_second().max(1)),
        aim: aim_sent(client),
    };
    if says_again(&player, &["drive_view_rig"]) {
        player.call("drive_view_rig", &turn.row());
    } else {
        drive(&mut player, &turn);
    }
}

/// The world's rig is the truth offline; the drawn one catches up with it as a connected client's does with the
/// server's snapshot.
fn offline(client: &mut Obj) {
    let Some(mut player) = obj(client, "player") else {
        return;
    };
    if obj(&player, "sampler").is_none() || said(client, "_covered") {
        return;
    }
    if obj(&player, "controller").is_some_and(|c| obj(&c, "current_command").is_some()) {
        player.set("wanted_slot", &client.get("_slot"));
        let bits = actions(client);
        player.set("actions", &bits.to_variant());
        player.set("shove_held", &client.get("_shoving"));
    }
    view_model(client);
    let Some(mut arsenal) = obj(&player, "weapons").and_then(|rig| obj(&rig, "arsenal")) else {
        return;
    };
    let Some(held) = crate::zz_tick::as_obj(&arsenal.call("current", &[])) else {
        return;
    };
    let kind = obj(&held, "def").map_or_else(Variant::nil, |def| def.get("ammo_type"));
    let reserve = if empty(&kind) {
        0
    } else {
        reserve_of(&mut arsenal, &kind)
    };
    let slot = float(&arsenal.call("current_slot", &[])) as i64;
    let busy = said(&mut arsenal, "is_reloading") || said(&mut arsenal, "is_switching");
    let magazine = int(&held, "magazine");
    if says_again(&player, &["correct_view_rig"]) {
        let with = [
            magazine.to_variant(),
            reserve.to_variant(),
            slot.to_variant(),
            busy.to_variant(),
        ];
        player.call("correct_view_rig", &with);
    } else {
        correct(&mut player, magazine, reserve, slot, busy);
    }
}

fn reserve_of(arsenal: &mut Obj, kind: &Variant) -> i64 {
    crate::zz_tick::as_obj(&arsenal.call("ammo", &[])).map_or(0, |mut ammo| {
        float(&ammo.call("count", std::slice::from_ref(kind))) as i64
    })
}

fn physics(client: &mut Obj, delta: f64) {
    if flag(client, "_offline") {
        offline(client);
        return;
    }
    let (Some(mut net), Some(mut bridge)) = (obj(client, "net"), obj(client, "bridge")) else {
        return;
    };
    if !said(&mut net, "is_running") {
        return;
    }
    // Snapshots read since the last frame are reconciled before the clock moves: the replay runs to the clock's tick,
    // and after `advance` that is a tick nobody has predicted yet, so it was played twice.
    net.call("flush_reconcile", &[]);
    let Some(mut clock) = obj(&net, "clock") else {
        return;
    };
    // Only the sampling waits under the cover, so the mouse does not pile up a turn behind it.
    let ticks = float(&clock.call("advance", &[delta.to_variant()])) as i64;
    if said(client, "_covered") {
        return;
    }
    let made = match obj(client, "_sampler") {
        Some(mut sampler) => sampler.call("sample", &[delta.to_variant()]),
        None => client.call("_idle_move", &[]),
    };
    let Some(mut command) = crate::zz_tick::as_obj(&made) else {
        return;
    };
    stamp(client, &mut command);
    for back in (0..ticks).rev() {
        if !said(&mut clock, "is_synced") {
            continue;
        }
        let at = float(&clock.call("input_tick", &[])) as i64 - back;
        let slot = client.get("_slot");
        let bits = actions(client).to_variant();
        bridge.call("client_tick", &[at.to_variant(), made.clone(), slot, bits]);
    }
    view_model(client);
}

/// One tick asked of the drawn rig.
struct Turn {
    fire: bool,
    reload: bool,
    slot: i64,
    tick: i64,
    delta: f64,
    aim: bool,
}

impl Turn {
    fn row(&self) -> [Variant; 6] {
        [
            self.fire.to_variant(),
            self.reload.to_variant(),
            self.slot.to_variant(),
            self.tick.to_variant(),
            self.delta.to_variant(),
            self.aim.to_variant(),
        ]
    }
}

/// The slot the drawn gun is on: a survivor who is down keeps the one picked when he fell.
fn slot_of(player: &mut Obj, wanted: i64) -> i64 {
    let down = said(player, "is_down") && obj(player, "downed_rules").is_some();
    let kept = int(player, "_view_down_slot");
    if !down {
        if kept != 0 {
            player.set("_view_down_slot", &0_i64.to_variant());
        }
        return wanted;
    }
    if kept != 0 {
        return kept;
    }
    let picked = player.call("_pick_down_slot", &[]);
    player.set("_view_down_slot", &picked);
    float(&picked) as i64
}

/// One tick of `view_rig` by the rule the server's rig follows. Nil without a rig.
fn drive(player: &mut Obj, turn: &Turn) -> Variant {
    let Some(rig) = obj(player, "view_rig") else {
        return Variant::nil();
    };
    let (Some(mut arsenal), Some(mut turns)) = (obj(&rig, "arsenal"), obj(player, "_turn")) else {
        return Variant::nil();
    };
    let slot = slot_of(player, turn.slot);
    let state = obj(player, "controller").and_then(|c| obj(&c, "state"));
    let (yaw, pitch) = state.map_or((0.0, 0.0), |s| (num(&s, "yaw"), num(&s, "pitch")));
    let command = turns.call(
        "command_for",
        &[
            turn.fire.to_variant(),
            turn.reload.to_variant(),
            player.call("is_held", &[]),
            yaw.to_variant(),
            pitch.to_variant(),
            slot.to_variant(),
            arsenal.to_variant(),
            turn.aim.to_variant(),
        ],
    );
    let pressed = crate::zz_tick::as_obj(&command).map_or(0, |c| int(&c, "buttons"));
    let hands = obj(player, "_view_hands")
        .or_else(|| crate::zz_tick::as_obj(&player.call("_load_view_hands", &[])));
    let Some(mut hands) = hands else {
        return Variant::nil();
    };
    let outcome = hands.call(
        "drive",
        &[rig.to_variant(), command, turn.tick.to_variant()],
    );
    let busy = pressed & GUN_BUSY != 0
        || said(&mut arsenal, "is_reloading")
        || said(&mut arsenal, "is_switching");
    let quiet = if busy {
        0.0
    } else {
        num(player, "_view_rig_quiet") + turn.delta.max(0.0)
    };
    player.set("_view_rig_quiet", &quiet.to_variant());
    outcome
}

/// Brings `view_rig`'s count to the server's once the drawn gun has been quiet long enough that the server has heard
/// every shot it fired. True when it changed anything.
fn correct(player: &mut Obj, magazine: i64, reserve: i64, slot: i64, busy: bool) -> bool {
    if busy || num(player, "_view_rig_quiet") < SETTLE_SEC {
        return false;
    }
    let Some(mut arsenal) = obj(player, "view_rig").and_then(|rig| obj(&rig, "arsenal")) else {
        return false;
    };
    let Some(mut held) = crate::zz_tick::as_obj(&arsenal.call("current", &[])) else {
        return false;
    };
    let Some(mut def) = obj(&held, "def") else {
        return false;
    };
    if slot != float(&arsenal.call("current_slot", &[])) as i64 {
        return false;
    }
    let mut changed = false;
    if said(&mut def, "uses_magazine") && int(&held, "magazine") != magazine {
        let kept = magazine.min(int(&def, "magazine")).max(0);
        held.set("magazine", &kept.to_variant());
        changed = true;
    }
    let kind = def.get("ammo_type");
    if empty(&kind) || flag(&def, "infinite_reserve") {
        return changed;
    }
    if reserve_of(&mut arsenal, &kind) != reserve
        && let Some(mut ammo) = crate::zz_tick::as_obj(&arsenal.call("ammo", &[]))
    {
        ammo.call("set_count", &[kind, reserve.to_variant()]);
        changed = true;
    }
    changed
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzClientTick {}

#[godot_api]
impl GSSimZzClientTick {
    /// `ZzClient._physics_process`: the clock's ticks sent and predicted, or the offline seat's, and the drawn gun.
    #[func]
    fn physics(mut client: Obj, delta: f64) {
        crate::calls::hit("GSSimZzClientTick.physics");
        physics(&mut client, delta);
    }

    /// The hands' bits for this tick; spends a tick of each counted key press.
    #[func]
    fn actions(mut client: Obj) -> i64 {
        crate::calls::hit("GSSimZzClientTick.actions");
        actions(&mut client)
    }

    /// The game's buttons put in a motor command.
    #[func]
    fn stamp(mut client: Obj, command: Option<Obj>) {
        crate::calls::hit("GSSimZzClientTick.stamp");
        if let Some(mut command) = command {
            stamp(&mut client, &mut command);
        }
    }

    /// Whether the fire button reaches the hands; `any` also while something else is carried.
    #[func]
    fn fire_held(mut client: Obj, any: bool) -> bool {
        crate::calls::hit("GSSimZzClientTick.fire_held");
        fire_held(&mut client, any)
    }

    /// What the command says of the sights.
    #[func]
    fn aim_sent(mut client: Obj) -> bool {
        crate::calls::hit("GSSimZzClientTick.aim_sent");
        aim_sent(&mut client)
    }

    /// `ZzPlayer.drive_view_rig`: the outcome, or null without a drawn rig.
    #[func]
    fn drive_view_rig(
        mut player: Obj,
        fire: bool,
        reload: bool,
        slot: i64,
        tick: i64,
        delta: f64,
        aim: bool,
    ) -> Variant {
        crate::calls::hit("GSSimZzClientTick.drive_view_rig");
        let turn = Turn {
            fire,
            reload,
            slot,
            tick,
            delta,
            aim,
        };
        drive(&mut player, &turn)
    }

    /// `ZzPlayer.correct_view_rig`.
    #[func]
    fn correct_view_rig(
        mut player: Obj,
        magazine: i64,
        reserve: i64,
        slot: i64,
        busy: bool,
    ) -> bool {
        crate::calls::hit("GSSimZzClientTick.correct_view_rig");
        correct(&mut player, magazine, reserve, slot, busy)
    }
}
