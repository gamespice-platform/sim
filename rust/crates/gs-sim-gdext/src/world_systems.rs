//! The part of [`GSSimWorld`] that runs after the shots: stomps, hurting and resupply volumes, projectiles and pickups
//! (`gs_sim_world::Systems`), in that order and in one call a tick.
//!
//! A system that was given no rules or no members does nothing, so a game whose own script extends one keeps it there.
//! A pickup whose taking a script decides is told ([method picked], kind 1) and answered with [method claim_pickup].

use godot::prelude::*;

use crate::any_dict;
use gs_sim_math::Vec3;
use gs_sim_weapon::flights::Bounce;
use gs_sim_world::{
    Field, Gives, History, Hull, Picked, Pickup, Projectiles, Shell, StompRules, What, Zone,
};

use crate::world::{Bodies, GSSimWorld, flag, named};
use crate::world_read::Read;

/// Values per hurting or resupply volume: position 3, size 3, amount, team.
const ZONE: usize = 8;
/// Values per weapon's projectile: sticks, explodes on contact, throws its owner, the owner's share.
const SHELL: usize = 4;

fn zones(rows: &PackedFloat64Array) -> Option<Vec<Zone>> {
    let (rows, rest) = rows.as_slice().as_chunks::<ZONE>();
    rest.is_empty().then(|| {
        rows.iter()
            .map(|r| Zone {
                position: [r[0] as f32, r[1] as f32, r[2] as f32],
                size: [r[3] as f32, r[4] as f32, r[5] as f32],
                amount: r[6],
                team: r[7] as i64,
            })
            .collect()
    })
}

#[godot_api(secondary)]
impl GSSimWorld {
    /// The players' hull: its radius, its height standing and crouched, and how far below the feet still touches.
    #[func]
    fn set_hull(&mut self, radius: f64, stand: f64, crouch: f64, below: f64) {
        crate::calls::hit("GSSimWorld.set_hull");
        self.world.systems.hull = Hull {
            radius,
            stand,
            crouch,
            below,
        };
    }

    /// How projectiles fly: `gravity`, `damping`, `bounce`, `friction`, `rest_speed`, `max_bounces`. [param shells] has
    /// four values per weapon of [method set_weapons]: sticks, goes off on contact, its blast throws its owner, and the
    /// owner's share of that damage.
    #[func]
    fn set_projectiles(&mut self, rules: AnyDictionary, shells: PackedFloat64Array) -> bool {
        crate::calls::hit("GSSimWorld.set_projectiles");
        let rules = any_dict::read(rules);
        let mut r = Read::new(&rules);
        let (gravity, damping) = (r.num("gravity"), r.num("damping"));
        let bounce = Bounce {
            bounce: r.num("bounce"),
            friction: r.num("friction"),
            rest_speed: r.num("rest_speed"),
            max_bounces: r.int("max_bounces"),
            ..Bounce::default()
        };
        if !r.done("projectile rules") {
            return false;
        }
        let (rows, rest) = shells.as_slice().as_chunks::<SHELL>();
        if !rest.is_empty() {
            godot_error!("GSSimWorld: projectile rows need {SHELL} values each");
            return false;
        }
        let all: &mut Projectiles = &mut self.world.systems.projectiles;
        all.gravity = gravity;
        all.damping = damping;
        all.bounce = bounce;
        all.shells = rows
            .iter()
            .map(|s| Shell {
                sticks: s[0] != 0.0,
                explodes: s[1] != 0.0,
                throws_owner: (s[2] != 0.0).then_some(s[3]),
            })
            .collect();
        true
    }

    /// The map's hurting and resupply volumes, eight values each: position 3, size 3, health per second (below 0
    /// heals; unused by a resupply), the one side it serves (0 = all). [param rules]: `pulse` (seconds one pulse stands
    /// for), `pulse_ticks`, `supply_ticks`, `damage_type`.
    #[func]
    fn set_zones(
        &mut self,
        rules: AnyDictionary,
        hurt: PackedFloat64Array,
        supply: PackedFloat64Array,
    ) -> bool {
        crate::calls::hit("GSSimWorld.set_zones");
        let rules = any_dict::read(rules);
        let mut r = Read::new(&rules);
        let pulse = r.num("pulse");
        let (pulse_ticks, supply_ticks) = (r.int("pulse_ticks"), r.int("supply_ticks"));
        let kind = named(r.num("damage_type"));
        if !r.done("volume rules") {
            return false;
        }
        let (Some(hurt), Some(supply)) = (zones(&hurt), zones(&supply)) else {
            godot_error!("GSSimWorld: volume rows need {ZONE} values each");
            return false;
        };
        let held = &mut self.world.systems.zones;
        held.pulse = pulse;
        held.pulse_ticks = pulse_ticks;
        held.supply_ticks = supply_ticks;
        held.kind = kind;
        held.hurt = hurt;
        held.supply = supply;
        held.clear_waits();
        true
    }

