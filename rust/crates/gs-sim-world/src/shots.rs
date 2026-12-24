//! What the uses of a tick hit, once everyone has moved: `GSCombatManager.resolve_shot` over the player table.
//!
//! [`World::shots`] walks [`World::fired`] in order. For each it puts the other bodies back where the shooter saw
//! them, walks every pellet, adds the splash, puts the bodies back and only then applies the damage, so a shot sees
//! who the shots before it killed. A shot the script must resolve (a breakable pane in its way, a simulated bullet)
//! changes nothing here: its index is returned, the caller resolves it in script and calls again from the next.

use crate::game::Game;
use crate::guests::Guest;
use crate::turn::{Fired, Site, World};
use crate::walls::Walls;
use gs_sim_arsenal::Kind;
use gs_sim_damage::{
    Damage, Group, Immunity, Refused, Resolver, Sides, Vitals, blast_at, splash_at,
};
use gs_sim_math::Vec3;
use gs_sim_players::state::{ALIVE, States, TEAM};
use gs_sim_unlag::Rings;
use gs_sim_weapon::bullet::{
    BoxInfo, Event, Found, HitSet, Pen, V3, WorldHit, WorldTrace, Xform, distance, trace_ray, walk,
};
use gs_sim_weapon::rig::{SetRest, fit_boxes, set_closest, set_contains, set_overlaps};

/// The motor's crouch column (`GSFpsStateColumns`).
const CROUCH: usize = 30;

/// Where a shooter's screen showed the others.
pub trait Shown {
    /// The feet of `player` as `shooter` was shown them at `view`; `None` = ask the history.
    fn feet(&self, _player: i64, _shooter: i64, _view: f64) -> Option<V3> {
        None
    }

    /// The same for the crouch, 0 to 1; below 0 = ask the history.
    fn crouch(&self, _player: i64, _shooter: i64, _view: f64) -> f64 {
        -1.0
    }
}

/// Nobody kept what was shown: the history answers.
#[derive(Clone, Copy, Debug, Default)]
pub struct History;

impl Shown for History {}

/// The hitboxes one kind of body wears.
#[derive(Clone, Debug)]
pub struct Rig {
    pub rest: SetRest,
    /// Per box: its hit group.
    pub groups: Vec<Group>,
    /// Per box: which body cost of a round's penetration it takes.
    pub costs: Vec<BoxInfo>,
    /// Crouched height over standing height.
    pub crouch_ratio: f64,
}

/// What a player's command claims about when it was fired.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Claim {
    /// The tick the command was made for, below 0 = this one.
    pub base: i64,
    /// How far behind the player saw the others, in ticks; below 0 = unknown, nobody is moved back.
    pub lag: f64,
}

impl Default for Claim {
    fn default() -> Self {
        Self {
            base: -1,
            lag: -1.0,
        }
    }
}

/// What a player is to the shots of others.
#[derive(Clone, Debug, Default)]
pub struct Target {
    /// Index into [`Combat::rigs`].
    pub rig: usize,
    pub claim: Claim,
    /// The tick the player died on, for shots fired before it.
    pub died: Option<i64>,
    pub immunity: Immunity,
    /// Everything of the player's health the player table has no column for.
    pub guard: Vitals,
    /// [`Target::guard`] is the script's own since the target was made ([`Combat::stale`]).
    pub told: bool,
}

/// One damage a shot, a blast or the map did, refused or not.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hurt {
    /// Index into [`World::fired`]; `None` for anything but a shot.
    pub shot: Option<usize>,
    pub damage: Damage,
    /// The hit box, for a body the shot itself met.
    pub hitbox: Option<usize>,
    /// Refused only because the victim had died after the shot was fired.
    pub traded: bool,
}

