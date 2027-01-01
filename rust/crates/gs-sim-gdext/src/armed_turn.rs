//! `GSSimArmedTurn`: one tick of everybody's guns in the round games (Smash Copter, Deathrun, Wipeout, Prop Hunt): each
//! gun simulated, its shots given to the toys, the combat and the map's logic, and the hits told to the shooter. Also
//! the gun a client draws. What a shot costs or breaks is a rule of the game, called only when it happens.

use godot::builtin::{AnyArray, AnyDictionary, VarDictionary};
use godot::classes::Node3D;
use godot::prelude::*;

use crate::held_slot;
use crate::names::{alive, names, read, read_array, read_dict, write};
use crate::stock::Stock;

type Obj = Gd<Object>;

/// `GSFpsCommand.BUTTON_USER_0..2` and the `GSWeaponCommand` button each one is.
const KEYS_TO_GUN: [(i64, i64); 3] = [(1 << 5, ATTACK), (1 << 6, 1 << 1), (1 << 7, RELOAD)];
const ATTACK: i64 = 1 << 0;
const RELOAD: i64 = 1 << 2;
const AIM: i64 = 1 << 8;
/// An impact this near a damage's point is on somebody.
const ON_SOMEBODY: real = 0.02;

/// What a game may write itself of a shot, called instead of the step here only when it does.
const STEPS: &[&str] = &[
    "_shoot_toys",
    "_note_hits",
    "_shoot_io",
    "_charge_for_decoys",
    "_break_furniture",
];
const OWN_TOYS: u32 = 1;
const OWN_HITS: u32 = 1 << 1;
const OWN_IO: u32 = 1 << 2;
const OWN_CHARGE: u32 = 1 << 3;
const OWN_BREAK: u32 = 1 << 4;
static GAMES: [Stock; 4] = [
    Stock::new("dr_game.gd", STEPS),
    Stock::new("sc_game.gd", STEPS),
    Stock::new("wo_game.gd", STEPS),
    Stock::new("ph_game.gd", STEPS),
];

/// Smash Copter's and Deathrun's stats, filed here unless a class above writes the hook.
#[cfg(feature = "rank")]
static STATS: [Stock; 2] = [
    Stock::new("sc_progress.gd", &["report_shot", "report_damage"]),
    Stock::new("dr_progress.gd", &["report_shot", "report_damage"]),
];

/// The feed a stock progress files hook `bit` in. `None`: the script has to be asked.
#[cfg(feature = "rank")]
fn filed(progress: &Obj, bit: u32) -> Option<Option<Gd<crate::stat_feed::GSSimStatFeed>>> {
    let stock = STATS.iter().find(|stock| stock.extends(progress))?;
    if stock.own(progress) & bit != 0 {
        return None;
    }
    if progress.get("stats").is_nil() {
        return Some(None);
    }
    let feed = progress.get("feed").try_to::<Obj>().ok();
    Some(feed.and_then(|feed| feed.get("native").try_to().ok()))
}

/// Tells [param progress] of a shot. Answers whether it counts by the shot at all.
fn tell_shot(k: &Names, progress: &mut Obj, shot: &Obj) -> bool {
    #[cfg(feature = "rank")]
    if let Some(native) = filed(progress, 1) {
        if let Some(native) = native {
            crate::stat_feed::GSSimStatFeed::walls_of(native, shot.to_variant());
        }
        return true;
    }
    let counts = progress.has_method(&k.report_shot);
    if counts {
        progress.call(&k.report_shot, &[shot.to_variant()]);
    }
    counts
}

fn tell_damage(k: &Names, progress: &mut Obj, damage: &Obj) {
    #[cfg(feature = "rank")]
    if let Some(native) = filed(progress, 1 << 1) {
        if let Some(native) = native {
            crate::stat_feed::GSSimStatFeed::penetration_of(native.clone(), damage.to_variant());
            crate::stat_feed::GSSimStatFeed::zone_of(native, damage.to_variant());
        }
        return;
    }
    progress.call(&k.report_damage, &[damage.to_variant()]);
}

