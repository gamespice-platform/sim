//! zz-mutants' special infected. A pack's brain names its special in `native_act` and its think runs here, from the
//! choice of a victim to what it does with one; a brain that leaves `native_act` empty is asked through its script.

use godot::prelude::*;
pub(super) mod actions;

use super::brains::{GSSimZzBrains, Z, anim, flat, flat_gap, with};
use super::{
    brains_common, brains_special, mutants_brute, mutants_fly, mutants_leap, mutants_sleeper,
    mutants_spit,
};
use crate::gs_npc_ai::npc;
use crate::names::{held, names, read, write};

pub(super) const DRIVE_ABILITY: i64 = 2;
/// `ZzZombieBody.GRAVITY`.
pub(super) const GRAVITY: f64 = 20.0;

names!(Names {
    blame = "_blame",
    angry = "_angry",
    areas,
    beam,
    bile,
    charge_from = "_charge_from",
    controller,
    cooldown_until = "_cooldown_until",
    dive_cool_until = "_dive_cool_until",
    direction = "_direction",
    director,
    drive,
    drive_pitch,
    eat_at = "_eat_at",
    eat_finished,
    eat_taken = "_eat_taken",
    eat_victim = "_eat_victim",
    flight_ready_at = "_flight_ready_at",
    flight_until = "_flight_until",
    flow,
    flying,
    enraged_until = "_enraged_until",
    game,
    goo_trail,
    grudge = "_grudge",
    guns = "_guns",
    hazards,
    heard = "_heard",
    hover,
    hover_velocity,
    hovering,
    id,
    instance_id,
    is_severed,
    knock,
    knocked = "_knocked",
    known_parts = "_known_parts",
    last_at = "_last_at",
    last_hit_survivor = "_last_hit_survivor",
    launched_at = "_launched_at",
    leapt_at = "_leapt_at",
    limbs,
    line_lost_since = "_line_lost_since",
    loose_prop_near,
    melee,
    meta,
    meter,
    native_act,
    nearest_hazard,
    next_swing = "_next_swing",
    npcs = "_npcs",
    pin,
    pinning,
    player_by_id,
    projectile,
    quarry = "_quarry",
    quarry_down_at = "_quarry_down_at",
    ray_hit,
    recover_until = "_recover_until",
    retreat_until = "_retreat_until",
    scream,
    seed,
    shooter = "_shooter",
    shot_at = "_shot_at",
    slam,
    spawner,
    spit_at = "_spit_at",
    state,
    swing_at = "_swing_at",
    swing_down = "_swing_down",
    swing_landed = "_swing_landed",
    target_at = "_target_at",
    throw_at = "_throw_at",
    throw_target = "_throw_target",
    thrown = "_thrown",
    tongue_hits_at = "_tongue_hits_at",
    unpin,
    velocity,
    victim,
    vomit_at = "_vomit_at",
    wish,
    yaw,
});
thread_local! {
    static NAMES: Names = Names::default();
}

/// The specials whose think is Rust, by the name a brain gives in `native_act`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Act {
    Spitter,
    Bloater,
    Screamer,
    Strangler,
    OilMonster,
    Leaper,
    Rider,
    Ram,
    Crawler,
    Riot,
    Brute,
    Mutant,
    Sleeper,
}

impl Act {
    pub(super) fn of(b: &Gd<Object>) -> Option<Self> {
        let name: StringName = NAMES.with(|m| read(b, &m.native_act));
        if name.is_empty() {
            return None;
        }
        Some(match name.to_string().as_str() {
            "spitter" => Self::Spitter,
            "bloater" => Self::Bloater,
            "screamer" => Self::Screamer,
            "strangler" => Self::Strangler,
            "oil_monster" => Self::OilMonster,
            "leaper" => Self::Leaper,
            "rider" => Self::Rider,
            "ram" => Self::Ram,
            "crawler" => Self::Crawler,
            "riot" => Self::Riot,
            "brute" => Self::Brute,
            "mutant" => Self::Mutant,
            "sleeper" => Self::Sleeper,
            _ => return None,
        })
    }

