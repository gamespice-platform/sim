//! One server tick of the survivors' weapons in Zombie Zone, in one walk: whose turn it is, the knives, the idle ones
//! set aside for one batch, and for the rest the hands, their shots and what they throw. The game's scripts are called
//! for a function a mod declares again.

mod idle;
mod thrown;
#[cfg(feature = "present")]
pub(crate) fn knives(game: &Gd<Object>, tick: i64, delta: f64) {
    let Ok(mut layer) = game.get("weapon_layer").try_to::<Gd<Object>>() else {
        return;
    };
    if says_again(&layer, &["knife_tick"]) {
        layer.call("knife_tick", &vslice![tick, delta]);
        return;
    }
    let Ok(mut knives) = layer.get("knives").try_to::<Gd<Object>>() else {
        return;
    };
    if !knives.get("is_authority").booleanize() {
        return;
    }
    knives.set("combat", &game.get("combat"));
    if says_again(&knives, &["tick"]) {
        knives.call("tick", &vslice![tick, delta]);
    } else if let Ok(native) = knives
        .get("_native")
        .try_to::<Gd<crate::knives::GSSimKnives>>()
    {
        knives.set("_tick", &tick.to_variant());
        crate::knives::GSSimKnives::tick(native, knives, delta)
    }
}

#[cfg(feature = "present")]
fn knife_input(
    layer: &mut Gd<Object>,
    player: &Gd<Object>,
    command: &Gd<Object>,
    aim: i64,
    k: &Keys,
) {
    if says_again(layer, &["knife_input", "_free"])
        || says_again(player, &["is_alive", "is_down", "is_held"])
    {
        layer.call(&k.knife_input, &vslice![player, command]);
        return;
    }
    let Some(mut knives) = alive::<Object>(layer, &k.knives) else {
        return;
    };
    if !knives.get("is_authority").booleanize()
        || !crate::zz_survivor::is_free(player)
        || !layer
            .get("drops")
            .try_to::<Gd<Object>>()
            .is_ok_and(|drops| drops.get("is_authority").booleanize())
    {
        return;
    }
    let Some(arsenal) =
        alive::<Object>(player, &k.weapons).and_then(|rig| alive::<Object>(&rig, &k.arsenal))
    else {
        return;
    };
    let id = player.get(&k.entity_id);
    let mut pressed = layer.get(&k.aim_sent).to::<VarDictionary>();
    if read::<i64>(command, &k.buttons) & aim != 0 {
        pressed.set(&id, true)
    } else if pressed.remove(&id).is_none() {
        return;
    }
    let count = |knives: &mut Gd<Object>| {
        if says_again(knives, &["count"]) {
            knives.call("count", &[]).to::<i64>()
        } else {
            knives.get("_knives").to::<VarDictionary>().len() as i64
        }
    };
    let before = count(&mut knives);
    crate::knives::command(
        &mut knives,
        id.to(),
        player.clone(),
        Some(command.clone()),
        false,
    );
    if before != count(&mut knives) {
        player
            .clone()
            .set("wanted_slot", &crate::held_slot::current_slot(&arsenal));
    }
}

use std::time::Instant;

use godot::builtin::{AnyArray, AnyDictionary, VarArray};
use godot::prelude::*;

use crate::gs_weapon::GSSimRigIdle;
use crate::names::{alive, held, names, read, read_dict, write};
use crate::npc_ai_world::GSSimNpcSounds;
use crate::weapon_lanes::GSSimWeaponLanes;
use crate::zz_ballistics::GSSimZzBallistics;
use crate::zz_hands::GSSimZzHands;
use crate::zz_own::says_again;
use crate::zz_survivor::is_alive;
use crate::zz_turn::GSSimZzTurn;

