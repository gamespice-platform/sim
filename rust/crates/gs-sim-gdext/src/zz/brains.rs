//! `ZzZombieBrain` in Rust: a zombie's think from its senses to the swing it lands, for commons (`brains_common`) and
//! specials (`brains_special`). What a pack's brain overrides is still called on its script.

use std::sync::atomic::Ordering;

use godot::prelude::*;
use gs_sim_zombie::think as beat;

use super::horde::GSSimZzHorde;
use super::{brains_common, brains_special, mutants};
use crate::gs_npc_ai::{motion, npc, steer_brain, think as ai};
use crate::names::{held, names, read, write};
use crate::stock::Stock;
use crate::zombie::{GSSimZombieBrains, THINKING, v3};

names!(Keys {
    bash,
    bits,
    active,
    alert_for = "_alert_for",
    alert_noise = "_alert_noise",
    alert_target = "_alert_target",
    alertness,
    anim,
    barricade_centre,
    bashing,
    body_cheap_from,
    body_stride_far,
    body_stride_near,
    box_attack_rate,
    brains_native,
    character,
    cheap_step,
    climb_speed,
    climb_top,
    clear_between,
    conditions,
    config,
    context,
    crowd,
    cruise_dest = "_cruise_dest",
    cruise_to = "_cruise_to",
    decide = "_decide",
    def,
    delta,
    director,
    dormant_from,
    dormant_think_every,
    down_attack_damage,
    drive,
    driven_clock = "_driven_clock",
    every = "_every",
    facing_at_tick = "_facing_at_tick",
    flags,
    flying,
    forced,
    game,
    go_rough,
    health_fraction,
    hide_at_time = "_hide_at_time",
    hide_for = "_hide_for",
    hide_spot = "_hide_spot",
    holder,
    home,
    hops = "_hops",
    horde = "_horde",
    horde_meta = "zz_horde",
    hovering,
    idle_kind,
    instance_id,
    is_on_floor,
    kind,
    last_hop_at = "_last_hop_at",
    leap,
    lure,
    melee,
    mill_goal = "_mill_goal",
    mill_wait_until = "_mill_wait_until",
    mob_incoming,
    move_speed,
    nav,
    nav_data = "_nav_data",
    nearest = "_nearest",
    nearest_at = "_nearest_at",
    next_swing = "_next_swing",
    node,
    note_unstick,
    notes,
    now,
    npc,
    owed_delta = "_owed_delta",
    pace,
    panic_until = "_panic_until",
    park_best = "_park_best",
    park_since = "_park_since",
    path,
    pinning,
    probe_goal,
    retreat_until = "_retreat_until",
    retreated_at_health = "_retreated_at_health",
    ring,
    runner_roll,
    rush_until = "_rush_until",
    seed,
    set_stride,
    sight_scale,
    since_thought = "_since_thought",
    snap,
    spread_alert,
    stagger_until,
    state,
    state_since,
    stuck_at = "_stuck_at",
    stuck_seconds,
    stuck_since = "_stuck_since",
    survivors = "_survivors",
    swing_at = "_swing_at",
    swing_down = "_swing_down",
    swing_landed = "_swing_landed",
    swing_victim = "_swing_victim",
    tables,
    target_id,
    target_since,
    think_range,
    time = "_time",
    unstick_nudge = "_unstick_nudge",
    unstick_relocate = "_unstick_relocate",
    unstick_seconds,
    victim,
    waited_since = "_waited_since",
    watch_at = "_watch_at",
    watch_for = "_watch_for",
    watch_stage = "_watch_stage",
    waypoint_for,
    wish,
    woken_at = "_woken_at",
    zombie_speed_scale,
    zombie_spread,
});

thread_local! {
    pub(super) static KEYS: Keys = Keys::default();
}

const THINK: u32 = 1;
const THINK_PACED: u32 = 2;
const THINK_NOW: u32 = 4;
const DECIDE: u32 = 8;
const ADVANCE_SWING: u32 = 16;
const ATTACK_SCALE: u32 = 32;

static ZOMBIE: Stock = Stock::new(
    "zz_zombie_brain.gd",
    &[
        "_npc_think",
        "think_paced",
        "_think_now",
        "_decide",
        "_advance_swing",
        "_attack_scale",
    ],
);
static COMMON: Stock = Stock::new("zz_common_brain.gd", &["_decide"]);
static SPECIAL: Stock = Stock::new("zz_special_brain.gd", &["_decide"]);
static BODY: Stock = Stock::new("zz_zombie_body.gd", &[]);