/// The rules and tables of a tick's shots, and what came of them.
#[derive(Clone, Debug, Default)]
pub struct Combat {
    pub resolver: Resolver,
    /// The type of a damage that names none.
    pub plain_type: Option<usize>,
    pub damage_scale: f64,
    pub lag_compensation: bool,
    /// The furthest a shot is moved back, in ticks.
    pub max_rewind: f64,
    pub rigs: Vec<Rig>,
    /// By weapon definition: how its rounds go through things, already scaled.
    pub pens: Vec<Option<Pen>>,
    /// By weapon definition: its rounds fly, which the script does.
    pub flying: Vec<bool>,
    /// The game's say over each damage.
    pub game: Game,
    /// By slot in the player table.
    pub targets: Vec<Option<Target>>,
    /// The bodies without a row in the player table.
    pub guests: Vec<Guest>,
    /// In the order it happened, until the caller clears it.
    pub hurts: Vec<Hurt>,
    /// What the pellets did on their way: shot, pellet, event. For effects only.
    pub marks: Vec<(usize, usize, Event)>,
    /// Shots of a shooter who had died by then.
    pub refused: Vec<usize>,
    bodies: Vec<Body>,
    sets: Vec<HitSet>,
    costs: Vec<Vec<BoxInfo>>,
    skip: Vec<bool>,
    left: Vec<bool>,
    walked: Vec<Event>,
    pending: Vec<Hurt>,
}

/// Where what a body is comes from.
#[derive(Clone, Copy, Debug)]
enum Seat {
    /// A slot of the player table.
    Player(usize),
    /// An index into [`Combat::guests`].
    Guest(usize),
}

/// One player or guest as a target for the shot at hand.
#[derive(Clone, Copy, Debug)]
struct Body {
    seat: Seat,
    entity: i64,
    rig: usize,
    global: Xform,
    fit: f64,
}

/// Everything around the players a tick's shots ask.
pub struct Field<'a, S, P, W> {
    pub site: &'a S,
    pub shown: &'a P,
    pub rings: &'a Rings,
    pub walls: &'a mut W,
    pub tick: i64,
}

/// Teams and immunities, off the player table and the guests.
struct Table<'a> {
    states: &'a States,
    targets: &'a [Option<Target>],
    guests: &'a [Guest],
}

impl Table<'_> {
    fn guest(&self, entity: i64) -> Option<&Guest> {
        self.guests.iter().find(|g| g.entity == entity)
    }
}

impl Sides for Table<'_> {
    fn team_of(&self, entity: i64) -> i64 {
        let Some(slot) = self.states.slot_of(entity) else {
            return self.guest(entity).map_or(0, |g| g.team);
        };
        self.states.cols(slot).map_or(0, |c| c[TEAM] as i64)
    }

    fn immunity(&self, entity: i64) -> Option<&Immunity> {
        let Some(slot) = self.states.slot_of(entity) else {
            return self.guest(entity).map(|g| &g.target.immunity);
        };
        self.targets.get(slot)?.as_ref().map(|t| &t.immunity)
    }
}

/// The walls, and the bodies whose boxes nobody has needed yet.
struct Scene<'a, W> {
    walls: &'a mut W,
    bodies: &'a [Body],
    rigs: &'a [Rig],
}

impl<W: Walls> WorldTrace for Scene<'_, W> {
    fn ray(&mut self, from: V3, dir: V3, max: f64) -> Option<WorldHit> {
        self.walls.ray(from, dir, max)
    }

    fn resolve(&mut self, index: usize, set: &mut HitSet) {
        fit(self.bodies, self.rigs, index, set);
    }
}

fn fit(bodies: &[Body], rigs: &[Rig], index: usize, set: &mut HitSet) {
    if set.pending {
        let body = &bodies[index];
        fit_boxes(&rigs[body.rig].rest, &body.global, body.fit, &mut set.boxes);
        set.pending = false;
    }
}

pub(crate) fn v3(v: Vec3) -> V3 {
    [v.x, v.y, v.z]
}

pub(crate) fn vec(v: V3) -> Vec3 {
    Vec3::new(v[0], v[1], v[2])
}

/// Where a body stands when nothing is moved back.
fn standing(cols: &[f64]) -> (V3, f64) {
    (
        [cols[0] as f32, cols[1] as f32, cols[2] as f32],
        cols[CROUCH],
    )
}

impl Combat {
    pub(crate) fn target(&self, slot: usize) -> Option<&Target> {
        self.targets.get(slot)?.as_ref()
    }