    pub(super) fn may_retreat(self) -> bool {
        matches!(
            self,
            Self::Spitter | Self::Screamer | Self::Strangler | Self::Leaper | Self::Rider
        )
    }
}

/// One special as its think sees it: the zombie, and the names only the pack's brains have.
pub(super) struct Special<'a> {
    pub(super) z: &'a Z<'a>,
    pub(super) m: &'a Names,
}

/// The whole decision of `act`.
pub(super) fn decide(z: &Z, act: Act, delta: f64) {
    match act {
        Act::Mutant => on(z, |s| mutants_fly::decide(s, delta)),
        Act::Sleeper => on(z, |s| mutants_sleeper::decide(s, delta)),
        _ => brains_special::decide(z, Some(act), delta),
    }
    if act == Act::OilMonster {
        on(z, mutants_spit::leak);
    }
}

/// What `act` does about the victim it chose.
pub(super) fn special(z: &Z, act: Act, victim: &StringName, delta: f64) {
    on(z, |s| match act {
        Act::Spitter => mutants_spit::spitter(s, victim),
        Act::Bloater => mutants_spit::bloater(s, victim),
        Act::Screamer => mutants_spit::screamer(s, victim),
        Act::Strangler => mutants_spit::strangler(s, victim),
        Act::OilMonster => mutants_spit::oil_monster(s, victim),
        Act::Leaper => mutants_leap::leaper(s, victim),
        Act::Rider => mutants_leap::rider(s, victim),
        Act::Crawler => mutants_leap::crawler(s, victim),
        Act::Ram => mutants_brute::ram(s, victim, delta),
        Act::Riot => mutants_brute::riot(s, victim),
        Act::Brute => mutants_brute::brute(s, victim),
        Act::Mutant | Act::Sleeper => {}
    });
}

/// What `act` does while it holds a survivor.
pub(super) fn holding(z: &Z, act: Act, delta: f64) {
    on(z, |s| match act {
        Act::Strangler => mutants_spit::strangler_holding(s),
        Act::OilMonster => mutants_spit::oil_monster_holding(s),
        Act::Rider => mutants_leap::rider_holding(s),
        Act::Ram if z.state() == "charge" => mutants_brute::charge(s, delta),
        Act::Crawler => s.pose(anim::GRAB),
        _ => s.pose(anim::PIN),
    });
}

/// The survivor `act` goes for.
pub(super) fn choose(z: &Z, act: Act) -> StringName {
    on(z, |s| {
        if act == Act::Brute {
            return mutants_brute::choose(s);
        }
        brains_special::choose_by(z, |id| s.allowed(act, id), |id, at| s.bonus(act, id, at))
    })
}

/// The brute's swing.
pub(super) fn advance_swing(z: &Z) {
    on(z, mutants_brute::advance_swing);
}

fn on<T>(z: &Z, run: impl FnOnce(&Special) -> T) -> T {
    NAMES.with(|m| run(&Special { z, m }))
}

pub(super) fn driven_ability(z: &Z, act: Act, delta: f64, pressed: i64) -> bool {
    on(z, |s| driven(s, act, delta, pressed))
}

fn driven(s: &Special, act: Act, delta: f64, pressed: i64) -> bool {
    match act {
        Act::Spitter => mutants_spit::spitter_driven(s, pressed),
        Act::Leaper => mutants_leap::leaper_driven(s, pressed),
        Act::Rider => mutants_leap::rider_driven(s, pressed),
        Act::Ram => mutants_brute::ram_driven(s, delta, pressed),
        Act::Brute => mutants_brute::brute_driven(s, pressed),
        _ => false,
    }
}