names!(Names {
    _hands,
    _prop_damage,
    _tick,
    accept,
    aiming,
    arsenal,
    attacker,
    authoritative,
    body_of,
    break_furniture = "_break_furniture",
    break_prop,
    breaks,
    buttons,
    charge_for_decoys = "_charge_for_decoys",
    combat,
    config,
    controller,
    count,
    current_command,
    damage,
    damages,
    decoy_penalty,
    decoy_penalty_min,
    direction,
    entities,
    entity_id,
    health_lost,
    hit_group,
    hit_landed,
    impacts,
    io,
    io_log,
    is_alive,
    key_for_id,
    lethal,
    map,
    max_range,
    note_hits = "_note_hits",
    on_broke = "_on_furniture_broke",
    on_charge = "_charge",
    origin,
    owner_entity,
    pellets,
    phase,
    pitch,
    player_id,
    players,
    point,
    progress,
    projectiles,
    prop_containing,
    prop_id,
    props_catalogue,
    refused,
    report_damage,
    report_hit,
    report_shot,
    resolve_shot,
    shoot,
    shoot_io = "_shoot_io",
    shoot_toys = "_shoot_toys",
    shot_along,
    shots,
    simulate_tick,
    slot,
    spawns,
    stage,
    tick,
    toys,
    victim,
    wanted_slot,
    weapon_command,
    weapon_command_for,
    weapon_command_last,
    weapons,
    world,
    yaw,
});

thread_local! {
    static NAMES: Names = Names::default();
}

/// Stateless, so a script called from a turn may call back.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimArmedTurn {}

#[godot_api]
impl GSSimArmedTurn {
    /// A tick of the guns of `shooters`, in order; one a shot of this tick has killed fires nothing. A shot meets
    /// `toys` within `mask` first. `asks` is whether the game answers `weapon_command_for` itself.
    #[func]
    pub(crate) fn run(
        &self,
        game: Gd<Object>,
        shooters: AnyArray,
        toys: Option<Gd<Object>>,
        mask: i64,
        asks: bool,
    ) {
        crate::calls::hit("GSSimArmedTurn.run");
        let own = overridden(&game);
        NAMES.with(|k| {
            for player in shooters.iter_shared() {
                let Some(mut player) = object(&player) else {
                    continue;
                };
                if !player.call(&k.is_alive, &[]).booleanize() {
                    continue;
                }
                let Some(command) = asked(k, &game, &mut player, asks) else {
                    continue;
                };
                for mut shot in fire(k, &game, &player, &command).1 {
                    knock(k, own, &game, toys.as_ref(), &shot, mask);
                    resolve(k, &game, &mut shot);
                    confirm(k, own, &game, &player, &shot);
                }
            }
        });
    }

    /// Wipeout: the guns of `everybody` at `seats`, whose commands are written. Before the phase `finale` a shot is for
    /// the map's buttons and breakables alone, and nobody is hurt.
    #[func]
    pub(crate) fn run_course(
        &self,
        game: Gd<Object>,
        everybody: AnyArray,
        seats: PackedInt32Array,
        finale: i64,
        mask: i64,
    ) {
        crate::calls::hit("GSSimArmedTurn.run_course");
        let own = overridden(&game);
        NAMES.with(|k| {
            for seat in seats.as_slice() {
                let player = usize::try_from(*seat)
                    .ok()
                    .and_then(|seat| everybody.get(seat));
                let Some(player) = player.as_ref().and_then(object) else {
                    continue;
                };
                let Some(command) = alive::<Object>(&player, &k.weapon_command) else {
                    continue;
                };
                for mut shot in fire(k, &game, &player, &command).1 {
                    if read::<i64>(&game, &k.phase) == finale {
                        let toys = read::<bool>(&game, &k.authoritative)
                            .then(|| alive::<Object>(&game, &k.stage))
                            .flatten()
                            .and_then(|stage| alive::<Object>(&stage, &k.toys));
                        knock(k, own, &game, toys.as_ref(), &shot, mask);
                        resolve(k, &game, &mut shot);
                        panel(k, own, &game, &player, &shot, mask);
                        confirm(k, own, &game, &player, &shot);
                    } else {
                        panel(k, own, &game, &player, &shot, mask);
                    }
                }
            }
        });
    }