/// `ZzZombieBody`'s poses and flags.
pub(super) mod anim {
    pub(crate) const IDLE: i64 = 0;
    pub(crate) const WALK: i64 = 1;
    pub(crate) const RUN: i64 = 2;
    pub(crate) const ATTACK: i64 = 3;
    pub(crate) const STAGGER: i64 = 4;
    pub(crate) const SIT: i64 = 5;
    pub(crate) const FEED: i64 = 6;
    pub(crate) const CROUCH: i64 = 7;
    pub(crate) const LEAP: i64 = 8;
    pub(crate) const PIN: i64 = 9;
    pub(crate) const VOMIT: i64 = 10;
    pub(crate) const SPIT: i64 = 11;
    pub(crate) const CHARGE: i64 = 12;
    pub(crate) const CARRY: i64 = 13;
    pub(crate) const THROW: i64 = 14;
    pub(crate) const CRY: i64 = 15;
    pub(crate) const RAGE: i64 = 16;
    pub(crate) const TONGUE: i64 = 17;
    pub(crate) const SHAMBLE: i64 = 19;
    pub(crate) const CRAWL: i64 = 20;
    pub(crate) const SCREAM: i64 = 21;
    pub(crate) const GRAB: i64 = 22;
    pub(crate) const BLOCK: i64 = 23;
    pub(crate) const STRIKE_DOWN: i64 = 24;
    pub(crate) const FLY: i64 = 25;
    pub(crate) const CHARGE_UP: i64 = 26;
    pub(crate) const DIVE: i64 = 27;
    pub(crate) const SLAM: i64 = 28;
    pub(crate) const ZAP: i64 = 29;
    pub(crate) const EAT: i64 = 30;
}
pub(super) const FLAG_BURNING: i64 = 1;

/// How high a zombie steps without a ladder (m): `ZzZombieBody.STEP_UP`.
const STEP_UP: f32 = 0.45;
/// How much climb is left when a zombie lets go of a ladder it no longer heads for (m).
const LADDER_FINISH: f32 = 1.0;
const LADDER_TOUCH: f32 = 1.0;
const LADDER_APPROACH: f32 = 3.0;
const LADDER_OVER: f32 = 1.6;
/// How often a zombie measures its distance to the survivors (s).
const NEAREST_SECONDS: f64 = 0.3;
/// How far above or below its victim a zombie still lands a hit (m).
pub(super) const REACH_UP: f32 = 1.6;
/// `ZzNavNotes`: a zombie this close to its choke point heads for its goal (m), and its state when it has its notes.
const NOTES_READY: i64 = 3;

/// The brain is one of Zombie Zone's.
pub(super) fn claims(b: &Gd<Object>) -> bool {
    THINKING.load(Ordering::Relaxed) && ZOMBIE.extends(b)
}

/// The brain's think runs here: it is a zombie's, and no script of its own replaces the think.
pub(crate) fn is_zombie(b: &Gd<Object>) -> bool {
    claims(b) && ZOMBIE.own(b) & (THINK | THINK_PACED | THINK_NOW) == 0
}

/// One paced think of `owed` seconds: how many ticks until the next.
pub(crate) fn think(b: &Gd<Object>, owed: f64) -> i64 {
    KEYS.with(|k| {
        think_now(k, b, owed);
        let every = every(k, b);
        write(&mut b.clone(), &k.every, every);
        every
    })
}

/// One tick of a zombie nobody paces: it thinks on every `_every`th.
pub(crate) fn turn(b: &Gd<Object>, delta: f64) {
    KEYS.with(|k| {
        let mut b = b.clone();
        let since = read::<i64>(&b, &k.since_thought) + 1;
        let owed = read::<f64>(&b, &k.owed_delta) + delta;
        if since < read::<i64>(&b, &k.every) {
            write(&mut b, &k.since_thought, since);
            write(&mut b, &k.owed_delta, owed);
            return;
        }
        write(&mut b, &k.since_thought, 0i64);
        write(&mut b, &k.owed_delta, 0.0f64);
        think(&b, owed);
    });
}

fn think_now(k: &Keys, b: &Gd<Object>, delta: f64) {
    ai::run(b, delta);
    let Some(z) = Z::of(k, b).filter(|z| npc::is_alive(&z.npc) && z.body.is_some()) else {
        return;
    };
    if z.horde
        .as_ref()
        .is_some_and(|h| read::<f64>(h, &k.zombie_speed_scale) <= 0.0)
    {
        z.halt();
        z.put(&k.swing_at, f64::INFINITY);
        return;
    }
    let act = mutants::Act::of(b);
    if act == Some(mutants::Act::Brute) {
        mutants::advance_swing(&z);
    } else if ZOMBIE.own(b) & ADVANCE_SWING != 0 {
        b.clone().call("_advance_swing", &[]);
    } else {
        z.advance_swing();
    }
    if z.staggered() {
        z.halt();
        return;
    }
    let probe: Vector3 = z.get(&k.probe_goal);
    if probe != Vector3::INF {
        z.go_to(probe, z.move_speed(), SPACING);
        z.anim(anim::RUN);
        z.unstick_watch(delta);
        return;
    }
    if let Some(act) = act {
        mutants::decide(&z, act, delta);
    } else if COMMON.own(b) & 1 == 0 {
        brains_common::decide(&z);
    } else if SPECIAL.own(b) & 1 == 0 {
        brains_special::decide(&z, None, delta);
    } else if ZOMBIE.own(b) & DECIDE != 0 {
        b.clone().call(&k.decide, &[delta.to_variant()]);
    }
    if !npc::is_alive(&z.npc) {
        return;
    }
    z.bash_if_barred(delta);
    z.unstick_watch(delta);
}

