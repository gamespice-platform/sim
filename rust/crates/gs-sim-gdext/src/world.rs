//! `GSSimWorld`: every player's weapon turn and every shot of a server tick, in one call each.
//!
//! The players themselves stay where they are, in [`GSSimPlayerState`] and its motor: this class adds what each of
//! them carries, what they can be hit in, where they were ([`gs_sim_unlag::Rings`]) and the map's collision. The game
//! sends definitions and rules once ([`crate::world_read`] names every field), orders once a tick, and reads back rows
//! of what happened, for its own rules, stats, effects and HUD. What a script has to do itself comes back too: a weapon
//! whose action is a script ([method scripted]), a player whose body did not run ([method turns]) and a shot the native
//! walk cannot finish ([method shots]).

use std::collections::HashMap;

use godot::obj::GdRef;
use godot::prelude::*;
use gs_sim_arsenal::{Arsenal, Dropped, Event, Mode, Use};
use gs_sim_damage::{Damage, Group, GroupScales, Immunity};
use gs_sim_unlag::Rings;
use gs_sim_weapon::bullet::{EVENT_STRIDE, V3};
use gs_sim_weapon::{Frame, Rules as SpreadRules};
use gs_sim_world::{
    Blast, Claim, Field, History, Hurt, Lamp, MirrorWalls, Order, Player, Rig, Site, Surface,
    Target, Torch, World,
};

use crate::batch::GSSimMotorBatch;
use crate::player_state::GSSimPlayerState;
use crate::trace_mirror::GSSimTraceMirror;
use crate::world_hands::Asking;
use crate::world_read as read;

/// The motor's rows as the world asks for them: only of a player whose body ran this tick.
pub(crate) struct Bodies<'a>(pub(crate) GdRef<'a, GSSimMotorBatch>);

impl Site for Bodies<'_> {
    fn cols(&self, slot: usize) -> Option<&[f64]> {
        let row = self.0.keyed_slot(slot);
        if self.0.is_current(row) {
            self.0.resident_cols(row)
        } else {
            None
        }
    }
}

pub(crate) fn flag(on: bool) -> f64 {
    f64::from(on)
}

fn index(i: Option<usize>) -> f64 {
    i.map_or(-1.0, |i| i as f64)
}

pub(crate) fn named(code: f64) -> Option<usize> {
    (code >= 0.0).then_some(code as usize)
}

/// The kind number and up to three values of a weapon event.
fn event_row(e: &Event) -> [f64; 4] {
    match *e {
        Event::DryUsed(slot) => [0.0, slot as f64, 0.0, 0.0],
        Event::ReloadStarted(slot) => [1.0, slot as f64, 0.0, 0.0],
        Event::ReloadFinished(slot, rounds) => [2.0, slot as f64, rounds as f64, 0.0],
        Event::ChargeFull(slot) => [3.0, slot as f64, 0.0, 0.0],
        Event::Switched(from, to) => [4.0, from as f64, to as f64, 0.0],
        Event::FireMode(slot, mode) => [5.0, slot as f64, mode.code() as f64, 0.0],
        Event::Ammo(pool, count) => [6.0, f64::from(pool), count as f64, 0.0],
        Event::Carried => [7.0, 0.0, 0.0, 0.0],
    }
}

/// Players, weapons and shots of one match.
#[derive(GodotClass)]
#[class(base = RefCounted)]
pub struct GSSimWorld {
    pub(crate) world: World,
    pub(crate) rings: Rings,
    pub(crate) walls: MirrorWalls,
    pub(crate) state: Option<Gd<GSSimPlayerState>>,
    pub(crate) wall_barrel: Option<Callable>,
    pub(crate) lamp: Lamp,
    pub(crate) torches: HashMap<i64, Torch>,
    /// Weapon events of calls between two ticks, told with the next [method turns].
    asides: Vec<(usize, Event)>,
    pub(crate) tick: i64,
    #[cfg(feature = "objective")]
    pub(crate) objectives: Option<Gd<crate::objective::GSSimObjectives>>,
    #[cfg(feature = "objective")]
    pub(crate) participants: Vec<crate::world_objectives::Participant>,
}

#[godot_api]
impl IRefCounted for GSSimWorld {
    fn init(_base: Base<RefCounted>) -> Self {
        let mut world = World::default();
        world.combat.damage_scale = 1.0;
        Self {
            world,
            rings: Rings::new(1),
            walls: MirrorWalls::default(),
            state: None,
            wall_barrel: None,
            lamp: Lamp::default(),
            torches: HashMap::new(),
            asides: Vec::new(),
            tick: -1,
            #[cfg(feature = "objective")]
            objectives: None,
            #[cfg(feature = "objective")]
            participants: Vec::new(),
        }
    }
}

