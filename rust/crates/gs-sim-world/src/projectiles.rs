//! Rockets, grenades and sticky charges between the use that throws them and their blast, in the order Fatal Contact's
//! `fc_projectiles.gd` flies them. A weapon's numbers come from its use and from its [`Shell`]; what a blast does beyond
//! damage (throwing its owner, smoke, fire) is the game's, told by [`Flown`].

use crate::shots::{Combat, Field, Shown, Splash, v3};
use crate::turn::{Fired, Site};
use crate::walls::Walls;
use gs_sim_arsenal::Kind;
use gs_sim_players::state::{ALIVE, States};
use gs_sim_weapon::bullet::{Found, V3, add, normalized, scale, sub};
use gs_sim_weapon::flights::{Bounce, Flight, Move};

/// Seconds a fused projectile passes its thrower and the bodies it started in.
const GRACE: f64 = 0.12;
/// Seconds it may take to leave its thrower's own boxes.
const INSIDE: f64 = 0.5;
/// How far off a surface a contact blast goes off.
const LIFT: f64 = 0.05;

/// What a weapon's projectile does that its use does not say.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shell {
    /// Stays where it lands.
    pub sticks: bool,
    /// Goes off on contact although it has a fuse.
    pub explodes: bool,
    /// Its blast throws its owner, and hurts them by this much of the damage type's own share.
    pub throws_owner: Option<f64>,
}

/// One projectile in the air or at rest.
#[derive(Clone, Debug)]
pub struct Projectile {
    /// Counts up from 1 over the life of the world.
    pub serial: i64,
    /// The kind of projectile, as the weapon names it.
    pub kind: i32,
    pub owner: i64,
    pub def: usize,
    /// The tick it was fired on.
    pub fired: i64,
    pub flight: Flight,
    pub radius: f64,
    pub splash_radius: f64,
    pub splash_damage: f64,
    pub damage_type: Option<usize>,
    pub charge: f64,
    pub shell: Shell,
    /// Bodies it still passes, by entity.
    passes: Vec<i64>,
    pass_all: bool,
    stuck: Option<(i64, V3)>,
}

/// What happened to a projectile.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum What {
    Launched,
    Bounced,
    /// Lies still from here on.
    Rested,
    /// Went off; the damage is already in [`Combat::hurts`].
    Burst,
}

/// One event of a projectile.
#[derive(Clone, Copy, Debug)]
pub struct Flown {
    pub what: What,
    pub serial: i64,
    pub kind: i32,
    pub owner: i64,
    pub def: usize,
    pub fired: i64,
    pub at: V3,
    pub velocity: V3,
    /// The owner is to be thrown by this burst.
    pub throws_owner: bool,
}

/// Every projectile of a match and the rules they share.
#[derive(Clone, Debug)]
pub struct Projectiles {
    /// Oldest first.
    pub live: Vec<Projectile>,
    pub gravity: f64,
    /// Speed a fused one loses, per second.
    pub damping: f64,
    pub bounce: Bounce,
    /// By weapon definition; a missing one is the default.
    pub shells: Vec<Shell>,
    /// What happened, until the caller clears it.
    pub flown: Vec<Flown>,
    serial: i64,
}

impl Default for Projectiles {
    fn default() -> Self {
        Self {
            live: Vec::new(),
            gravity: 20.0,
            damping: 0.0,
            bounce: Bounce::default(),
            shells: Vec::new(),
            flown: Vec::new(),
            serial: 0,
        }
    }
}

impl Projectile {
    fn told(&self, what: What, at: V3) -> Flown {
        Flown {
            what,
            serial: self.serial,
            kind: self.kind,
            owner: self.owner,
            def: self.def,
            fired: self.fired,
            at,
            velocity: self.flight.velocity,
            throws_owner: what == What::Burst
                && self.flight.fuse <= 0
                && self.shell.throws_owner.is_some(),
        }
    }
}

impl Projectiles {
    /// Puts what `shot` threw in the air. The caller has gathered the bodies.
    pub(crate) fn launch<S: Site, P: Shown, W>(
        &mut self,
        combat: &mut Combat,
        shot: &Fired,
        states: &States,
        field: &Field<'_, S, P, W>,
    ) {
        let used = &shot.used;
        if !matches!(used.kind, Kind::Spawn | Kind::Throw) {
            return;
        }
        let spawn = &used.spawn;
        let owner = states.id(shot.player).unwrap_or(0);
        let rules = &combat.resolver.rules;
        let pass_all = rules.pass_through_team_mates;
        let mut passes = Vec::new();
        if pass_all || rules.pass_through_team_mate_at_muzzle {
            combat.pose(states, field, None);
            passes = combat.passed(states, owner, v3(used.origin));
        }
        self.serial += 1;
        let one = Projectile {
            serial: self.serial,
            kind: spawn.projectile,
            owner,
            def: used.def,
            fired: used.tick,
            flight: Flight {
                position: v3(spawn.origin),
                velocity: v3(spawn.velocity),
                fuse: spawn.fuse_ticks,
                life: spawn.life_ticks,
                gravity_scale: spawn.gravity_scale,
                ..Flight::default()
            },
            radius: spawn.radius,
            splash_radius: used.splash_radius,
            splash_damage: used.splash_damage,
            damage_type: usize::try_from(used.damage_type).ok(),
            charge: spawn.charge,
            shell: self.shells.get(used.def).copied().unwrap_or_default(),
            passes,
            pass_all,
            stuck: None,
        };
        self.flown
            .push(one.told(What::Launched, one.flight.position));
        self.live.push(one);
    }