/// What a hit leaves in the special's mind, after the shared brain has dealt with it: whom the brute is angry at, who
/// shot the riot zombie, whom the sleeper blames, and what breaks off the oil monster's meal.
pub(super) fn hurt(brain: &Gd<Object>, amount: f64, by: &StringName) {
    let Some(act) = Act::of(brain) else {
        return;
    };
    if !matches!(
        act,
        Act::Brute | Act::Riot | Act::Sleeper | Act::OilMonster
    ) {
        return;
    }
    with(brain, (), |z| {
        on(z, |s| match act {
            Act::Brute if !by.is_empty() => s.add(&s.m.grudge, by, amount),
            Act::Riot if !by.is_empty() => {
                z.put(&s.m.shooter, by.clone());
                z.put(&s.m.shot_at, z.now());
            }
            Act::Sleeper if z.state() == "sitting" || z.state() == "rising" => {
                s.add(&s.m.blame, by, 1000.0);
                z.put(&s.m.meter, z.tune("startle_seconds", 3.0));
            }
            Act::OilMonster if z.state() == "eat" => {
                z.put(&s.m.eat_taken, z.get::<f64>(&s.m.eat_taken) + amount);
            }
            _ => {}
        });
    });
}

#[godot_api(secondary)]
impl GSSimZzBrains {
    /// The special's move for the player who holds it; true while the move owns the body. The game's own
    /// `_driven_special` is this, for a class that overrides it and calls super.
    #[func]
    fn mutant_driven(&self, brain: Gd<Object>, delta: f64, pressed: i64) -> bool {
        crate::calls::hit("GSSimZzBrains.mutant_driven");
        let Some(act) = Act::of(&brain) else {
            return false;
        };
        with(&brain, false, |z| driven_ability(z, act, delta, pressed))
    }
}

pub(super) fn up(metres: f32) -> Vector3 {
    Vector3::new(0.0, metres, 0.0)
}

/// `Vector3.normalized`, which leaves a zero vector alone.
pub(super) fn norm(v: Vector3) -> Vector3 {
    v.try_normalized().unwrap_or(Vector3::ZERO)
}

/// The throw that lands on `to` at about `speed` under `gravity`.
pub(super) fn launch_to(from: Vector3, to: Vector3, speed: f64, gravity: f64) -> Vector3 {
    let along = flat(to - from);
    let far = f64::from(along.length());
    let seconds = (far / speed.max(1.0)).max(0.2);
    let rise = (f64::from(to.y - from.y) + 0.5 * gravity * seconds * seconds) / seconds;
    norm(along) * (far / seconds) as f32 + up(rise.clamp(2.0, 14.0) as f32)
}