    /// Prop Hunt: the guns of `hunters`. A shot that stops on furniture costs its shooter and may break the piece, and
    /// a thrown grenade goes to the game's projectiles, owned by its thrower.
    #[func]
    pub(crate) fn run_seek(
        &self,
        game: Gd<Object>,
        hunters: AnyArray,
        toys: Option<Gd<Object>>,
        mask: i64,
        asks: bool,
    ) {
        crate::calls::hit("GSSimArmedTurn.run_seek");
        let own = overridden(&game);
        NAMES.with(|k| {
            for player in hunters.iter_shared() {
                let Some(mut player) = object(&player) else {
                    continue;
                };
                let command = if asks {
                    asked(k, &game, &mut player, true)
                } else {
                    alive(&player, &k.weapon_command)
                };
                let Some(command) = command else {
                    continue;
                };
                let (outcome, shots) = fire(k, &game, &player, &command);
                for mut shot in shots {
                    knock(k, own, &game, toys.as_ref(), &shot, mask);
                    resolve(k, &game, &mut shot);
                    confirm(k, own, &game, &player, &shot);
                    if own & (OWN_CHARGE | OWN_BREAK) == 0 {
                        furniture(k, &game, Some(&player), true, &shot);
                        continue;
                    }
                    if own & OWN_CHARGE == 0 {
                        furniture(k, &game, Some(&player), false, &shot);
                    } else {
                        let with = [player.to_variant(), shot.to_variant()];
                        game.clone().call(&k.charge_for_decoys, &with);
                    }
                    if own & OWN_BREAK == 0 {
                        furniture(k, &game, None, true, &shot);
                    } else {
                        game.clone().call(&k.break_furniture, &[shot.to_variant()]);
                    }
                }
                if let Some(outcome) = outcome {
                    throw(k, &game, &player, &outcome);
                }
            }
        });
    }

    /// Breaks the furniture `shot` stopped on, once the shots that landed on a piece add up to its number.
    #[func]
    fn break_furniture(&self, game: Gd<Object>, shot: Gd<Object>) {
        crate::calls::hit("GSSimArmedTurn.break_furniture");
        NAMES.with(|k| furniture(k, &game, None, true, &shot));
    }

    /// Charges `shooter` for every pellet of `shot` that stopped on furniture and on nobody.
    #[func]
    fn charge(&self, game: Gd<Object>, shooter: Gd<Object>, shot: Gd<Object>) {
        crate::calls::hit("GSSimArmedTurn.charge");
        NAMES.with(|k| furniture(k, &game, Some(&shooter), false, &shot));
    }

    /// `shot` against the map's own breakables, buttons and doors, for a course game's `_shoot_io`.
    #[func]
    fn press(&self, game: Gd<Object>, shooter: Gd<Object>, shot: Gd<Object>, mask: i64) {
        crate::calls::hit("GSSimArmedTurn.press");
        NAMES.with(|k| press(k, &game, &shooter, &shot, mask));
    }

    /// Pushes the first of `toys` on each of the shot's rays, nearer than a wall of `mask`. The shot goes on.
    #[func]
    fn toys(&self, toys: Option<Gd<Object>>, shot: Gd<Object>, mask: i64) {
        crate::calls::hit("GSSimArmedTurn.toys");
        NAMES.with(|k| push(k, toys.as_ref(), &shot, mask));
    }

    /// Tells the game's progress and its `hit_landed` every damage of `shot` that took health from somebody other than
    /// its `shooter`. Only on the authority.
    #[func]
    fn note(&self, game: Gd<Object>, shooter: Option<Gd<Object>>, shot: Option<Gd<Object>>) {
        crate::calls::hit("GSSimArmedTurn.note");
        if let Some((shooter, shot)) = shooter.zip(shot) {
            NAMES.with(|k| told(k, &game, &shooter, &shot));
        }
    }

    /// Writes the player's `weapon_command` from the buttons pending for them, and answers it. The two command objects
    /// take turns: a gun compares the one it is given with the one before.
    #[func]
    fn command(&self, mut player: Gd<Object>) -> Option<Gd<Object>> {
        crate::calls::hit("GSSimArmedTurn.command");
        NAMES.with(|k| pending(k, &mut player))
    }

    /// The gun a client draws, a tick on: `gun` written from the movement command (null for none), the slot and whether
    /// the player aims, then simulated. True while it is busy: firing, reloading or switching.
    #[func]
    pub(crate) fn drawn(
        &self,
        mut weapons: Gd<Object>,
        command: Option<Gd<Object>>,
        mut gun: Gd<Object>,
        slot: i64,
        aim: bool,
        tick: i64,
    ) -> bool {
        crate::calls::hit("GSSimArmedTurn.drawn");
        NAMES.with(|k| {
            let buttons = write_gun(k, &mut gun, command.as_ref(), slot, aim);
            weapons.call(&k.simulate_tick, &[gun.to_variant(), tick.to_variant()]);
            buttons & (ATTACK | RELOAD) != 0
                || alive::<Object>(&weapons, &k.arsenal).is_some_and(|arsenal| {
                    held_slot::is_reloading(&arsenal) || held_slot::is_switching(&arsenal)
                })
        })
    }
}

