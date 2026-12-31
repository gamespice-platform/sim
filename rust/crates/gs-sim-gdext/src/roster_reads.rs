//! `GSSimRosterReads`: the short loops over the players around a tick's other passes, each one read of the script objects.
//! Fatal Contact's `fc_post_head_pass.gd` `run`, `fc_game_tick.gd` `_begin_hull_world`, `fc_game_idle.gd` `_scatter_idle`,
//! `fc_drops.gd` `tick`, `fc_objectives.gd` `_touch_flags` and `fc_map_io.gd` `bodies` are the specification.

use crate::roster_tick::{field, put};
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;
use std::collections::HashMap;

use crate::fc_tick::feet::{self, GSSimFcFeet};
use crate::hulls::GSSimHullWorld;
use crate::stock::Stock;

static HULL_BODY: Stock = Stock::new("gs_fps_hull_body.gd", &["set_hull_world"]);
static PHYSICS: Stock = Stock::new("gs_fps_physics_body.gd", &["set_hull_world"]);
static FLAT: Stock = Stock::new("gs_fps_flat_body.gd", &["set_hull_world"]);

/// Values of a hull slot (`GSSimHullWorld.begin`) and its flags: there, alive, its body gathers from the world.
const HULL: usize = 6;
const PRESENT: i64 = 1;
const ALIVE: i64 = 2;
const NATIVE: i64 = 4;
/// The key a map body's side has.
const TEAM: &str = "team";

macro_rules! names {
    ($($n:ident),* $(,)?) => {
        /// The script names read and written here, made once.
        #[allow(non_snake_case)]
        struct Names { $($n: StringName),* }
        impl Names {
            fn new() -> Self {
                Self { $($n: StringName::from(stringify!($n))),* }
            }
        }
    };
}

names! {
    // The head pass.
    _settled_tick, _quiet_tick, _head_tick, _head_row, _head_ratio, _head_out,
    head_gate, batch_slot,
    // The hull world.
    hull_world, hull_slot, _hull_body, _hull_body_slot, _hull_body_ok, use_hull_world, body,
    // Lag compensation.
    game, remote_feet_fn, _tick, inner, _hull_world, _hull_slot, _hull_world_sent, set_hull_world,
    // A player.
    unsent, controller, motor, tunables, state, position, health, alive, is_alive, radius, stand_height, height,
    crouch_height, crouch_fraction, team,
    // A side.
    id, spawn_tag,
    // A weapon turn's outcome.
    shots, spawns, invulnerable, invulnerable_until_tick, protected_view, erase,
}