impl Special<'_> {
    /// Adds `amount` to what the brain's dictionary `name` holds for `id`.
    fn add(&self, name: &StringName, id: &StringName, amount: f64) {
        let mut held: VarDictionary = self.z.get(name);
        let before = held
            .get(id)
            .and_then(|value| value.try_to_relaxed::<f64>().ok())
            .unwrap_or(0.0);
        held.set(id, before + amount);
    }

    pub(super) fn cooled(&self) -> bool {
        self.z.now() >= self.z.get::<f64>(&self.m.cooldown_until)
    }

    pub(super) fn cool_down(&self, seconds: f64) {
        self.z.put(&self.m.cooldown_until, self.z.now() + seconds);
    }

    pub(super) fn begin_retreat(&self, seconds: f64) {
        self.z.put(&self.m.retreat_until, self.z.now() + seconds);
        self.z.go("retreat");
    }

    /// The flat distance to a survivor; infinity for one who is not alive.
    pub(super) fn gap(&self, id: &StringName) -> f64 {
        let at = self.z.survivor_at(id);
        if at == Vector3::INF {
            return f64::INFINITY;
        }
        flat_gap(self.z.here(), at)
    }

    pub(super) fn reacted(&self) -> bool {
        brains_common::has_reacted(self.z, self.z.now())
    }

    pub(super) fn facing(&self) -> Vector3 {
        npc::facing(&self.z.npc)
    }

    /// Stands still in `pose`.
    pub(super) fn pose(&self, pose: i64) {
        self.z.halt();
        self.z.anim(pose);
    }

    pub(super) fn walk(&self, to: Vector3, speed: f64, spacing: f64, pose: i64) {
        self.z.go_to(to, speed, spacing);
        self.z.anim(pose);
    }

    /// The swing's pose while it swings, else standing.
    pub(super) fn swing_pose(&self) {
        self.z.anim(if !self.z.swinging() {
            anim::IDLE
        } else if self.z.get::<bool>(&self.m.swing_down) {
            anim::STRIKE_DOWN
        } else {
            anim::ATTACK
        });
    }

    /// A moment kept in `name` that has come: it is cleared.
    pub(super) fn due(&self, name: &StringName) -> bool {
        let at: f64 = self.z.get(name);
        if at == f64::INFINITY || self.z.now() < at {
            return false;
        }
        self.z.put(name, f64::INFINITY);
        true
    }

    pub(super) fn game(&self) -> Option<Gd<Object>> {
        held(self.z.horde.as_ref()?, &self.m.game)
    }

    pub(super) fn spawner(&self) -> Option<Gd<Object>> {
        held(self.z.horde.as_ref()?, &self.m.spawner)
    }

    pub(super) fn player(&self, id: &StringName) -> Option<Gd<Object>> {
        let mut game = self.game()?;
        static GAME: crate::stock::Stock =
            crate::stock::Stock::new("zz_game.gd", &["player_by_id"]);
        if !GAME.extends(&game) || GAME.own(&game) != 0 {
            return game.call(&self.m.player_by_id, vslice![*id]).try_to().ok();
        }
        crate::zz_asks::player(&game, &id.to_variant())
    }

    pub(super) fn pin(&self, victim: &StringName, how: &str) -> bool {
        actions::pin(self, victim, how)
    }
    pub(super) fn pinned(&self) -> StringName {
        actions::pinned(self)
    }
    pub(super) fn unpin(&self) {
        actions::unpin(self)
    }
    pub(super) fn projectile(&self, kind: &str, from: Vector3, velocity: Vector3, amount: f64) {
        actions::projectile(self, kind, from, velocity, amount);
    }

    pub(super) fn melee(&self, victim: &StringName, amount: f64) {
        if let Some(mut horde) = self.z.horde.clone() {
            super::boards::melee(&mut horde, &self.z.npc, victim, amount);
        }
    }

    pub(super) fn knock(&self, victim: &StringName, from: Vector3, amount: f64) {
        actions::knock(self, victim, from, amount);
    }

    /// Where the world stops a ray; infinity for a clear one.
    pub(super) fn ray(&self, from: Vector3, to: Vector3) -> Vector3 {
        let Some(mut game) = self.game() else {
            return Vector3::INF;
        };
        #[cfg(feature = "volumes")]
        return super::loot::ray(&game, from, to);
        #[cfg(not(feature = "volumes"))]
        game.call(&self.m.ray_hit, vslice![from, to])
            .try_to()
            .unwrap_or(Vector3::INF)
    }

    pub(super) fn leap(&self, velocity: Vector3) {
        if let Some(mut body) = self.z.body.clone() {
            brains_common::launch(&mut body.upcast(), velocity);
        }
    }

    pub(super) fn body<T: FromGodot + Default>(&self, name: &StringName) -> T {
        self.z
            .body
            .as_ref()
            .map(|body| read(body, name))
            .unwrap_or_default()
    }

    pub(super) fn set_body(&self, name: &StringName, value: impl ToGodot) {
        if let Some(mut body) = self.z.body.clone() {
            write(&mut body, name, value);
        }
    }

    pub(super) fn flag(&self, flag: i64, on: bool) {
        if let Some(mut body) = self.z.body.clone() {
            static BODY: crate::stock::Stock =
                crate::stock::Stock::new("zz_zombie_body.gd", &["set_flag"]);
            if BODY.extends(&body) && BODY.own(&body) == 0 {
                let old = body.get("flags").to::<i64>();
                let value = if on { old | flag } else { old & !flag };
                body.set("flags", &value.to_variant());
            } else {
                body.call("set_flag", vslice![flag, on]);
            }
        }
    }

    pub(super) fn on_floor(&self) -> bool {
        self.z.body.clone().is_some_and(|mut body| {
            if let Ok(character) = body.clone().try_cast::<godot::classes::CharacterBody3D>() {
                return character.is_on_floor();
            }
            body.call("is_on_floor", &[]).booleanize()
        })
    }

    fn yaw(&self) -> f32 {
        held::<Object>(&self.z.b, &self.m.drive)
            .map_or(0.0, |drive| read::<f64>(&drive, &self.m.yaw) as f32)
    }

    /// Turns the body to where its player looks.
    pub(super) fn turn_to_player(&self) {
        if let Some(mut body) = self.z.body.clone() {
            let turn = body.get_rotation();
            body.set_rotation(Vector3::new(turn.x, self.yaw(), turn.z));
        }
    }

    pub(super) fn driven_forward(&self) -> Vector3 {
        Basis::from_axis_angle(Vector3::UP, self.yaw()) * Vector3::FORWARD
    }

    /// What the player aims at within `reach`.
    pub(super) fn driven_target(&self, from: Vector3, reach: f64) -> Vector3 {
        let pitch = self.z.get::<f64>(&self.m.drive_pitch) as f32;
        let aim = Basis::from_euler(EulerOrder::YXZ, Vector3::new(pitch, self.yaw(), 0.0))
            * Vector3::FORWARD;
        let to = from + aim * reach as f32;
        let hit = self.ray(from, to);
        if hit == Vector3::INF { to } else { hit }
    }

    /// How squarely a survivor looks at this zombie (cosine); `None` when that cannot be said.
    fn looked_at_by(&self, id: &StringName, at: Vector3) -> Option<f32> {
        let player = self.player(id)?;
        let aim = flat(crate::zz_survivor::aim(&player)?);
        let to_me = flat(self.z.here() - at);
        (aim != Vector3::ZERO && to_me.length() > 0.1).then(|| norm(aim).dot(norm(to_me)))
    }

    fn allowed(&self, act: Act, id: &StringName) -> bool {
        match act {
            Act::Spitter | Act::Screamer | Act::Mutant => self.z.survivor_is(id, "alive"),
            Act::OilMonster => {
                self.z.survivor_is(id, "alive")
                    && (!self.z.survivor_is(id, "pinned")
                        || *id == self.z.get::<StringName>(&self.m.eat_victim))
            }
            _ => brains_special::stock_allowed(self.z, id),
        }
    }

    fn bonus(&self, act: Act, id: &StringName, at: Vector3) -> f64 {
        let z = self.z;
        let when = |on: bool, value: f64| if on { value } else { 0.0 };
        match act {
            Act::Spitter => {
                when(
                    z.survivor_is(id, "pinned") || z.survivor_is(id, "down"),
                    -40.0,
                ) - 16.0 * brains_special::company(z, at, 4.0, id) as f64
            }
            Act::Bloater => {
                -14.0 * brains_special::company(z, at, 5.0, &StringName::default()) as f64
            }
            Act::Screamer => when(z.line_clear(z.here() + up(1.8), at + up(1.4)), -15.0),
            Act::Strangler => mutants_spit::ahead_on_the_way(self, at),
            Act::OilMonster => when(mutants_spit::edible(self, id), -60.0),
            Act::Leaper => when(
                self.looked_at_by(id, at).is_some_and(|look| look < 0.2),
                -10.0,
            ),
            Act::Crawler => when(
                self.looked_at_by(id, at).is_some_and(|look| look < 0.3),
                -8.0,
            ),
            Act::Ram => when(!z.line_clear(z.here() + up(1.0), at + up(1.0)), 25.0),
            Act::Riot => when(
                *id == z.get::<StringName>(&self.m.shooter)
                    && z.now() - z.get::<f64>(&self.m.shot_at) < 4.0,
                -12.0,
            ),
            _ => 0.0,
        }
    }
}
