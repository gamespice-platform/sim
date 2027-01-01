//! `GSSimRosterBots`: the loops around `GSSimBotTable.act` and `coast`, over the bots' own objects, and the command table a
//! tick is played from. A surf pilot a game extends is asked through its `steer` hook, and an arsenal it extends through
//! its methods.

use crate::bot_guns::GunRules;
use crate::bot_recoil::BotRecoil;
use crate::fatal_contact::surf_legs::Legs;
use crate::roster_tick::{field, put};
use godot::builtin::{AnyArray, AnyDictionary, VarArray, VarDictionary};
use godot::prelude::*;

/// Flags of a `GSSimBotTable.act` row (`gs-sim-bots/src/table.rs`).
const LIMITS: i64 = 2;
const MASKED: i64 = 8;
const RELEASED: i64 = 16;
/// The row has recoil numbers in [method GSSimRosterBots.recoil].
const RECOILS: i64 = 32;
const TIERED: i64 = 64;
const ENGAGED: i64 = 128;
const IDLE: i64 = 256;
/// The bot rides: its legs are the pilot's, not to be masked.
const ROOTED: i64 = 512;
/// The bit of an intent that wants to shoot, and where a row of ints has its intent.
const FIRE: i64 = 1;
/// The bit of an intent whose bot is stranded.
const STRANDED: i64 = 1 << 7;
const BITS: usize = 2;
/// `GSWeaponDef.Fire`'s modes that fire on a fresh press only.
const SEMI: i64 = 0;
const BURST: i64 = 2;
const CHARGE: i64 = 3;
/// The row sizes of `act`'s input and answer, and of `coast`'s answer.
const INTS: usize = 6;
const FLOATS: usize = 7;
const MADE: usize = 12;
/// Values per bot whose throw is or was under way, after the commands.
const THROW: usize = 7;
const COAST: usize = 4;
const FRESH: usize = 6;

macro_rules! names {
    ($($n:ident),* $(,)?) => {
        /// The script names read and written here, made once.
        struct Names { $($n: StringName),* }
        impl Names {
            fn new() -> Self {
                Self { $($n: StringName::from(stringify!($n).trim_start_matches("r#"))),* }
            }
        }
    };
}

names! {
    // A bot's mind.
    t_world, t_me, t_intent, brain, ride, throw_stage, throw_back, throw_view, throw_at, throw_cook_from, seed, out, every, coasting, teleported, door,
    controller, ride_ended,
    // Its world.
    woken, brains, steer,
    // Its brain and intent.
    aim, _n, _mind, settings, profile, turn_rate, yaw, pitch, r#move, fire, crouch, jump, walk, air_jump, throw, r#use, stranded,
    target_id, state,
    // Its contact, player and commands.
    position, view_yaw, view_pitch, arsenal, health, alive, player_id, bot_loadout, body_every, buttons, slot,
    // Its net.
    player,
    last_move, last_fire, last_view_lag, last_view_back, last_view_tick, last_view_base, command_row,
    // Its trigger.
    trigger_down, def, charge_requires_min, charge_ticks, tick_rate, authored_tick_rate, _held_ticks,
    fire_mode,
}

/// The state name of a dead bot's intent and the array method a typed array is written with.
struct Words {
    dead: StringName,
    set: StringName,
    append: StringName,
    roam: StringName,
}

impl Words {
    fn new() -> Self {
        Self {
            dead: StringName::from("dead"),
            set: StringName::from("set"),
            append: StringName::from("append"),
            roam: StringName::from("roam"),
        }
    }
}

/// What one [method GSSimRosterBots.push] asks for every bot.
struct Pass {
    tick: i64,
    tick_rate: f64,
    coasting: bool,
    recoil: bool,
    gun_beat: i64,
}

/// The bots' world a mind thought in.
struct World {
    id: InstanceId,
    held: Gd<Object>,
    brains: AnyDictionary,
    woken: AnyDictionary,
    /// Whether it is the first bot's, the one [method GSSimRosterBots.set_surf] was told of.
    home: bool,
}

/// A map's surf pilot.
struct Surf {
    pilot: Gd<Object>,
    /// Whether it has teleports a roamer can walk into.
    doors: bool,
    /// Whether it is a game's own, steered through its `steer` hook.
    own: bool,
}