    /// One tick of all of them, newest first.
    pub(crate) fn step<S: Site, P: Shown, W: Walls>(
        &mut self,
        combat: &mut Combat,
        states: &mut States,
        field: &mut Field<'_, S, P, W>,
        delta: f64,
    ) {
        if self.live.is_empty() {
            return;
        }
        let delta = delta.max(0.0001);
        let damp = if self.damping > 0.0 {
            (-self.damping * delta).exp()
        } else {
            1.0
        };
        combat.gather(states);
        combat.pose(states, field, None);
        for at in (0..self.live.len()).rev() {
            let one = &mut self.live[at];
            let burst = one.step(
                combat,
                states,
                field,
                (delta, self.gravity, damp),
                &self.bounce,
            );
            match burst {
                Next::Touched => {
                    let what = if one.flight.resting {
                        What::Rested
                    } else {
                        What::Bounced
                    };
                    let told = one.told(what, one.flight.position);
                    self.flown.push(told);
                }
                Next::Fly | Next::Burst(_) => {}
            }
            let place = match burst {
                Next::Burst(place) => place,
                _ if one.flight.life_over() => one.flight.position,
                _ => continue,
            };
            let one = self.live.remove(at);
            one.burst(combat, states, field, place);
            self.flown.push(one.told(What::Burst, place));
            // Whoever it killed is in nobody's way any more.
            combat.pose(states, field, None);
        }
    }
}

/// How one projectile's tick ended.
enum Next {
    Fly,
    Touched,
    Burst(V3),
}

impl Projectile {
    fn step<S: Site, P, W: Walls>(
        &mut self,
        combat: &mut Combat,
        states: &States,
        field: &mut Field<'_, S, P, W>,
        (delta, gravity, damp): (f64, f64, f64),
        rules: &Bounce,
    ) -> Next {
        let (step, direction, far) = match self.flight.begin(delta, gravity, damp) {
            Move::Due => return Next::Burst(self.flight.position),
            Move::Still => return Next::Fly,
            Move::Rest => {
                self.follow(states, field.site);
                return Next::Fly;
            }
            Move::Fly {
                step,
                direction,
                distance,
            } => (step, direction, distance),
        };
        let skip = self.passing(combat, delta);
        let found = combat.sweep(field.walls, &skip, self.flight.position, direction, far);
        let (point, normal, body) = match found {
            None => {
                self.flight.advance(step);
                return Next::Fly;
            }
            Some(Found::World { hit, .. }) => (hit.point, hit.normal, None),
            Some(Found::Body {
                set, point, normal, ..
            }) => (point, normal, Some(combat.entity(set))),
        };
        if self.flight.fuse <= 0 || self.shell.explodes {
            return Next::Burst(add(point, scale(normalized(normal), LIFT)));
        }
        self.flight
            .touch(point, normal, self.radius, self.shell.sticks, rules);
        if self.shell.sticks
            && let Some(entity) = body
            && let Some(feet) = feet_of(states, field.site, entity)
        {
            self.stuck = Some((entity, sub(self.flight.position, feet)));
        }
        Next::Touched
    }

    /// Rides on the body it sticks to, until that body is gone.
    fn follow(&mut self, states: &States, site: &impl Site) {
        let Some((entity, offset)) = self.stuck else {
            return;
        };
        if states.slot_of(entity).is_none() {
            self.stuck = None;
        } else if let Some(feet) = feet_of(states, site, entity) {
            self.flight.position = add(feet, offset);
        }
    }

    /// The bodies this tick's sweep leaves out. A team mate it has left for good is met from then on.
    fn passing(&mut self, combat: &mut Combat, delta: f64) -> Vec<bool> {
        let at = self.flight.position;
        let grace = if self.flight.fuse <= 0 {
            1
        } else {
            ((GRACE / delta).round() as i64).max(1)
        };
        let early = self.flight.age <= grace;
        let near = self.flight.age as f64 * delta <= INSIDE;
        let mut skip = vec![false; combat.bodies()];
        for (index, out) in skip.iter_mut().enumerate() {
            let entity = combat.entity(index);
            if entity == self.owner {
                *out = early || (near && combat.holds(index, at));
            } else if let Some(place) = self.passes.iter().position(|&p| p == entity) {
                *out = self.pass_all || early || combat.holds(index, at);
                if !*out {
                    self.passes.remove(place);
                }
            }
        }
        skip
    }

    /// Damages everyone its blast reaches. A thrower who has died since hurts nobody, as their shots do not.
    fn burst<S: Site, P: Shown, W: Walls>(
        &self,
        combat: &mut Combat,
        states: &mut States,
        field: &mut Field<'_, S, P, W>,
        centre: V3,
    ) {
        let owner = states.slot_of(self.owner).and_then(|s| states.cols(s));
        if self.splash_radius <= 0.0 || owner.is_some_and(|c| c[ALIVE] == 0.0) {
            return;
        }
        let own = self.shell.throws_owner.filter(|_| self.flight.fuse <= 0);
        combat.pose(states, field, None);
        combat.burst(
            states,
            field.walls,
            &Splash {
                centre,
                radius: self.splash_radius,
                amount: self.splash_damage,
                kind: self.damage_type,
                shooter: self.owner,
                weapon: self.def,
                tick: self.fired,
                hurts_owner: true,
            },
            own,
            field.tick,
        );
    }
}

fn feet_of(states: &States, site: &impl Site, entity: i64) -> Option<V3> {
    let cols = site.cols(states.slot_of(entity)?)?;
    Some([cols[0] as f32, cols[1] as f32, cols[2] as f32])
}