    /// How a landing on somebody's head goes (`GSStompRules`): `enabled`, `damage`, `min_speed`, `head_tolerance`,
    /// `same_team`, `bounce`, `cooldown_ticks`, `damage_type`, `weapon`.
    #[func]
    fn set_stomps(&mut self, rules: AnyDictionary) -> bool {
        crate::calls::hit("GSSimWorld.set_stomps");
        let rules = any_dict::read(rules);
        let mut r = Read::new(&rules);
        let read = StompRules {
            enabled: r.flag("enabled"),
            damage: r.num("damage"),
            min_speed: r.num("min_speed"),
            head_tolerance: r.num("head_tolerance"),
            same_team: r.flag("same_team"),
            bounce: r.num("bounce"),
            cooldown_ticks: r.int("cooldown_ticks"),
            kind: named(r.num("damage_type")),
            weapon: named(r.num("weapon")),
        };
        if !r.done("stomp rules") {
            return false;
        }
        self.world.systems.stomps.rules = read;
        true
    }

    /// Puts a pickup down, in place of any with its `id`: `gives` (0 points, 1 health, 2 a share of the reserve, 3 a
    /// script decides), `amount`, `at` (Vector3), `radius`, `height`, and, when they apply, `respawn_ticks` (0 = gone
    /// once taken), `expires` (tick) and `wasteful` (may be taken by someone who has no need of it).
    #[func]
    fn add_pickup(&mut self, pickup: AnyDictionary) -> bool {
        crate::calls::hit("GSSimWorld.add_pickup");
        let pickup = any_dict::read(pickup);
        let mut r = Read::new(&pickup);
        let (id, code, amount) = (r.int("id"), r.int("gives"), r.num("amount"));
        let at = r.maybe::<Vector3>("at");
        let (radius, height) = (r.num("radius"), r.num("height"));
        let (respawn_ticks, expires) = (r.int_or("respawn_ticks", 0), r.int_or("expires", -1));
        let wasteful = r.flag_or("wasteful", false);
        if !r.done("pickup") {
            return false;
        }
        let gives = match code {
            0 => Gives::Points(amount as i64),
            1 => Gives::Health(amount),
            2 => Gives::Ammo(amount),
            3 => Gives::Script,
            _ => {
                godot_error!("GSSimWorld: pickup {id} gives {code}, which is nothing");
                return false;
            }
        };
        let Some(at) = at else {
            godot_error!("GSSimWorld: pickup {id} has no place");
            return false;
        };
        self.world.systems.pickups.add(Pickup {
            id,
            gives,
            at: Vec3::new(at.x, at.y, at.z),
            radius,
            height,
            respawn_ticks,
            expires: (expires >= 0).then_some(expires),
            wasteful,
            available: true,
            back: None,
        });
        true
    }

    #[func]
    fn remove_pickup(&mut self, id: i64) -> bool {
        crate::calls::hit("GSSimWorld.remove_pickup");
        self.world.systems.pickups.remove(id)
    }

    /// A script took pickup [param id] for the player it was told of: it goes, or waits for its return. False when it
    /// is not there to take.
    #[func]
    fn claim_pickup(&mut self, id: i64) -> bool {
        crate::calls::hit("GSSimWorld.claim_pickup");
        let tick = self.tick;
        self.world.systems.pickups.claim(id, tick)
    }

    /// Player [param id] respawned: nothing of an earlier stomp holds it back.
    #[func]
    fn forget_stomp(&mut self, id: i64) {
        crate::calls::hit("GSSimWorld.forget_stomp");
        self.world.systems.stomps.forget(id);
    }

    /// Clears what a round left behind: projectiles, pickups and every wait. Rules, volumes and players stay.
    #[func]
    fn clear_field(&mut self) {
        crate::calls::hit("GSSimWorld.clear_field");
        let held = &mut self.world.systems;
        held.projectiles.live.clear();
        held.projectiles.flown.clear();
        held.pickups.list.clear();
        held.pickups.picked.clear();
        held.zones.clear_waits();
        held.stomps.clear_waits();
    }

