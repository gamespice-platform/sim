//! `GSSimPlaylotHands`: what the connected players' commands do on the server, one call a pass: the movement command handed
//! to each controller, then the buttons run the tool in each hand (a weapon's rig, a toy, the gravity gun, the physics
//! gun). The script is called for what happens: a press, a shot, a prop picked up or let go.

use godot::builtin::AnyDictionary;
use godot::classes::Node3D;
use godot::prelude::*;
use gs_sim_snapshot::net_rest::aim_direction;

use super::{object, rows, shots, soldier};
use crate::fc_prop_guns::{carry_one, hold_one};
use crate::names::{alive, held, names, read, read_array, read_dict, write};
use crate::player_controller::drive::{new_command, take_command};
use crate::stock::Stock;

/// `GSFpsCommand.BUTTON_USER_0` to `_2`: the trigger, the second trigger and reload.
const PRIMARY: i64 = 1 << 5;
const SECONDARY: i64 = 1 << 6;
const RELOAD: i64 = 1 << 7;
/// `GSWeaponCommand`'s attack, alt, reload and aim.
const GUN_ATTACK: i64 = 1;
const GUN_ALT: i64 = 1 << 1;
const GUN_RELOAD: i64 = 1 << 2;
const GUN_AIM: i64 = 1 << 8;

const WEAPON_COMMAND: &str = "res://addons/gs_weapon/core/gs_weapon_command.gd";

static CONTROLLER: Stock = Stock::new("gs_fps_controller.gd", &["apply_command"]);
static PLAYER: Stock = Stock::new("playlot_player_base.gd", &["eye_position", "aim_direction"]);
static MOTOR: Stock = Stock::new("gs_fps_motor.gd", &["eye_position", "_height"]);
static TOY: Stock = Stock::new("playlot_weapon.gd", &["tick", "_tick", "held", "_held"]);
static SPAWN: Stock = Stock::new("swep_spawn.gd", &["held", "_held"]);
const TOY_TICK: u32 = 1 | 2;
const TOY_HELD: u32 = 4 | 8;