impl GSSimWorld {
    pub(crate) fn slot_of(&self, id: i64) -> Option<usize> {
        self.state.as_ref()?.bind().states().slot_of(id)
    }

    pub(crate) fn id_of(&self, slot: usize) -> i64 {
        let state = self.state.as_ref();
        state.map_or(-1, |s| s.bind().states().id(slot).unwrap_or(-1))
    }

    /// Runs `act` on the arsenal of player `id`; its events are told with the next tick's.
    fn with_arsenal<R>(
        &mut self,
        id: i64,
        act: impl FnOnce(&mut Arsenal, &[gs_sim_arsenal::Def], &mut Vec<Event>) -> R,
    ) -> Option<R> {
        let slot = self.slot_of(id)?;
        let defs = std::mem::take(&mut self.world.defs);
        let mut told = Vec::new();
        let out = self
            .world
            .player_mut(slot)
            .map(|p| act(&mut p.arsenal, &defs, &mut told));
        self.world.defs = defs;
        self.asides.extend(told.into_iter().map(|e| (slot, e)));
        out
    }

    pub(crate) fn target_mut(&mut self, slot: usize) -> &mut Option<Target> {
        let targets = &mut self.world.combat.targets;
        if targets.len() <= slot {
            targets.resize(slot + 1, None);
        }
        &mut targets[slot]
    }

    fn hurt_row(h: &Hurt, out: &mut Vec<f64>) {
        let d = &h.damage;
        let refused = d.refused.map_or(0.0, |r| f64::from(refused_code(r)));
        out.extend([
            index(h.shot),
            d.attacker as f64,
            d.victim as f64,
            d.amount,
            index(d.kind),
            f64::from(d.group.0),
            f64::from(d.point.x),
            f64::from(d.point.y),
            f64::from(d.point.z),
            f64::from(d.direction.x),
            f64::from(d.direction.y),
            f64::from(d.direction.z),
            d.distance,
            index(d.weapon),
            d.tick as f64,
            flag(d.critical),
            d.penetrated as f64,
            flag(d.wallbang),
            flag(d.ricochet),
            d.reflected_from as f64,
            refused,
            d.armour_absorbed,
            d.health_lost,
            flag(d.lethal),
            index(h.hitbox),
            flag(h.traded),
        ]);
    }
}

/// Why a damage was refused, as [method GSSimWorld.hurts] numbers it.
fn refused_code(r: gs_sim_damage::Refused) -> u8 {
    use gs_sim_damage::Refused as R;
    match r {
        R::NoType => 1,
        R::Immune => 2,
        R::SelfOff => 3,
        R::FriendlyOff => 4,
        R::BelowMinimum(_) => 5,
        R::ByGame => 6,
        R::NoHealth => 7,
        R::AlreadyDead => 8,
        R::Invulnerable => 9,
        R::SpawnProtected => 10,
    }
}

#[godot_api]
impl GSSimWorld {
    /// The API level: callers check it and say loudly what is missing.
    #[constant]
    const API: i64 = 8;
    /// Values per row of [method set_orders].
    #[constant]
    const ORDER_STRIDE: i64 = 10;
    /// Values per row of [method fired].
    #[constant]
    const FIRED_STRIDE: i64 = 44;
    /// Values per row of [method hurts].
    #[constant]
    const HURT_STRIDE: i64 = 26;
    /// Values per row of [method events].
    #[constant]
    const EVENT_STRIDE: i64 = 5;
    /// Values per row of [method marks].
    #[constant]
    const MARK_STRIDE: i64 = EVENT_STRIDE as i64 + 1;
    /// Values per row of [method flown].
    #[constant]
    const FLOWN_STRIDE: i64 = 13;
    /// Values per row of [method flying].
    #[constant]
    const FLYING_STRIDE: i64 = 12;
    /// Values per row of [method picked].
    #[constant]
    const PICKED_STRIDE: i64 = 5;
    /// Values per row of [method stomped].
    #[constant]
    const STOMPED_STRIDE: i64 = 7;

    /// The players this world runs. False when [param state] has no motor to read their bodies from.
    #[func]
    fn bind_players(&mut self, state: Gd<GSSimPlayerState>) -> bool {
        crate::calls::hit("GSSimWorld.bind_players");
        let ok = state.bind().motor.is_some();
        self.state = ok.then_some(state);
        ok
    }