/// One bot's row, as `act` takes it.
struct Row {
    ints: [i64; INTS],
    floats: [f64; FLOATS],
    at: Vector3,
    recoil: bool,
    native: bool,
    player: i64,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimRosterBots {
    #[init(val = Names::new())]
    k: Names,
    #[init(val = Words::new())]
    w: Words,
    ints: Vec<i64>,
    floats: Vec<f64>,
    ats: Vec<Vector3>,
    tallies: Vector2i,
    guns: Option<GunRules>,
    #[init(val = BotRecoil::new())]
    weapons: BotRecoil,
    /// The recoil rows of the last push, for the rows flagged [RECOILS].
    kicks: Vec<f64>,
    surf: Option<Surf>,
    /// The last pilot asked about, and whether its `steer` is the stock one.
    pub(crate) stock_of: Option<(InstanceId, bool)>,
    #[init(val = Legs::new())]
    legs: Legs,
}

#[godot_api]
impl GSSimRosterBots {
    /// How a bot chooses the gun it holds, so [method push] answers for throws and gun changes too. [param stock] is the
    /// scripts of a stock arsenal, weapon slot, ammo store and weapon definition: anything else is asked by its methods.
    /// [param kinds] says per slot whether it holds a primary (1), a sidearm (2) or no gun (0), [param thrown] is the
    /// grenades' slot, and a weapon tagged [param scoped] does not suit inside [param close] metres.
    #[func]
    fn guns(
        &mut self,
        stock: AnyArray,
        kinds: PackedInt32Array,
        thrown: i64,
        close: f64,
        scoped: StringName,
    ) -> bool {
        crate::calls::hit("GSSimRosterBots.guns");
        self.guns = GunRules::new(&stock, &kinds, thrown, close, scoped);
        self.guns.is_some()
    }

    /// The bots of [param minds] (a mind by session id) whose net in [param nets] has a player: the net, the player and the
    /// mind of each, added to three empty script arrays in that order.
    #[func]
    pub(crate) fn gather(
        &self,
        minds: AnyDictionary,
        nets: AnyDictionary,
        driven: Variant,
        players: Variant,
        driven_minds: Variant,
    ) {
        crate::calls::hit("GSSimRosterBots.gather");
        for (id, mind) in minds.iter_shared() {
            let Some(net) = nets.get(&id) else {
                continue;
            };
            let Ok(held) = net.try_to::<Gd<Object>>() else {
                continue;
            };
            let player = held.get(&self.k.player);
            if player.is_nil() {
                continue;
            }
            driven.call(&self.w.append, &[net]);
            players.call(&self.w.append, &[player]);
            driven_minds.call(&self.w.append, &[mind]);
        }
    }

    /// The map's surf pilot for the [method push]es after it, `fc_surf.gd`'s own (null: no surf map), and whether it has
    /// teleport [param doors]: it steers the bots that ride, start a ride or could walk into a door. A game's [param own]
    /// pilot steers every bot through its hook.
    pub(crate) fn set_surf(&mut self, pilot: Option<Gd<Object>>, doors: bool, own: bool) {
        self.surf = pilot.map(|pilot| Surf { pilot, doors, own });
    }

    /// The share of the recoil a bot keeps by preset name, and the preset of a bot without one.
    #[func]
    fn set_shares(&mut self, shares: AnyDictionary, preset: Variant) {
        crate::calls::hit("GSSimRosterBots.set_shares");
        self.weapons.set_shares(shares, preset);
    }

    /// gs-bot's `GSBotIntent.stranded`: a bot stuck with no way off goes back to a spawn, when a game listens to its
    /// `stranded` signal. Whether it respawned.
    #[func]
    fn unstrand(&self, bot: Gd<Object>, mind: Gd<Object>, intent: Option<Gd<Object>>) -> bool {
        crate::calls::hit("GSSimRosterBots.unstrand");
        intent.is_some_and(|intent| self.respawn(&bot, &mind, &intent))
    }

    /// The slot [param arsenal]'s bot should draw against a target [param dist] metres off (-1 for none), 0 for no change.
    #[func]
    fn gun_for(&self, arsenal: Gd<Object>, dist: f64) -> i64 {
        crate::calls::hit("GSSimRosterBots.gun_for");
        self.guns
            .as_ref()
            .and_then(|rules| rules.open(&arsenal.to_variant())?.wanted(dist))
            .unwrap_or(0)
    }