    /// Makes room for the players and guests there are and asks what each of their boxes costs a round.
    pub(crate) fn gather(&mut self, states: &States) {
        self.bodies.clear();
        self.costs.clear();
        for &slot in states.roster() {
            let Some(target) = self.targets.get(slot).and_then(Option::as_ref) else {
                continue;
            };
            let (Some(rig), Some(entity)) = (self.rigs.get(target.rig), states.id(slot)) else {
                continue;
            };
            self.bodies.push(Body {
                seat: Seat::Player(slot),
                entity,
                rig: target.rig,
                global: Xform::IDENTITY,
                fit: -1.0,
            });
            self.costs.push(rig.costs.clone());
        }
        for (index, guest) in self.guests.iter().enumerate() {
            let Some(rig) = self.rigs.get(guest.target.rig) else {
                continue;
            };
            if states.slot_of(guest.entity).is_some() {
                continue;
            }
            self.bodies.push(Body {
                seat: Seat::Guest(index),
                entity: guest.entity,
                rig: guest.target.rig,
                global: guest.global,
                fit: 1.0,
            });
            self.costs.push(rig.costs.clone());
        }
        self.sets.resize_with(self.bodies.len(), HitSet::default);
    }

    /// Stands every body where `view` = (shooter, tick) saw it, or where it is now.
    pub(crate) fn pose<S: Site, P: Shown, W>(
        &mut self,
        states: &States,
        field: &Field<'_, S, P, W>,
        view: Option<(i64, f64)>,
    ) {
        for (body, set) in self.bodies.iter_mut().zip(&mut self.sets) {
            let rig = &self.rigs[body.rig];
            set.entity = body.entity;
            set.boxes.clear();
            let slot = match body.seat {
                Seat::Player(slot) => slot,
                Seat::Guest(index) => {
                    set.enabled = self.guests[index].stands();
                    set.pending = set.enabled;
                    set.centre = body.global.xform(rig.rest.bounds_offset);
                    set.radius = rig.rest.bounds_radius;
                    continue;
                }
            };
            let alive = states.cols(slot).is_some_and(|c| c[ALIVE] != 0.0);
            let died = self.targets[slot].as_ref().and_then(|t| t.died);
            set.enabled = alive;
            set.pending = true;
            let Some(cols) = field.site.cols(slot) else {
                set.enabled = false;
                set.pending = false;
                continue;
            };
            let (mut feet, mut crouch) = standing(cols);
            if let Some((shooter, at)) = view
                && shooter != body.entity
                && (alive || died.is_some_and(|d| d as f64 >= at))
                && let Some(seen) = field
                    .shown
                    .feet(body.entity, shooter, at)
                    .or_else(|| field.rings.position_at(body.entity, at))
            {
                feet = seen;
                set.enabled = true;
                let mut then = field.shown.crouch(body.entity, shooter, at);
                if then < 0.0 {
                    then = field.rings.crouch_at(body.entity, at);
                }
                if then >= 0.0 {
                    crouch = then;
                }
            }
            set.pending = set.enabled;
            body.fit = 1.0 + (rig.crouch_ratio - 1.0) * crouch.clamp(0.0, 1.0);
            body.global = field.site.root(slot, feet).mul(&rig.rest.local);
            set.centre = body.global.xform(rig.rest.bounds_offset);
            set.radius = rig.rest.bounds_radius;
        }
    }

    /// Bodies the shot never sees: the shooter, and team mates as the rules have it.
    fn leave_out(&mut self, states: &States, shooter: i64, muzzle: V3) {
        let rules = &self.resolver.rules;
        let table = Table {
            states,
            targets: &self.targets,
            guests: &self.guests,
        };
        self.left.clear();
        for (index, body) in self.bodies.iter().enumerate() {
            let set = &mut self.sets[index];
            let out = body.entity == shooter
                || ((rules.pass_through_team_mates || rules.pass_through_team_mate_at_muzzle)
                    && set.enabled
                    && Resolver::are_team_mates(&table, shooter, body.entity)
                    && (rules.pass_through_team_mates
                        || (f64::from(distance(set.centre, muzzle)) <= set.radius && {
                            fit(&self.bodies, &self.rigs, index, set);
                            set_contains(set, muzzle)
                        })));
            self.left.push(out);
        }
    }