    /// The map's collision, and which layers stop a shot and a line of sight. Again after a map change: the shapes are
    /// shared, moving ones are where `sync_dynamic` last put them, so a map with movers sends it every tick.
    #[func]
    fn set_walls(&mut self, mirror: Gd<GSSimTraceMirror>, shot_mask: i64, sight_mask: i64) {
        crate::calls::hit("GSSimWorld.set_walls");
        self.walls.mirror = Some(mirror.bind().mirror());
        self.walls.shot_mask = shot_mask as u32;
        self.walls.sight_mask = sight_mask as u32;
    }

    /// What the shapes are made of, rows of `[shape, material, resistance, ricochet, sheet, pane]`; shape -1 is every
    /// shape without a row. Replaces the rows held.
    #[func]
    fn set_surfaces(&mut self, rows: PackedFloat64Array) -> bool {
        crate::calls::hit("GSSimWorld.set_surfaces");
        let (rows, rest) = rows.as_slice().as_chunks::<6>();
        if !rest.is_empty() {
            return false;
        }
        self.walls.surfaces.clear();
        self.walls.plain = Surface::default();
        for r in rows {
            let made = Surface {
                material: r[1] as i64,
                resistance: r[2],
                ricochet: r[3] != 0.0,
                sheet: r[4],
                pane: r[5] != 0.0,
            };
            if r[0] < 0.0 {
                self.walls.plain = made;
            } else {
                self.walls.surfaces.insert(r[0] as u32, made);
            }
        }
        true
    }

    /// The weapons, in the order every other call numbers them. False, and the held ones kept, when one was not
    /// understood (the error names it). Only while nobody carries any; [method append_weapons] adds more later.
    #[func]
    fn set_weapons(&mut self, weapons: Array<VarDictionary>) -> bool {
        crate::calls::hit("GSSimWorld.set_weapons");
        let read: Option<Vec<_>> = weapons
            .iter_shared()
            .enumerate()
            .map(|(i, w)| read::weapon(&w, i))
            .collect();
        let Some(read) = read else {
            return false;
        };
        self.world.defs.clear();
        self.world.handling.clear();
        self.world.combat.resolver.weapons.clear();
        for (name, def, handling) in read {
            self.world.combat.resolver.weapons.push(name);
            self.world.defs.push(def);
            self.world.handling.push(handling);
        }
        true
    }

    /// The spread rules (empty = none), whether the arsenals track a crosshair cone, and the tick rate.
    #[func]
    fn set_spread(&mut self, rules: PackedFloat64Array, cone: bool, rate: i64) -> bool {
        crate::calls::hit("GSSimWorld.set_spread");
        let held = SpreadRules::from_row(rules.as_slice());
        let ok = held.is_some() || rules.is_empty();
        self.world.frame = Frame {
            rules: held,
            cone,
            rate,
        };
        ok
    }

    /// How a player's turn goes (`world_read::turn_rules`).
    #[func]
    fn set_turn_rules(&mut self, rules: VarDictionary) -> bool {
        crate::calls::hit("GSSimWorld.set_turn_rules");
        read::turn_rules(&rules)
            .map(|r| self.world.rules = r)
            .is_some()
    }

    /// How damage is settled: `world_read::damage_rules`, with `plain_type`, `damage_scale`, `lag_compensation` and
    /// `max_rewind` (ticks).
    #[func]
    fn set_damage_rules(&mut self, rules: VarDictionary) -> bool {
        crate::calls::hit("GSSimWorld.set_damage_rules");
        let mut r = read::Read::new(&rules);
        let held = read::damage_rules(&mut r);
        let plain = named(r.num("plain_type"));
        let scale = r.num("damage_scale");
        let compensated = r.flag("lag_compensation");
        let rewind = r.num("max_rewind");
        if !r.done("damage rules") {
            return false;
        }
        let combat = &mut self.world.combat;
        combat.resolver.rules = held;
        combat.plain_type = plain;
        combat.damage_scale = scale;
        combat.lag_compensation = compensated;
        combat.max_rewind = rewind;
        true
    }

    /// The damage types, in the order every other call numbers them, and the scale per hit group (by group number, a
    /// negative one keeps the standard scale).
    #[func]
    fn set_damage_types(
        &mut self,
        types: Array<VarDictionary>,
        groups: PackedFloat64Array,
    ) -> bool {
        crate::calls::hit("GSSimWorld.set_damage_types");
        let read: Option<Vec<_>> = types
            .iter_shared()
            .enumerate()
            .map(|(i, t)| read::damage_type(&t, i))
            .collect();
        let Some(read) = read else {
            return false;
        };
        let mut scales = GroupScales::default();
        for (i, scale) in groups.as_slice().iter().enumerate() {
            if *scale >= 0.0 {
                scales.set(Group(i as u16), *scale);
            }
        }
        self.world.combat.resolver.types = read;
        self.world.combat.resolver.groups = scales;
        true
    }