/// How many ticks the zombie may leave between two thinks.
fn every(k: &Keys, b: &Gd<Object>) -> i64 {
    let Some(z) = Z::of(k, b) else {
        return 1;
    };
    let now = z.now();
    let swing_at: f64 = z.get(&k.swing_at);
    let mut flags = 0;
    if !npc::is_alive(&z.npc) || z.staggered() {
        flags |= beat::EVERY_OFF;
    }
    if swing_at != f64::INFINITY {
        flags |= beat::EVERY_SWINGING;
        if z.get::<bool>(&k.swing_landed) {
            flags |= beat::EVERY_LANDED;
        }
    }
    if z.get::<bool>(&k.bashing) {
        flags |= beat::EVERY_BASHING;
    }
    let config = z.config();
    if config.is_none() {
        flags |= beat::EVERY_NO_HORDE;
    }
    let early = beat::think_every_early(flags, now, swing_at, z.attack_scale());
    let Some(config) = config.filter(|_| early == 0) else {
        return early.max(1);
    };
    let dormant: f64 = read(&config, &k.dormant_from);
    let mut nearest: f64 = z.get(&k.nearest);
    if now - z.get::<f64>(&k.nearest_at) >= NEAREST_SECONDS {
        z.put(&k.nearest_at, now);
        if let Some(brains) = z.brains() {
            nearest =
                brains.bind().nearest(z.here()) / read::<f64>(&config, &k.think_range).max(0.001);
        }
        z.put(&k.nearest, nearest);
        if let Some(mut body) = z.body.clone() {
            let packed = beat::body_stride(
                nearest,
                read(&config, &k.body_stride_near),
                read(&config, &k.body_stride_far),
                dormant,
                read(&config, &k.body_cheap_from),
            );
            body.call(&k.set_stride, &[(packed & 255).to_variant()]);
            write(&mut body, &k.cheap_step, (packed >> 8) != 0);
        }
    }
    beat::think_every_tier(nearest, dormant, read(&config, &k.dormant_think_every))
}

pub(super) fn flat(v: Vector3) -> Vector3 {
    Vector3::new(v.x, 0.0, v.z)
}

pub(super) fn flat_gap(a: Vector3, b: Vector3) -> f64 {
    f64::from(flat(a - b).length())
}

/// How close zombies walk to one another unless a move says otherwise (m).
pub(super) const SPACING: f64 = 1.1;

/// One zombie as its think sees it.
pub(super) struct Z<'a> {
    pub(super) k: &'a Keys,
    pub(super) b: Gd<Object>,
    pub(super) npc: Gd<Object>,
    pub(super) body: Option<Gd<Node3D>>,
    pub(super) horde: Option<Gd<Object>>,
}

impl<'a> Z<'a> {
    /// `None` for a brain without an NPC.
    pub(super) fn of(k: &'a Keys, b: &Gd<Object>) -> Option<Self> {
        let npc = held::<Object>(b, &k.npc)?;
        let body = held::<Node3D>(&npc, &k.node).filter(|node| BODY.extends(node));
        let horde = held::<Object>(b, &k.horde).or_else(|| {
            let director = held::<Object>(b, &k.director)?;
            if !director.has_meta(&k.horde_meta) {
                return None;
            }
            let horde = director
                .get_meta(&k.horde_meta)
                .try_to::<Gd<Object>>()
                .ok()?;
            write(&mut b.clone(), &k.horde, horde.clone());
            Some(horde)
        });
        Some(Self {
            k,
            b: b.clone(),
            npc,
            body,
            horde,
        })
    }

    pub(super) fn get<T: FromGodot + Default>(&self, name: &StringName) -> T {
        read(&self.b, name)
    }

    pub(super) fn put(&self, name: &StringName, value: impl ToGodot) {
        write(&mut self.b.clone(), name, value);
    }

    /// A function of the brain's script.
    pub(super) fn call(&self, name: &str, with: &[Variant]) -> Variant {
        self.b.clone().call(name, with)
    }

    /// A function of the horde; nil without one.
    pub(super) fn ask(&self, name: &StringName, with: &[Variant]) -> Variant {
        self.horde
            .clone()
            .map_or(Variant::nil(), |mut horde| horde.call(name, with))
    }

    pub(super) fn config(&self) -> Option<Gd<Object>> {
        held(self.horde.as_ref()?, &self.k.config)
    }

    pub(super) fn brains(&self) -> Option<Gd<GSSimZombieBrains>> {
        held(self.horde.as_ref()?, &self.k.brains_native)
    }

    pub(super) fn tables(&self) -> Option<Gd<GSSimZzHorde>> {
        held(self.horde.as_ref()?, &self.k.tables)
    }

    /// The simulated time, or the clock of whoever holds this zombie when that is ahead.
    pub(super) fn now(&self) -> f64 {
        let k = self.k;
        let world = held::<Object>(&self.b, &k.context)
            .map_or(0.0, |context| read::<f64>(&context, &k.now));
        world.max(self.get(&k.driven_clock))
    }

    pub(super) fn here(&self) -> Vector3 {
        npc::position(&self.npc)
    }

    pub(super) fn state(&self) -> StringName {
        self.get(&self.k.state)
    }