    /// The bodies a sphere reaches with a clear line from its centre: set, point, distance, nearest first.
    fn reached<W: Walls>(
        &mut self,
        walls: &mut W,
        centre: V3,
        radius: f64,
    ) -> Vec<(usize, V3, f64)> {
        let mut out: Vec<(usize, V3, f64)> = Vec::new();
        for index in 0..self.sets.len() {
            let set = &mut self.sets[index];
            if !set.enabled || f64::from(distance(set.centre, centre)) > set.radius + radius {
                continue;
            }
            fit(&self.bodies, &self.rigs, index, set);
            if !set_overlaps(set, centre, radius) {
                continue;
            }
            let point = set_closest(set, centre);
            if !walls.clear(centre, point) {
                continue;
            }
            let away = f64::from(distance(centre, point));
            let at = out.iter().position(|o| o.2 > away).unwrap_or(out.len());
            out.insert(at, (index, point, away));
        }
        out
    }

    fn resolved(&self, states: &States, mut damage: Damage) -> Damage {
        damage.kind = damage.kind.or(self.plain_type);
        let sides = Table {
            states,
            targets: &self.targets,
            guests: &self.guests,
        };
        self.resolver.before_adjust(&sides, &mut damage);
        self.game.adjust(&mut damage);
        self.resolver.after_adjust(&mut damage);
        damage
    }

    /// Applies one resolved damage to its victim's row, or to the guest it is.
    fn land(&mut self, states: &mut States, damage: &mut Damage, fired: i64) {
        if damage.refused.is_some() {
            return;
        }
        let Some(slot) = states.slot_of(damage.victim) else {
            self.land_on_guest(damage, fired);
            return;
        };
        let Some(body) = self.guard(states, slot) else {
            damage.refuse(Refused::NoHealth);
            return;
        };
        let mut body = body;
        body.apply(damage, damage.kind.and_then(|k| self.resolver.types.get(k)));
        if damage.refused.is_some() {
            return;
        }
        if damage.lethal
            && let Some(target) = self.target_mut(slot)
        {
            target.died = Some(fired);
        }
        self.keep(states, slot, body);
    }

    fn target_mut(&mut self, slot: usize) -> Option<&mut Target> {
        self.targets.get_mut(slot)?.as_mut()
    }

    /// A player's vitals with what the table says of them now.
    fn guard(&self, states: &States, slot: usize) -> Option<Vitals> {
        let mut body = self.target(slot)?.guard;
        let cols = states.cols(slot)?;
        body.alive = cols[ALIVE] != 0.0;
        body.health = cols[ALIVE + 1];
        body.max_health = cols[ALIVE + 2];
        body.armour = cols[ALIVE + 3];
        body.last_damage_tick = cols[ALIVE + 4] as i64;
        Some(body)
    }

    /// Writes vitals back to the table.
    fn keep(&mut self, states: &mut States, slot: usize, body: Vitals) {
        let row = [
            f64::from(u8::from(body.alive)),
            body.health,
            body.max_health,
            body.armour,
            body.last_damage_tick as f64,
        ];
        states.set(slot, ALIVE, &row);
        if let Some(target) = self.target_mut(slot) {
            target.guard = body;
        }
    }

    /// Heals the player in table slot `slot`; returns by how much.
    pub fn heal(&mut self, states: &mut States, slot: usize, amount: f64) -> f64 {
        let Some(mut body) = self.guard(states, slot) else {
            return 0.0;
        };
        let healed = body.heal(amount);
        if healed > 0.0 {
            self.keep(states, slot, body);
        }
        healed
    }

    pub(crate) fn bodies(&self) -> usize {
        self.bodies.len()
    }

    pub(crate) fn entity(&self, body: usize) -> i64 {
        self.bodies[body].entity
    }

    /// Whether `point` is inside a body's boxes.
    pub(crate) fn holds(&mut self, body: usize, point: V3) -> bool {
        let set = &mut self.sets[body];
        if !set.enabled || f64::from(distance(set.centre, point)) > set.radius {
            return false;
        }
        fit(&self.bodies, &self.rigs, body, set);
        set_contains(set, point)
    }