    /// The rows of the [param pending] bots' intents for `GSSimBotTable.act` ([method ints], [method floats], [method ats],
    /// [method recoil]), steered, with what each arsenal says of its throw and its gun. [param clock] is the tick and how
    /// often a bot with a kit asks for its gun. With [param recoil], [param control] is the share of it a bot counters,
    /// below 0 its preset's.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn push(
        &mut self,
        minds: AnyArray,
        players: AnyArray,
        pending: AnyArray,
        clock: Vector2i,
        tick_rate: f64,
        coasting: bool,
        recoil: bool,
        control: f64,
    ) {
        let n = pending.len();
        self.ints.clear();
        self.ints.resize(n * INTS, 0);
        self.floats.clear();
        self.floats.resize(n * FLOATS, 0.0);
        self.ats.clear();
        self.ats.resize(n, Vector3::ZERO);
        self.kicks.clear();
        self.tallies = Vector2i::ZERO;
        let pass = Pass {
            tick: i64::from(clock.x),
            tick_rate,
            coasting,
            recoil,
            gun_beat: i64::from(clock.y).max(1),
        };
        let mut home = None;
        let mut world: Option<World> = None;
        for k in 0..n {
            let Some((i, mind, bot)) = entry(&minds, &players, &pending, k) else {
                continue;
            };
            self.ints[k * INTS] = i as i64;
            let id = mind.get(&self.k.t_world).object_id_unchecked();
            if world.as_ref().map(|w| w.id) != id {
                world = self.world(&mind, home);
                home = home.or(id);
            }
            let Some(at) = world.as_mut() else {
                continue;
            };
            let Some(mut row) = self.read(&pass, at, &mind, &bot) else {
                continue;
            };
            row.ints[0] = i as i64;
            at.woken.erase(&row.player.to_variant());
            if row.native {
                self.tallies.x += 1;
            } else {
                self.tallies.y += 1;
            }
            if row.recoil
                && let Some(kick) = self.weapons.row(&bot, &mind, control)
            {
                self.kicks.extend(kick);
                row.ints[1] |= RECOILS;
            }
            self.ints[k * INTS..(k + 1) * INTS].copy_from_slice(&row.ints);
            self.floats[k * FLOATS..(k + 1) * FLOATS].copy_from_slice(&row.floats);
            self.ats[k] = row.at;
        }
    }

    /// The recoil rows of the last [method push], one for each row of [method ints] flagged for it, in their order.
    pub(crate) fn recoil(&self) -> PackedFloat64Array {
        PackedFloat64Array::from(&self.kicks[..])
    }

    /// The ints of the last [method push].
    pub(crate) fn ints(&self) -> PackedInt64Array {
        PackedInt64Array::from(&self.ints[..])
    }

    /// The rows [param ints] of the [param pending] bots with their triggers let go between the shots of a semi-automatic or
    /// burst gun, which fires on a fresh press only. Each mind keeps its trigger (Fatal Contact's `fc_bot_trigger.gd`).
    #[func]
    pub(crate) fn press(
        &self,
        ints: PackedInt64Array,
        minds: AnyArray,
        players: AnyArray,
        pending: AnyArray,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimRosterBots.press");
        let mut rows = ints;
        for (i, row) in rows
            .as_mut_slice()
            .as_chunks_mut::<INTS>()
            .0
            .iter_mut()
            .enumerate()
        {
            let Some((_, mut mind, bot)) = entry(&minds, &players, &pending, i) else {
                continue;
            };
            let want = row[BITS] & FIRE != 0;
            let was = field::<bool>(&mind, &self.k.trigger_down).unwrap_or(false);
            // The weapon is only asked while the trigger is wanted or down.
            let down = (want || was)
                && match self.trigger(&bot) {
                    Trigger::Held => want,
                    Trigger::Fresh => want && !was,
                    // Once drawing, hold to a full charge and then let go: the shot is the release.
                    Trigger::Charge { full } if was => !full,
                    Trigger::Charge { .. } => want,
                };
            if down != was {
                put(&mut mind, &self.k.trigger_down, down);
            }
            if down {
                row[BITS] |= FIRE;
            } else {
                row[BITS] &= !FIRE;
            }
        }
        rows
    }

    /// The floats of the last [method push].
    pub(crate) fn floats(&self) -> PackedFloat64Array {
        PackedFloat64Array::from(&self.floats[..])
    }

    /// Where each bot of the last [method push] stands.
    pub(crate) fn ats(&self) -> PackedVector3Array {
        PackedVector3Array::from(&self.ats[..])
    }

    /// How many bots of the last [method push] aim in gs-sim, and how many in script.
    pub(crate) fn tallies(&self) -> Vector2i {
        self.tallies
    }