    /// How weapon [param weapon]'s rounds go through things (`GSSimShots.set_pen` rows, already scaled; empty = they
    /// do not), and whether they fly, which leaves them to the script.
    #[func]
    fn set_rounds(
        &mut self,
        weapon: i64,
        pen: PackedFloat64Array,
        zones: PackedFloat64Array,
        flying: bool,
    ) -> bool {
        crate::calls::hit("GSSimWorld.set_rounds");
        let Some(at) = usize::try_from(weapon)
            .ok()
            .filter(|w| *w < self.world.defs.len())
        else {
            return false;
        };
        let held = crate::shots::pen_of(pen.as_slice(), zones.as_slice());
        let ok = held.is_some() || pen.is_empty();
        let combat = &mut self.world.combat;
        combat.pens.resize(self.world.defs.len(), None);
        combat.flying.resize(self.world.defs.len(), false);
        combat.pens[at] = held;
        combat.flying[at] = flying;
        ok
    }

    /// The hitbox sets a player can wear, in `GSSimShots.set_boxes` rows (the box's group is the hit group's number),
    /// and per set its crouched height over the standing one.
    #[func]
    fn set_rigs(
        &mut self,
        sets: PackedFloat64Array,
        boxes: PackedFloat64Array,
        crouch: PackedFloat64Array,
    ) -> bool {
        crate::calls::hit("GSSimWorld.set_rigs");
        let Some((rests, costs)) = crate::shots::sets_of(sets.as_slice(), boxes.as_slice()) else {
            return false;
        };
        if rests.len() != crouch.len() {
            return false;
        }
        let ratios = crouch.as_slice().iter();
        self.world.combat.rigs = rests
            .into_iter()
            .zip(costs)
            .zip(ratios)
            .map(|((rest, costs), ratio)| Rig {
                rest,
                groups: costs.iter().map(|c| Group(c.group as u16)).collect(),
                costs,
                crouch_ratio: *ratio,
            })
            .collect();
        true
    }

    /// Player [param id] carries weapons from now on, under [param rules] (`world_read::arsenal_rules`), none yet.
    /// False when the player is not in the bound state or a rule was not understood.
    #[func]
    fn add_player(&mut self, id: i64, rules: VarDictionary) -> bool {
        crate::calls::hit("GSSimWorld.add_player");
        let (Some(slot), Some(rules)) = (self.slot_of(id), read::arsenal_rules(&rules)) else {
            return false;
        };
        self.world.put(slot, Player::new(id, Arsenal::new(rules)));
        true
    }

    /// Forgets player [param id]. Before the player leaves the bound state, whose slot is used again.
    #[func]
    fn remove_player(&mut self, id: i64) -> bool {
        crate::calls::hit("GSSimWorld.remove_player");
        self.rings.forget(id);
        let Some(slot) = self.slot_of(id) else {
            return false;
        };
        if let Some(t) = self.world.combat.targets.get_mut(slot) {
            *t = None;
        }
        self.asides.retain(|(s, _)| *s != slot);
        self.world.remove(slot).is_some()
    }

    /// Player [param id] can be hit from now on, in set [param rig] of [method set_rigs]; also on a respawn. [param
    /// guard] is `world_read::vitals`, [param immune] the damage types it does not feel (-1 = all).
    #[func]
    fn set_target(
        &mut self,
        id: i64,
        rig: i64,
        guard: VarDictionary,
        immune: PackedInt64Array,
    ) -> bool {
        crate::calls::hit("GSSimWorld.set_target");
        let (Some(slot), Some(guard)) = (self.slot_of(id), read::vitals(&guard)) else {
            return false;
        };
        let Some(rig) = usize::try_from(rig)
            .ok()
            .filter(|r| *r < self.world.combat.rigs.len())
        else {
            return false;
        };
        let types = immune.as_slice();
        *self.target_mut(slot) = Some(Target {
            rig,
            claim: Claim::default(),
            died: None,
            immunity: Immunity {
                all: types.contains(&-1),
                types: types
                    .iter()
                    .filter_map(|t| usize::try_from(*t).ok())
                    .collect(),
            },
            guard,
        });
        true
    }

    /// The weapon slots player [param id] may fire from right now; empty = all.
    #[func]
    fn set_allowed(&mut self, id: i64, slots: PackedInt64Array) -> bool {
        crate::calls::hit("GSSimWorld.set_allowed");
        let slot = self.slot_of(id);
        let player = slot.and_then(|s| self.world.player_mut(s));
        player
            .map(|p| p.allowed = slots.as_slice().to_vec())
            .is_some()
    }