    /// The team mates something `shooter` launches from `muzzle` passes.
    pub(crate) fn passed(&mut self, states: &States, shooter: i64, muzzle: V3) -> Vec<i64> {
        self.leave_out(states, shooter, muzzle);
        let bodies = self.bodies.iter().zip(&self.left);
        bodies
            .filter(|(b, left)| **left && b.entity != shooter)
            .map(|(b, _)| b.entity)
            .collect()
    }

    /// The first thing in the way of a step, past the bodies in `skip`.
    pub(crate) fn sweep<W: Walls>(
        &mut self,
        walls: &mut W,
        skip: &[bool],
        from: V3,
        direction: V3,
        far: f64,
    ) -> Option<Found> {
        let mut scene = Scene {
            walls,
            bodies: &self.bodies,
            rigs: &self.rigs,
        };
        trace_ray(&mut scene, &mut self.sets, skip, from, direction, far)
    }

    /// A projectile's blast. `own` scales what it does to its shooter further.
    pub(crate) fn burst<W: Walls>(
        &mut self,
        states: &mut States,
        walls: &mut W,
        splash: &Splash,
        own: Option<f64>,
        now: i64,
    ) {
        let kind = splash.kind.or(self.plain_type);
        let own = own.zip(kind.filter(|&k| k < self.resolver.types.len()));
        let before = own.map(|(scale, k)| {
            let share = &mut self.resolver.types[k].self_scale;
            let before = *share;
            *share = before * scale;
            (k, before)
        });
        self.pending.clear();
        self.around(None, states, walls, splash);
        if let Some((k, share)) = before {
            self.resolver.types[k].self_scale = share;
        }
        self.settle(states, None, now);
    }

    /// `GSCombatManager.apply_damage`: one damage of the map, a fall, a stomp. Returns what came of it.
    pub fn hurt(&mut self, states: &mut States, damage: Damage) -> Damage {
        let mut damage = self.resolved(states, damage);
        let tick = damage.tick;
        self.land(states, &mut damage, tick);
        self.hurts.push(Hurt {
            shot: None,
            damage,
            hitbox: None,
            traded: false,
        });
        damage
    }

    /// `GSCombatManager.explode`: a blast that is no weapon's splash, on everyone it reaches.
    pub fn explode<S: Site, P: Shown, W: Walls>(
        &mut self,
        states: &mut States,
        field: &mut Field<'_, S, P, W>,
        blast: &Blast,
    ) {
        self.gather(states);
        self.pose(states, field, None);
        for (index, point, away) in self.reached(field.walls, blast.centre, blast.radius) {
            let amount = blast_at(blast.amount, blast.radius, away);
            if amount <= 0.0 {
                continue;
            }
            self.hurt(
                states,
                Damage {
                    point: vec(point),
                    direction: (vec(point) - vec(blast.centre)).normalized(),
                    tick: field.tick,
                    ..Damage::new(
                        blast.attacker,
                        self.bodies[index].entity,
                        amount * self.damage_scale,
                        blast.kind,
                    )
                },
            );
        }
    }

    /// The tick a shot counts as fired on, and the one its shooter saw; `None` = the present.
    #[must_use]
    pub fn view_of(&self, shot: &Fired, tick: i64) -> (i64, Option<f64>) {
        let claim = self
            .target(shot.player)
            .map(|t| t.claim)
            .unwrap_or_default();
        let fired = if claim.base >= 0 {
            claim.base.min(tick)
        } else {
            tick
        };
        let view = fired as f64 - claim.lag;
        let seen = self.lag_compensation && claim.lag >= 0.0 && view >= 0.0;
        let view = seen.then(|| view.max(shot.used.tick as f64 - self.max_rewind));
        (fired, view)
    }