names!(Keys {
    age, aim_direction, apply_command, arsenal, buttons, carried, config, controller, crouch_height,
    current_tick, drop, eye_position, freeze_held, game, grav_gun, held, holds = "_holds", identity, last_aim, last_move,
    motor, moves = "move", multi_fire, multi_spawn_repeat, place, since = "_since", on_grab_pressed = "_on_grab_pressed",
    on_held_changed = "_on_held_changed", owner_peer_id, phys_gun, phys_gun_release,
    pickup, pitch, player, player_id, prev_buttons = "_prev_buttons", primary, pull, punt, radius, reload,
    secondary, shot_fn, shots, slot, stand_height, state, tick, tick_rate, tool_of = "_tool_of",
    touch_others_props, toy_of = "_toy_of", toy_result = "_toy_result", tunables, wielder, yaw, zee_rig,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// The connected players' commands and tools.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPlaylotHands {}

#[godot_api]
impl GSSimPlaylotHands {
    /// `swep_spawn.gd`'s `_held`, for a mode of a mod's own that calls it.
    #[func]
    fn hold_spawn(
        toy: Gd<Object>,
        space: Variant,
        from: Vector3,
        aim: Vector3,
        delta: f64,
    ) -> Variant {
        crate::calls::hit("GSSimPlaylotHands.hold_spawn");
        let mut toy = toy;
        KEYS.with(|k| repeat_place(k, &mut toy, &space, from, aim, delta))
    }

    /// Hands each of [param behaviours] (session id to `PlaylotPlayerNet`) the last command its peer sent. A bot has no
    /// peer, and an empty command over its own would stand it still.
    #[func]
    pub(crate) fn command(&self, behaviours: AnyDictionary) {
        crate::calls::hit("GSSimPlaylotHands.command");
        KEYS.with(|k| {
            for (_, behaviour) in rows(&behaviours) {
                let Some(Driven { player, sent, .. }) = driven(k, &behaviour) else {
                    continue;
                };
                let controller = alive::<Object>(&player, &k.controller);
                let (Some(mut controller), Some(mut command)) = (controller, new_command()) else {
                    continue;
                };
                for name in [&k.moves, &k.yaw, &k.pitch, &k.buttons] {
                    command.set(name, &sent.get(name));
                }
                if CONTROLLER.own(&controller) == 0 {
                    take_command(controller, Some(command));
                } else {
                    controller.call(&k.apply_command, &[command.to_variant()]);
                }
            }
        });
    }

    /// One tick of the tool in each connected player's hand, from the buttons their command carried, after the move:
    /// a gun is aimed from where the player ended the tick. [param bridge] is the `PlaylotNetBridge`.
    #[func]
    pub(crate) fn run(&self, bridge: Gd<Object>, behaviours: AnyDictionary, game: Gd<Object>) {
        crate::calls::hit("GSSimPlaylotHands.run");
        KEYS.with(|k| {
            let may_touch = held::<Object>(&game, &k.config)
                .is_none_or(|config| read(&config, &k.touch_others_props));
            let rate = read::<i64>(&game, &k.tick_rate).max(1);
            let mut pass = Pass {
                k,
                holds: held::<Object>(&game, &k.pickup).map(|p| read_dict(&p, &k.holds)),
                before: crate::any_dict::read(read_dict(&bridge, &k.prev_buttons)),
                tools: read_dict(&bridge, &k.tool_of),
                toys: read_dict(&bridge, &k.toy_of),
                bridge,
                game,
                may_touch,
                delta: 1.0 / rate as f64,
                tick: None,
            };
            for (session, behaviour) in rows(&behaviours) {
                if let Some(of) = driven(k, &behaviour) {
                    pass.hand(session, of);
                }
            }
        });
    }
}

/// A player a peer drives, and what it sent.
struct Driven {
    behaviour: Gd<Object>,
    player: Gd<Object>,
    sent: Gd<Object>,
}

fn driven(k: &Keys, behaviour: &Variant) -> Option<Driven> {
    let behaviour = object(behaviour)?;
    let player = alive::<Object>(&behaviour, &k.player)?;
    let identity = alive::<Object>(&behaviour, &k.identity)?;
    if read::<i64>(&identity, &k.owner_peer_id) <= 0 {
        return None;
    }
    let sent = held::<Object>(&behaviour, &k.last_move)?;
    Some(Driven {
        behaviour,
        player,
        sent,
    })
}

/// The buttons down now and those that went down this tick.
#[derive(Clone, Copy)]
struct Buttons {
    down: i64,
    pressed: i64,
}

/// Where a player looks from and at.
struct Sight {
    space: Variant,
    from: Vector3,
    aim: Vector3,
}

impl Sight {
    fn args(&self) -> [Variant; 3] {
        [
            self.space.clone(),
            self.from.to_variant(),
            self.aim.to_variant(),
        ]
    }

    fn with(&self, last: Variant) -> [Variant; 4] {
        let [space, from, aim] = self.args();
        [space, from, aim, last]
    }
}

struct Pass<'a> {
    k: &'a Keys,
    bridge: Gd<Object>,
    game: Gd<Object>,
    holds: Option<AnyDictionary>,
    before: VarDictionary,
    tools: AnyDictionary,
    toys: AnyDictionary,
    may_touch: bool,
    delta: f64,
    tick: Option<i64>,
}

impl Pass<'_> {
    fn hand(&mut self, session: Variant, of: Driven) {
        let k = self.k;
        let mut player = of.player.clone();
        let down: i64 = read(&of.sent, &k.buttons);
        let before = self
            .before
            .get(&session)
            .and_then(|b| b.try_to_relaxed::<i64>().ok())
            .unwrap_or(0);
        if before != down {
            self.before.set(&session, down);
        }
        let buttons = Buttons {
            down,
            pressed: down & !before,
        };
        if buttons.pressed & PRIMARY != 0 {
            self.kick(&mut player);
        }
        if let Some(rig) = alive::<Object>(&player, &k.zee_rig) {
            self.rig(rig, &of, down);
            return;
        }
        if let Some(toy) = self.toys.get(&session).as_ref().and_then(object) {
            self.toy(&session, &mut player, toy, buttons);
            return;
        }
        let grav = self
            .tools
            .get(&session)
            .is_some_and(|tool| tool.stringify() == GString::from("grav"));
        if grav {
            self.grav(&player, buttons);
        } else {
            self.phys(&session, &player, buttons);
        }
    }

    /// The device's kick, for everyone: a counter that changes, not a message a shot.
    fn kick(&self, player: &mut Gd<Object>) {
        let shots: i64 = read(player, &self.k.multi_fire);
        write(player, &self.k.multi_fire, (shots + 1) & 0xF);
    }

    /// The weapon in hand owns all three buttons, and the physics gun none of them.
    fn rig(&mut self, mut rig: Gd<Object>, of: &Driven, down: i64) {
        let k = self.k;
        let aim = read(&of.behaviour, &k.last_aim);
        let (yaw, pitch) = (of.sent.get(&k.yaw), of.sent.get(&k.pitch));
        let Some(command) = gun_command(&rig, down, &yaw, &pitch, aim) else {
            return;
        };
        let tick = match self.tick {
            Some(tick) => tick,
            None => {
                let now = self.game.get("_tick");
                *self.tick.insert(now.try_to_relaxed().unwrap_or(0))
            }
        };

        let Some(outcome) = simulate(&mut rig, command, tick) else {
            return;
        };
        shots::shove(&of.player, &outcome, self.may_touch);
        let id: StringName = read(&of.player, &k.player_id);
        shots::player_fired(&self.game, &id, &outcome);
        // The module's own resolver (gs-combat), told of each shot.
        let told = read_array(&outcome, &k.shots);
        if told.is_empty() {
            return;
        }
        if let Ok(resolve) = self.bridge.get(&k.shot_fn).try_to::<Callable>()
            && resolve.is_valid()
        {
            for shot in told.iter_shared() {
                resolve.call(&[id.to_variant(), shot]);
            }
        }
    }

    /// A toy's buttons: pressed edges for primary, secondary and reload, a tick every tick.
    fn toy(
        &mut self,
        session: &Variant,
        player: &mut Gd<Object>,
        mut toy: Gd<Object>,
        buttons: Buttons,
    ) {
        let k = self.k;
        let own = TOY.own(&toy);
        let (ticks, repeats) = (own & TOY_TICK != 0, own & TOY_HELD != 0);
        let busy = buttons.pressed & (PRIMARY | SECONDARY | RELOAD) != 0
            || ticks
            || (repeats && buttons.down & PRIMARY != 0);
        if busy {
            let Some(sight) = self.sight(player) else {
                return;
            };
            if buttons.pressed & PRIMARY != 0 {
                let result = toy.call(&k.primary, &sight.args());
                self.tell(session, player, &toy, result);
            } else if repeats && buttons.down & PRIMARY != 0 {
                let again = hold(k, &mut toy, &sight.space, sight.from, sight.aim, self.delta);
                if !again.is_nil() {
                    self.kick(player);
                    self.tell(session, player, &toy, again);
                }
            }
            for (button, name) in [(SECONDARY, &k.secondary), (RELOAD, &k.reload)] {
                if buttons.pressed & button != 0 {
                    let result = toy.call(name, &sight.args());
                    self.tell(session, player, &toy, result);
                }
            }
            if ticks {
                toy.call(&k.tick, &sight.with(self.delta.to_variant()));
            }
        }
        if !ticks && toy.is_instance_valid() {
            let age: f64 = read(&toy, &k.age);
            write(&mut toy, &k.age, age + self.delta);
        }
    }

    fn tell(&mut self, session: &Variant, player: &Gd<Object>, toy: &Gd<Object>, result: Variant) {
        if result.is_nil() {
            return;
        }
        let id = player.get(&self.k.player_id);
        let with = [session.clone(), id, toy.to_variant(), result];
        #[cfg(feature = "net_bits")]
        if crate::gs_net::playlot::tools::result(&mut self.bridge, &with) {
            return;
        }
        self.bridge.call(&self.k.toy_result, &with);
    }

    /// The gravity gun: punt, pull, carry or drop.
    fn grav(&mut self, player: &Gd<Object>, buttons: Buttons) {
        let k = self.k;
        let Some(mut gun) = held::<Object>(player, &k.grav_gun) else {
            return;
        };
        let before = held::<Object>(&gun, &k.carried);
        if buttons.pressed & (PRIMARY | SECONDARY) != 0 {
            let Some(sight) = self.sight(player) else {
                return;
            };
            let with = sight.with(self.may_touch.to_variant());
            if buttons.pressed & PRIMARY != 0 {
                gun.call(&k.punt, &with);
            }
            if buttons.pressed & SECONDARY != 0 {
                gun.call(&k.pull, &with);
            }
        }
        if buttons.down & SECONDARY == 0 {
            if held::<Object>(&gun, &k.carried).is_some() {
                gun.call(&k.drop, &[]);
            }
        } else if buttons.pressed & SECONDARY == 0
            && before.is_some()
            && let Some((from, aim)) = eye(k, player)
        {
            carry_one(&mut gun, from, aim, self.delta);
        }
        // A carry is told like a physics gun's hold, so every client draws its beam from the palm.
        let now = held::<Object>(&gun, &k.carried);
        if now == before {
            return;
        }
        let with = [
            gun.get(&k.wielder),
            now.as_ref().or(before.as_ref()).cloned().to_variant(),
            now.is_some().to_variant(),
        ];
        self.bridge.call(&k.on_held_changed, &with);
    }

    /// The physics gun: grabs on the press, holds while it is down, lets go after, freezes on the second trigger.
    fn phys(&mut self, session: &Variant, player: &Gd<Object>, buttons: Buttons) {
        let k = self.k;
        let Some(mut gun) = held::<Object>(player, &k.phys_gun) else {
            return;
        };
        if buttons.pressed & PRIMARY != 0 {
            let Some(sight) = self.sight(player) else {
                return;
            };
            let [space, from, aim] = sight.args();
            let with = [
                session.clone(),
                player.to_variant(),
                space,
                from,
                aim,
                self.may_touch.to_variant(),
            ];
            #[cfg(feature = "net_bits")]
            if crate::gs_net::playlot::tools::grab(&mut self.bridge, &with) {
                return;
            }
            self.bridge.call(&k.on_grab_pressed, &with);
        } else if buttons.down & PRIMARY != 0 {
            if held::<Object>(&gun, &k.held).is_some()
                && let Some((from, aim)) = eye(k, player)
            {
                hold_one(&mut gun, from, aim, Basis::IDENTITY, self.delta);
            }
        } else {
            let id = player.get(&k.player_id);
            let carries = self.holds.as_ref().is_some_and(|h| h.contains_key(&id));
            if carries || held::<Object>(&gun, &k.held).is_some() {
                self.game.call(&k.phys_gun_release, &[player.to_variant()]);
            }
        }
        if buttons.pressed & SECONDARY != 0 {
            gun.call(&k.freeze_held, &[]);
        }
    }

    fn sight(&self, player: &Gd<Object>) -> Option<Sight> {
        let (from, aim) = eye(self.k, player)?;
        let space = player
            .clone()
            .try_cast::<Node3D>()
            .ok()
            .filter(|body| body.is_inside_tree())
            .and_then(|body| body.get_world_3d())
            .and_then(|mut world| world.get_direct_space_state());
        Some(Sight {
            space: space.to_variant(),
            from,
            aim,
        })
    }
}

