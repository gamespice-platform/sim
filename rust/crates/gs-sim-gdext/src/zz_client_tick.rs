//! `GSSimZzClientTick`: Zombie Zone's client physics tick and the drawn gun's own rig, one call each. The order is
//! `zz_client.gd`'s and `zz_player.gd`'s; the state stays the scripts' fields.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use godot::classes::{Engine, INode, Node};

#[cfg(all(
    feature = "zombie",
    feature = "killview",
    feature = "players",
    feature = "events",
    feature = "weapon",
    feature = "motor",
    feature = "present",
    feature = "survivors"
))]
mod input;
pub(crate) mod touch;
use godot::prelude::*;

use crate::game_frame::{float, num, obj};
use crate::net_clock_frame::{input_tick, synced};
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
    if crate::zz_asks::is_spectating(client) {
        return false;
    }
    let carries = obj(client, "_items").is_some_and(|items| !empty(&items.get("held")));
    if carries && !any {
        return false;
    }
    flag(client, "_firing")
        || obj(client, "_touch")
            .is_some_and(|mut touch| touch::held(&mut touch, &StringName::from("fire")))
}

/// What the command says of the sights: the view model's own state, so a toggle reaches the server too.
fn flinch_sampler(client: &Obj) -> Variant {
    if flag(client, "_offline")
        && let Some(player) = obj(client, "player")
        && let Some(sampler) = obj(&player, "sampler")
    {
        return sampler.to_variant();
    }
    client.get("_sampler")
}

pub(crate) fn flinch_hook(hook: &Callable) -> Option<Variant> {
    static CLIENT: crate::stock::Stock = crate::stock::Stock::new(
        "zz_client.gd",
        &["_flinch_sampler", "_flinch_camera", "_aim_sent"],
    );
    let method = hook.method_name()?;
    let mut client = hook.object()?;
    if !CLIENT.extends(&client) || CLIENT.own(&client) != 0 {
        return None;
    }
    match method.to_string().as_str() {
        "_flinch_sampler" => Some(flinch_sampler(&client)),
        "_flinch_camera" => Some(client.get("camera")),
        "_aim_sent" => Some(aim_sent(&mut client).to_variant()),
        _ => None,
    }
}