    /// One use. `false`: the script must resolve it, and nothing was changed.
    fn one<S: Site, P: Shown, W: Walls>(
        &mut self,
        at: usize,
        shot: &Fired,
        rays: &[Vec3],
        states: &mut States,
        field: &mut Field<'_, S, P, W>,
    ) -> bool {
        let used = &shot.used;
        let shooter = states.id(shot.player).unwrap_or(0);
        if states.cols(shot.player).is_none_or(|c| c[ALIVE] == 0.0) {
            self.refused.push(at);
            return true;
        }
        let (fired, view) = self.view_of(shot, field.tick);
        let view = view.map(|v| (shooter, v));
        let muzzle = v3(used.origin);
        self.pose(states, field, view);
        self.leave_out(states, shooter, muzzle);
        self.pending.clear();
        let marks = self.marks.len();
        for (pellet, &ray) in rays.iter().enumerate() {
            if !self.pellet(at, shot, (pellet, ray), states, field) {
                self.marks.truncate(marks);
                return false;
            }
        }
        if used.splash_radius > 0.0 {
            self.splash(at, shot, marks, states, field);
        }
        self.settle(states, Some(at), fired);
        true
    }

    /// Walks one pellet and resolves what it met. `false`: a pane is in its way.
    fn pellet<S, P, W: Walls>(
        &mut self,
        at: usize,
        shot: &Fired,
        (pellet, ray): (usize, Vec3),
        states: &States,
        field: &mut Field<'_, S, P, W>,
    ) -> bool {
        let used = &shot.used;
        self.skip.clone_from(&self.left);
        self.walked.clear();
        let mut scene = Scene {
            walls: field.walls,
            bodies: &self.bodies,
            rigs: &self.rigs,
        };
        walk(
            &mut scene,
            &mut self.sets,
            &self.costs,
            &mut self.skip,
            self.pens.get(used.def).and_then(Option::as_ref),
            v3(used.origin),
            v3(ray),
            used.max_range,
            &mut self.walked,
        );
        let mut along = ray;
        for event in &self.walked {
            match *event {
                Event::Script => return false,
                Event::Ricochet { direction, .. } => along = vec(direction),
                Event::Body {
                    set,
                    index,
                    point,
                    distance,
                    strength,
                    passes,
                    walls,
                    bounces,
                    ..
                } => {
                    let body = &self.bodies[set];
                    let rig = &self.rigs[body.rig];
                    let amount = used.damage * self.damage_scale * strength;
                    let mut damage = Damage {
                        group: rig.groups.get(index).copied().unwrap_or_default(),
                        point: vec(point),
                        direction: along,
                        distance,
                        weapon: Some(used.def),
                        tick: used.tick,
                        penetrated: passes,
                        wallbang: passes > 0 && walls > 0,
                        ricochet: bounces > 0,
                        ..Damage::new(
                            states.id(shot.player).unwrap_or(0),
                            body.entity,
                            amount,
                            usize::try_from(used.damage_type).ok(),
                        )
                    };
                    damage.scale_by(rig.rest.boxes[index].damage_scale);
                    let damage = self.resolved(states, damage);
                    self.pending.push(Hurt {
                        shot: Some(at),
                        damage,
                        hitbox: Some(index),
                        traded: false,
                    });
                }
                Event::Impact { .. } | Event::Pass { .. } => {}
            }
            self.marks.push((at, pellet, *event));
        }
        true
    }

    /// `GSCombatManager._apply_splash`, around the shot's first impact (its marks start at `marks`).
    fn splash<S, P, W: Walls>(
        &mut self,
        at: usize,
        shot: &Fired,
        marks: usize,
        states: &States,
        field: &mut Field<'_, S, P, W>,
    ) {
        let used = &shot.used;
        let Some(centre) = self.marks[marks..].iter().find_map(|m| match m.2 {
            Event::Impact { point } => Some(point),
            _ => None,
        }) else {
            return;
        };
        let splash = Splash {
            centre,
            radius: used.splash_radius,
            amount: used.splash_damage,
            kind: usize::try_from(used.splash_type)
                .or_else(|_| usize::try_from(used.damage_type))
                .ok(),
            shooter: states.id(shot.player).unwrap_or(0),
            weapon: used.def,
            tick: used.tick,
            hurts_owner: used.splash_hurts_owner,
        };
        self.around(Some(at), states, field.walls, &splash);
    }