pub(super) fn eye_at(
    player: &Gd<Object>,
    controller: &Gd<Object>,
    state: &Gd<Object>,
) -> Option<Vector3> {
    KEYS.with(|k| {
        let motor = held::<Object>(controller, &k.motor)?;
        let own = PLAYER.own(player);
        let from = if own & 1 != 0 && state == &controller.get("state").to::<Gd<Object>>() {
            player.clone().call(&k.eye_position, &[]).try_to().ok()?
        } else {
            motor_eye(k, &motor, state)?
        };
        Some(from)
    })
}

/// `GSFpsMotor.eye_position` of `state`.
fn motor_eye(k: &Keys, motor: &Gd<Object>, state: &Gd<Object>) -> Option<Vector3> {
    if MOTOR.own(motor) != 0 {
        let eye = motor
            .clone()
            .call(&k.eye_position, &[state.to_variant()]);
        return eye.try_to().ok();
    }
    let tunables = held::<Object>(motor, &k.tunables)?;
    let stand: f64 = read(&tunables, &k.stand_height);
    let crouch: f64 = read(&tunables, &k.crouch_height);
    let share = crate::fps_state::read::<f64>(state, "crouch_fraction").clamp(0.0, 1.0);
    let up = stand + (crouch - stand) * share - read::<f64>(&tunables, &k.radius) * 0.5;
    Some(crate::fps_state::read::<Vector3>(state, "position") + Vector3::new(0.0, up as f32, 0.0))
}