fn object(value: &Variant) -> Option<Obj> {
    value.try_to::<Obj>().ok().filter(Gd::is_instance_valid)
}

/// The [`STEPS`] this game's own class overrides.
fn overridden(game: &Obj) -> u32 {
    GAMES
        .iter()
        .find(|stock| stock.extends(game))
        .map_or(0, |stock| stock.own(game))
}

/// The shot against the toys, or the game's own `_shoot_toys`.
fn knock(k: &Names, own: u32, game: &Obj, toys: Option<&Obj>, shot: &Obj, mask: i64) {
    if own & OWN_TOYS == 0 {
        push(k, toys, shot, mask);
    } else {
        game.clone().call(&k.shoot_toys, &[shot.to_variant()]);
    }
}

/// The shooter's confirmed hits, or the game's own `_note_hits`.
fn confirm(k: &Names, own: u32, game: &Obj, shooter: &Obj, shot: &Obj) {
    if own & OWN_HITS == 0 {
        told(k, game, shooter, shot);
    } else {
        let with = [shooter.to_variant(), shot.to_variant()];
        game.clone().call(&k.note_hits, &with);
    }
}

/// The shot against the map's logic, or the game's own `_shoot_io`.
fn panel(k: &Names, own: u32, game: &Obj, shooter: &Obj, shot: &Obj, mask: i64) {
    if own & OWN_IO == 0 {
        press(k, game, shooter, shot, mask);
    } else {
        let with = [shooter.to_variant(), shot.to_variant()];
        game.clone().call(&k.shoot_io, &with);
    }
}

/// The command a player's gun is given this tick.
fn asked(k: &Names, game: &Obj, player: &mut Obj, asks: bool) -> Option<Obj> {
    if asks {
        let with = [player.to_variant()];
        object(&game.clone().call(&k.weapon_command_for, &with))
    } else {
        pending(k, player)
    }
}

fn pending(k: &Names, player: &mut Obj) -> Option<Obj> {
    let last = alive::<Object>(player, &k.weapon_command)?;
    let mut command = alive::<Object>(player, &k.weapon_command_last)?;
    write(player, &k.weapon_command_last, last);
    write(player, &k.weapon_command, command.clone());
    let moves = alive::<Object>(player, &k.controller)
        .and_then(|controller| alive::<Object>(&controller, &k.current_command));
    let (slot, aim) = if moves.is_some() {
        (read(player, &k.wanted_slot), read(player, &k.aiming))
    } else {
        (0, false)
    };
    write_gun(k, &mut command, moves.as_ref(), slot, aim);
    Some(command)
}

/// Writes a gun's command from a movement command; answers its buttons.
fn write_gun(k: &Names, gun: &mut Obj, moves: Option<&Obj>, slot: i64, aim: bool) -> i64 {
    let mut buttons = if aim { AIM } else { 0 };
    let (mut yaw, mut pitch) = (0.0f64, 0.0f64);
    if let Some(moves) = moves {
        let pressed = read::<i64>(moves, &k.buttons);
        for (key, does) in KEYS_TO_GUN {
            if pressed & key != 0 {
                buttons |= does;
            }
        }
        yaw = read(moves, &k.yaw);
        pitch = read(moves, &k.pitch);
    }
    write(gun, &k.buttons, buttons);
    write(gun, &k.yaw, yaw);
    write(gun, &k.pitch, pitch);
    write(gun, &k.slot, slot);
    buttons
}

