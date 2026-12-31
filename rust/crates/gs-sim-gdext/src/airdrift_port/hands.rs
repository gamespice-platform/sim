//! `GSSimAirdriftHands`: the deathmatch's tick over its armed players, one call a tick: the weapon in hand and the eye of
//! everybody, the whole tick of each weapon nobody is using, and the posture, the use and the shots of each one in use.

use std::cell::Cell;

use godot::builtin::AnyDictionary;
use godot::prelude::*;
use gs_sim_arsenal::Command;
use gs_sim_weapon::{Posture, lanes};

use crate::any_dict;
use crate::names::{held, names, read, write};
use crate::player_present::{self as present, Moving};
use crate::stock::Stock;
use crate::weapon_rest::Resting;

use super::turn::Turns;

names!(Keys {
    // The deathmatch and its game.
    authoritative,
    enabled,
    game,
    hunters,
    kits = "_kit",
    manager,
    note_held = "_note_held",
    now = "_now",
    origins = "_origins",
    players,
    sounds,
    spawner,
    tick_kit = "_tick_kit",
    weapon_used,
    // A kit.
    alive,
    arsenal,
    entity,
    health,
    regen_per_second,
    // An arsenal.
    current = "_current",
    def,
    id,
    lane_refresh,
    lane_row,
    revision_box = "_revision_box",
    simulate_tick,
    slots = "_slots",
    // A player.
    controller,
    crouch_height,
    fire = "airdrift_fire",
    held_weapon,
    motor,
    previous = "airdrift_fire_previous",
    radius,
    stand_height,
    tunables,
    // A command, the context of its use and what came of it.
    airborne,
    authority,
    buttons,
    crouched,
    direction,
    new,
    origin,
    pitch,
    replayed,
    shots,
    slot,
    speed,
    tick,
    used,
    yaw,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// `GSNpcAiSounds.Kind.COMBAT`, how far gunfire carries to a hunter, metres, and how long it is heard.
const COMBAT_NOISE: i64 = 2;
const GUNFIRE_RADIUS: f64 = 28.0;
const GUNFIRE_SEC: f64 = 0.5;

static COMBAT: Stock = Stock::new("airdrift_combat.gd", &["_tick_kit", "_note_held"]);
const TICK_KIT: u32 = 1;
const NOTE_HELD: u32 = 2;
static HEALTH: Stock = Stock::new("gs_health.gd", &["tick"]);

/// Above this a player counts as crouched (`GSFpsState.is_crouched`).
const CROUCHED: f64 = 0.001;

type Obj = Gd<Object>;

/// What one tick reads of the deathmatch, the same for every kit.
struct Tick {
    combat: Obj,
    game: Obj,
    manager: Obj,
    kits: AnyDictionary,
    players: AnyDictionary,
    contexts: Obj,
    now: i64,
    delta: f64,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimAirdriftHands {
    #[init(val = Resting::new())]
    resting: Resting,
    turns: Turns,
    /// How many kits had their hands emptied since deathmatch went off, or -1 while it is on.
    #[init(val = Cell::new(-1))]
    emptied: Cell<i64>,
    _base: Base<RefCounted>,
}

// Every method takes `&self`: an override called from `run` may call `one` or `note_held` on this same object.
#[godot_api]
impl GSSimAirdriftHands {
    /// The armed players' tick of `combat` (`airdrift_combat.gd`). `contexts` is the `GSWeaponContext` script, `shots` an
    /// empty `Array[GSShot]`, filled with what was fired and, on the authority, resolved once everybody has ticked. A
    /// class that overrides `_tick_kit` or `_note_held` runs its own. Returns how many idle weapons ticked here.
    #[func]
    pub(crate) fn run(
        &self,
        combat: Obj,
        contexts: Obj,
        shots: Variant,
        tick: i64,
        delta: f64,
    ) -> i64 {
        crate::calls::hit("GSSimAirdriftHands.run");
        KEYS.with(|k| {
            let own = COMBAT.own(&combat);
            let on: bool = read(&combat, &k.enabled);
            if own & NOTE_HELD != 0 {
                combat.clone().call(&k.note_held, &[]);
            } else {
                self.told(k, &combat, on);
            }
            if !on {
                return 0;
            }
            let Some(t) = open(k, combat, contexts, tick, delta) else {
                return 0;
            };
            let mut rested = 0;
            for id in t.kits.keys_array().iter_shared() {
                if own & TICK_KIT != 0 {
                    t.combat
                        .clone()
                        .call(&k.tick_kit, &[id, delta.to_variant(), shots.clone()]);
                } else {
                    rested += i64::from(self.kit(k, &t, &id, &shots) == Some(true));
                }
            }
            if read(&t.game, &k.authoritative) {
                crate::gs_combat::resolve::resolve_all(&t.manager, &listed(&shots));
            }
            if own & TICK_KIT == 0 {
                self.turns.reclaim(&listed(&shots));
            }
            rested
        })
    }

    /// One kit's tick, for an override of `_tick_kit` that asks its parent.
    #[func]
    fn one(&self, combat: Obj, contexts: Obj, id: Variant, shots: Variant, tick: i64, delta: f64) {
        crate::calls::hit("GSSimAirdriftHands.one");
        KEYS.with(|k| {
            if let Some(t) = open(k, combat, contexts, tick, delta) {
                self.kit(k, &t, &id, &shots);
            }
        });
    }

    /// Tells every armed player the weapon in hand, or none with the deathmatch off: the arsenal stays armed then, but
    /// nobody can use it.
    #[func]
    fn note_held(&self, combat: Obj) {
        crate::calls::hit("GSSimAirdriftHands.note_held");
        KEYS.with(|k| {
            let on = read(&combat, &k.enabled);
            self.told(k, &combat, on);
        });
    }
}

fn open(k: &Keys, combat: Obj, contexts: Obj, now: i64, delta: f64) -> Option<Tick> {
    let game: Obj = held(&combat, &k.game)?;
    Some(Tick {
        manager: held(&combat, &k.manager)?,
        kits: combat.get(&k.kits).try_to().ok()?,
        players: game.get(&k.players).try_to().ok()?,
        combat,
        game,
        contexts,
        now,
        delta,
    })
}

fn listed(shots: &Variant) -> VarArray {
    shots.try_to().map(any_dict::array).unwrap_or_default()
}

fn object(value: Option<Variant>) -> Option<Obj> {
    value?.try_to::<Option<Obj>>().ok().flatten()
}

/// The slot in `arsenal`'s hand.
fn in_hand(k: &Keys, arsenal: &Obj) -> Option<Obj> {
    let slots: AnyDictionary = arsenal.get(&k.slots).try_to().ok()?;
    object(slots.get(read::<i64>(arsenal, &k.current)))
}

/// The id of the weapon in `slot`, empty for no weapon.
fn weapon(k: &Keys, slot: Option<&Obj>) -> StringName {
    slot.and_then(|s| held::<Object>(s, &k.def))
        .map(|def| read(&def, &k.id))
        .unwrap_or_default()
}

/// `GSWeaponCommand.aim_direction`, as `GSWeaponContext.make` keeps it.
#[allow(clippy::cast_possible_truncation)] // the engine's own vectors
pub(super) fn aim(yaw: f64, pitch: f64) -> Vector3 {
    let (yaw, pitch) = (yaw.to_radians(), pitch.to_radians());
    let flat = pitch.cos();
    Vector3::new(
        (-yaw.sin() * flat) as f32,
        pitch.sin() as f32,
        (-yaw.cos() * flat) as f32,
    )
    .try_normalized()
    .unwrap_or(Vector3::ZERO)
}

/// The eye of a player who moves as `m` (`AirdriftPlayer.eye_position`).
#[allow(clippy::cast_possible_truncation)] // the engine's own vectors
fn eye(k: &Keys, controller: &Obj, m: &Moving) -> Option<Vector3> {
    let tunables: Obj = held(&held::<Object>(controller, &k.motor)?, &k.tunables)?;
    let stand: f64 = read(&tunables, &k.stand_height);
    let crouch: f64 = read(&tunables, &k.crouch_height);
    let height = stand + (crouch - stand) * m.crouch.clamp(0.0, 1.0);
    let radius: f64 = read(&tunables, &k.radius);
    Some(m.position + Vector3::UP * (height - radius * 0.5) as f32)
}

/// Where a player looks from, for the keys over a dropped weapon.
pub(super) struct Look {
    pub(super) feet: Vector3,
    pub(super) velocity: Vector3,
    pub(super) eye: Vector3,
    pub(super) aim: Vector3,
}

pub(super) fn look(controller: &Obj) -> Option<Look> {
    let state = present::state(controller)?;
    let m = present::moving(&state);
    Some(Look {
        feet: m.position,
        velocity: m.velocity,
        eye: KEYS.with(|k| eye(k, controller, &m))?,
        aim: aim(m.yaw, m.pitch),
    })
}

/// Everything a hunter could hear: `player` fired at `at`. The board keeps who, so a hunter that was patrolling comes to look.
fn heard(k: &Keys, game: &Obj, player: &Variant, at: Vector3) -> Option<()> {
    let hunters = held::<Object>(game, &k.hunters)?;
    let spawner = held::<Object>(&hunters, &k.spawner)?;
    let now: f64 = read(&spawner, &k.now);
    let owner = StringName::from(&player.stringify());
    let mut sounds = held::<Object>(&hunters, &k.sounds)?;
    #[cfg(feature = "npc_ai_world")]
    crate::npc_ai_world::sound(
        &mut sounds,
        COMBAT_NOISE,
        at,
        GUNFIRE_RADIUS,
        now,
        GUNFIRE_SEC,
        owner,
        -1.0,
    );
    #[cfg(not(feature = "npc_ai_world"))]
    sounds.call(
        "emit",
        vslice![COMBAT_NOISE, at, GUNFIRE_RADIUS, now, GUNFIRE_SEC, owner],
    );
    Some(())
}

impl GSSimAirdriftHands {
    fn told(&self, k: &Keys, combat: &Obj, on: bool) {
        let Ok(kits) = combat.get(&k.kits).try_to::<AnyDictionary>() else {
            return;
        };
        #[allow(clippy::cast_possible_wrap)]
        let armed = kits.len() as i64;
        if !on && self.emptied.get() == armed {
            return;
        }
        self.emptied.set(if on { -1 } else { armed });
        let players = held::<Object>(combat, &k.game)
            .and_then(|g| g.get(&k.players).try_to::<AnyDictionary>().ok());
        let Some(players) = players else {
            return;
        };
        for (id, kit) in kits.iter_shared() {
            let Some(mut player) = object(players.get(&id)) else {
                continue;
            };
            let now = if on {
                let arsenal = object(any_dict::element(&kit).get(&k.arsenal));
                weapon(k, arsenal.and_then(|a| in_hand(k, &a)).as_ref())
            } else {
                StringName::default()
            };
            if read::<StringName>(&player, &k.held_weapon) != now {
                write(&mut player, &k.held_weapon, now);
            }
        }
    }

    /// One kit's tick: whether its weapon idled here, or None for a player with nothing to tick.
    fn kit(&self, k: &Keys, t: &Tick, id: &Variant, shots: &Variant) -> Option<bool> {
        let mut player = object(t.players.get(id))?;
        let kit = any_dict::element(&t.kits.get(id)?);
        let mut health = object(kit.get(&k.health))?;
        if !read::<bool>(&health, &k.alive) {
            return None;
        }
        // A stock health with nothing to regenerate does nothing in its tick.
        if read::<f64>(&health, &k.regen_per_second) != 0.0 || HEALTH.own(&health) != 0 {
            health.call(&k.tick, &[t.now.to_variant(), t.delta.to_variant()]);
        }
        let mut arsenal = object(kit.get(&k.arsenal))?;
        let controller: Obj = held(&player, &k.controller)?;
        let m = present::moving(&present::state(&controller)?);
        let eye = eye(k, &controller, &m)?;
        let entity: i64 = kit.get(&k.entity)?.try_to().ok()?;
        if let Ok(mut origins) = t
            .manager
            .get(&k.origins)
            .try_to::<Dictionary<i64, Vector3>>()
        {
            origins.set(entity, eye);
        }
        if !player.has_meta(&k.fire) {
            return None;
        }
        // Consumed, so a dropped packet does not replay the last trigger; the previous one stays.
        let command = object(Some(player.get_meta(&k.fire)));
        player.remove_meta(&k.fire);
        let mut command = command?;
        write(&mut command, &k.yaw, m.yaw);
        write(&mut command, &k.pitch, m.pitch);
        let previous = if player.has_meta(&k.previous) {
            object(Some(player.get_meta(&k.previous)))
        } else {
            None
        };
        let slot = in_hand(k, &arsenal);
        if let (Some(mut before), Some(slot)) = (previous.clone(), slot)
            && idles(k, &arsenal, &command, &before, t.now) == Some(true)
        {
            crate::command_copy::fill(&mut before, &command);
            return Some(self.resting.tick(&mut arsenal, slot, &posture(&m, t.now)));
        }
        self.used(
            k,
            t,
            id,
            &mut arsenal,
            &command,
            previous.as_ref(),
            (&m, eye, entity),
            shots,
        );
        if let Some(mut before) = previous {
            crate::command_copy::fill(&mut before, &command);
        } else {
            player.set_meta(&k.previous, &crate::command_copy::of(&command));
        }
        // A weapon changed since rests only once its row is up to date.
        if row(k, &arsenal)
            .is_some_and(|(row, revision)| row.get(lanes::SLOT_REV) != Some(revision))
        {
            arsenal.call(&k.lane_refresh, &[]);
        }
        Some(false)
    }

    /// The tick of a weapon somebody is using, its shots added to `shots`.
    #[allow(clippy::too_many_arguments)]
    fn used(
        &self,
        k: &Keys,
        t: &Tick,
        id: &Variant,
        arsenal: &mut Obj,
        command: &Obj,
        previous: Option<&Obj>,
        (m, eye, entity): (&Moving, Vector3, i64),
        shots: &Variant,
    ) -> Option<()> {
        let facing = aim(m.yaw, m.pitch);
        let asked = Command {
            buttons: read(command, &k.buttons),
            previous: previous.map_or(0, |p| read(p, &k.buttons)),
            slot: read(command, &k.slot),
        };
        let stance = Posture {
            speed: m.speed(),
            airborne: !m.grounded,
            crouched: m.crouch > CROUCHED,
            tick: t.now,
            ..Posture::SETTLED
        };
        let (used, any) = match self
            .turns
            .run(arsenal, asked, (entity, eye, facing), stance)
        {
            Some(fired) => {
                let shot = fired.as_ref().and_then(|f| f.shot.as_ref());
                if let Some(shot) = shot {
                    shots.call("append", &[shot.to_variant()]);
                }
                (fired.is_some(), shot.is_some())
            }
            None => own_turn(k, t, arsenal, command, previous, (m, eye, entity), shots)?,
        };
        if used {
            let what = weapon(k, in_hand(k, arsenal).as_ref());
            let args = [id.clone(), what.to_variant(), eye.to_variant()];
            t.combat.clone().emit_signal(&k.weapon_used, &args);
        }
        // Heard by the hunters: a gunfight on a course brings them.
        if any {
            heard(k, &t.game, id, eye);
        }
        Some(())
    }
}

/// The tick of an arsenal whose class or rules are its own, by its `simulate_tick`: whether it was used and whether it
/// fired.
fn own_turn(
    k: &Keys,
    t: &Tick,
    arsenal: &mut Obj,
    command: &Obj,
    previous: Option<&Obj>,
    (m, eye, entity): (&Moving, Vector3, i64),
    shots: &Variant,
) -> Option<(bool, bool)> {
    let mut ctx = object(Some(t.contexts.clone().call(&k.new, &[])))?;
    write(&mut ctx, &k.entity, entity);
    write(&mut ctx, &k.tick, t.now);
    write(&mut ctx, &k.origin, eye);
    write(&mut ctx, &k.direction, aim(m.yaw, m.pitch));
    write(&mut ctx, &k.speed, m.speed());
    write(&mut ctx, &k.airborne, !m.grounded);
    write(&mut ctx, &k.crouched, m.crouch > CROUCHED);
    write(
        &mut ctx,
        &k.authority,
        read::<bool>(&t.game, &k.authoritative),
    );
    let before = previous.map_or_else(Variant::nil, ToGodot::to_variant);
    let args = [command.to_variant(), ctx.to_variant(), before];
    let outcome = object(Some(arsenal.call(&k.simulate_tick, &args)))?;
    let fired = outcome.get(&k.shots);
    let any = !listed(&fired).is_empty();
    if any {
        shots.call("append_array", &[fired]);
    }
    let used = read::<bool>(&outcome, &k.used) && !read::<bool>(&ctx, &k.replayed);
    Some((used, any))
}

/// An arsenal's lane row and the revision its slots are at.
fn row(k: &Keys, arsenal: &Obj) -> Option<(PackedInt64Array, i64)> {
    let row = arsenal.get(&k.lane_row).try_to().ok()?;
    let revision = listed(&arsenal.get(&k.revision_box))
        .get(0)?
        .try_to()
        .ok()?;
    Some((row, revision))
}

/// Whether nobody is using the weapon in `arsenal`'s hand this tick.
fn idles(k: &Keys, arsenal: &Obj, command: &Obj, previous: &Obj, tick: i64) -> Option<bool> {
    let buttons: i64 = read(command, &k.buttons);
    if buttons != 0 {
        return Some(false);
    }
    let (row, revision) = row(k, arsenal)?;
    let ask = lanes::Ask {
        revision,
        buttons,
        slot: read(command, &k.slot),
        prev_buttons: read(previous, &k.buttons),
        tick,
        ..Default::default()
    };
    Some(lanes::lane(&lanes::Rules::default(), row.as_slice(), &ask) == lanes::IDLE)
}

/// How a resting weapon is held, as [`Resting::tick`] takes it.
#[allow(clippy::cast_precision_loss)]
fn posture(m: &Moving, tick: i64) -> [f64; 9] {
    let flag = |on: bool| if on { 1.0 } else { 0.0 };
    let crouched = flag(m.crouch > CROUCHED);
    [
        m.speed(),
        flag(!m.grounded),
        crouched,
        0.0,
        0.0,
        0.0,
        0.0,
        tick as f64,
        -1.0,
    ]
}