    pub(super) fn go(&self, next: &str) {
        let next = StringName::from(next);
        if self.state() != next {
            self.put(&self.k.state, next);
            self.put(&self.k.state_since, self.now());
        }
    }

    pub(super) fn in_state_for(&self) -> f64 {
        self.now() - self.get::<f64>(&self.k.state_since)
    }

    pub(super) fn staggered(&self) -> bool {
        self.now() < self.get::<f64>(&self.k.stagger_until)
    }

    pub(super) fn swinging(&self) -> bool {
        self.get::<f64>(&self.k.swing_at) != f64::INFINITY
    }

    pub(super) fn tune(&self, key: &str, fallback: f64) -> f64 {
        steer_brain::tuned(&self.b, &self.npc, key, fallback)
    }

    pub(super) fn move_speed(&self) -> f64 {
        held::<Object>(&self.npc, &self.k.def).map_or(0.0, |def| read(&def, &self.k.move_speed))
    }

    pub(super) fn anim(&self, pose: i64) {
        if let Some(mut body) = self.body.clone() {
            write(&mut body, &self.k.anim, pose);
        }
    }

    pub(super) fn halt(&self) {
        motion::halt(&self.b);
    }

    pub(super) fn face(&self, direction: Vector3) {
        motion::face(&self.b, direction);
    }

    pub(super) fn wish(&self) -> Vector3 {
        self.body
            .as_ref()
            .map_or(Vector3::ZERO, |body| read(body, &self.k.wish))
    }

    pub(super) fn target(&self) -> StringName {
        if npc::has_target(&self.npc) {
            read(&self.npc, &self.k.target_id)
        } else {
            StringName::default()
        }
    }

    pub(super) fn survivors(&self) -> VarDictionary {
        self.horde
            .as_ref()
            .map_or_else(VarDictionary::new, |horde| read(horde, &self.k.survivors))
    }

    /// What the horde knows of a survivor.
    pub(super) fn survivor(&self, id: &StringName) -> Option<VarDictionary> {
        self.survivors().get(&id.to_variant())?.try_to().ok()
    }

    pub(super) fn survivor_is(&self, id: &StringName, what: &str) -> bool {
        self.survivor(id)
            .and_then(|facts| facts.get(what))
            .is_some_and(|on| on.booleanize())
    }

    /// Where a living survivor stands; infinity for anyone else.
    pub(super) fn survivor_at(&self, id: &StringName) -> Vector3 {
        self.survivor(id)
            .filter(|facts| facts.get("alive").is_some_and(|on| on.booleanize()))
            .and_then(|facts| facts.get("position")?.try_to().ok())
            .unwrap_or(Vector3::INF)
    }

    pub(super) fn line_clear(&self, from: Vector3, to: Vector3) -> bool {
        self.horde
            .as_ref()
            .and_then(|horde| held::<Object>(horde, &self.k.game))
            .is_none_or(|mut game| {
                game.call(&self.k.clear_between, &[from.to_variant(), to.to_variant()])
                    .booleanize()
            })
    }

    pub(super) fn snap_to_nav(&self, at: Vector3) -> Vector3 {
        self.horde
            .as_ref()
            .and_then(|horde| held::<Object>(horde, &self.k.nav))
            .and_then(|mut nav| {
                nav.call(&self.k.snap, &[at.to_variant(), 3.0f64.to_variant()])
                    .try_to()
                    .ok()
            })
            .unwrap_or(at)
    }

    /// Whom it is after: the survivor it was set on, else its own target.
    pub(super) fn quarry(&self) -> StringName {
        let forced: StringName = self.get(&self.k.forced);
        if !forced.is_empty() {
            if self.survivor_is(&forced, "alive") {
                return forced;
            }
            self.put(&self.k.forced, StringName::default());
        }
        self.target()
    }

    /// Walks to `to` and takes the ladder in between.
    pub(super) fn go_to(&self, to: Vector3, speed: f64, spacing: f64) {
        let delta = held::<Object>(&self.b, &self.k.context)
            .map_or(0.016, |context| read::<f64>(&context, &self.k.delta));
        motion::steer_with_spacing(&self.b, to, speed, delta, spacing);
        self.take_ladder();
    }

    /// [`Self::go_to`] by the choke point the horde's notes gave this zombie.
    pub(super) fn chase_to(&self, at: Vector3, speed: f64, spacing: f64) {
        self.go_to(self.waypoint(at), speed, spacing);
    }

    fn waypoint(&self, goal: Vector3) -> Vector3 {
        let k = self.k;
        let Some(horde) = &self.horde else {
            return goal;
        };
        if !self
            .config()
            .is_some_and(|config| read::<bool>(&config, &k.zombie_spread))
        {
            return goal;
        }
        let Some(notes) = held::<Object>(horde, &k.notes) else {
            return goal;
        };
        if read::<i64>(&notes, &k.state) != NOTES_READY {
            return goal;
        }
        let here = self.here();
        let id = read::<i64>(&self.npc, &k.instance_id);
        static NOTES: crate::stock::Stock =
            crate::stock::Stock::new("zz_nav_notes.gd", &["waypoint_for"]);
        if NOTES.extends(&notes) && NOTES.own(&notes) == 0 {
            crate::zz_ticks::GSSimZzTicks::choke_waypoint(
                notes,
                id.to_variant(),
                here,
                goal,
                NOTES_READY,
            )
        } else {
            notes
                .clone()
                .call(&k.waypoint_for, &vslice![id, here, goal])
                .try_to()
                .unwrap_or(goal)
        }
    }