    /// Everything after the shots of this tick, once: stomps, hurting volumes, resupply, projectiles, pickups. [param
    /// falls] is a player and the speed of its landing, each. False when there are no players to run them for.
    #[func]
    fn systems(&mut self, delta: f64, falls: PackedFloat64Array) -> bool {
        crate::calls::hit("GSSimWorld.systems");
        let Some(mut state) = self.state.clone() else {
            return false;
        };
        let Some(motor) = state.bind().motor.clone() else {
            return false;
        };
        let (pairs, _) = falls.as_slice().as_chunks::<2>();
        let falls: Vec<(i64, f64)> = pairs.iter().map(|p| (p[0] as i64, p[1])).collect();
        self.walls.ready();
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
            .systems(&mut table.states, &mut field, &falls, delta);
        true
    }

    /// Rows of what projectiles did since [method turns]: `[what, serial, kind, owner, weapon, tick fired, position 3,
    /// velocity 3, throws its owner]`. What: 0 launched, 1 bounced, 2 came to rest, 3 went off (its damage is already
    /// among [method hurts]).
    #[func]
    fn flown(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimWorld.flown");
        let told = &self.world.systems.projectiles.flown;
        let mut out = Vec::with_capacity(told.len() * 13);
        for f in told {
            let what = match f.what {
                What::Launched => 0.0,
                What::Bounced => 1.0,
                What::Rested => 2.0,
                What::Burst => 3.0,
            };
            out.extend([what, f.serial as f64, f64::from(f.kind), f.owner as f64]);
            out.extend([f.def as f64, f.fired as f64]);
            out.extend(f.at.map(f64::from));
            out.extend(f.velocity.map(f64::from));
            out.push(flag(f.throws_owner));
        }
        PackedFloat64Array::from(out)
    }

    /// Rows of the projectiles out now, oldest first: `[serial, kind, owner, weapon, position 3, velocity 3, resting,
    /// charge]`.
    #[func]
    fn flying(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimWorld.flying");
        let live = &self.world.systems.projectiles.live;
        let mut out = Vec::with_capacity(live.len() * 12);
        for p in live {
            out.extend([p.serial as f64, f64::from(p.kind), p.owner as f64]);
            out.push(p.def as f64);
            out.extend(p.flight.position.map(f64::from));
            out.extend(p.flight.velocity.map(f64::from));
            out.extend([flag(p.flight.resting), p.charge]);
        }
        PackedFloat64Array::from(out)
    }

    /// Rows of what happened to pickups since [method turns]: `[what, pickup, player, gives, amount]`. What: 0 taken
    /// (health and ammunition are already given), 1 a script's own is under this player's feet, 2 back, 3 gone by
    /// itself. Gives as in [method add_pickup].
    #[func]
    fn picked(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimWorld.picked");
        let told = &self.world.systems.pickups.picked;
        let mut out = Vec::with_capacity(told.len() * 5);
        for p in told {
            out.extend(match *p {
                Picked::Taken(id, player, gives) => {
                    let (code, amount) = match gives {
                        Gives::Points(n) => (0.0, n as f64),
                        Gives::Health(n) => (1.0, n),
                        Gives::Ammo(n) => (2.0, n),
                        Gives::Script => (3.0, 0.0),
                    };
                    [0.0, id as f64, player as f64, code, amount]
                }
                Picked::Touched(id, player) => [1.0, id as f64, player as f64, 3.0, 0.0],
                Picked::Back(id) => [2.0, id as f64, 0.0, 0.0, 0.0],
                Picked::Expired(id) => [3.0, id as f64, 0.0, 0.0, 0.0],
            });
        }
        PackedFloat64Array::from(out)
    }

    /// Rows of this tick's stomps that hurt: `[attacker, victim, fall speed, position 3, bounce]`. The bounce is the
    /// upward speed the script gives the attacker's body; 0 = leave it.
    #[func]
    fn stomped(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimWorld.stomped");
        let told = &self.world.systems.stomped;
        let mut out = Vec::with_capacity(told.len() * 7);
        for s in told {
            out.extend([s.attacker as f64, s.victim as f64, s.fall]);
            out.extend([s.at.x, s.at.y, s.at.z].map(f64::from));
            out.push(s.bounce);
        }
        PackedFloat64Array::from(out)
    }
}