names!(Keys {
    // The game.
    authoritative,
    ballistics,
    bot_every = "bot_weapon_idle_every",
    config,
    gunfire_radius,
    hands,
    hazards,
    horde,
    native,
    now,
    players,
    progress,
    sounds,
    throw = "_throw",
    weapon_layer,
    // The survivor.
    entity_id,
    is_bot,
    player_id,
    weapons,
    // Their knives.
    aim_sent = "_aim_sent",
    knife_input,
    knives,
    // Their weapon.
    arsenal,
    behaviour,
    buttons,
    current = "_current",
    def,
    idle_posture,
    is_idle_for,
    lane_row,
    previous_command = "_previous_command",
    ready_for_use = "_ready_for_use",
    revision_box = "_revision_box",
    slot,
    slots = "_slots",
    tags,
    would_idle,
    // A shot.
    attacker,
    origin,
    penetrations,
    report_shot,
    shots,
    spawns,
    tick,
    // The stats and the noise.
    board = "_board",
    emit,
    expires_at,
    extent,
    feed,
    id,
    kind,
    made_at,
    next_id = "_next_id",
    owner,
    position,
    radius,
    stats,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// `GSNpcAiSounds.Kind.COMBAT` and its `CAPACITY`, and how long a shot is heard.
const COMBAT: i64 = 2;
const CAPACITY: i64 = 128;
const HEARD_FOR: f64 = 0.5;
/// How much of a shot's reach a silencer leaves.
const QUIET: f64 = 0.35;

/// What the walk calls, given once.
#[derive(Clone)]
struct Parts {
    turn: Gd<GSSimZzTurn>,
    lanes: Gd<GSSimWeaponLanes>,
    rigs: Gd<GSSimRigIdle>,
    /// `GSWeaponPlayerBridge.posture_for`, bound to a bot the first time it is seen.
    posture: Callable,
    /// `GSNpcAiSounds.Sound`.
    sound: Gd<Object>,
    aim: i64,
}

/// The server's weapon walk (`ZzGame._advance_weapons`).
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzArms {
    parts: Option<Parts>,
    taken: i64,
    joined: i64,
}

#[godot_api]
impl GSSimZzArms {
    /// `turn` is the game's `GSSimZzTurn`, `lanes` the arsenals' `GSSimWeaponLanes`, `posture` the bridge's
    /// `posture_for`, `sound` the class of one noise and `aim` the weapon command's aim bit.
    #[func]
    fn configure(
        &mut self,
        turn: Gd<GSSimZzTurn>,
        lanes: Gd<GSSimWeaponLanes>,
        posture: Callable,
        sound: Gd<Object>,
        aim: i64,
    ) {
        crate::calls::hit("GSSimZzArms.configure");
        let rigs = GSSimRigIdle::new_gd();
        self.parts = Some(Parts {
            turn,
            lanes,
            rigs,
            posture,
            sound,
            aim,
        });
    }

    /// Idle weapon ticks taken off the full tick so far.
    #[func]
    fn npc_damage(&self, damage: Gd<Object>, game: Gd<Object>) {
        if damage.get("victim").to::<i64>() / 1_000_000_000_000 != 2 {
            return;
        }
        let Ok(mut progress) = game.get("progress").try_to::<Gd<Object>>() else {
            return;
        };
        if says_again(&progress, &["on_damage"]) {
            progress.call("on_damage", &vslice![damage]);
        } else {
            Self::report_damage(progress, damage.to_variant())
        }
    }

    #[func]
    fn report_shot(progress: Gd<Object>, shot: Variant) {
        report_shot(&progress, &shot)
    }
    #[func]
    fn report_damage(progress: Gd<Object>, damage: Variant) {
        if !damage
            .try_to::<Gd<Object>>()
            .is_ok_and(|damage| damage.get("health_lost").to::<f64>() > 0.0)
        {
            return;
        }
        #[cfg(feature = "rank")]
        if let Some(native) = feed(&progress) {
            crate::stat_feed::GSSimStatFeed::penetration_of(native.clone(), damage.clone());
            crate::stat_feed::GSSimStatFeed::zone_of(native, damage);
        }
    }

    #[func]
    fn taken(&self) -> i64 {
        crate::calls::hit("GSSimZzArms.taken");
        self.taken
    }

    /// How many of [method taken] were stepped here, not by their rig's own script.
    #[func]
    fn joined(&self) -> i64 {
        crate::calls::hit("GSSimZzArms.joined");
        self.joined
    }

    /// One tick of every survivor's weapon in `game`. `ui_held` are the ids whose hands a map's panel has, `gate` is
    /// `GSWeaponBehaviour.idle_gate` not being 0. Returns the microseconds the shots took to resolve.
    #[func(gd_self)]
    pub(crate) fn step(
        mut this: Gd<Self>,
        game: Gd<Node>,
        ui_held: VarArray,
        tick: i64,
        gate: bool,
    ) -> i64 {
        crate::calls::hit("GSSimZzArms.step");
        let Some(parts) = this.bind().parts.clone() else {
            return 0;
        };
        let (mut idle_players, mut idle_commands) = (VarArray::new(), VarArray::new());
        let spent = KEYS.with(|k| {
            let mut walk = Walk::of(&game, tick, k);
            let players = read_dict(&game, &k.players);
            let every = walk.config.as_ref().map_or(1, |c| read(c, &k.bot_every));
            let turns = parts.turn.bind().turns(players, ui_held, tick, every);
            let mut turns = turns.iter_shared();
            while let (Some(player), Some(command)) = (turns.next(), turns.next()) {
                let (Ok(player), Ok(command)) = (
                    player.try_to::<Gd<Object>>(),
                    command.try_to::<Gd<Object>>(),
                ) else {
                    continue;
                };
                // A shot fired earlier in this walk may have killed them.
                if !is_alive(&player) {
                    continue;
                }
                let Some(mut rig) = alive::<Object>(&player, &k.weapons) else {
                    continue;
                };
                stand_in(&player, &rig, &parts.posture, k);
                walk.knife(&player, &command, parts.aim, k);
                if idle::would_idle(&mut rig, &command, &parts.lanes, gate) {
                    idle_players.push(&player.to_variant());
                    idle_commands.push(&command.to_variant());
                    continue;
                }
                walk.use_weapon(&player, &rig, command, &parts.sound, k);
            }
            walk.spent
        });
        Self::finish(&mut this, &parts, idle_players, idle_commands, tick, gate);
        spent
    }

    /// Steps `player`'s weapon when `command` leaves it idle; whether it did.
    #[func(gd_self)]
    fn idle(
        mut this: Gd<Self>,
        player: Gd<Object>,
        command: Gd<Object>,
        tick: i64,
        gate: bool,
    ) -> bool {
        crate::calls::hit("GSSimZzArms.idle");
        let Some(parts) = this.bind().parts.clone() else {
            return false;
        };
        let Some(mut rig) = KEYS.with(|k| alive::<Object>(&player, &k.weapons)) else {
            return false;
        };
        if !idle::would_idle(&mut rig, &command, &parts.lanes, gate) {
            return false;
        }
        let (players, commands) = (varray![&player], varray![&command]);
        Self::finish(&mut this, &parts, players, commands, tick, gate);
        true
    }
}

impl GSSimZzArms {
    /// Steps the weapons set aside, with nothing of this object held.
    fn finish(
        this: &mut Gd<Self>,
        parts: &Parts,
        players: VarArray,
        commands: VarArray,
        tick: i64,
        gate: bool,
    ) {
        if players.is_empty() {
            return;
        }
        let taken = players.len() as i64;
        let joined = parts.rigs.bind().run_players(players, commands, tick, gate);
        let mut own = this.bind_mut();
        own.taken += taken;
        own.joined += joined;
    }
}

/// Lets a bot's arsenal ask for its posture, so its idle ticks need no context.
fn stand_in(player: &Gd<Object>, rig: &Gd<Object>, posture: &Callable, k: &Keys) {
    if !read::<bool>(player, &k.is_bot) {
        return;
    }
    if let Some(mut arsenal) = alive::<Object>(rig, &k.arsenal)
        && !idle::read_posture(&arsenal, k).is_valid()
    {
        write(
            &mut arsenal,
            &k.idle_posture,
            posture.bind(&[player.to_variant()]),
        );
    }
}

#[cfg(feature = "rank")]
fn feed(progress: &Gd<Object>) -> Option<Gd<crate::stat_feed::GSSimStatFeed>> {
    progress
        .get("feed")
        .try_to::<Gd<Object>>()
        .ok()?
        .get("native")
        .try_to()
        .ok()
}

fn report_shot(progress: &Gd<Object>, shot: &Variant) {
    if progress.get("stats").is_nil() || shot.is_nil() {
        return;
    }
    #[cfg(feature = "rank")]
    if let Some(native) = feed(progress) {
        crate::stat_feed::GSSimStatFeed::walls_of(native, shot.clone());
    }
}

/// The game's side of one walk, read once.
struct Walk {
    game: Gd<Node>,
    tick: i64,
    config: Option<Gd<Object>>,
    hands: Option<Gd<GSSimZzHands>>,
    bullets: Option<Gd<GSSimZzBallistics>>,
    progress: Option<Gd<Object>>,
    layer: Option<Gd<Object>>,
    horde: Option<Gd<Object>>,
    throws: bool,
    /// The horde's clock, asked at the first shot.
    now: Option<f64>,
    spent: i64,
}

impl Walk {
    fn of(game: &Gd<Node>, tick: i64, k: &Keys) -> Self {
        Self {
            tick,
            config: held(game, &k.config),
            hands: held(game, &k.hands),
            bullets: alive::<Object>(game, &k.ballistics).and_then(|b| alive(&b, &k.native)),
            progress: alive(game, &k.progress),
            layer: alive(game, &k.weapon_layer),
            horde: alive(game, &k.horde),
            throws: read(game, &k.authoritative) && alive::<Object>(game, &k.hazards).is_some(),
            now: None,
            spent: 0,
            game: game.clone(),
        }
    }

    /// `ZzWeaponLayer.knife_input`, called for a pressed aim key and for the one letting it go.
    fn knife(&mut self, player: &Gd<Object>, command: &Gd<Object>, aim: i64, k: &Keys) {
        let Some(layer) = &mut self.layer else {
            return;
        };
        let wanted = says_again(layer, &["knife_input"])
            || (alive::<Object>(layer, &k.knives).is_some()
                && (read::<i64>(command, &k.buttons) & aim != 0
                    || layer
                        .get(&k.aim_sent)
                        .try_to::<AnyDictionary>()
                        .is_ok_and(|sent| sent.contains_key(&player.get(&k.entity_id)))));
        if wanted {
            #[cfg(feature = "present")]
            knife_input(layer, player, command, aim, k);
            #[cfg(not(feature = "present"))]
            layer.call(&k.knife_input, &vslice![player, command]);
        }
    }

    /// The full tick of one weapon, its shots in order and then what it throws.
    fn use_weapon(
        &mut self,
        player: &Gd<Object>,
        rig: &Gd<Object>,
        command: Gd<Object>,
        sound: &Gd<Object>,
        k: &Keys,
    ) {
        let Some(hands) = &self.hands else {
            return;
        };
        let outcome = hands.bind().simulate(
            self.game.clone().upcast(),
            player.clone(),
            command,
            self.tick,
        );
        let Ok(outcome) = outcome.try_to::<Gd<Object>>() else {
            return;
        };
        if let Ok(shots) = outcome.get(&k.shots).try_to::<AnyArray>() {
            for shot in shots.iter_shared() {
                if let Ok(shot) = shot.try_to::<Gd<Object>>() {
                    self.fire(player, rig, shot, sound, k);
                }
            }
        }
        if !self.throws {
            return;
        }
        if let Ok(spawns) = outcome.get(&k.spawns).try_to::<AnyArray>() {
            for spawn in spawns.iter_shared() {
                if says_again(&self.game, &["_throw"]) {
                    self.game.call(&k.throw, &[player.to_variant(), spawn]);
                } else if let Ok(spawn) = spawn.try_to::<Gd<Object>>() {
                    thrown::throw(&mut self.game.clone().upcast(), player, &spawn);
                }
            }
        }
    }

    fn fire(
        &mut self,
        player: &Gd<Object>,
        rig: &Gd<Object>,
        mut shot: Gd<Object>,
        sound: &Gd<Object>,
        k: &Keys,
    ) {
        shot.set(&k.attacker, &player.get(&k.entity_id));
        write(&mut shot, &k.tick, self.tick);
        let def = alive::<Object>(rig, &k.arsenal)
            .and_then(|arsenal| idle::slot_of(&arsenal, k))
            .and_then(|slot| alive::<Object>(&slot, &k.def));
        let started = Instant::now();
        let resolved = match &self.bullets {
            Some(bullets) => {
                bullets
                    .bind()
                    .resolve_shot(self.game.clone(), shot.to_variant(), def.clone())
            }
            None => Variant::nil(),
        };
        self.spent += started.elapsed().as_micros() as i64;
        self.count(&resolved, k);
        self.sound_off(player, &shot, def.as_ref(), sound, k);
    }

    /// `ZzProgress.report_shot`, which only files the walls a shot went through.
    fn count(&mut self, shot: &Variant, k: &Keys) {
        let Some(progress) = &mut self.progress else {
            return;
        };
        if says_again(progress, &["report_shot"]) {
            progress.call(&k.report_shot, std::slice::from_ref(shot));
            return;
        }
        let files = (shot
            .try_to::<Gd<Object>>()
            .ok()
            .and_then(|shot| shot.get(&k.penetrations).try_to::<AnyArray>().ok())
            .is_some_and(|walls| !walls.is_empty())
            && alive::<Object>(progress, &k.feed).is_some()
            && alive::<Object>(progress, &k.stats).is_some());
        if files {
            report_shot(progress, shot)
        }
    }

    /// Lets the horde hear a shot (`GSNpcAiSounds.emit`).
    fn sound_off(
        &mut self,
        player: &Gd<Object>,
        shot: &Gd<Object>,
        def: Option<&Gd<Object>>,
        sound: &Gd<Object>,
        k: &Keys,
    ) {
        let Some(horde) = &mut self.horde else {
            return;
        };
        let Some(mut sounds) = alive::<Object>(horde, &k.sounds) else {
            return;
        };
        let now = *self.now.get_or_insert_with(|| {
            if says_again(horde, &["now"]) {
                return horde.call(&k.now, &[]).try_to().unwrap_or_default();
            }
            if let Ok(mut spawner) = horde.get("spawner").try_to::<Gd<Object>>() {
                if says_again(&spawner, &["now"]) {
                    return spawner.call("now", &[]).to();
                }
                return spawner.get("_now").try_to().unwrap_or_default();
            }
            horde.get("_time").try_to().unwrap_or_default()
        });
        let quiet = def
            .and_then(|def| def.get(&k.tags).try_to::<AnyArray>().ok())
            .is_some_and(|tags| tags.contains(&StringName::from("silenced").to_variant()));
        let reach: f64 = self
            .config
            .as_ref()
            .map_or(0.0, |c| read(c, &k.gunfire_radius));
        let radius = reach * if quiet { QUIET } else { 1.0 };
        let (at, owner) = (shot.get(&k.origin), player.get(&k.player_id));
        if says_again(&sounds, &["emit"]) {
            let told = [
                COMBAT.to_variant(),
                at,
                radius.to_variant(),
                now.to_variant(),
                HEARD_FOR.to_variant(),
                owner,
            ];
            sounds.call(&k.emit, &told);
            return;
        }
        let id: i64 = read(&sounds, &k.next_id);
        write(&mut sounds, &k.next_id, id + 1);
        let Ok(mut noise) = sound.clone().call("new", &[]).try_to::<Gd<Object>>() else {
            return;
        };
        let (radius, ends) = (radius.max(0.0), now + HEARD_FOR);
        write(&mut noise, &k.id, id);
        write(&mut noise, &k.kind, COMBAT);
        noise.set(&k.position, &at);
        write(&mut noise, &k.radius, radius);
        write(&mut noise, &k.extent, radius);
        noise.set(&k.owner, &owner);
        write(&mut noise, &k.made_at, now);
        write(&mut noise, &k.expires_at, ends);
        if let Some(mut board) = held::<GSSimNpcSounds>(&sounds, &k.board) {
            let at = at.try_to().unwrap_or_default();
            board
                .bind_mut()
                .add(noise.to_variant(), id, now, ends, at, radius, CAPACITY);
        }
    }
}

fn drop_armed(game: &mut Gd<Object>, player: &Gd<Object>, arsenal: &mut Gd<Object>) {
    use crate::gs_weapon::carry;
    use crate::{game_frame::obj, zz_tick::int};
    let started = if says_again(arsenal, &["charging_since"]) {
        arsenal.call("charging_since", &[]).to::<i64>()
    } else {
        int(arsenal, "_charge_started")
    };
    if started < 0 {
        return;
    }
    let Ok(def) = crate::held_slot::current_def(arsenal).try_to::<Gd<Object>>() else {
        return;
    };
    if int(&def, "fire_mode") != 3
        || !def
            .get("tags")
            .to::<Array<StringName>>()
            .contains(&StringName::from("thrown"))
        || def
            .get("params")
            .to::<VarDictionary>()
            .get("fuse_ticks")
            .is_none_or(|v| v.to::<i64>() <= 0)
    {
        return;
    }
    let left =
        carry::ticks_for(arsenal, &def, int(&def, "charge_ticks")) - (int(game, "_tick") - started);
    let Some(mut class) = crate::zz_tick::global("GSWeaponSpawn") else {
        return;
    };
    let Ok(mut spawn) = class.call("new", &[]).try_to::<Gd<Object>>() else {
        return;
    };
    spawn.set("id", &def.get("id"));
    spawn.set(
        "origin",
        &(crate::zz_survivor::feet(player) + Vector3::UP).to_variant(),
    );
    spawn.set("velocity", &Vector3::DOWN.to_variant());
    spawn.set("fuse_ticks", &left.max(1).to_variant());
    if let Some(tuning) = obj(&def, "tuning") {
        for key in ["splash_radius", "splash_damage", "gravity_scale"] {
            spawn.set(key, &tuning.get(key));
        }
    }
    if says_again(game, &["_throw"]) {
        game.call("_throw", vslice![player, spawn]);
    } else {
        thrown::throw(game, player, &spawn);
    }
    let slot = crate::held_slot::current_slot(arsenal).to::<i64>();
    if says_again(arsenal, &["take"]) {
        arsenal.call("take", vslice![slot]);
    } else {
        carry::remove(arsenal, slot);
    }
    player.clone().set("cooking", &false.to_variant());
    game.emit_signal("grenade_armed", vslice![player.get("player_id"), false]);
}

pub(crate) fn drop_dead(game: &mut Gd<Object>, player: &Gd<Object>) {
    use crate::game_frame::obj;
    let Some(mut layer) = obj(game, "weapon_layer") else {
        return;
    };
    if says_again(&layer, &["drop_dead"]) {
        layer.call("drop_dead", vslice![player]);
        return;
    }
    let Some(mut arsenal) = obj(player, "weapons").and_then(|w| obj(&w, "arsenal")) else {
        return;
    };
    drop_armed(game, player, &mut arsenal);
    let Some(mut drops) = obj(&layer, "drops") else {
        return;
    };
    if !drops.get("is_authority").booleanize() {
        return;
    }
    let at = crate::zz_survivor::feet(player) + Vector3::UP;
    let velocity = obj(player, "controller")
        .and_then(|c| obj(&c, "state"))
        .map_or(Vector3::ZERO, |s| s.get("velocity").to());
    let aim = crate::zz_survivor::aim(player).unwrap_or_default();
    crate::weapon_ticks::spawn::dead(
        &mut drops,
        arsenal,
        at,
        velocity * 0.5 + aim * 0.5 + Vector3::UP * 2.,
        player.get("entity_id").to(),
        &player.get("class_def"),
    );
}

#[godot_api(secondary)]
impl GSSimZzArms {
    #[func]
    fn drop_armed(mut game: Gd<Object>, player: Gd<Object>) {
        use crate::game_frame::obj;
        if let Some(mut arsenal) = obj(&player, "weapons").and_then(|w| obj(&w, "arsenal")) {
            drop_armed(&mut game, &player, &mut arsenal);
        }
    }
    #[func]
    fn death_drop(mut game: Gd<Object>, player: Gd<Object>) {
        drop_dead(&mut game, &player);
    }
}