    fn take_ladder(&self) {
        let k = self.k;
        let (Some(mut body), Some(brains)) = (self.body.clone(), self.brains()) else {
            return;
        };
        if read::<bool>(&body, &k.flying) {
            return;
        }
        let here = body.get_global_position();
        let goal: Vector3 = self.get(&k.cruise_to);
        let (ladder, speed) = {
            let brains = brains.bind();
            (
                ladder_to(brains.ladders(), brains.ladder_speed(), here, goal),
                brains.ladder_speed(),
            )
        };
        let toward = |body: &mut Gd<Node3D>, ladder: &Aabb| {
            let into = flat(ladder.center() - here);
            if into.length() > 0.05 {
                let wish: Vector3 = read(body, &k.wish);
                write(body, &k.wish, into.normalized() * wish.length().max(1.0));
            }
        };
        if let Some(ladder) = &ladder
            && flat_off(ladder, here) <= LADDER_TOUCH
        {
            let top = (goal.y + 0.1).min(ladder.end().y + LADDER_OVER);
            write(&mut body, &k.climb_top, top);
            write(&mut body, &k.climb_speed, speed);
            if here.y < ladder.end().y && flat_off(ladder, here) > 0.0 {
                toward(&mut body, ladder);
            }
            return;
        }
        let mut top: f64 = read(&body, &k.climb_top);
        if top - f64::from(here.y) > f64::from(LADDER_FINISH) {
            top = f64::NEG_INFINITY;
            write(&mut body, &k.climb_top, top);
        }
        let climbing = top > f64::from(here.y)
            && read::<f64>(&body, &k.climb_speed) > 0.0
            && !read::<bool>(&body, &k.hovering);
        if let Some(ladder) = &ladder
            && !climbing
        {
            toward(&mut body, ladder);
        }
    }

    /// The horde lets a zombie strike a survivor on the ground harder, and this one can.
    pub(super) fn strikes_down(&self, victim: &StringName) -> bool {
        self.body
            .as_ref()
            .is_some_and(|body| read::<StringName>(body, &self.k.kind) != "crawler")
            && self
                .brains()
                .is_some_and(|brains| brains.bind().rules().down_attack)
            && self.survivor_is(victim, "down")
    }

    /// Starts a swing at `victim`; false while one runs, is owed a pause, or the zombie staggers.
    pub(super) fn swing_at(&self, victim: &StringName) -> bool {
        let k = self.k;
        let now = self.now();
        if self.swinging() || now < self.get::<f64>(&k.next_swing) || self.staggered() {
            return false;
        }
        let down = self.strikes_down(victim);
        self.put(&k.swing_at, now);
        self.put(&k.swing_victim, victim.clone());
        self.put(&k.swing_landed, false);
        self.put(&k.swing_down, down);
        self.anim(if down {
            anim::STRIKE_DOWN
        } else {
            anim::ATTACK
        });
        true
    }

    /// Lands and ends the swing that runs.
    pub(super) fn advance_swing(&self) {
        let k = self.k;
        let swing_at: f64 = self.get(&k.swing_at);
        if swing_at == f64::INFINITY {
            return;
        }
        let now = self.now();
        let scale = self.attack_scale();
        match beat::swing_step(swing_at, self.get(&k.swing_landed), now, scale) {
            beat::SWING_LAND => {
                self.put(&k.swing_landed, true);
                self.land_swing();
            }
            beat::SWING_END => {
                self.put(&k.swing_at, f64::INFINITY);
                let next = beat::swing_next(now, scale, self.tune("attack_interval", 0.9));
                self.put(&k.next_swing, next);
            }
            _ => {}
        }
    }

    fn land_swing(&self) {
        let k = self.k;
        let victim: StringName = self.get(&k.swing_victim);
        let at = self.survivor_at(&victim);
        let here = self.here();
        if at == Vector3::INF
            || flat_gap(here, at) > self.tune("reach", 1.5) + 0.45
            || (at.y - here.y).abs() >= REACH_UP
        {
            return;
        }
        let mut damage = self.tune("damage", 2.0);
        if self.get::<bool>(&k.swing_down) {
            damage *= self
                .config()
                .map_or(1.0, |config| read::<f64>(&config, &k.down_attack_damage));
        }
        #[cfg(feature = "motor")]
        if let Some(mut horde) = self.horde.clone() {
            static HORDE: crate::stock::Stock = crate::stock::Stock::new("zz_horde.gd", &["melee"]);
            static GAME: crate::stock::Stock =
                crate::stock::Stock::new("zz_game.gd", &["zombie_hit"]);
            if HORDE.own(&horde) == 0
                && let Some(mut game) = horde.get("game").try_to::<Gd<Object>>().ok()
                && GAME.own(&game) == 0
            {
                let entity = crate::zz_asks::npc_id(&game, &mut horde, &self.npc);
                let scale = self.body.as_ref().map_or(1.0, |body| {
                    crate::horde_bodies::limb_scale(body.upcast_ref(), true)
                });
                super::hazards::hits::strike(
                    &mut game,
                    Some(self.npc.clone()),
                    entity,
                    &victim.to_variant(),
                    damage * scale,
                    false,
                );
                return;
            }
        }
        self.ask(&k.melee, &vslice![self.npc, victim, damage]);
    }