fn aim_sent(client: &mut Obj) -> bool {
    aim_allowed(client)
        && match obj(client, "view_model") {
            Some(hands) => crate::gs_weapon::zee::aim::is_aim_held(&hands),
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
    #[cfg(feature = "zombie")]
    let mut out = client
        .get("_hands")
        .try_to::<Gd<crate::zz_hands::GSSimZzHands>>()
        .map_or(0, |hands| hands.bind().supply_bits(client.clone(), fire));
    #[cfg(not(feature = "zombie"))]
    let mut out = 0;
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
pub(crate) fn stamp(client: &mut Obj, command: &mut Obj) {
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
    if obj(&player, "sampler").is_none() || covered(client) {
        return;
    }
    if obj(&player, "controller").is_some_and(|c| obj(&c, "current_command").is_some()) {
        player.set("wanted_slot", &client.get("_slot"));
        let bits = actions(client);
        player.set("actions", &bits.to_variant());
        player.set("shove_held", &client.get("_shoving"));
    }
    view_model(client);
    let Some(arsenal) = obj(&player, "weapons").and_then(|rig| obj(&rig, "arsenal")) else {
        return;
    };
    let Some(held) = crate::zz_tick::as_obj(&crate::held_slot::current(&arsenal)) else {
        return;
    };
    let kind = obj(&held, "def").map_or_else(Variant::nil, |def| def.get("ammo_type"));
    let reserve = if empty(&kind) {
        0
    } else {
        crate::held_slot::reserve(&arsenal, &kind).unwrap_or(0)
    };
    let slot = float(&crate::held_slot::current_slot(&arsenal)) as i64;
    let busy = crate::held_slot::is_reloading(&arsenal) || crate::held_slot::is_switching(&arsenal);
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

fn physics(client: &mut Obj, delta: f64) {
    if flag(client, "_offline") {
        offline(client);
        return;
    }
    let (Some(mut net), Some(mut bridge)) = (obj(client, "net"), obj(client, "bridge")) else {
        return;
    };
    if !crate::net_frame::running(&net) {
        return;
    }
    // Snapshots read since the last frame are reconciled before the clock moves: the replay runs to the clock's tick,
    // and after `advance` that is a tick nobody has predicted yet, so it was played twice.
    crate::net_frame::flush_reconcile(&mut net);
    let Some(clock) = obj(&net, "clock") else {
        return;
    };
    // Only the sampling waits under the cover, so the mouse does not pile up a turn behind it.
    let ticks = crate::net_clock_frame::advance(&clock, delta);
    if covered(client) {
        return;
    }
    let made = match obj(client, "_sampler") {
        #[cfg(feature = "motor")]
        Some(sampler) => {
            crate::player_controller::sampler::sample_command(sampler, delta).to_variant()
        }
        #[cfg(not(feature = "motor"))]
        Some(mut sampler) => sampler.call("sample", &[delta.to_variant()]),
        #[cfg(not(feature = "motor"))]
        None => client.call("_idle_move", &[]),
        #[cfg(feature = "motor")]
        None => {
            static CLIENT: crate::stock::Stock =
                crate::stock::Stock::new("zz_client.gd", &["_idle_move"]);
            if CLIENT.extends(client) && CLIENT.own(client) == 0 {
                crate::fc_tick::global("GSFpsCommand")
                    .map(|mut class| class.call("new", &[]))
                    .unwrap_or_default()
            } else {
                client.call("_idle_move", &[])
            }
        }
    };
    let Some(mut command) = crate::zz_tick::as_obj(&made) else {
        return;
    };
    stamp(client, &mut command);
    for back in (0..ticks).rev() {
        if !synced(&clock) {
            continue;
        }
        let at = input_tick(&clock) - back;
        let slot = client.get("_slot");
        let bits = actions(client).to_variant();
        crate::zz_ticks::net::client_tick(&mut bridge, at, made.clone(), slot, bits);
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
    let down = if says_again(player, &["is_down"]) {
        said(player, "is_down")
    } else {
        int(player, "life") == 1
    };
    let down = down && obj(player, "downed_rules").is_some();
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
    #[cfg(feature = "zombie")]
    let picked = if !says_again(player, &["_pick_down_slot"])
        && let Some(mut arsenal) = obj(player, "view_rig").and_then(|rig| obj(&rig, "arsenal"))
        && let Some(mut rules) = obj(player, "downed_rules")
    {
        let default = crate::zz_hands::resolve_for(player, player.get("downed_default").to());
        crate::zz_hands::downed_slot(&mut arsenal, &mut rules, default).to_variant()
    } else {
        player.call("_pick_down_slot", &[])
    };
    #[cfg(not(feature = "zombie"))]
    let picked = player.call("_pick_down_slot", &[]);
    player.set("_view_down_slot", &picked);
    float(&picked) as i64
}

/// One tick of `view_rig` by the rule the server's rig follows. Nil without a rig.
fn drive(player: &mut Obj, turn: &Turn) -> Variant {
    let Some(rig) = obj(player, "view_rig") else {
        return Variant::nil();
    };
    let (Some(arsenal), Some(turns)) = (obj(&rig, "arsenal"), obj(player, "_turn")) else {
        return Variant::nil();
    };
    let slot = slot_of(player, turn.slot);
    let state = obj(player, "controller").and_then(|c| obj(&c, "state"));
    let (yaw, pitch) = state.map_or((0.0, 0.0), |s| {
        (crate::fps_state::value::<f64>(&s, "yaw"), num(&s, "pitch"))
    });
    #[cfg(feature = "survivors")]
    let command = turns
        .try_cast::<crate::zz_turn::GSSimZzTurn>()
        .ok()
        .and_then(|turns| {
            turns.bind().command_for(
                turn.fire,
                turn.reload,
                held(player),
                yaw,
                pitch,
                slot,
                Some(arsenal.clone()),
                turn.aim,
            )
        });
    #[cfg(not(feature = "survivors"))]
    let command: Option<Obj> = None;
    let Some(command) = command else {
        return Variant::nil();
    };
    let pressed = int(&command, "buttons");
    let hands = obj(player, "_view_hands").or_else(|| {
        if says_again(player, &["_load_view_hands"]) {
            return crate::zz_tick::as_obj(&player.call("_load_view_hands", &[]));
        }
        let mut script = crate::stock::beside(player, "zz_player.gd", "zz_hands.gd")?;
        let hands = script.call("create", &[]);
        player.set("_view_hands", &hands);
        crate::zz_tick::as_obj(&hands)
    });
    let Some(hands) = hands else {
        return Variant::nil();
    };
    #[cfg(feature = "zombie")]
    let outcome = hands
        .try_cast::<crate::zz_hands::GSSimZzHands>()
        .ok()
        .map_or_else(Variant::nil, |hands| {
            hands.bind().drive(rig, command, turn.tick)
        });
    #[cfg(not(feature = "zombie"))]
    let outcome = Variant::nil();
    let busy = pressed & GUN_BUSY != 0
        || crate::held_slot::is_reloading(&arsenal)
        || crate::held_slot::is_switching(&arsenal);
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
    let Some(arsenal) = obj(player, "view_rig").and_then(|rig| obj(&rig, "arsenal")) else {
        return false;
    };
    let Some(mut held) = crate::zz_tick::as_obj(&crate::held_slot::current(&arsenal)) else {
        return false;
    };
    let Some(mut def) = obj(&held, "def") else {
        return false;
    };
    if slot != float(&crate::held_slot::current_slot(&arsenal)) as i64 {
        return false;
    }
    let mut changed = false;
    static DEF: crate::stock::Stock =
        crate::stock::Stock::new("gs_weapon_def.gd", &["uses_magazine"]);
    let uses = if DEF.extends(&def) && DEF.own(&def) == 0 {
        int(&def, "magazine") > 0
    } else {
        said(&mut def, "uses_magazine")
    };
    if uses && int(&held, "magazine") != magazine {
        let kept = magazine.min(int(&def, "magazine")).max(0);
        held.set("magazine", &kept.to_variant());
        changed = true;
    }
    let kind = def.get("ammo_type");
    if empty(&kind) || flag(&def, "infinite_reserve") {
        return changed;
    }
    if crate::held_slot::reserve(&arsenal, &kind).unwrap_or(0) != reserve
        && let Some(mut ammo) = obj(&arsenal, "_ammo")
    {
        crate::gs_weapon::carry::set_pool(&mut ammo, &kind, reserve, false);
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

#[cfg(feature = "survivors")]
pub(crate) fn held(player: &mut Obj) -> bool {
    if says_again(player, &["is_held"]) {
        return said(player, "is_held");
    }
    crate::zz_turn::hands_held(player)
}

pub(crate) fn covered(client: &mut Obj) -> bool {
    static CLIENT: crate::stock::Stock = crate::stock::Stock::new("zz_client.gd", &["_covered"]);

    if CLIENT.own(client) != 0 {
        return said(client, "_covered");
    }
    obj(client, "gate").is_some_and(|mut gate| !gate_open(&mut gate))
}

pub(crate) fn gate_open(gate: &mut Obj) -> bool {
    static GATE: crate::stock::Stock = crate::stock::Stock::new("gs_load_gate.gd", &["is_open"]);
    if GATE.extends(gate) && GATE.own(gate) == 0 {
        int(gate, "_state") == 2
    } else {
        said(gate, "is_open")
    }
}

fn aim_allowed(client: &mut Obj) -> bool {
    static CLIENT: crate::stock::Stock =
        crate::stock::Stock::new("zz_client.gd", &["_aim_allowed"]);
    if CLIENT.own(client) != 0 {
        return said(client, "_aim_allowed");
    }
    #[cfg(all(
        feature = "killview",
        feature = "motor",
        feature = "players",
        feature = "events",
        feature = "weapon",
        feature = "present",
        feature = "survivors",
        feature = "zombie"
    ))]
    if let (Ok(frame), Ok(node)) = (
        client
            .get("_frame")
            .try_to::<Gd<crate::zz_frame::GSSimZzFrame>>(),
        client.clone().try_cast::<Node>(),
    ) {
        return frame.bind().aim_allowed(node);
    }
    false
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimZzClientNode {
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimZzClientNode {
    #[cfg(all(
        feature = "zombie",
        feature = "killview",
        feature = "players",
        feature = "events",
        feature = "weapon",
        feature = "motor",
        feature = "present",
        feature = "survivors"
    ))]
    fn unhandled_input(&mut self, event: Gd<godot::classes::InputEvent>) {
        let mut client = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        input::unhandled(&mut client, event);
    }
    fn physics_process(&mut self, delta: f64) {
        let mut client = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        physics(&mut client, delta);
    }

    #[cfg(all(
        feature = "killview",
        feature = "motor",
        feature = "players",
        feature = "events",
        feature = "weapon",
        feature = "present",
        feature = "survivors",
        feature = "zombie"
    ))]
    fn process(&mut self, delta: f64) {
        let client = self.to_gd().upcast::<Node>();
        let _free = self.base_mut();
        if let Ok(frame) = client
            .get("_frame")
            .try_to::<Gd<crate::zz_frame::GSSimZzFrame>>()
        {
            frame.bind().process(client, delta);
        }
    }
}