/// The Zee rig shares its native turn between the game and the player's drawn gun.
pub(crate) fn simulate(owner: &Obj, mut rig: Obj, command: Obj, tick: i64) -> Option<Obj> {
    static RIG: Stock = Stock::new("zee_weapon_rig.gd", &["simulate_tick"]);
    if !RIG.extends(&rig) || RIG.own(&rig) != 0 {
        return rig
            .call("simulate_tick", vslice![command, tick])
            .try_to()
            .ok();
    }
    if !rig.get("_ready_for_use").booleanize() {
        return None;
    }
    let turn = rig
        .get("_turn")
        .try_to::<Gd<crate::gs_weapon::rig_turn::GSSimRigTurn>>()
        .ok()?;
    let gate = owner
        .get("_behaviour")
        .try_to::<Obj>()
        .ok()
        .is_none_or(|script| script.get("idle_gate").try_to_relaxed::<i64>().unwrap_or(1) != 0);
    turn.bind()
        .tick(rig, command, tick, None, gate, true, false)
}

/// A tick of one player's gun: its outcome, and the shots, signed.
fn fire(k: &Names, game: &Obj, player: &Obj, command: &Obj) -> (Option<Obj>, Vec<Obj>) {
    let Some(mut weapons) = alive::<Object>(player, &k.weapons) else {
        return (None, Vec::new());
    };
    let tick = game.get(&k._tick);
    let outcome = if GAMES[2].extends(game) || GAMES[3].extends(game) {
        simulate(
            game,
            weapons,
            command.clone(),
            tick.try_to().unwrap_or_default(),
        )
    } else {
        object(&weapons.call(&k.simulate_tick, &[command.to_variant(), tick.clone()]))
    };
    let Some(outcome) = outcome else {
        return (None, Vec::new());
    };
    let mut shots = Vec::new();
    for shot in read_array(&outcome, &k.shots).iter_shared() {
        if let Some(mut shot) = object(&shot) {
            shot.set(&k.attacker, &player.get(&k.entity_id));
            shot.set(&k.tick, &tick);
            shots.push(shot);
        }
    }
    (Some(outcome), shots)
}

fn resolve(k: &Names, game: &Obj, shot: &mut Obj) {
    if let Some(mut combat) = alive::<Object>(game, &k.combat) {
        static COMBAT: Stock = Stock::new("gs_combat_manager.gd", &["resolve_shot"]);
        if COMBAT.extends(&combat) && COMBAT.own(&combat) == 0 {
            if let Ok(resolver) = combat
                .get("_shots")
                .try_to::<Gd<crate::gs_combat::resolve::GSSimCombatShots>>()
            {
                resolver.bind().resolve(combat, shot.clone(), -1.);
            }
        } else {
            combat.call(&k.resolve_shot, &[shot.to_variant()]);
        }
    }
}

/// Where the shot's pellets go, or its one direction.
fn directions(k: &Names, shot: &Obj) -> Vec<Vector3> {
    let pellets = read::<Array<Vector3>>(shot, &k.pellets);
    if pellets.is_empty() {
        vec![read(shot, &k.direction)]
    } else {
        pellets.iter_shared().collect()
    }
}

fn push(k: &Names, toys: Option<&Obj>, shot: &Obj, mask: i64) {
    let Some(mut toys) = toys.filter(|t| t.is_instance_valid()).cloned() else {
        return;
    };
    if toys.call(&k.count, &[]).try_to_relaxed::<i64>().unwrap_or(0) == 0 {
        return;
    }
    let origin = shot.get(&k.origin);
    let reach = read::<f64>(shot, &k.max_range).max(1.0).to_variant();
    let damage = shot.get(&k.damage);
    for direction in directions(k, shot) {
        let with = [
            origin.clone(),
            direction.to_variant(),
            reach.clone(),
            damage.clone(),
            mask.to_variant(),
        ];
        toys.call(&k.shot_along, &with);
    }
}