    /// The tick's commands, rows of `[player, buttons, weapon slot, sprinting, has late aim, late yaw, late pitch, ticks
    /// the late aim is behind, claimed tick or -1, claimed lag or -1]`. A player without a row keeps the last one.
    /// Returns the ids nobody here is known by.
    #[func]
    fn set_orders(&mut self, rows: PackedFloat64Array) -> PackedInt64Array {
        crate::calls::hit("GSSimWorld.set_orders");
        let mut unknown = PackedInt64Array::new();
        for r in rows.as_slice().as_chunks::<10>().0 {
            let id = r[0] as i64;
            let slot = self.slot_of(id);
            let Some((slot, p)) = slot.and_then(|s| Some((s, self.world.player_mut(s)?))) else {
                unknown.push(id);
                continue;
            };
            p.order = Order {
                buttons: r[1] as i64,
                slot: r[2] as i64,
                sprinting: r[3] != 0.0,
            };
            p.late_aim = (r[4] != 0.0).then_some((r[5], r[6]));
            p.late_behind = r[7] as i64;
            if let Some(Some(t)) = self.world.combat.targets.get_mut(slot) {
                t.claim = Claim {
                    base: r[8] as i64,
                    lag: r[9],
                };
            }
        }
        unknown
    }

    /// Every player's weapon turn of tick [param tick], after everybody has moved. Returns the players with a weapon
    /// whose body has no row for this tick: they had no turn, and the script owes them one.
    #[func]
    fn turns(&mut self, tick: i64, delta: f64) -> PackedInt64Array {
        crate::calls::hit("GSSimWorld.turns");
        let mut owed = PackedInt64Array::new();
        self.tick = tick;
        let combat = &mut self.world.combat;
        combat.hurts.clear();
        combat.marks.clear();
        combat.refused.clear();
        let systems = &mut self.world.systems;
        systems.projectiles.flown.clear();
        systems.pickups.picked.clear();
        systems.stomped.clear();
        let Some(mut state) = self.state.clone() else {
            return owed;
        };
        let Some(motor) = state.bind().motor.clone() else {
            return owed;
        };
        let mut ids = Vec::new();
        if self.wall_barrel.is_some() {
            let table = state.bind();
            for &slot in table.states.roster() {
                ids.resize(ids.len().max(slot + 1), -1);
                ids[slot] = table.states.id(slot).unwrap_or(-1);
            }
        }
        let site = Asking {
            bodies: Bodies(motor.bind()),
            ask: self.wall_barrel.clone(),
            ids,
        };
        let mut table = state.bind_mut();
        for &slot in table.states.roster() {
            if self.world.player(slot).is_some_and(|p| !p.sits_out) && site.cols(slot).is_none() {
                owed.push(table.states.id(slot).unwrap_or(-1));
            }
        }
        self.world.turns(&mut table.states, &site, tick, delta);
        let mut told = std::mem::take(&mut self.asides);
        told.append(&mut self.world.events);
        self.world.events = told;
        owed
    }

    /// What the shots of the last [method turns] hit and what it cost, from shot [param from] on. Returns the shot the
    /// script has to resolve (nothing of it was changed; call again from the next one), -1 when all are done.
    #[func]
    fn shots(&mut self, from: i64) -> i64 {
        crate::calls::hit("GSSimWorld.shots");
        let Some(mut state) = self.state.clone() else {
            return -1;
        };
        let Some(motor) = state.bind().motor.clone() else {
            return -1;
        };
        let bodies = Bodies(motor.bind());
        let mut table = state.bind_mut();
        let mut field = Field {
            site: &bodies,
            shown: &History,
            rings: &self.rings,
            walls: &mut self.walls,
            tick: self.tick,
        };
        self.world
            .shots(from.max(0) as usize, &mut table.states, &mut field)
            .map_or(-1, |i| i as i64)
    }

    /// Remembers where everybody is on tick [param tick], for shots fired by players who saw it later. A step longer
    /// than [param cut] is a teleport and forgets what was before. Returns the players without a row for this tick.
    #[func]
    fn record(&mut self, tick: i64, cut: f64) -> PackedInt64Array {
        crate::calls::hit("GSSimWorld.record");
        let mut owed = PackedInt64Array::new();
        let Some(state) = self.state.clone() else {
            return owed;
        };
        state.bind().each_current(|s, current| {
            if current && tick >= 0 {
                let feet = s.position.map(|v| v as f32);
                self.rings.record(tick, s.id, feet, s.crouch as f32, cut);
            } else {
                owed.push(s.id);
            }
        });
        owed
    }