    /// How long a swing takes against the stock one.
    pub(super) fn attack_scale(&self) -> f64 {
        if ZOMBIE.own(&self.b) & ATTACK_SCALE != 0 {
            return self
                .call("_attack_scale", &[])
                .try_to_relaxed()
                .unwrap_or(1.0);
        }
        self.stock_attack_scale()
    }

    pub(super) fn stock_attack_scale(&self) -> f64 {
        let k = self.k;
        let burning = self
            .body
            .as_ref()
            .is_some_and(|body| read::<i64>(body, &k.flags) & FLAG_BURNING != 0);
        let scale = if burning { 0.8 } else { 1.0 };
        let rate = self
            .horde
            .as_ref()
            .map_or(1.0, |horde| read::<f64>(horde, &k.box_attack_rate));
        if rate == 1.0 || rate <= 0.0 || !COMMON.extends(&self.b) {
            return scale;
        }
        let runner = self.brains().is_some_and(|brains| {
            self.get::<f64>(&k.runner_roll) < brains.bind().rules().runner_fraction
        });
        if runner { scale / rate } else { scale }
    }

    /// Closes in on the quarry and hits it; false without one.
    pub(super) fn melee_chase(&self, speed: f64) -> bool {
        let quarry = self.quarry();
        if quarry.is_empty() {
            return false;
        }
        let at = self.survivor_at(&quarry);
        if at == Vector3::INF {
            return false;
        }
        let here = self.here();
        let mut reach = self.tune("reach", 1.5);
        if self.strikes_down(&quarry) {
            reach = reach.min(1.1);
        }
        if flat_gap(here, at) <= reach && (at.y - here.y).abs() < REACH_UP {
            self.halt();
            self.face(at - here);
            if !self.swinging() {
                self.swing_at(&quarry);
            }
        } else if !self.swinging() {
            self.chase_to(at, speed, SPACING);
            self.anim(anim::RUN);
        } else {
            self.go_to(at, speed * 0.35, SPACING);
        }
        true
    }

    pub(super) fn bash_if_barred(&self, delta: f64) {
        let k = self.k;
        if self.get::<bool>(&k.bashing) {
            self.put(&k.bashing, false);
        }
        let Some(body) = &self.body else {
            return;
        };
        let wish = self.wish();
        if wish.length() < 0.5 || read::<bool>(body, &k.flying) {
            return;
        }
        let here = self.here();
        let Some(barred) = self
            .brains()
            .and_then(|brains| brains.bind().barred(here, wish))
        else {
            return;
        };
        let barred = StringName::from(&barred).to_variant();
        self.put(&k.bashing, true);
        self.halt();
        if let Ok(centre) = self
            .ask(&k.barricade_centre, std::slice::from_ref(&barred))
            .try_to::<Vector3>()
        {
            self.face(centre - here);
        }
        self.anim(anim::ATTACK);
        self.ask(
            &k.bash,
            &[barred, self.npc.to_variant(), delta.to_variant()],
        );
    }

    pub(super) fn note_unstick(&self, what: &str) {
        static BRAIN: crate::stock::Stock =
            crate::stock::Stock::new("zz_zombie_brain.gd", &["note_unstick", "now"]);
        if !BRAIN.extends(&self.b) || BRAIN.own(&self.b) != 0 {
            self.b.clone().call(&self.k.note_unstick, vslice![what]);
            return;
        }
        let mut log = self.b.get("unstick_log").to::<godot::builtin::AnyArray>();
        let at = self.here().snapped(Vector3::ONE * 0.1);
        log.push(&format!("{:.1} {what} at {at}", self.now()).to_variant());
        if log.len() > 6 {
            log.pop_front();
        }
    }