/// The team number a map's filters speak for a side's spawn tag, 0 for any other: Source's 2 red and 3 blue, or
/// with `swapped` (a Day of Defeat map) the other way round.
fn map_side(tag: &str, swapped: bool) -> i64 {
    match (tag, swapped) {
        ("red", false) | ("blue", true) => 2,
        ("blue", false) | ("red", true) => 3,
        _ => 0,
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimRosterReads {
    #[init(val = Names::new())]
    k: Names,
    turn: crate::fatal_contact::player_turn::Turn,
    #[init(val = Callable::invalid())]
    is_plain: Callable,
    plain: HashMap<InstanceId, bool>,
    answered: Vec<Gd<Object>>,
    ids: Vec<i32>,
    at: Vec<Vector3>,
    /// `map_bodies`: each player's Dictionary, the same one every tick.
    map_body: HashMap<i64, VarDictionary>,
}

/// The server has one ring and wire format per loop. Its per-mover view is only
/// the three numbers needed to read that ring, with no position changes to undo.
struct Lag {
    lags: Callable,
    reader: Option<Gd<GSSimFcFeet>>,
    server: Option<(Gd<Object>, i64)>,
}

impl Lag {
    fn new(k: &Names, lags: Callable, world: Option<&mut Gd<GSSimHullWorld>>) -> Self {
        let reader = feet::reader(&lags);
        let server = world.and_then(|world| {
            world.bind_mut().drop_ring();
            let bridge = reader.as_ref()?.bind().bridge()?;
            let game = child(&bridge, &k.game)?;
            if !crate::fc_tick::hulls::native_hulls(&game) {
                return None;
            }
            let feet = field::<Callable>(&game, &k.remote_feet_fn)?;
            let wire = feet::server_view(&bridge, &feet)?;
            let tick = field::<i64>(&game, &k._tick)?;
            #[cfg(feature = "unlag")]
            {
                let ring = crate::fc_tick::unlag_ring(&game)?
                    .try_cast::<crate::unlag::GSSimUnlagRing>()
                    .ok()?;
                let mut world = world.bind_mut();
                let coarse = game.get("HULL_NEAR_SQ").try_to::<f64>().unwrap_or(144.0);
                world.name_ring(ring, coarse);
                world.set_wire(&wire);
                Some((bridge, tick))
            }
            #[cfg(not(feature = "unlag"))]
            {
                let _ = (wire, tick);
                None
            }
        });
        Self {
            lags,
            reader,
            server,
        }
    }

    fn bind(&self, world: Option<&mut Gd<GSSimHullWorld>>, i: usize, id: i64) -> bool {
        if !self.lags.is_valid() {
            return false;
        }
        if let Some(reader) = &self.reader {
            if let (Some((bridge, tick)), Some(world)) = (&self.server, world) {
                if let Some(view) = feet::view(bridge, id, *tick) {
                    world.bind_mut().view(i, view);
                }
                // The reader returns no view for bots and players without a lag.
                return true;
            }
            return !reader.bind().lags(id);
        }
        // An injected lags rule has no native view to file for a compensated mover.
        self.lags.call(&[id.to_variant()]).try_to::<bool>().ok() == Some(false)
    }
}

impl GSSimRosterReads {
    /// [method hulls].
    fn file_hulls(
        &mut self,
        roster: AnyArray,
        ids: PackedInt64Array,
        world: Variant,
        bind: bool,
        lag: Option<Lag>,
    ) -> PackedFloat64Array {
        let mut out = vec![0.0; roster.len() * HULL];
        let mut tall = world.try_to::<Gd<GSSimHullWorld>>().ok();
        if let Some(tall) = &mut tall {
            tall.bind_mut().untrack();
        }
        let slots = out.as_chunks_mut::<HULL>().0;
        for (i, (player, slot)) in roster.iter_shared().zip(slots).enumerate() {
            let Some(mut player) = object(player) else {
                continue;
            };
            let plain = self.stock(&player);
            let k = &self.k;
            let Some((feet, radius, height)) = stance(k, &player) else {
                file(k, &mut player, &Variant::nil(), -1, false, plain);
                continue;
            };
            let alive = child(&player, &k.health).and_then(|h| field(&h, &k.alive));
            let id = ids.get(i).unwrap_or(-1);
            let native = bind
                && lag
                    .as_ref()
                    .is_none_or(|lag| lag.bind(tall.as_mut(), i, id));
            if field::<bool>(&player, &k.unsent) == Some(true)
                && let Some(tall) = &mut tall
            {
                tall.bind_mut().mark_unsent(i);
            }
            let mut flags = PRESENT;
            if alive.unwrap_or(false) {
                flags |= ALIVE;
            }
            if file(k, &mut player, &world, i as i64, native, plain) && native {
                flags |= NATIVE;
            }
            if let Some(tall) = &mut tall {
                track(k, &player, &mut tall.bind_mut(), i);
            }
            let height = crouched(k, &player).unwrap_or(height);
            *slot = [
                f64::from(feet.x),
                f64::from(feet.y),
                f64::from(feet.z),
                radius,
                height,
                flags as f64,
            ];
        }
        PackedFloat64Array::from(&out[..])
    }
}

#[godot_api]
impl GSSimRosterReads {
    /// [param is_plain] answers whether a player (asked once per script) keeps the stock `head_gate`, `use_hull_world` and
    /// `is_alive`; any other has its own called.
    #[func]
    pub(crate) fn setup(&mut self, is_plain: Callable) {
        crate::calls::hit("GSSimRosterReads.setup");
        self.is_plain = is_plain;
        self.plain.clear();
        self.answered.clear();
    }

    /// [param sizes] is the body tunables script, for the crouched zones' scale.
    #[func]
    pub(crate) fn set_sizes(&mut self, sizes: Gd<Object>) {
        crate::calls::hit("GSSimRosterReads.set_sizes");
        self.turn.sizes = Some(sizes);
    }

    /// The rows of `GSSimServerTick.post_head` for the players of [param ids] whose [param rows] entry is not negative and whose
    /// turn has not settled on [param tick]; each is told its row. [method give] hands them the answer.
    #[func]
    pub(crate) fn heads(
        &mut self,
        tick: i64,
        ids: AnyArray,
        players: AnyDictionary,
        rows: PackedInt32Array,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimRosterReads.heads");
        self.answered.clear();
        let mut out = Vec::with_capacity(rows.len() * 3);
        for (id, &row) in ids.iter_shared().zip(rows.as_slice()) {
            if row < 0 {
                continue;
            }
            let Some(mut player) = players.get(&id).and_then(object) else {
                continue;
            };
            let plain = self.stock(&player);
            let k = &self.k;
            if field::<i64>(&player, &k._settled_tick) == Some(tick)
                || field::<i64>(&player, &k._quiet_tick) == Some(tick)
            {
                continue;
            }
            let gate = if plain {
                self.turn.gate(&mut player, tick)
            } else {
                let told = player.call(&k.head_gate, &[tick.to_variant()]);
                told.try_to::<f64>().unwrap_or(-1.0)
            };
            if gate < 0.0 {
                continue;
            }
            let slot = child(&player, &k.controller)
                .and_then(|c| child(&c, &k.motor))
                .and_then(|m| field::<i64>(&m, &k.batch_slot));
            let Some(slot) = slot else {
                continue;
            };
            let ratio: f64 = field(&player, &k._head_ratio).unwrap_or(1.0);
            out.extend([slot as f64, gate, ratio]);
            put(&mut player, &k._head_tick, tick);
            put(&mut player, &k._head_row, self.answered.len() as i64);
            self.answered.push(player);
        }
        PackedFloat64Array::from(&out[..])
    }

    /// Hands [param out], `post_head`'s answer, to the players of the last [method heads].
    #[func]
    pub(crate) fn give(&mut self, out: PackedFloat64Array) {
        crate::calls::hit("GSSimRosterReads.give");
        let out = out.to_variant();
        for mut player in self.answered.drain(..) {
            player.set(&self.k._head_out, &out);
        }
    }

    /// Files each player of [param roster] in [param world] under its index and returns the slots for `GSSimHullWorld.begin`.
    /// With [param bind] its body gathers there too, unless [param lagged] and [param lags] (by id) says it plays behind.
    #[func]
    pub(crate) fn hulls(
        &mut self,
        roster: AnyArray,
        ids: PackedInt64Array,
        world: Variant,
        bind: bool,
        lagged: bool,
        lags: Callable,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimRosterReads.hulls");
        let mut tall = world.try_to::<Gd<GSSimHullWorld>>().ok();
        let lag = lagged.then(|| Lag::new(&self.k, lags, tall.as_mut()));
        self.file_hulls(roster, ids, world, bind, lag)
    }

    /// Posts the empty outcomes of the first [param count] players: an unprotected one loses its record in [param anchors] and its
    /// protected look. Returns the rows with shots, spawns or protection, for the script.
    #[func]
    fn settle(
        &mut self,
        outs: AnyArray,
        players: AnyArray,
        ids: PackedInt64Array,
        count: i64,
        tick: i64,
        anchors: AnyDictionary,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimRosterReads.settle");
        let k = &self.k;
        let anchored = !anchors.is_empty();
        let anchors = anchors.to_variant();
        let mut rest = Vec::new();
        for i in 0..count.max(0) as usize {
            let player = players.get(i).and_then(object);
            let idle = player.as_ref().and_then(|p| {
                let out = object(outs.get(i)?)?;
                let health = child(p, &k.health)?;
                let still = field::<AnyArray>(&out, &k.shots)?.is_empty()
                    && field::<AnyArray>(&out, &k.spawns)?.is_empty();
                let bare = !field::<bool>(&health, &k.invulnerable)?
                    && tick > field::<i64>(&health, &k.invulnerable_until_tick)?;
                Some(still && bare)
            });
            let (Some(mut player), Some(true)) = (player, idle) else {
                rest.push(i as i32);
                continue;
            };
            if anchored && let Some(id) = ids.get(i) {
                anchors.call(&k.erase, &[id.to_variant()]);
            }
            put(&mut player, &k.protected_view, false);
        }
        PackedInt32Array::from(&rest[..])
    }

    /// Where everybody in [param players] stands (each a player, or a Dictionary with "position"): the ids, in the
    /// dictionary's order; [method standing_at] has the places.
    #[func]
    fn standing(&mut self, players: AnyDictionary) -> PackedInt32Array {
        crate::calls::hit("GSSimRosterReads.standing");
        self.ids.clear();
        self.at.clear();
        for (id, who) in players.iter_shared() {
            let at = match object(who.clone()) {
                Some(player) => place(&self.k, &player),
                None => who
                    .try_to::<AnyDictionary>()
                    .ok()
                    .and_then(|d| d.get(&self.k.position))
                    .and_then(|v| v.try_to::<Vector3>().ok()),
            };
            self.ids.push(id.try_to::<i64>().unwrap_or(0) as i32);
            self.at.push(at.unwrap_or(Vector3::ZERO));
        }
        PackedInt32Array::from(&self.ids[..])
    }

    #[func]
    fn standing_at(&self) -> PackedVector3Array {
        crate::calls::hit("GSSimRosterReads.standing_at");
        PackedVector3Array::from(&self.at[..])
    }

    /// The living of [param players] with a body, but for [param skip], in the dictionary's order; [method standing_at] has
    /// the places.
    #[func]
    fn living(&mut self, players: AnyDictionary, skip: i64) -> PackedInt32Array {
        crate::calls::hit("GSSimRosterReads.living");
        self.ids.clear();
        self.at.clear();
        for (key, who) in players.iter_shared() {
            let id = key.try_to::<i64>().unwrap_or(-1);
            if id == skip {
                continue;
            }
            let Some(mut player) = object(who) else {
                continue;
            };
            if !self.lives(&mut player) {
                continue;
            }
            if let Some(at) = place(&self.k, &player) {
                self.ids.push(id as i32);
                self.at.push(at);
            }
        }
        PackedInt32Array::from(&self.ids[..])
    }

    /// The living of [param ids] with a body, in that order; each one's Dictionary in [param bodies] (by id) is told its
    /// "position", "height" and "radius". One without a Dictionary is returned all the same, for the script to make.
    #[func]
    fn bodies(
        &mut self,
        ids: AnyArray,
        players: AnyDictionary,
        bodies: AnyDictionary,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimRosterReads.bodies");
        let mut living = Vec::new();
        for id in ids.iter_shared() {
            let Some(mut player) = players.get(&id).and_then(object) else {
                continue;
            };
            let Some((feet, radius, height)) = stance(&self.k, &player) else {
                continue;
            };
            if !self.lives(&mut player) {
                continue;
            }
            let Ok(number) = id.try_to::<i64>() else {
                continue;
            };
            if let Some(mut body) = bodies
                .get(&id)
                .and_then(|b| b.try_to::<VarDictionary>().ok())
            {
                body.set(&self.k.position, feet);
                body.set(&self.k.height, height);
                body.set(&self.k.radius, radius);
            }
            living.push(number as i32);
        }
        PackedInt32Array::from(&living[..])
    }

    /// [method bodies] with the sides: each living player's Dictionary in [param bodies] also gets the "team" that
    /// [param sides] has for its [param records] entry (a scoreboard's, by the id as text; none is side 0), or loses that key
    /// for 0. Returns those Dictionaries in that order; nil (one has none yet): the caller does all of it.
    #[func]
    fn bodies_sided(
        &mut self,
        ids: AnyArray,
        players: AnyDictionary,
        bodies: AnyDictionary,
        records: AnyDictionary,
        sides: AnyDictionary,
    ) -> Variant {
        crate::calls::hit("GSSimRosterReads.bodies_sided");
        let mut living = VarArray::new();
        let one_side = records.is_empty();
        for id in ids.iter_shared() {
            let Some(mut player) = players.get(&id).and_then(object) else {
                continue;
            };
            let Some((feet, radius, height)) = stance(&self.k, &player) else {
                continue;
            };
            if !self.lives(&mut player) {
                continue;
            }
            let Some(mut body) = bodies
                .get(&id)
                .and_then(|b| b.try_to::<VarDictionary>().ok())
            else {
                return Variant::nil();
            };
            let k = &self.k;
            body.set(&k.position, feet);
            body.set(&k.height, height);
            body.set(&k.radius, radius);
            let side = if one_side {
                0
            } else {
                records
                    .get(&id.stringify())
                    .and_then(object)
                    .and_then(|r| field::<i64>(&r, &k.team))
                    .unwrap_or(0)
            };
            let known = sides.get(side).and_then(|s| s.try_to::<i64>().ok());
            match known.unwrap_or(0) {
                0 => drop(body.remove(TEAM)),
                source => body.set(TEAM, source),
            }
            living.push(&body.to_variant());
        }
        living.to_variant()
    }

    /// The map world's list of bodies: the living of [param ids] with a body, in that order, each a Dictionary
    /// with "id", "body" (the id too), "position", "height", "radius" and "team": 2 or 3 when its side in
    /// [param teams] spawns on "red" or "blue", else no such key. Its side is [param records]' "team" (a
    /// scoreboard's, by the id as text; none is side 0). With [param swapped] red is 3 and blue 2, as a Day of
    /// Defeat map counts them. A player's Dictionary is the same one every call.
    #[func]
    pub(crate) fn map_bodies(
        &mut self,
        ids: AnyArray,
        players: AnyDictionary,
        records: AnyDictionary,
        teams: AnyArray,
        #[opt(default = false)] swapped: bool,
    ) -> VarArray {
        crate::calls::hit("GSSimRosterReads.map_bodies");
        let sides: Vec<(i64, i64)> = teams
            .iter_shared()
            .filter_map(object)
            .filter_map(|side| {
                let tag = field::<StringName>(&side, &self.k.spawn_tag)?;
                let source = map_side(&tag.to_string(), swapped);
                Some((field::<i64>(&side, &self.k.id)?, source))
            })
            .filter(|&(id, source)| id != 0 && source != 0)
            .collect();
        let mut living = VarArray::new();
        for id in ids.iter_shared() {
            let Some(mut player) = players.get(&id).and_then(object) else {
                continue;
            };
            let Some((feet, radius, height)) = stance(&self.k, &player) else {
                continue;
            };
            if !self.lives(&mut player) {
                continue;
            }
            let Ok(number) = id.try_to::<i64>() else {
                continue;
            };
            let k = &self.k;
            let body = self.map_body.entry(number).or_insert_with(|| {
                let mut fresh = VarDictionary::new();
                fresh.set("id", number);
                fresh.set("body", number);
                fresh
            });
            body.set(&k.position, feet);
            body.set(&k.height, height);
            body.set(&k.radius, radius);
            let side = if sides.is_empty() {
                0
            } else {
                records
                    .get(&id.stringify())
                    .and_then(object)
                    .and_then(|r| field::<i64>(&r, &k.team))
                    .unwrap_or(0)
            };
            match sides.iter().find(|(known, _)| *known == side) {
                Some(&(_, source)) => body.set(TEAM, source),
                None => drop(body.remove(TEAM)),
            }
            living.push(&body.to_variant());
        }
        living
    }

    /// The living players of [param ids] no further than [param reach] from [param at], in that order.
    #[func]
    fn living_near(
        &mut self,
        ids: AnyArray,
        players: AnyDictionary,
        at: Vector3,
        reach: f64,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimRosterReads.living_near");
        let mut near = Vec::new();
        for id in ids.iter_shared() {
            let Some(mut player) = players.get(&id).and_then(object) else {
                continue;
            };
            let Some(from) = place(&self.k, &player) else {
                continue;
            };
            if f64::from(from.distance_to(at)) > reach {
                continue;
            }
            if self.lives(&mut player)
                && let Ok(id) = id.try_to::<i64>()
            {
                near.push(id as i32);
            }
        }
        PackedInt32Array::from(&near[..])
    }
}

impl GSSimRosterReads {
    fn lives(&mut self, player: &mut Gd<Object>) -> bool {
        let alive = if self.stock(player) {
            child(player, &self.k.health).and_then(|h| field(&h, &self.k.alive))
        } else {
            player.call(&self.k.is_alive, &[]).try_to::<bool>().ok()
        };
        alive.unwrap_or(false)
    }

    /// Whether `player` keeps the stock methods, asked once per script.
    fn stock(&mut self, player: &Gd<Object>) -> bool {
        static PLAYER: Stock =
            Stock::new("fc_player.gd", &["head_gate", "use_hull_world", "is_alive"]);
        let Some(script) = player.get_script() else {
            return false;
        };
        let ask = &self.is_plain;
        *self.plain.entry(script.instance_id()).or_insert_with(|| {
            if PLAYER.extends(player)
                && ask.method_name() == Some(StringName::from("is_plain"))
                && ask.object().is_some_and(|owner| {
                    owner
                        .get_script()
                        .is_some_and(|s| s.get_path().to_string().ends_with("/fc_roster_reads.gd"))
                })
            {
                return PLAYER.own(player) == 0;
            }
            ask.call(&[player.to_variant()])
                .try_to::<bool>()
                .unwrap_or(false)
        })
    }
}

fn object(v: Variant) -> Option<Gd<Object>> {
    v.try_to().ok()
}

fn child(from: &Gd<Object>, name: &StringName) -> Option<Gd<Object>> {
    field(from, name)
}

/// How tall a player that crouches at all is; `None` for one who stands.
fn crouched(k: &Names, player: &Gd<Object>) -> Option<f64> {
    let controller = child(player, &k.controller)?;
    let part: f64 = field(&child(&controller, &k.state)?, &k.crouch_fraction)?;
    if part <= 0.0 {
        return None;
    }
    let tunables = child(&controller, &k.tunables)?;
    let stand: f64 = field(&tunables, &k.stand_height)?;
    let low: f64 = field(&tunables, &k.crouch_height)?;
    Some(stand + (low - stand) * part)
}

/// Hands `world` what it needs to resize slot `slot` as its player crouches and stands.
fn track(k: &Names, player: &Gd<Object>, world: &mut GSSimHullWorld, slot: usize) {
    let Some(controller) = child(player, &k.controller) else {
        return;
    };
    let (Some(state), Some(tunables)) = (
        child(&controller, &k.state),
        child(&controller, &k.tunables),
    ) else {
        return;
    };
    if let (Some(stand), Some(low)) = (
        field(&tunables, &k.stand_height),
        field(&tunables, &k.crouch_height),
    ) {
        world.track(slot, state, k.crouch_fraction.clone(), stand, low);
    }
}

fn place(k: &Names, player: &Gd<Object>) -> Option<Vector3> {
    field(
        &child(&child(player, &k.controller)?, &k.state)?,
        &k.position,
    )
}

/// A player's feet, radius and standing height; `None` before it has a body.
fn stance(k: &Names, player: &Gd<Object>) -> Option<(Vector3, f64, f64)> {
    let feet = place(k, player)?;
    let tunables = child(&child(player, &k.controller)?, &k.tunables)?;
    Some((
        feet,
        field(&tunables, &k.radius)?,
        field(&tunables, &k.stand_height)?,
    ))
}

/// The wrapper and its physics or flat body share a slot. Re-send only when one of the
/// two changes, and leave custom set_hull_world implementations in charge of their binding.
fn bind_body(k: &Names, mut body: Gd<Object>, world: &Variant, slot: i64) -> bool {
    if HULL_BODY.extends(&body) && HULL_BODY.own(&body) == 0 {
        let accepted = child(&body, &k.inner).is_some_and(|inner| bind_body(k, inner, world, slot));
        let held = if accepted {
            world.clone()
        } else {
            Variant::nil()
        };
        body.set(&k.hull_world, &held);
        return accepted;
    }
    if (PHYSICS.extends(&body) && PHYSICS.own(&body) == 0)
        || (FLAT.extends(&body) && FLAT.own(&body) == 0)
    {
        if body.get(&k._hull_world) != *world || field::<i64>(&body, &k._hull_slot) != Some(slot) {
            body.set(&k._hull_world, world);
            put(&mut body, &k._hull_slot, slot);
            put(&mut body, &k._hull_world_sent, false);
        }
        return !world.is_nil();
    }
    body.call(&k.set_hull_world, &[world.clone(), slot.to_variant()])
        .booleanize()
}

/// `use_hull_world`: a plain player whose body and slot stand as last filed is only marked.
fn file(
    k: &Names,
    player: &mut Gd<Object>,
    world: &Variant,
    slot: i64,
    native: bool,
    plain: bool,
) -> bool {
    let body = if native {
        child(player, &k.controller).map_or_else(Variant::nil, |c| c.get(&k.body))
    } else {
        Variant::nil()
    };
    if !plain {
        let args = [world.clone(), slot.to_variant(), native.to_variant()];
        return player.call(&k.use_hull_world, &args).booleanize();
    }
    player.set(&k.hull_world, world);
    put(player, &k.hull_slot, slot);
    let filed = player.get(&k._hull_body);
    if body.object_id_unchecked() == filed.object_id_unchecked()
        && field::<i64>(player, &k._hull_body_slot) == Some(slot)
    {
        return field(player, &k._hull_body_ok).unwrap_or(false);
    }
    if filed.object_id_unchecked() != body.object_id_unchecked()
        && let Some(old) = object(filed)
    {
        bind_body(k, old, &Variant::nil(), -1);
    }
    player.set(&k._hull_body, &body);
    put(player, &k._hull_body_slot, slot);
    let ok = object(body).is_some_and(|body| bind_body(k, body, world, slot));
    put(player, &k._hull_body_ok, ok);
    ok
}

#[cfg(test)]
mod tests {
    use super::map_side;

    #[test]
    fn a_day_of_defeat_map_swaps_the_two_numbers() {
        assert_eq!((map_side("red", false), map_side("blue", false)), (2, 3));
        assert_eq!((map_side("red", true), map_side("blue", true)), (3, 2));
        assert_eq!((map_side("", false), map_side("", true)), (0, 0));
    }
}