/// The shot against a map's own breakables, buttons and doors (`GSMapWorld.shoot`): each ray no further than where the
/// combat stopped it, so a player in front shields the panel.
fn press(k: &Names, game: &Obj, shooter: &Obj, shot: &Obj, mask: i64) {
    if !read::<bool>(game, &k.authoritative) {
        return;
    }
    let Some(stage) = alive::<Node3D>(game, &k.stage) else {
        return;
    };
    let world = alive::<Object>(&stage, &k.io).and_then(|io| alive::<Object>(&io, &k.world));
    let space = stage
        .get_world_3d()
        .and_then(|mut world| world.get_direct_space_state());
    let (Some(mut world), Some(space)) = (world, space) else {
        return;
    };
    let by = alive::<Object>(game, &k._hands).map_or_else(
        || VarDictionary::new().to_variant(),
        |mut hands| {
            #[cfg(all(feature = "course", feature = "hazards"))]
            if let Some(info) = crate::wipeout::body_of(&hands, shooter) {
                return info.to_variant();
            }
            hands.call(&k.body_of, &[shooter.to_variant()])
        },
    );
    let origin = read::<Vector3>(shot, &k.origin);
    let reach = read::<f64>(shot, &k.max_range) as real;
    let impacts = read::<Array<Vector3>>(shot, &k.impacts);
    let mut pressed = 0i64;
    for (at, direction) in directions(k, shot).into_iter().enumerate() {
        let to = origin + direction * reach;
        let limit = origin.distance_to(impacts.get(at).unwrap_or(to));
        #[cfg(feature = "movers")]
        let index = crate::map_shots::shoot(
            &mut world,
            space.clone(),
            origin,
            to,
            read::<f64>(shot, &k.damage),
            by.clone(),
            mask,
            limit,
        );
        #[cfg(not(feature = "movers"))]
        let index = world
            .call(
                &k.shoot,
                vslice![space, origin, to, shot.get(&k.damage), by, mask, limit],
            )
            .try_to_relaxed::<i64>()
            .unwrap_or(-1);
        if index >= 0 {
            pressed += 1;
        }
    }
    if pressed > 0 {
        let log = read_dict(game, &k.io_log);
        let key = "shots".to_variant();
        let so_far = log
            .get(&key)
            .and_then(|n| n.try_to_relaxed::<i64>().ok())
            .unwrap_or(0);
        put(&log, &key, &(so_far + pressed).to_variant());
    }
}

/// Writes into a script's dictionary, typed or not.
fn put(into: &AnyDictionary, key: &Variant, value: &Variant) {
    into.to_variant().call("set", &[key.clone(), value.clone()]);
}

pub(crate) fn confirm_ph(game: &Obj, shooter: &Obj, shot: &Obj) {
    NAMES.with(|k| confirm(k, overridden(game), game, shooter, shot));
}
fn told(k: &Names, game: &Obj, shooter: &Obj, shot: &Obj) {
    if !read::<bool>(game, &k.authoritative) {
        return;
    }
    let mut progress = alive::<Object>(game, &k.progress);
    let by_shot = progress
        .as_mut()
        .is_some_and(|progress| tell_shot(k, progress, shot));
    let own = read::<i64>(shooter, &k.entity_id);
    for damage in read_array(shot, &k.damages).iter_shared() {
        let Some(damage) = object(&damage) else {
            continue;
        };
        let victim = read::<i64>(&damage, &k.victim);
        if read::<bool>(&damage, &k.refused)
            || read::<f64>(&damage, &k.health_lost) <= 0.0
            || victim == own
        {
            continue;
        }
        if let Some(progress) = progress.as_mut() {
            if by_shot {
                tell_damage(k, progress, &damage);
            } else if let Some(mut entities) = alive::<Object>(game, &k.entities) {
                let id = entities.call(&k.key_for_id, &[victim.to_variant()]);
                if read_dict(game, &k.players).contains_key(&id) {
                    let with = [shooter.get(&k.player_id), id, damage.to_variant()];
                    progress.call(&k.report_hit, &with);
                }
            }
        }
        let head = damage.get(&k.hit_group).stringify() == GString::from("head");
        let with = [
            shooter.get(&k.player_id),
            damage.get(&k.point),
            damage.get(&k.lethal),
            head.to_variant(),
        ];
        game.clone().emit_signal(&k.hit_landed, &with);
    }
}