    /// `ZzUnstick.nudge` on its body.
    pub(super) fn nudge(&self, forward: Vector3) -> bool {
        #[cfg(all(
            feature = "npc_director",
            feature = "npc_ai_think",
            feature = "volumes",
            feature = "spawn"
        ))]
        {
            static BRAIN: crate::stock::Stock =
                crate::stock::Stock::new("zz_zombie_brain.gd", &["_unstick_nudge", "body"]);
            if BRAIN.extends(&self.b) && BRAIN.own(&self.b) == 0 {
                return self
                    .body
                    .clone()
                    .and_then(|body| body.try_cast::<godot::classes::CharacterBody3D>().ok())
                    .is_some_and(|body| crate::zz_horde_tick::watch::nudge(body, forward));
            }
        }
        self.b
            .clone()
            .call(&self.k.unstick_nudge, &[forward.to_variant()])
            .booleanize()
    }

    /// Gets a zombie moving again that wants to walk and has not left its place for `unstick_seconds`.
    fn unstick_watch(&self, delta: f64) {
        let k = self.k;
        let here = self.here();
        let wish = self.wish();
        let limit = self
            .config()
            .map_or(0.0, |config| read::<f64>(&config, &k.unstick_seconds));
        let flying = self
            .body
            .as_ref()
            .is_some_and(|body| read::<bool>(body, &k.flying));
        let no_try = self.body.is_none() || self.get::<bool>(&k.bashing) || self.swinging();
        let waited: f64 = self.get(&k.watch_for);
        let stage: i64 = self.get(&k.watch_stage);
        let step = beat::unstick_step(
            flying,
            limit,
            no_try,
            f64::from(wish.length()),
            v3(here),
            v3(self.get(&k.watch_at)),
            waited,
            stage,
            delta,
        );
        match step {
            beat::WATCH_HOLD => return,
            beat::WATCH_RESET => {
                self.put(&k.watch_at, Vector3::INF);
                self.put(&k.watch_for, 0.0f64);
                return;
            }
            beat::WATCH_ANCHOR => {
                self.put(&k.watch_at, here);
                self.put(&k.watch_for, 0.0f64);
                self.put(&k.watch_stage, 0i64);
                return;
            }
            beat::WATCH_COUNT => {
                self.put(&k.watch_for, waited + delta);
                return;
            }
            _ => self.put(&k.watch_for, 0.0f64),
        }
        let quarry = self.quarry();
        let goal = if quarry.is_empty() {
            Vector3::INF
        } else {
            self.survivor_at(&quarry)
        };
        let forward = if goal == Vector3::INF {
            wish
        } else {
            goal - here
        };
        if step == beat::WATCH_NUDGE && self.nudge(forward) {
            self.note_unstick("watch nudge");
            self.put(&k.watch_stage, 1i64);
            self.put(&k.watch_at, self.here());
            return;
        }
        let aim = if goal == Vector3::INF {
            here + forward.try_normalized().unwrap_or(Vector3::ZERO) * 6.0
        } else {
            goal
        };
        #[cfg(all(
            feature = "npc_director",
            feature = "npc_ai_think",
            feature = "volumes",
            feature = "spawn"
        ))]
        let moved = {
            static BRAIN: crate::stock::Stock =
                crate::stock::Stock::new("zz_zombie_brain.gd", &["_unstick_relocate", "body"]);
            if BRAIN.extends(&self.b) && BRAIN.own(&self.b) == 0 {
                self.body
                    .clone()
                    .and_then(|body| body.try_cast::<godot::classes::CharacterBody3D>().ok())
                    .is_some_and(|body| {
                        crate::zz_horde_tick::watch::relocate(body.clone(), aim, false)
                            || crate::zz_horde_tick::watch::relocate(body, aim, true)
                    })
            } else {
                self.b
                    .clone()
                    .call(&k.unstick_relocate, vslice![aim])
                    .booleanize()
            }
        };
        #[cfg(not(all(
            feature = "npc_director",
            feature = "npc_ai_think",
            feature = "volumes",
            feature = "spawn"
        )))]
        let moved = self
            .b
            .clone()
            .call(&k.unstick_relocate, vslice![aim])
            .booleanize();
        if moved {
            self.note_unstick("watch relocate");
            self.put(&k.watch_at, Vector3::INF);
            self.put(&k.watch_stage, 0i64);
            return;
        }
        self.note_unstick(&format!("watch failed stage {stage}"));
        self.put(&k.watch_stage, 1i64);
    }
}

/// The nearest ladder that leads from `here` up to `goal`.
fn ladder_to(ladders: &[Aabb], speed: f64, here: Vector3, goal: Vector3) -> Option<Aabb> {
    if speed <= 0.0 || goal == Vector3::INF || goal.y - here.y <= STEP_UP {
        return None;
    }
    let mut best = None;
    let mut nearest = LADDER_APPROACH;
    for ladder in ladders {
        let off = flat_off(ladder, here);
        if here.y >= ladder.position.y - 1.0 && here.y <= ladder.end().y && off <= nearest {
            nearest = off;
            best = Some(*ladder);
        }
    }
    best
}

/// How far `at` is from the side of a ladder, level.
fn flat_off(ladder: &Aabb, at: Vector3) -> f32 {
    let end = ladder.end();
    let x = (ladder.position.x - at.x).max(at.x - end.x).max(0.0);
    let z = (ladder.position.z - at.z).max(at.z - end.z).max(0.0);
    x.hypot(z)
}

/// The moves of a zombie's brain for its scripts: a player-held body, and what a pack's special does.
#[derive(GodotClass)]
#[class(base = RefCounted)]
pub struct GSSimZzBrains {}

#[godot_api]
impl IRefCounted for GSSimZzBrains {
    fn init(_base: Base<RefCounted>) -> Self {
        THINKING.store(true, Ordering::Relaxed);
        Self {}
    }
}

pub(super) fn with<T>(brain: &Gd<Object>, otherwise: T, run: impl FnOnce(&Z) -> T) -> T {
    KEYS.with(|k| match Z::of(k, brain) {
        Some(z) => run(&z),
        None => otherwise,
    })
}