fn state_aim(k: &Keys, state: &Gd<Object>) -> Vector3 {
    let [x, y, z] = aim_direction(crate::fps_state::read(state, "yaw"), read(state, &k.pitch));
    Vector3::new(x, y, z)
}

/// The stock eye of `player`, whatever its script overrides: an override's `super` call lands here.
pub(super) fn stock_eye(player: &Gd<Object>) -> Option<Vector3> {
    KEYS.with(|k| {
        let controller = held::<Object>(player, &k.controller)?;
        let state = held::<Object>(&controller, &k.state)?;
        motor_eye(k, &held::<Object>(&controller, &k.motor)?, &state)
    })
}

/// The stock aim of `player`, whatever its script overrides.
pub(super) fn stock_aim(player: &Gd<Object>) -> Option<Vector3> {
    KEYS.with(|k| {
        let controller = held::<Object>(player, &k.controller)?;
        Some(state_aim(k, &held::<Object>(&controller, &k.state)?))
    })
}

/// `PlaylotPlayer.eye_position` and `aim_direction`.
fn eye(k: &Keys, player: &Gd<Object>) -> Option<(Vector3, Vector3)> {
    let controller = held::<Object>(player, &k.controller)?;
    let state = held::<Object>(&controller, &k.state)?;
    let own = PLAYER.own(player);
    let from = eye_at(player, &controller, &state)?;
    let aim = if own & 2 != 0 {
        player.clone().call(&k.aim_direction, &[]).try_to().ok()?
    } else {
        state_aim(k, &state)
    };
    Some((from, aim))
}