#[godot_api]
impl GSSimZzClientNode {
    #[func]
    fn _release_shove(&mut self) {
        crate::calls::hit("GSSimZzClientNode._release_shove");
        self.to_gd().set("_shoving", &false.to_variant());
    }

    #[cfg(all(
        feature = "zombie",
        feature = "killview",
        feature = "players",
        feature = "events",
        feature = "weapon",
        feature = "motor",
        feature = "present",
        feature = "survivors"
    ))]
    #[func]
    fn _step_slot(&mut self, step: i64) {
        crate::calls::hit("GSSimZzClientNode._step_slot");
        let mut client = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        input::step_slot(&mut client, step, true);
    }
    #[func]
    fn _stamp(&mut self, mut command: Gd<Object>) {
        crate::calls::hit("GSSimZzClientNode._stamp");
        let mut client = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        stamp(&mut client, &mut command);
    }
    #[func]
    fn _actions(&mut self) -> i64 {
        crate::calls::hit("GSSimZzClientNode._actions");
        let mut client = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        actions(&mut client)
    }
    #[func]
    fn _aim_sent(&mut self) -> bool {
        crate::calls::hit("GSSimZzClientNode._aim_sent");
        let mut client = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        aim_sent(&mut client)
    }
    #[func]
    fn _aim_allowed(&mut self) -> bool {
        crate::calls::hit("GSSimZzClientNode._aim_allowed");
        let _entered = crate::stock::entered(&self.to_gd(), "_aim_allowed");
        let mut client = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        aim_allowed(&mut client)
    }
    #[func]
    fn _flinch_sampler(&mut self) -> Variant {
        crate::calls::hit("GSSimZzClientNode._flinch_sampler");
        flinch_sampler(&self.to_gd().upcast())
    }

    #[func]
    fn _flinch_camera(&mut self) -> Variant {
        crate::calls::hit("GSSimZzClientNode._flinch_camera");
        self.to_gd().get("camera")
    }

    #[func]
    fn _covered(&mut self) -> bool {
        crate::calls::hit("GSSimZzClientNode._covered");
        let _entered = crate::stock::entered(&self.to_gd(), "_covered");
        let mut client = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        covered(&mut client)
    }
}