    /// The same for one player the last [method record] returned.
    #[func]
    fn record_one(&mut self, tick: i64, id: i64, feet: Vector3, crouch: f64, cut: f64) {
        crate::calls::hit("GSSimWorld.record_one");
        let feet = [feet.x, feet.y, feet.z];
        self.rings.record(tick, id, feet, crouch as f32, cut);
    }

    /// How many ticks [method record] keeps.
    #[func]
    fn set_history(&mut self, ticks: i64) {
        crate::calls::hit("GSSimWorld.set_history");
        self.rings.set_len(ticks.max(1) as usize);
    }

    /// One damage that is no shot (a hurt volume, a fall, a game rule), settled and applied like one. [param weapon] and
    /// [param kind] are numbers of [method set_weapons] and [method set_damage_types], -1 = none. Its row is among
    /// [method hurts]; returns the health it took.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn hurt(
        &mut self,
        attacker: i64,
        victim: i64,
        amount: f64,
        kind: i64,
        weapon: i64,
        point: Vector3,
        direction: Vector3,
        ignores_teams: bool,
    ) -> f64 {
        crate::calls::hit("GSSimWorld.hurt");
        let Some(mut state) = self.state.clone() else {
            return 0.0;
        };
        let mut damage = Damage::new(attacker, victim, amount, usize::try_from(kind).ok());
        damage.weapon = usize::try_from(weapon).ok();
        damage.point = crate::weapon::vec3(point);
        damage.direction = crate::weapon::vec3(direction);
        damage.ignores_teams = ignores_teams;
        damage.tick = self.tick;
        let mut table = state.bind_mut();
        self.world
            .combat
            .hurt(&mut table.states, damage)
            .health_lost
    }

    /// A blast at [param centre]: everybody within [param radius] in sight of it, by distance. Its rows are among
    /// [method hurts].
    #[func]
    fn explode(&mut self, centre: Vector3, radius: f64, amount: f64, attacker: i64, kind: i64) {
        crate::calls::hit("GSSimWorld.explode");
        let Some(mut state) = self.state.clone() else {
            return;
        };
        let Some(motor) = state.bind().motor.clone() else {
            return;
        };
        let bodies = Bodies(motor.bind());
        let mut table = state.bind_mut();
        let mut field = Field {
            site: &bodies,
            shown: &History,
            rings: &self.rings,
            walls: &mut self.walls,
            tick: self.tick,
        };
        let centre: V3 = [centre.x, centre.y, centre.z];
        let blast = Blast {
            centre,
            radius,
            amount,
            attacker,
            kind: usize::try_from(kind).ok(),
        };
        self.world
            .combat
            .explode(&mut table.states, &mut field, &blast);
    }

    /// Rows of what was fired in the last [method turns]: `[player, kind, weapon, slot, index, tick, origin 3,
    /// direction 3, damage, damage type, range, spread, shown spread, splash radius, splash damage, splash type, splash
    /// hurts owner, recoil pitch, recoil yaw, recoil recovery, recoil signed, first ray, ray after the last, sights,
    /// quickscope, ticks behind, projectile, spawn origin 3, spawn velocity 3, gravity scale, radius, life ticks, fuse
    /// ticks, cooked ticks, cooked off, charge]`.
    #[func]
    fn fired(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimWorld.fired");
        let mut out: Vec<f64> = Vec::with_capacity(self.world.fired.len() * 44);
        for f in &self.world.fired {
            let u: &Use = &f.used;
            let s = &u.spawn;
            out.extend([
                self.id_of(f.player) as f64,
                u.kind as i64 as f64,
                u.def as f64,
                u.slot as f64,
                u.index as f64,
                u.tick as f64,
                f64::from(u.origin.x),
                f64::from(u.origin.y),
                f64::from(u.origin.z),
                f64::from(u.direction.x),
                f64::from(u.direction.y),
                f64::from(u.direction.z),
                u.damage,
                f64::from(u.damage_type),
                u.max_range,
                u.spread,
                u.shown,
                u.splash_radius,
                u.splash_damage,
                f64::from(u.splash_type),
                flag(u.splash_hurts_owner),
                f64::from(u.recoil.0),
                f64::from(u.recoil.1),
                u.recoil_recovery,
                flag(u.recoil_signed),
                f.rays.0 as f64,
                f.rays.1 as f64,
                f.sights,
                flag(f.quickscope),
                f.behind as f64,
                f64::from(s.projectile),
                f64::from(s.origin.x),
                f64::from(s.origin.y),
                f64::from(s.origin.z),
                f64::from(s.velocity.x),
                f64::from(s.velocity.y),
                f64::from(s.velocity.z),
                s.gravity_scale,
                s.radius,
                s.life_ticks as f64,
                s.fuse_ticks as f64,
                s.cooked_ticks as f64,
                flag(s.cooked_off),
                s.charge,
            ]);
        }
        PackedFloat64Array::from(out)
    }

    /// The pellets' directions, which [method fired] rows point into.
    #[func]
    fn rays(&self) -> PackedVector3Array {
        crate::calls::hit("GSSimWorld.rays");
        self.world
            .rays
            .iter()
            .map(|v| Vector3::new(v.x, v.y, v.z))
            .collect()
    }

    /// Rows of the damage since the last [method turns], refused or not: `[shot or -1, attacker, victim, amount, type,
    /// hit group, point 3, direction 3, distance, weapon, tick, critical, bodies passed, through a wall, ricochet,
    /// reflected from, refused (0 = not), armour lost, health lost, lethal, hitbox or -1, traded]`.
    #[func]
    fn hurts(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimWorld.hurts");
        let mut out = Vec::new();
        for h in &self.world.combat.hurts {
            Self::hurt_row(h, &mut out);
        }
        PackedFloat64Array::from(out)
    }

    /// What the pellets did on their way, for effects: the shot, then a `GSSimShots` event row.
    #[func]
    fn marks(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimWorld.marks");
        let mut out = Vec::new();
        for (shot, pellet, event) in &self.world.combat.marks {
            out.push(*shot as f64);
            event.write(*pellet, &mut out);
        }
        PackedFloat64Array::from(out)
    }

    /// The shots of the last [method shots] whose shooter had died before them.
    #[func]
    fn refused(&self) -> PackedInt64Array {
        crate::calls::hit("GSSimWorld.refused");
        let shots = self.world.combat.refused.iter();
        shots.map(|s| *s as i64).collect()
    }

    /// Rows of what happened to the weapons up to the last [method turns]: `[player, kind, values 3]`. Kinds: 0 fired
    /// dry (slot), 1 reload started (slot), 2 reload finished (slot, rounds), 3 charge full (slot), 4 switched (from,
    /// to), 5 fire mode (slot, mode), 6 ammunition (pool, count), 7 what is carried changed.
    #[func]
    fn events(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimWorld.events");
        let mut out = Vec::with_capacity(self.world.events.len() * 5);
        for (slot, event) in &self.world.events {
            out.push(self.id_of(*slot) as f64);
            out.extend(event_row(event));
        }
        PackedFloat64Array::from(out)
    }

    /// The players whose weapon in hand is a script's to run this tick, and which weapon: `[player, weapon, ...]`.
    #[func]
    fn scripted(&self) -> PackedInt64Array {
        crate::calls::hit("GSSimWorld.scripted");
        let turns = self.world.scripted.iter();
        turns
            .flat_map(|(slot, def)| [self.id_of(*slot), *def as i64])
            .collect()
    }

    /// Weapon [param weapon] into player [param id]'s hands' slot, with its rounds when [param full]. 0 = taken, 1 = no
    /// such player or weapon, 2 = no room in its slot, 3 = too heavy.
    #[func]
    fn give(&mut self, id: i64, weapon: i64, full: bool) -> i64 {
        crate::calls::hit("GSSimWorld.give");
        let Ok(weapon) = usize::try_from(weapon) else {
            return 1;
        };
        let given = self.with_arsenal(id, |a, defs, told| a.give(defs, weapon, full, told));
        match given {
            None | Some(Err(gs_sim_arsenal::Refused::Unknown)) => 1,
            Some(Ok(())) => 0,
            Some(Err(gs_sim_arsenal::Refused::Slot)) => 2,
            Some(Err(gs_sim_arsenal::Refused::Heavy)) => 3,
        }
    }

    /// Takes what is in slot [param number].
    #[func]
    fn take(&mut self, id: i64, number: i64) -> bool {
        crate::calls::hit("GSSimWorld.take");
        self.with_arsenal(id, |a, _, told| a.take(number, told))
            .unwrap_or(false)
    }

    #[func]
    fn take_all(&mut self, id: i64) -> bool {
        crate::calls::hit("GSSimWorld.take_all");
        self.with_arsenal(id, |a, _, told| a.clear(told)).is_some()
    }

    /// Rounds into pool [param pool]; returns how many fitted.
    #[func]
    fn add_ammo(&mut self, id: i64, pool: i64, amount: i64) -> i64 {
        crate::calls::hit("GSSimWorld.add_ammo");
        self.with_arsenal(id, |a, _, told| a.add_ammo(pool as i32, amount, told))
            .unwrap_or(0)
    }

    #[func]
    fn set_ammo_cap(&mut self, id: i64, pool: i64, cap: i64) -> bool {
        crate::calls::hit("GSSimWorld.set_ammo_cap");
        self.with_arsenal(id, |a, _, _| a.pools.set_cap(pool as i32, cap))
            .is_some()
    }

    /// No weapon turn while true (a freeze, a menu, a dead player).
    #[func]
    fn set_disabled(&mut self, id: i64, disabled: bool) -> bool {
        crate::calls::hit("GSSimWorld.set_disabled");
        self.with_arsenal(id, |a, _, _| a.disabled = disabled)
            .is_some()
    }

    /// Slot [param number] into the hands at once, no switch time.
    #[func]
    fn equip(&mut self, id: i64, number: i64) -> bool {
        crate::calls::hit("GSSimWorld.equip");
        self.with_arsenal(id, |a, _, told| a.equip(number, told))
            .unwrap_or(false)
    }

    /// Starts a switch to slot [param number], as a player's own.
    #[func]
    fn select(&mut self, id: i64, number: i64) -> bool {
        crate::calls::hit("GSSimWorld.select");
        let tick = self.tick;
        self.with_arsenal(id, |a, defs, _| a.select(defs, number, tick))
            .unwrap_or(false)
    }

    #[func]
    fn set_fire_mode(&mut self, id: i64, mode: i64) -> bool {
        crate::calls::hit("GSSimWorld.set_fire_mode");
        let Some(mode) = Mode::of(mode) else {
            return false;
        };
        self.with_arsenal(id, |a, defs, told| a.set_fire_mode(defs, mode, told))
            .unwrap_or(false)
    }

    /// What is in slot [param number], out of the player's hands: `[weapon, magazine, reserve, fire mode]`, empty when
    /// there was nothing.
    #[func]
    fn drop_slot(&mut self, id: i64, number: i64) -> PackedInt64Array {
        crate::calls::hit("GSSimWorld.drop_slot");
        let dropped = self.with_arsenal(id, |a, defs, told| a.drop_slot(defs, number, told));
        dropped
            .flatten()
            .map(|d| PackedInt64Array::from([d.def as i64, d.magazine, d.reserve, d.mode]))
            .unwrap_or_default()
    }

    /// The rounds and fire mode of a dropped weapon ([method drop_slot]'s row) into the one just given.
    #[func]
    fn apply_dropped(&mut self, id: i64, row: PackedInt64Array) -> bool {
        crate::calls::hit("GSSimWorld.apply_dropped");
        let &[def, magazine, reserve, mode] = row.as_slice() else {
            return false;
        };
        let Ok(def) = usize::try_from(def) else {
            return false;
        };
        let from = Dropped {
            def,
            magazine,
            reserve,
            mode,
        };
        self.with_arsenal(id, |a, defs, told| a.apply_dropped(defs, &from, told))
            .is_some()
    }

    /// What player [param id] carries, rows of `[slot, weapon, magazine, reserve, fire mode]`.
    #[func]
    fn carried(&self, id: i64) -> PackedInt64Array {
        crate::calls::hit("GSSimWorld.carried");
        let mut out = PackedInt64Array::new();
        let Some(p) = self.slot_of(id).and_then(|s| self.world.player(s)) else {
            return out;
        };
        for (number, held) in p.arsenal.carried() {
            let pool = self.world.defs.get(held.def).map_or(-1, |d| d.ammo);
            for v in [
                number,
                held.def as i64,
                held.magazine,
                p.arsenal.pools.count(pool),
                held.mode,
            ] {
                out.push(v);
            }
        }
        out
    }

    /// What a HUD, a figure and the net code ask of player [param id]: `[slot in hand, switching, reloading, sights,
    /// sights' speed factor, shots fired so far, kind of the last]`; empty for nobody.
    #[func]
    fn hands(&self, id: i64) -> PackedFloat64Array {
        crate::calls::hit("GSSimWorld.hands");
        let Some(p) = self.slot_of(id).and_then(|s| self.world.player(s)) else {
            return PackedFloat64Array::new();
        };
        PackedFloat64Array::from([
            p.arsenal.current() as f64,
            flag(p.arsenal.is_switching()),
            flag(p.arsenal.is_reloading()),
            p.ads_progress,
            p.ads_move,
            p.fire_seq as f64,
            p.fire_kind as f64,
        ])
    }
}