#[godot_api]
impl GSSimZzBrains {
    /// One whole think of [param brain], as the paced scheduler runs it.
    #[func]
    fn think(&self, brain: Gd<Object>, owed: f64) -> i64 {
        crate::calls::hit("GSSimZzBrains.think");
        think(&brain, owed)
    }

    #[func]
    fn go_to(&self, brain: Gd<Object>, to: Vector3, speed: f64, spacing: f64) {
        crate::calls::hit("GSSimZzBrains.go_to");
        with(&brain, (), |z| z.go_to(to, speed, spacing));
    }

    #[func]
    fn chase_to(&self, brain: Gd<Object>, at: Vector3, speed: f64, spacing: f64) {
        crate::calls::hit("GSSimZzBrains.chase_to");
        with(&brain, (), |z| z.chase_to(at, speed, spacing));
    }

    #[func]
    fn melee_chase(&self, brain: Gd<Object>, speed: f64) -> bool {
        crate::calls::hit("GSSimZzBrains.melee_chase");
        with(&brain, false, |z| z.melee_chase(speed))
    }

    #[func]
    fn swing_at(&self, brain: Gd<Object>, victim: StringName) -> bool {
        crate::calls::hit("GSSimZzBrains.swing_at");
        with(&brain, false, |z| z.swing_at(&victim))
    }

    #[func]
    fn advance_swing(&self, brain: Gd<Object>) {
        crate::calls::hit("GSSimZzBrains.advance_swing");
        with(&brain, (), |z| z.advance_swing());
    }

    /// The stock length of a swing against 1.
    #[func]
    fn attack_scale(&self, brain: Gd<Object>) -> f64 {
        crate::calls::hit("GSSimZzBrains.attack_scale");
        with(&brain, 1.0, |z| z.stock_attack_scale())
    }

    #[func]
    fn quarry(&self, brain: Gd<Object>) -> StringName {
        crate::calls::hit("GSSimZzBrains.quarry");
        with(&brain, StringName::default(), |z| z.quarry())
    }

    /// A common's stock decision.
    #[func]
    fn common_decide(&self, brain: Gd<Object>) {
        crate::calls::hit("GSSimZzBrains.common_decide");
        with(&brain, (), brains_common::decide);
    }

    /// Alerts a common to [param who] at [param noise] for [param extra] seconds more.
    #[func]
    fn begin_alert(&self, brain: Gd<Object>, who: StringName, noise: Vector3, extra: f64) {
        crate::calls::hit("GSSimZzBrains.begin_alert");
        with(&brain, (), |z| {
            brains_common::begin_alert(z, &who, noise, extra)
        });
    }

    /// The unstick watchdog alone, for a suite that shows it a body mid-hop.
    #[func]
    fn unstick_watch(&self, brain: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimZzBrains.unstick_watch");
        with(&brain, (), |z| z.unstick_watch(delta));
    }

    /// A special's stock decision.
    #[func]
    fn special_decide(&self, brain: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimZzBrains.special_decide");
        with(&brain, (), |z| brains_special::decide(z, None, delta));
    }

    #[func]
    fn choose_victim(&self, brain: Gd<Object>) -> StringName {
        crate::calls::hit("GSSimZzBrains.choose_victim");
        with(&brain, StringName::default(), brains_special::choose_victim)
    }

    /// The living survivors, without the player who holds this zombie.
    #[func]
    fn hunted(&self, brain: Gd<Object>) -> VarArray {
        crate::calls::hit("GSSimZzBrains.hunted");
        with(&brain, VarArray::new(), |z| {
            brains_special::hunted(z)
                .iter()
                .map(|(id, _)| id.to_variant())
                .collect()
        })
    }

    #[func]
    fn ready_to_strike(&self, brain: Gd<Object>, target: StringName) -> bool {
        crate::calls::hit("GSSimZzBrains.ready_to_strike");
        with(&brain, false, |z| {
            brains_special::ready_to_strike(z, &target)
        })
    }

    #[func]
    fn hidden_spot_near(
        &self,
        brain: Gd<Object>,
        id: StringName,
        near: f64,
        far: f64,
        need_line: bool,
    ) -> Vector3 {
        crate::calls::hit("GSSimZzBrains.hidden_spot_near");
        with(&brain, Vector3::INF, |z| {
            brains_special::hidden_spot_near(z, &id, near, far, need_line)
        })
    }

    #[func]
    fn claw_if_close(&self, brain: Gd<Object>, speed: f64, within: f64) -> bool {
        crate::calls::hit("GSSimZzBrains.claw_if_close");
        with(&brain, false, |z| {
            brains_special::claw_if_close(z, speed, within)
        })
    }

    /// Where a survivor will be in [param seconds], from the speed this zombie remembers.
    #[func]
    fn lead(&self, brain: Gd<Object>, id: StringName, seconds: f64) -> Vector3 {
        crate::calls::hit("GSSimZzBrains.lead");
        with(&brain, Vector3::INF, |z| {
            brains_special::lead(z, &id, seconds)
        })
    }
}