    /// Resolves what a splash does to everyone it reaches, for [`Combat::settle`] to apply.
    fn around<W: Walls>(
        &mut self,
        shot: Option<usize>,
        states: &States,
        walls: &mut W,
        splash: &Splash,
    ) {
        for (index, point, away) in self.reached(walls, splash.centre, splash.radius) {
            let victim = self.bodies[index].entity;
            let amount = splash_at(splash.amount, splash.radius, away) * self.damage_scale;
            if victim == 0 || amount <= 0.0 || (victim == splash.shooter && !splash.hurts_owner) {
                continue;
            }
            let damage = self.resolved(
                states,
                Damage {
                    point: vec(point),
                    direction: (vec(point) - vec(splash.centre)).normalized(),
                    weapon: Some(splash.weapon),
                    tick: splash.tick,
                    ..Damage::new(splash.shooter, victim, amount, splash.kind)
                },
            );
            self.pending.push(Hurt {
                shot,
                damage,
                hitbox: None,
                traded: false,
            });
        }
    }

    /// `GSCombatManager._apply_damages`, with what team mates answer.
    fn settle(&mut self, states: &mut States, at: Option<usize>, fired: i64) {
        let mut next = 0;
        while next < self.pending.len() {
            let mut hurt = self.pending[next];
            next += 1;
            let was_taken = hurt.damage.refused.is_none();
            self.land(states, &mut hurt.damage, fired);
            hurt.traded = at.is_some()
                && was_taken
                && hurt.damage.refused == Some(Refused::AlreadyDead)
                && hurt.damage.attacker != hurt.damage.victim;
            self.hurts.push(hurt);
            let table = Table {
                states,
                targets: &self.targets,
                guests: &self.guests,
            };
            if let Some(damage) = self.resolver.reflection(&table, &hurt.damage) {
                self.pending.push(Hurt {
                    shot: at,
                    damage,
                    hitbox: None,
                    traded: false,
                });
            }
        }
    }
}

/// The blast of something a weapon threw or shot.
pub(crate) struct Splash {
    pub centre: V3,
    pub radius: f64,
    pub amount: f64,
    pub kind: Option<usize>,
    pub shooter: i64,
    pub weapon: usize,
    pub tick: i64,
    pub hurts_owner: bool,
}

/// An explosion of its own.
#[derive(Clone, Copy, Debug)]
pub struct Blast {
    pub centre: V3,
    pub radius: f64,
    pub amount: f64,
    pub attacker: i64,
    pub kind: Option<usize>,
}

impl World {
    /// Resolves the uses from `from` on. `Some(index)`: that one is the script's; call again from the next.
    ///
    /// Clear [`Combat::hurts`], [`Combat::marks`] and [`Combat::refused`] once read, before the next tick's first call.
    pub fn shots<S: Site, P: Shown, W: Walls>(
        &mut self,
        from: usize,
        states: &mut States,
        field: &mut Field<'_, S, P, W>,
    ) -> Option<usize> {
        self.shots_until(from, usize::MAX, states, field)
    }

    /// [`World::shots`] up to and without `until`, for a script that resolves shots of its own in between.
    pub fn shots_until<S: Site, P: Shown, W: Walls>(
        &mut self,
        from: usize,
        until: usize,
        states: &mut States,
        field: &mut Field<'_, S, P, W>,
    ) -> Option<usize> {
        let until = until.min(self.fired.len());
        if from >= until {
            return None;
        }
        self.combat.gather(states);
        for (at, shot) in self.fired.iter().enumerate().take(until).skip(from) {
            if matches!(shot.used.kind, Kind::Spawn | Kind::Throw) {
                self.systems
                    .projectiles
                    .launch(&mut self.combat, shot, states, field);
                continue;
            }
            if !matches!(shot.used.kind, Kind::Shot | Kind::Swing | Kind::Beam) {
                continue;
            }
            let flies = self
                .combat
                .flying
                .get(shot.used.def)
                .copied()
                .unwrap_or(false);
            let rays = &self.rays[shot.rays.0..shot.rays.1];
            if flies || !self.combat.one(at, shot, rays, states, field) {
                return Some(at);
            }
        }
        None
    }
}