    /// The answer of `act` or `act_flat` [param got] onto the [param pending] bots, throws too, their command pairs into
    /// [param out]. False, with nothing
    /// written, when a bot has no pair yet.
    pub(crate) fn take(
        &self,
        got: PackedFloat64Array,
        minds: AnyArray,
        players: AnyArray,
        pending: AnyArray,
        out: Variant,
    ) -> bool {
        let k = &self.k;
        let n = pending.len();
        let Some((made, thrown)) = got.as_slice().split_at_checked(n * MADE) else {
            return false;
        };
        let (rows, (throws, rest)) = (made.as_chunks::<MADE>().0, thrown.as_chunks::<THROW>());
        if !rest.is_empty() {
            return false;
        }
        let mut held = Vec::with_capacity(n);
        for i in 0..n {
            let Some((row, mind, bot)) = entry(&minds, &players, &pending, i) else {
                return false;
            };
            let Some(pair) = self.pair(&mind) else {
                return false;
            };
            held.push((row, mind, bot, pair));
        }
        for ((row, mut mind, mut bot, mut pair), v) in held.into_iter().zip(rows) {
            put(
                &mut pair.r#move,
                &k.r#move,
                Vector2::new(v[0] as f32, v[1] as f32),
            );
            put(&mut pair.r#move, &k.yaw, v[2]);
            put(&mut pair.r#move, &k.pitch, v[3]);
            put(&mut pair.r#move, &k.buttons, v[4] as i64);
            put(&mut pair.fire, &k.slot, v[5] as i64);
            put(&mut pair.fire, &k.buttons, v[6] as i64);
            put(&mut pair.fire, &k.yaw, v[7]);
            put(&mut pair.fire, &k.pitch, v[8]);
            put(&mut mind, &k.every, v[9] as i64);
            put(&mut bot, &k.body_every, v[10] as i64);
            put(&mut mind, &k.coasting, v[11] != 0.0);
            for held in [&k.t_me, &k.t_world, &k.t_intent] {
                mind.set(held, &Variant::nil());
            }
            out.call(&self.w.set, &[(row as i64).to_variant(), pair.array]);
        }
        for t in throws {
            let Some((_, mut mind, _)) = entry(&minds, &players, &pending, t[0] as usize) else {
                continue;
            };
            put(&mut mind, &k.throw_stage, t[1] as i64);
            put(
                &mut mind,
                &k.throw_view,
                Vector2::new(t[2] as f32, t[3] as f32),
            );
            put(&mut mind, &k.throw_back, t[4] as i64);
            put(&mut mind, &k.throw_at, t[5] as i64);
            put(&mut mind, &k.throw_cook_from, t[6] as i64);
        }
        true
    }

    /// The brain and the own contact of each of the [param pending] rows of [param minds], in order, onto the script's
    /// typed arrays [param brains] and [param mes].
    #[func]
    pub(crate) fn thinkers(
        &self,
        pending: AnyArray,
        minds: AnyArray,
        brains: Variant,
        mes: Variant,
    ) {
        crate::calls::hit("GSSimRosterBots.thinkers");
        for row in pending.iter_shared() {
            let mind = mind_at(&minds, &row);
            let (brain, me) = match &mind {
                Some(m) => (m.get(&self.k.brain), m.get(&self.k.t_me)),
                None => (Variant::nil(), Variant::nil()),
            };
            brains.call(&self.w.append, &[brain]);
            mes.call(&self.w.append, &[me]);
        }
    }

    /// The [param intents] of the same rows onto their minds. Returns the rows whose word in [param words] is 0: gs-sim
    /// left those brains out, and they think by themselves.
    #[func]
    pub(crate) fn thought(
        &self,
        pending: AnyArray,
        minds: AnyArray,
        words: PackedByteArray,
        intents: AnyArray,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimRosterBots.thought");
        let mut left = Vec::new();
        for (i, row) in pending.iter_shared().enumerate() {
            if words.get(i).unwrap_or(0) == 0 {
                left.push(row.try_to_relaxed::<i64>().unwrap_or(0) as i32);
            } else if let Some(mut mind) = mind_at(&minds, &row) {
                mind.set(&self.k.t_intent, &intents.get(i).unwrap_or_default());
            }
        }
        PackedInt32Array::from(left)
    }

    /// `coast`'s answer [param got] onto the [param coasting] bots, their command pairs into [param out]. False, with
    /// nothing written, when a bot has no pair yet.
    #[func]
    pub(crate) fn coast(
        &self,
        got: PackedFloat64Array,
        coasting: PackedInt32Array,
        minds: AnyArray,
        out: Variant,
    ) -> bool {
        crate::calls::hit("GSSimRosterBots.coast");
        let k = &self.k;
        let (rows, n) = (coasting.as_slice(), coasting.len());
        let Some((held, fresh)) = got.as_slice().split_at_checked(n * COAST) else {
            return false;
        };
        let mut pairs = Vec::with_capacity(n);
        for &row in rows {
            let pair = usize::try_from(row)
                .ok()
                .and_then(|i| minds.get(i))
                .and_then(|m| m.try_to::<Gd<Object>>().ok())
                .and_then(|m| self.pair(&m));
            let Some(pair) = pair else {
                return false;
            };
            pairs.push(pair);
        }
        for ((pair, v), &row) in pairs.iter_mut().zip(held.as_chunks::<COAST>().0).zip(rows) {
            put(&mut pair.r#move, &k.yaw, v[0]);
            put(&mut pair.r#move, &k.pitch, v[1]);
            put(&mut pair.r#move, &k.buttons, v[2] as i64);
            put(&mut pair.fire, &k.buttons, v[3] as i64);
            out.call(
                &self.w.set,
                &[i64::from(row).to_variant(), pair.array.clone()],
            );
        }
        // The rest of a command is as it was left, but for a bot whose held command is new.
        for v in fresh.as_chunks::<FRESH>().0 {
            let Some(pair) = pairs.get_mut(v[0] as usize) else {
                continue;
            };
            put(
                &mut pair.r#move,
                &k.r#move,
                Vector2::new(v[1] as f32, v[2] as f32),
            );
            put(&mut pair.fire, &k.slot, v[3] as i64);
            put(&mut pair.fire, &k.yaw, v[4]);
            put(&mut pair.fire, &k.pitch, v[5]);
        }
        true
    }

    /// Leaves each bot's command pair of [param made] in its net, as a command seen without lag.
    #[func]
    pub(crate) fn drive(&self, driven: AnyArray, made: AnyArray) {
        crate::calls::hit("GSSimRosterBots.drive");
        let k = &self.k;
        for (net, pair) in driven.iter_shared().zip(made.iter_shared()) {
            let (Ok(mut net), Ok(pair)) = (net.try_to::<Gd<Object>>(), pair.try_to::<AnyArray>())
            else {
                continue;
            };
            let (Some(steps), Some(shot)) = (pair.get(0), pair.get(1)) else {
                continue;
            };
            net.set(&k.last_move, &steps);
            net.set(&k.last_fire, &shot);
            put(&mut net, &k.last_view_lag, -1.0_f64);
            for held in [&k.last_view_back, &k.last_view_tick, &k.last_view_base] {
                put(&mut net, held, -1_i64);
            }
        }
    }

    /// Each net's command row, filled in place, into [param out] by player id. Returns the player id, buttons and wanted slot
    /// of each that is not in [param bots], or nothing without [param tell].
    #[func]
    pub(crate) fn table(
        &self,
        nets: AnyDictionary,
        mut out: VarDictionary,
        bots: AnyDictionary,
        tell: bool,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimRosterBots.table");
        let k = &self.k;
        let mut told = Vec::new();
        for (id, net) in nets.iter_shared() {
            let (Ok(id), Ok(net)) = (id.try_to::<i64>(), net.try_to::<Gd<Object>>()) else {
                continue;
            };
            let Some(mut row) = field::<VarArray>(&net, &k.command_row).filter(|r| r.len() >= 4)
            else {
                continue;
            };
            let shot = net.get(&k.last_fire);
            if tell
                && !bots.contains_key(&id.to_variant())
                && let Ok(fire) = shot.try_to::<Gd<Object>>()
            {
                let int = |name| field::<i64>(&fire, name).unwrap_or(0);
                told.extend([id, int(&k.buttons), int(&k.slot)]);
            }
            row.set(0, &net.get(&k.last_move));
            row.set(1, &shot);
            row.set(2, &net.get(&k.last_view_lag));
            row.set(3, &net.get(&k.last_view_base));
            out.set(&id.to_variant(), &row.to_variant());
        }
        PackedInt64Array::from(&told[..])
    }
}

/// A bot's kept command pair, and the script's array of it.
struct Pair {
    array: Variant,
    r#move: Gd<Object>,
    fire: Gd<Object>,
}

impl GSSimRosterBots {
    /// The throw slot of the gun rules, -1 before they are set.
    pub(crate) fn thrown_slot(&self) -> i64 {
        self.guns.as_ref().map_or(-1, GunRules::thrown)
    }

    fn pair(&self, mind: &Gd<Object>) -> Option<Pair> {
        let array = mind.get(&self.k.out);
        let held = array.try_to::<AnyArray>().ok()?;
        Some(Pair {
            r#move: held.get(0)?.try_to().ok()?,
            fire: held.get(1)?.try_to().ok()?,
            array,
        })
    }

    /// The world `mind` thought in; `home` is the first bot's.
    fn world(&self, mind: &Gd<Object>, home: Option<InstanceId>) -> Option<World> {
        let held: Gd<Object> = field(mind, &self.k.t_world)?;
        let id = held.instance_id_unchecked();
        Some(World {
            id,
            brains: field(&held, &self.k.brains)?,
            woken: field(&held, &self.k.woken)?,
            home: home.is_none_or(|first| first == id),
            held,
        })
    }

    /// The bot's intent, steered by the map's pilot; a stranded bot is respawned first.
    fn steered_wish(
        &self,
        pass: &Pass,
        world: &World,
        mind: &Gd<Object>,
        brain: &Gd<Object>,
        bot: &Gd<Object>,
    ) -> Option<Wish> {
        let k = &self.k;
        let mut mind = mind.clone();
        let first = match self.wish(&mind, brain) {
            Some(wish) => wish,
            None if mind.get(&k.t_intent).is_nil() => {
                self.fetch(&mut mind, brain);
                self.wish(&mind, brain)?
            }
            None => return None,
        };
        let own = self.surf.as_ref().is_some_and(|surf| surf.own);
        if own || !world.home || first.bits & STRANDED != 0 {
            if mind.get(&k.t_intent).is_nil() {
                self.fetch(&mut mind, brain);
            }
            self.steer_apart(pass, world, &mut mind, brain, bot)?;
            return self.wish(&mind, brain);
        }
        let Some(surf) = &self.surf else {
            if !mind.get(&k.ride).is_nil() {
                mind.set(&k.ride, &Variant::nil());
            }
            return Some(first);
        };
        if !self.steered(&mind, surf.doors)? {
            return Some(first);
        }
        self.ride(&surf.pilot, &mind, brain, bot, pass)?;
        self.wish(&mind, brain)
    }

    /// A stranded bot, one of another world and one under a game's own pilot.
    fn steer_apart(
        &self,
        pass: &Pass,
        world: &World,
        mind: &mut Gd<Object>,
        brain: &Gd<Object>,
        bot: &Gd<Object>,
    ) -> Option<()> {
        let k = &self.k;
        let mut intent: Gd<Object> = field(mind, &k.t_intent)?;
        if self.respawn(bot, mind, &intent)
            && let Some(state) = field::<Gd<Object>>(bot, &k.controller)
                .and_then(|controller| field::<Gd<Object>>(&controller, &k.state))
        {
            // The respawn turned the body to the spawn's view; the brain's aim was for the old place. Commanding that aim
            // would snap the view the whole gap in one tick, so the tick holds the view the spawn gave.
            intent.set(&k.yaw, &crate::fps_state::get(&state, "yaw"));
            intent.set(&k.pitch, &state.get(&k.pitch));
        }
        let pilot = if world.home {
            self.surf
                .as_ref()
                .map(|surf| (surf.pilot.clone(), surf.own))
        } else {
            // Another world's pilot is not the one `set_surf` was told of: ask its hook.
            crate::fc_tick::bot_world::surf_at(&world.held, pass.tick).map(|pilot| (pilot, true))
        };
        match pilot {
            Some((pilot, false)) => self.ride(&pilot, mind, brain, bot, pass)?,
            Some((mut pilot, true)) => {
                pilot.call(
                    &k.steer,
                    &[
                        bot.to_variant(),
                        mind.to_variant(),
                        intent.to_variant(),
                        pass.tick.to_variant(),
                        pass.tick_rate.to_variant(),
                    ],
                );
            }
            None => {
                if !mind.get(&k.ride).is_nil() {
                    mind.set(&k.ride, &Variant::nil());
                }
            }
        }
        Some(())
    }

    fn respawn(&self, bot: &Gd<Object>, mind: &Gd<Object>, intent: &Gd<Object>) -> bool {
        let k = &self.k;
        if field::<bool>(intent, &k.stranded) != Some(true)
            || bot.get_signal_connection_list(&k.stranded).is_empty()
        {
            return false;
        }
        mind.clone().set(&k.ride, &Variant::nil());
        let mut bot = bot.clone();
        let id = bot.get(&k.player_id);
        bot.emit_signal(&k.stranded, &[id]);
        if let Some(mut brain) = field::<Gd<Object>>(mind, &k.brain) {
            brain.call(&k.ride_ended, &[true.to_variant()]);
        }
        true
    }

    /// Brings the intent `brain`'s native mind kept into the script's mind.
    fn fetch(&self, mind: &mut Gd<Object>, brain: &Gd<Object>) {
        #[cfg(feature = "brain")]
        let fetched = crate::gs_bot::plain::intent(&mut brain.clone());
        #[cfg(not(feature = "brain"))]
        let fetched = {
            let _ = brain;
            Variant::nil()
        };
        mind.set(&self.k.t_intent, &fetched);
    }

    /// One bot's row, or `None` when it has no mind or body to read.
    fn read(&self, pass: &Pass, world: &World, mind: &Gd<Object>, bot: &Gd<Object>) -> Option<Row> {
        let k = &self.k;
        let me: Gd<Object> = field(mind, &k.t_me)?;
        let brain: Gd<Object> = field(mind, &k.brain)?;
        let seed: i64 = field(mind, &k.seed)?;
        let throwing = field::<i64>(mind, &k.throw_stage)? != 0;
        let beat = (pass.tick + seed) % pass.gun_beat == 0 && bot.has_meta(&k.bot_loadout);
        let wish = self.steered_wish(pass, world, mind, &brain, bot)?;
        let (bits, target) = (wish.bits, wish.target);
        let me_at: Vector3 = field(&me, &k.position)?;
        let throws = throwing || bits & (1 << 5) != 0;
        let gun = if throws || beat {
            let back = throwing.then(|| field::<i64>(mind, &k.throw_back));
            self.gun(
                world,
                bot,
                (throws, back.flatten()),
                beat.then_some((target, me_at)),
            )?
        } else {
            [0; 3]
        };
        let mut flags = TIERED | MASKED | gun[0];
        if wish.dead {
            flags |= RELEASED;
        }
        if !mind.get(&k.ride).is_nil() {
            flags |= ROOTED;
        }
        if target < 0 {
            flags |= IDLE;
        } else if !world.brains.contains_key(&target.to_variant()) {
            flags |= ENGAGED;
        }
        let mut rate = 0.0;
        if pass.coasting {
            flags |= LIMITS;
            let settings: Gd<Object> = field(&brain, &k.settings)?;
            let profile: Gd<Object> = field(&settings, &k.profile)?;
            rate = field::<f64>(&profile, &k.turn_rate)? / pass.tick_rate;
        }
        let aim: Gd<Object> = field(&brain, &k.aim)?;
        Some(Row {
            ints: [0, flags, bits, gun[1], gun[2], seed],
            floats: [
                wish.yaw,
                wish.pitch,
                f64::from(wish.stick.x),
                f64::from(wish.stick.y),
                field(&me, &k.view_yaw)?,
                field(&me, &k.view_pitch)?,
                rate,
            ],
            at: me_at,
            recoil: pass.recoil && (throws || bits & 1 != 0) && !bot.get(&k.arsenal).is_nil(),
            native: !aim.get(&k._n).is_nil(),
            player: field(bot, &k.player_id)?,
        })
    }
}

impl GSSimRosterBots {
    /// What the arsenal of a bot that throws, or whose gun is due against `duel`, adds to its row: flags, the slot in hand
    /// and the slot it wants.
    fn gun(
        &self,
        world: &World,
        bot: &Gd<Object>,
        (throws, back): (bool, Option<i64>),
        duel: Option<(i64, Vector3)>,
    ) -> Option<[i64; 3]> {
        let k = &self.k;
        let Some(rules) = &self.guns else {
            return Some([0; 3]);
        };
        let arsenal = bot.get(&k.arsenal);
        if arsenal.is_nil() {
            return Some([0; 3]);
        }
        let health: Gd<Object> = field(bot, &k.health)?;
        if !field::<bool>(&health, &k.alive)? {
            return Some([0; 3]);
        }
        let carried = rules.open(&arsenal)?;
        let mut out = [0; 3];
        if throws {
            out[0] = carried.throw_flags(back)?;
            out[1] = carried.current;
        }
        if let Some((target, at)) = duel
            && !carried.switching
        {
            out[2] = carried.wanted(rules.dist(&mut world.held.clone(), target, at)?)?;
        }
        Some(out)
    }
}

/// How a weapon takes the trigger.
enum Trigger {
    Held,
    /// A shot or a burst per press.
    Fresh,
    /// The shot goes when the trigger is let go; `full` once held for the whole charge.
    Charge {
        full: bool,
    },
}

/// What a bot wants of its body this tick.
struct Wish {
    /// Fire, crouch, jump, walk, air jump, throw, use and stranded from bit 0 on.
    bits: i64,
    target: i64,
    dead: bool,
    stick: Vector2,
    yaw: f64,
    pitch: f64,
}

impl GSSimRosterBots {
    /// How the gun in the bot's hands takes the trigger. No gun counts as automatic.
    fn trigger(&self, bot: &Gd<Object>) -> Trigger {
        self.trigger_of(bot).unwrap_or(Trigger::Held)
    }

    fn trigger_of(&self, bot: &Gd<Object>) -> Option<Trigger> {
        let k = &self.k;
        let arsenal = field::<Option<Gd<Object>>>(bot, &k.arsenal).flatten()?;
        let mut slot: Gd<Object> = crate::held_slot::current(&arsenal)
            .try_to::<Option<_>>()
            .ok()??;
        match slot.call(&k.fire_mode, &[]).try_to::<i64>().ok()? {
            SEMI | BURST => Some(Trigger::Fresh),
            CHARGE => {
                let def: Gd<Object> = slot.get(&k.def).try_to().ok()?;
                // A thrown weapon is charged too; the throw owns its own timing.
                if !field::<bool>(&def, &k.charge_requires_min)? {
                    return None;
                }
                let ticks = crate::bot_guns::ticks_at(
                    field(&def, &k.charge_ticks)?,
                    field(&arsenal, &k.tick_rate)?,
                    field(&def, &k.authored_tick_rate)?,
                );
                Some(Trigger::Charge {
                    full: field::<i64>(&arsenal, &k._held_ticks)? >= ticks,
                })
            }
            _ => None,
        }
    }

    /// Whether the map's surf pilot could change what a bot does this tick: it rides, its route reached a ride edge, a
    /// teleport took it, or it walks (or, roaming, could start to walk) into a teleport's door.
    fn steered(&self, mind: &Gd<Object>, doors: bool) -> Option<bool> {
        let k = &self.k;
        if !mind.get(&k.ride).is_nil()
            || field::<bool>(mind, &k.teleported)?
            || field::<Vector3>(mind, &k.door)?
                != Vector3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY)
        {
            return Some(true);
        }
        let intent = mind.get(&k.t_intent);
        if intent.is_nil() {
            // A native mind's own intent never starts a ride; its state is not read here.
            return Some(doors);
        }
        let intent: Gd<Object> = intent.try_to().ok()?;
        Some(
            field::<i64>(&intent, &k.ride)? >= 0
                || (doors && field::<StringName>(&intent, &k.state)? == self.w.roam),
        )
    }

    /// The pilot's legs in the bot's intent, which is fetched from gs-sim first when its think left it there.
    fn ride(
        &self,
        surf: &Gd<Object>,
        mind: &Gd<Object>,
        brain: &Gd<Object>,
        bot: &Gd<Object>,
        pass: &Pass,
    ) -> Option<()> {
        let k = &self.k;
        let (mut surf, mut mind) = (surf.clone(), mind.clone());
        if mind.get(&k.t_intent).is_nil() {
            self.fetch(&mut mind, brain);
        }
        let mut intent: Gd<Object> = field(&mind, &k.t_intent)?;
        self.legs.steer(
            &mut surf,
            bot,
            &mut mind,
            &mut intent,
            pass.tick,
            pass.tick_rate,
        )
    }

    /// The bot's intent; without one, what its brain's native mind decided (`GSSimBotRows`).
    fn wish(&self, mind: &Gd<Object>, brain: &Gd<Object>) -> Option<Wish> {
        let k = &self.k;
        let intent = mind.get(&k.t_intent);
        if intent.is_nil() {
            return self.resident_wish(brain);
        }
        let intent: Gd<Object> = intent.try_to().ok()?;
        let mut bits = 0;
        for (b, name) in [
            &k.fire,
            &k.crouch,
            &k.jump,
            &k.walk,
            &k.air_jump,
            &k.throw,
            &k.r#use,
            &k.stranded,
        ]
        .into_iter()
        .enumerate()
        {
            bits |= i64::from(field::<bool>(&intent, name)?) << b;
        }
        Some(Wish {
            bits,
            target: field(&intent, &k.target_id)?,
            dead: field::<StringName>(&intent, &k.state)? == self.w.dead,
            stick: field(&intent, &k.r#move)?,
            yaw: field(&intent, &k.yaw)?,
            pitch: field(&intent, &k.pitch)?,
        })
    }

    #[cfg(feature = "brain")]
    fn resident_wish(&self, brain: &Gd<Object>) -> Option<Wish> {
        let mind: Gd<crate::brain::GSSimBotMind> = field(brain, &self.k._mind)?;
        let mind = mind.bind();
        let wish = mind.resident.intent(&mind.memory)?;
        Some(Wish {
            bits: wish.buttons,
            target: wish.target,
            dead: false,
            stick: wish.stick,
            yaw: wish.yaw,
            pitch: wish.pitch,
        })
    }

    #[cfg(not(feature = "brain"))]
    fn resident_wish(&self, _brain: &Gd<Object>) -> Option<Wish> {
        None
    }
}

/// The mind a row number names, or none.
fn mind_at(minds: &AnyArray, row: &Variant) -> Option<Gd<Object>> {
    let i = usize::try_from(row.try_to::<i64>().ok()?).ok()?;
    minds.get(i)?.try_to::<Gd<Object>>().ok()
}

/// Row `k` of `pending`: the bot's index, its mind and its player.
fn entry(
    minds: &AnyArray,
    players: &AnyArray,
    pending: &AnyArray,
    k: usize,
) -> Option<(usize, Gd<Object>, Gd<Object>)> {
    let i = usize::try_from(pending.get(k)?.try_to::<i64>().ok()?).ok()?;
    Some((
        i,
        minds.get(i)?.try_to().ok()?,
        players.get(i)?.try_to().ok()?,
    ))
}