/// `held` of the toy `toy`, the trigger down past its press; nil when nothing came of it.
fn hold(
    k: &Keys,
    toy: &mut Gd<Object>,
    space: &Variant,
    from: Vector3,
    aim: Vector3,
    delta: f64,
) -> Variant {
    if SPAWN.extends(toy) && SPAWN.own(toy) == 0 {
        return repeat_place(k, toy, space, from, aim, delta);
    }
    let with = [
        space.clone(),
        from.to_variant(),
        aim.to_variant(),
        delta.to_variant(),
    ];
    toy.call(&k.held, &with)
}

/// The spawn mode's repeat: another item every `multi_spawn_repeat` seconds, 0 every tick. The script is called only for
/// the item that is due.
fn repeat_place(
    k: &Keys,
    toy: &mut Gd<Object>,
    space: &Variant,
    from: Vector3,
    aim: Vector3,
    delta: f64,
) -> Variant {
    let every = held::<Object>(toy, &k.game)
        .and_then(|game| held::<Object>(&game, &k.config))
        .map_or(0.15, |config| {
            read::<f64>(&config, &k.multi_spawn_repeat).max(0.0)
        });
    let since = read::<f64>(toy, &k.since) + delta;
    if since < every {
        write(toy, &k.since, since);
        return Variant::nil();
    }
    write(toy, &k.since, if every <= 0.0 { 0.0 } else { since % every });
    let aim = aim.try_normalized().unwrap_or(Vector3::ZERO);
    toy.call(
        &k.place,
        &[space.clone(), from.to_variant(), aim.to_variant()],
    )
}

/// [`hold`], for the client's own tick.
pub(super) fn hold_toy(
    toy: &mut Gd<Object>,
    space: &Variant,
    from: Vector3,
    aim: Vector3,
    delta: f64,
) -> Variant {
    KEYS.with(|k| hold(k, toy, space, from, aim, delta))
}

/// `PlaylotPlayer.eye_position` and `aim_direction`, for the client's own tick.
pub(crate) fn sight_line(player: &Gd<Object>) -> Option<(Vector3, Vector3)> {
    KEYS.with(|k| eye(k, player))
}

/// The weapon command (`PlaylotZee.command_for`) the held movement buttons make for `rig`. A new one every tick: the
/// rig keeps the last to find the edges with.
pub(super) fn gun_command(
    rig: &Gd<Object>,
    down: i64,
    yaw: &Variant,
    pitch: &Variant,
    aim: bool,
) -> Option<Gd<Object>> {
    let mut command = godot::classes::ResourceLoader::singleton()
        .load(WEAPON_COMMAND)
        .and_then(|mut script| script.call("new", &[]).try_to::<Gd<Object>>().ok())?;
    let mut gun = if aim { GUN_AIM } else { 0 };
    for (from, to) in [
        (PRIMARY, GUN_ATTACK),
        (SECONDARY, GUN_ALT),
        (RELOAD, GUN_RELOAD),
    ] {
        if down & from != 0 {
            gun |= to;
        }
    }
    KEYS.with(|k| {
        write(&mut command, &k.buttons, gun);
        command.set(&k.yaw, yaw);
        command.set(&k.pitch, pitch);
        let slot = alive::<Object>(rig, &k.arsenal)
            .map_or(0, |mut arsenal| soldier::slot_in_hand(&mut arsenal));
        write(&mut command, &k.slot, slot);
    });
    Some(command)
}

pub(super) fn simulate(rig: &mut Gd<Object>, command: Gd<Object>, tick: i64) -> Option<Gd<Object>> {
    static RIG: Stock = Stock::new("zee_weapon_rig.gd", &["simulate_tick"]);
    if RIG.extends(rig)
        && RIG.own(rig) == 0
        && rig.get("_ready_for_use").booleanize()
        && !rig.get("_turn").is_nil()
        && let Some(arsenal) = super::child(rig, "arsenal")
    {
        return crate::gs_weapon::rig_turn::GSSimRigTurn {}.tick(
            rig.clone(),
            command,
            tick,
            None,
            crate::gs_weapon::lanes::gate(&arsenal),
            true,
            false,
        );
    }
    object(&rig.call("simulate_tick", vslice![command, tick]))
}