/// What a shot does to the furniture it stopped on, never to a piece beside somebody it hit: with `payer`, every pellet
/// on a real prop costs them a share of its damage; then, with `breaks`, the pieces the shots have worn down break.
fn furniture(k: &Names, game: &Obj, payer: Option<&Obj>, breaks: bool, shot: &Obj) {
    let Some(mut map) = alive::<Object>(game, &k.map) else {
        return;
    };
    let struck: Vec<Vector3> = read_array(shot, &k.damages)
        .iter_shared()
        .filter_map(|damage| object(&damage))
        .map(|damage| read(&damage, &k.point))
        .collect();
    let mut stopped_on = Vec::new();
    for point in read::<Array<Vector3>>(shot, &k.impacts).iter_shared() {
        if struck.iter().any(|at| at.distance_to(point) < ON_SOMEBODY) {
            continue;
        }
        #[cfg(all(feature = "seek", feature = "brain"))]
        let index = if GAMES[3].extends(game) {
            crate::prophunt::world::furniture::containing(&mut map, point)
        } else {
            map.call(&k.prop_containing, &[point.to_variant()])
                .try_to_relaxed()
                .unwrap_or(-1)
        };
        #[cfg(not(all(feature = "seek", feature = "brain")))]
        let index = map
            .call(&k.prop_containing, &[point.to_variant()])
            .try_to_relaxed::<i64>()
            .unwrap_or(-1);
        if index >= 0 {
            stopped_on.push(index);
        }
    }
    if stopped_on.is_empty() {
        return;
    }
    let damage = read::<f64>(shot, &k.damage);
    if let Some((payer, config)) = payer.zip(alive::<Object>(game, &k.config)) {
        let penalty = read::<f64>(&config, &k.decoy_penalty);
        if penalty > 0.0 {
            let cost = (damage * stopped_on.len() as f64 * penalty)
                .max(read(&config, &k.decoy_penalty_min));
            let with = [payer.to_variant(), cost.to_variant()];
            #[cfg(all(feature = "seek", feature = "brain"))]
            if GAMES[3].extends(game) {
                crate::prophunt::world::blast::charge(game, payer, cost);
            } else {
                game.clone().call(&k.on_charge, &with);
            }
            #[cfg(not(all(feature = "seek", feature = "brain")))]
            game.clone().call(&k.on_charge, &with);
        }
    }
    if !breaks {
        return;
    }
    let Some(mut catalogue) = alive::<Object>(game, &k.props_catalogue) else {
        return;
    };
    let worn = read_dict(game, &k._prop_damage);
    for index in stopped_on {
        let index = index.to_variant();
        // The piece may have gone with the pellet before.
        #[cfg(all(feature = "seek", feature = "brain"))]
        let native = GAMES[3].extends(game);
        #[cfg(not(all(feature = "seek", feature = "brain")))]
        let native = false;
        let limit = if native {
            #[cfg(all(feature = "seek", feature = "brain"))]
            {
                crate::prophunt::world::furniture::limit(&map, &mut catalogue, index.to())
            }
            #[cfg(not(all(feature = "seek", feature = "brain")))]
            {
                0.0
            }
        } else {
            let prop = map.call(&k.prop_id, std::slice::from_ref(&index));
            catalogue
                .call(&k.breaks, &[prop])
                .try_to_relaxed::<f64>()
                .unwrap_or(0.0)
        };
        if limit <= 0.0 {
            continue;
        }
        let taken = worn
            .get(&index)
            .and_then(|n| n.try_to_relaxed::<f64>().ok())
            .unwrap_or(0.0)
            + damage;
        put(&worn, &index, &taken.to_variant());
        #[cfg(all(feature = "seek", feature = "brain"))]
        if native {
            if taken >= limit && crate::prophunt::world::furniture::break_prop(&mut map, index.to())
            {
                crate::prophunt::world::furniture::broke(
                    game,
                    index.to(),
                    shot.get(&k.direction).to(),
                );
            }
            continue;
        }
        if taken >= limit
            && map
                .call(&k.break_prop, std::slice::from_ref(&index))
                .booleanize()
        {
            let with = [index, shot.get(&k.direction)];
            game.clone().call(&k.on_broke, &with);
        }
    }
}

/// Hands what the gun threw to the game's projectiles. Owned by id, as a shot is: a flight leaves its owner's hitboxes
/// out only by that id.
fn throw(k: &Names, game: &Obj, player: &Obj, outcome: &Obj) {
    if !read::<bool>(game, &k.authoritative) {
        return;
    }
    let Some(mut projectiles) = alive::<Object>(game, &k.projectiles) else {
        return;
    };
    for spawn in read_array(outcome, &k.spawns).iter_shared() {
        if let Some(mut spawn) = object(&spawn) {
            spawn.set(&k.owner_entity, &player.get(&k.entity_id));
            spawn.set(&k.tick, &game.get(&k._tick));
        }
    }
    #[cfg(all(feature = "seek", feature = "brain"))]
    if crate::prophunt::world::projectiles::accept(&mut projectiles, outcome) {
        return;
    }
    projectiles.call(&k.accept, &[outcome.to_variant()]);
}
