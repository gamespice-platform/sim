//! `GSSimMonsterBrain`: the states of zz-historical-monsters' `zhm_brain.gd`.
//!
//! What a subclass may read or replace (a mounted pack's wrapper does) stays a variable or a method
//! of the script: the variables are read and written there, and a replaced method is called. The
//! `#[func]`s that a stock script method forwards to never look for the replacement, so a
//! replacement may call `super`.

use std::cell::Cell;

use godot::classes::CharacterBody3D;
use godot::prelude::*;

use super::{KEYS, Link, Mind, TRACKING, Victim, flat, number, victims};
use crate::any_dict;
use crate::gs_npc_ai::{motion, npc};
use crate::names::{held, names, read, write};
use crate::stock::Stock;

names!(MonsterKeys {
    add_bleed = "_add_bleed",
    attack_scale,
    bleeds = "_bleeds",
    body = "_body",
    claws = "_claws",
    cooldown = "_cooldown",
    d,
    director,
    go_to,
    hit = "_hit",
    hit_victims = "_hit_victims",
    horde,
    land,
    locked_dir = "_locked_dir",
    locked_target = "_locked_target",
    perception = "_perception",
    prey,
    set_action = "_set_action",
    speed_scale,
    status = "_status",
    survivors = "_survivors",
    targets_within = "_targets_within",
    tick_bleeds = "_tick_bleeds",
    tick_leap = "_tick_leap",
    variant,
    zhm_hit,
    zhm_status,
    zhm_targets,
    zhm_targets_within,
});

thread_local! {
    static MONSTER: MonsterKeys = MonsterKeys::default();
}

const BODY: u32 = 1;
const HOST: u32 = 1 << 1;
const HIT: u32 = 1 << 2;
const STATUS: u32 = 1 << 3;
const ADD_BLEED: u32 = 1 << 4;
const TICK_BLEEDS: u32 = 1 << 5;
const TARGETS_WITHIN: u32 = 1 << 6;
const SET_ACTION: u32 = 1 << 7;
const TICK_LEAP: u32 = 1 << 8;
const SCALE: u32 = 1 << 9;

/// The pack's own host: without a version of these it reads gs-npc's candidates.
static HOST_OF_PACK: Stock = Stock::new("zhm_host.gd", &["zhm_targets", "zhm_targets_within"]);
static HOST_OF_ZZ: Stock = Stock::new("zz_monster_host.gd", &["zhm_targets"]);
static BRAIN: Stock = Stock::new(
    "zhm_brain.gd",
    &[
        "_body",
        "_host",
        "_hit",
        "_status",
        "_add_bleed",
        "_tick_bleeds",
        "_targets_within",
        "_set_action",
        "_tick_leap",
        "_scale",
    ],
);

/// How far above or below the monster an attack still reaches.
const REACH_HEIGHT: f64 = 3.5;
/// Bites and claws hit what they face: a dot-product floor.
const CONE: f64 = 0.2;
/// No cone at all.
const AROUND: f64 = -2.0;
/// What a leap falls with.
const FALL: f64 = 9.8;

// The effects, as the script names them to `tick_action`.
const BITE: i64 = 0;
const CLAW: i64 = 1;
const MAUL: i64 = 2;
const SWEEP: i64 = 3;
const ROAR: i64 = 4;
const SLAM: i64 = 5;

/// One monster's mind. Its methods are the state machine's callables; each takes the machine's context.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimMonsterBrain {
    link: Link,
    /// Swings of the maul landed so far.
    combo: Cell<i64>,
}

fn is_own(m: &Mind, hook: u32) -> bool {
    BRAIN.own(&m.b) & hook != 0
}

fn body(m: &Mind) -> Option<Gd<Node>> {
    if is_own(m, BODY) {
        #[cfg(all(
            feature = "zombie",
            feature = "figure",
            feature = "present",
            feature = "crowd",
            feature = "brain",
            feature = "survivors",
            feature = "threat"
        ))]
        if let Some(adapter) = crate::zz::pack_brain::body(&m.b) {
            return Some(adapter);
        }
        MONSTER
            .with(|k| m.b.clone().call(&k.body, &[]))
            .try_to::<Option<Gd<Node>>>()
            .ok()
            .flatten()
    } else {
        m.node()
    }
}

/// A factor the body answers with when it has [param method], else 1.
fn scale(m: &Mind, method: &StringName) -> f64 {
    if is_own(m, SCALE) {
        return m
            .b
            .clone()
            .call("_scale", &[method.to_variant()])
            .try_to_relaxed()
            .unwrap_or(1.0);
    }
    let Some(mut body) = body(m) else { return 1.0 };
    if let Some(factor) = crate::pack_factor::of_adapter(&body, method) {
        return factor;
    }
    if !body.has_method(method) {
        return 1.0;
    }
    body.call(method, &[]).try_to_relaxed().unwrap_or(1.0)
}

fn act(m: &Mind, action: i64) {
    if is_own(m, SET_ACTION) {
        MONSTER.with(|k| m.b.clone().call(&k.set_action, &[action.to_variant()]));
    } else if let Some(mut body) = body(m) {
        KEYS.with(|k| write(&mut body, &k.action, action));
    }
}

/// One of the brain's dictionaries, the same one the script holds.
fn shared(m: &Mind, name: &StringName) -> VarDictionary {
    read(&m.b, name)
}

fn started(m: &Mind, id: &StringName) {
    let mut count = m.b.get("started").to::<VarDictionary>();
    let old = count.get(id).map_or(0, |v| v.to::<i64>());
    count.set(id, old + 1);
}

fn ready(m: &Mind, attack: &str) -> bool {
    let until = MONSTER.with(|k| number(&shared(m, &k.cooldown), attack, f64::NEG_INFINITY));
    m.now() >= until
}

fn rest(m: &Mind, attack: &str, seconds: f64) {
    let until = m.now() + seconds;
    MONSTER.with(|k| shared(m, &k.cooldown).set(&StringName::from(attack), until));
}

/// False when the blow of this state has landed already; marks it landed.
fn land_once(m: &Mind) -> bool {
    KEYS.with(|k| {
        let first = !read::<bool>(&m.b, &k.landed);
        if first {
            write(&mut m.b.clone(), &k.landed, true);
        }
        first
    })
}

/// The generated Zombie Zone body lands under gravity of its own. Its
/// chosen victims and damage still come from the monster's live hooks.
pub(crate) fn pack_landing(brain: &Gd<Object>, radius: f64, damage: f64) -> bool {
    let Ok(native) = brain.get("_native").try_to::<Gd<GSSimMonsterBrain>>() else {
        return false;
    };
    let native = native.bind();
    let Some(m) = native.link.mind() else {
        return false;
    };
    static CUSTOM: Stock = Stock::new("zhm_brain.gd", &["_impulse_to"]);
    for victim in within(&m, radius, AROUND) {
        let push = if CUSTOM.own(brain) != 0 {
            brain
                .clone()
                .call("_impulse_to", vslice![victim.at, 3.0f64])
                .to()
        } else {
            impulse(&m, victim.at, 3.)
        };
        hit(&m, &victim.id, damage, "pounce", push);
        native.wound(&m, &victim.id);
    }
    true
}

fn impulse(m: &Mind, at: Vector3, strength: f64) -> Vector3 {
    let way = flat(at - m.at);
    let dir = if way.length() > 0.01 {
        way.normalized()
    } else {
        Vector3::ZERO
    };
    dir * strength as f32 + Vector3::UP * (strength * 0.3) as f32
}

fn within(m: &Mind, radius: f64, cone: f64) -> Vec<Victim> {
    if is_own(m, TARGETS_WITHIN) {
        let rows = MONSTER.with(|k| {
            m.b.clone()
                .call(&k.targets_within, &[radius.to_variant(), cone.to_variant()])
        });
        return victims(
            &rows
                .try_to::<AnyArray>()
                .map(any_dict::array)
                .unwrap_or_default(),
        );
    }
    victims(&rows_within(m, radius, cone))
}

/// [fn rows_within] of the pack's own host, or of the one game-zombie-zone sets: read off gs-npc's candidates or the
/// horde's survivors. `None` when the host is to be asked.
fn stock_rows(
    host: &Gd<Object>,
    m: &Mind,
    forward: Vector3,
    radius: f64,
    cone: f64,
) -> Option<VarArray> {
    if !HOST_OF_PACK.extends(host) || HOST_OF_PACK.own(host) != 0 {
        return None;
    }
    let prey = MONSTER.with(|k| {
        let director = held::<Object>(host, &k.director)?;
        held::<Object>(&held::<Object>(&director, &k.perception)?, &k.prey)
    })?;
    let reach = gs_sim_senses::prey::Reach {
        from: crate::prey::v3(m.at),
        forward: crate::prey::v3(forward),
        radius,
        height: REACH_HEIGHT,
        cone,
    };
    Some(crate::prey::targets(&prey, &reach))
}

/// Everybody the host lets a monster hunt; game-zombie-zone's living survivors without asking it.
fn hunted(host: &mut Gd<Object>, k: &MonsterKeys) -> Vec<Victim> {
    if HOST_OF_ZZ.extends(host) && HOST_OF_ZZ.own(host) == 0 {
        let Some(horde) = held::<Object>(host, &k.horde) else {
            return Vec::new();
        };
        return crate::names::read_dict(&horde, &k.survivors)
            .iter_shared()
            .filter_map(|(id, row)| {
                let row = any_dict::element(&row);
                if !row.get("alive")?.booleanize() {
                    return None;
                }
                Some(Victim {
                    id: id.try_to_relaxed().ok()?,
                    at: row.get("position")?.try_to().ok()?,
                })
            })
            .collect();
    }
    if !host.has_method(&k.zhm_targets) {
        return Vec::new();
    }
    let all = host
        .call(&k.zhm_targets, &[])
        .try_to::<AnyArray>()
        .map(any_dict::array)
        .unwrap_or_default();
    victims(&all)
}

/// `{id, position, d}` of everybody within [param radius] over the floor, nearest first; with a cone
/// also in front of the monster.
fn rows_within(m: &Mind, radius: f64, cone: f64) -> VarArray {
    MONSTER.with(|k| {
        let Some(mut host) = m.host(is_own(m, HOST)) else {
            return VarArray::new();
        };
        let forward = flat(m.forward()).normalized_or_zero();
        if let Some(near) = stock_rows(&host, m, forward, radius, cone) {
            return near;
        }
        if host.has_method(&k.zhm_targets_within) {
            let near = host.call(
                &k.zhm_targets_within,
                &[
                    m.at.to_variant(),
                    forward.to_variant(),
                    radius.to_variant(),
                    REACH_HEIGHT.to_variant(),
                    cone.to_variant(),
                ],
            );
            if let Ok(near) = near.try_to::<AnyArray>() {
                return any_dict::array(near);
            }
        }
        let mut near: Vec<(f64, Victim)> = hunted(&mut host, k)
            .into_iter()
            .filter_map(|v| {
                let way = v.at - m.at;
                let far = motion::flat_length(way);
                let faced = cone <= -1.5
                    || far <= 0.5
                    || f64::from(forward.dot(flat(way).normalized_or_zero())) >= cone;
                (far <= radius && f64::from(way.y.abs()) <= REACH_HEIGHT && faced)
                    .then_some((far, v))
            })
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        KEYS.with(|names| {
            near.iter()
                .map(|(far, v)| {
                    let mut row = VarDictionary::new();
                    row.set(&names.id, &v.id);
                    row.set(&names.position, v.at);
                    row.set(&k.d, *far);
                    row.to_variant()
                })
                .collect()
        })
    })
}

fn hit(m: &Mind, victim: &StringName, amount: f64, kind: &str, push: Vector3) {
    let kind = StringName::from(kind);
    if is_own(m, HIT) {
        MONSTER.with(|k| {
            m.b.clone().call(
                &k.hit,
                &[
                    victim.to_variant(),
                    amount.to_variant(),
                    kind.to_variant(),
                    push.to_variant(),
                ],
            )
        });
    } else {
        hit_here(m, victim, amount, &kind, push);
    }
}

fn hit_here(m: &Mind, victim: &StringName, amount: f64, kind: &StringName, push: Vector3) {
    MONSTER.with(|k| {
        let Some(mut host) = m.host(is_own(m, HOST)).filter(|h| h.has_method(&k.zhm_hit)) else {
            return;
        };
        let info = vdict! { "impulse" => push, "source" => m.at };
        host.call(
            &k.zhm_hit,
            &[
                m.npc.to_variant(),
                victim.to_variant(),
                (amount * scale(m, &k.attack_scale)).to_variant(),
                kind.to_variant(),
                info.to_variant(),
            ],
        );
    });
}

fn afflict(m: &Mind, victim: &StringName, status: &str, seconds: f64) {
    let status = StringName::from(status);
    if is_own(m, STATUS) {
        MONSTER.with(|k| {
            m.b.clone().call(
                &k.status,
                &[
                    victim.to_variant(),
                    status.to_variant(),
                    seconds.to_variant(),
                ],
            )
        });
    } else {
        afflict_here(m, victim, &status, seconds);
    }
}

fn afflict_here(m: &Mind, victim: &StringName, status: &StringName, seconds: f64) {
    MONSTER.with(|k| {
        let Some(mut host) = m
            .host(is_own(m, HOST))
            .filter(|h| h.has_method(&k.zhm_status))
        else {
            return;
        };
        let info = vdict! { "source" => m.at };
        host.call(
            &k.zhm_status,
            &[
                victim.to_variant(),
                status.to_variant(),
                seconds.to_variant(),
                info.to_variant(),
            ],
        );
    });
}

impl GSSimMonsterBrain {
    fn wound(&self, m: &Mind, victim: &StringName) {
        if is_own(m, ADD_BLEED) {
            MONSTER.with(|k| m.b.clone().call(&k.add_bleed, &[victim.to_variant()]));
        } else {
            self.wound_here(m, victim);
        }
    }

    fn wound_here(&self, m: &Mind, victim: &StringName) {
        let bleed = self.link.group("bleed");
        let lasts = number(&bleed, "duration", 6.0);
        let now = m.now();
        MONSTER.with(|k| {
            let mut all = shared(m, &k.bleeds);
            let mut entry = all
                .get(victim)
                .map(|e| any_dict::element(&e))
                .unwrap_or_else(|| {
                    let next = now + number(&bleed, "tick", 1.0);
                    vdict! { "stacks" => 0_i64, "until" => 0.0_f64, "next" => next }
                });
            let most = number(&bleed, "max_stacks", 3.0) as i64;
            let stacks = number(&entry, "stacks", 0.0) as i64;
            entry.set("stacks", (stacks + 1).min(most));
            entry.set("until", now + lasts);
            all.set(victim, &entry);
        });
        afflict(m, victim, "bleed", lasts);
    }

    fn bleed(&self, m: &Mind) {
        if is_own(m, TICK_BLEEDS) {
            MONSTER.with(|k| m.b.clone().call(&k.tick_bleeds, &[]));
        } else {
            self.bleed_here(m);
        }
    }

    /// Every wound this monster opened runs on whatever its state: a bleed outlives the pounce.
    fn bleed_here(&self, m: &Mind) {
        let mut all = MONSTER.with(|k| shared(m, &k.bleeds));
        if all.is_empty() {
            return;
        }
        let bleed = self.link.group("bleed");
        let tick = number(&bleed, "tick", 1.0).max(0.1);
        let hurts = number(&bleed, "damage_per_second", 4.0);
        let now = m.now();
        for (victim, entry) in all.iter_shared().collect::<Vec<_>>() {
            let mut entry = any_dict::element(&entry);
            if now >= number(&entry, "until", 0.0) {
                all.remove(&victim);
                continue;
            }
            let next = number(&entry, "next", 0.0);
            if now < next {
                continue;
            }
            entry.set("next", next + tick);
            if let Ok(id) = victim.try_to_relaxed::<StringName>() {
                let amount = hurts * number(&entry, "stacks", 0.0) * tick;
                hit(m, &id, amount, "bleed", Vector3::ZERO);
            }
        }
    }

    /// A wound-up attack's effect, once [param windup] is over.
    fn land(&self, m: &Mind, effect: i64, t: f64, windup: f64) {
        if effect == MAUL {
            self.maul(m, t);
            return;
        }
        if t < windup || !land_once(m) {
            return;
        }
        match effect {
            BITE => {
                let a = self.link.group("bite");
                rest(m, "melee", number(&a, "interval", 1.5));
                for v in within(m, number(&a, "reach", 2.0) + 0.5, CONE) {
                    hit(
                        m,
                        &v.id,
                        number(&a, "damage", 10.0),
                        "bite",
                        impulse(m, v.at, 3.0),
                    );
                }
            }
            CLAW => self.claw(m),
            SWEEP => {
                // The tail covers the half behind the monster and the sides; the front is the bite's.
                let a = self.link.group("tail_sweep");
                rest(m, "sweep", number(&a, "cooldown", 7.0));
                let push = number(&a, "knockback", 9.0);
                for v in within(m, number(&a, "radius", 6.0), AROUND) {
                    hit(
                        m,
                        &v.id,
                        number(&a, "damage", 30.0),
                        "tail",
                        impulse(m, v.at, push),
                    );
                }
            }
            ROAR => {
                let a = self.link.group("roar");
                rest(m, "roar", number(&a, "cooldown", 16.0));
                let stun = number(&a, "stun", 2.5);
                for v in within(m, number(&a, "range", 16.0), AROUND) {
                    afflict(m, &v.id, "stun", stun);
                    afflict(m, &v.id, "slow", stun * 2.0);
                }
            }
            SLAM => {
                let a = self.link.group("slam");
                rest(m, "slam", number(&a, "cooldown", 9.0));
                let radius = number(&a, "radius", 5.0);
                let push = number(&a, "knockback", 7.0);
                for v in within(m, radius, AROUND) {
                    // Closer takes more: a slam is a shockwave, not a flat area.
                    let far = (motion::flat_length(v.at - m.at) / radius).clamp(0.0, 1.0);
                    let amount = number(&a, "damage", 30.0) * (1.0 - 0.5 * far);
                    hit(m, &v.id, amount, "slam", impulse(m, v.at, push));
                    afflict(m, &v.id, "stun", number(&a, "stun", 1.2));
                }
            }
            _ => {}
        }
    }

    fn claw(&self, m: &Mind) {
        let a = self.link.group("claw");
        rest(m, "melee", number(&a, "interval", 0.8));
        let claws = MONSTER.with(|k| {
            let claws = read::<i64>(&m.b, &k.claws) + 1;
            write(&mut m.b.clone(), &k.claws, claws);
            claws
        });
        for v in within(m, number(&a, "reach", 2.0) + 0.5, CONE) {
            hit(
                m,
                &v.id,
                number(&a, "damage", 14.0),
                "claw",
                impulse(m, v.at, 2.0),
            );
            // Every third claw opens a wound: the bleed is a threat of its own, not only a pounce rider.
            if claws % 3 == 0 {
                self.wound(m, &v.id);
            }
        }
    }

    /// One state long enough for every swing; each swing lands on its own beat.
    fn maul(&self, m: &Mind, t: f64) {
        let a = self.link.group("maul");
        rest(m, "melee", number(&a, "interval", 1.4));
        let hits = number(&a, "hits", 3.0) as i64;
        let gap = number(&a, "gap", 0.45);
        let first = number(&a, "windup", 0.3);
        while self.combo.get() < hits && t >= first + gap * self.combo.get() as f64 {
            let swing = self.combo.get();
            self.combo.set(swing + 1);
            if let Some(mut body) = body(m) {
                MONSTER.with(|k| write(&mut body, &k.variant, swing % 2));
            }
            for v in within(m, number(&a, "reach", 2.6) + 0.5, CONE) {
                hit(
                    m,
                    &v.id,
                    number(&a, "damage", 13.0),
                    "maul",
                    impulse(m, v.at, 2.5),
                );
            }
        }
    }

    fn leap_here(&self, m: &Mind) {
        let Some(mut body) = body(m).and_then(|b| b.try_cast::<CharacterBody3D>().ok()) else {
            return;
        };
        let pounce = self.link.group("pounce");
        let delta = m.delta();
        let (dir, to) = MONSTER.with(|k| {
            (
                read::<Vector3>(&m.b, &k.locked_dir),
                read::<Vector3>(&m.b, &k.locked_target),
            )
        });
        let left = motion::flat_length(to - body.get_global_position());
        let run = number(&pounce, "speed", 17.0).min(left / delta.max(0.001)) as f32;
        let mut velocity = body.get_velocity();
        velocity.x = dir.x * run;
        velocity.z = dir.z * run;
        velocity.y -= (FALL * delta) as f32;
        body.set_velocity(velocity);
        body.move_and_slide();
        motion::face(&m.b, dir);
        self.bleed(m);
        if m.elapsed() < 0.12 || !body.is_on_floor() {
            return;
        }
        // It moved: the blow lands from where it came down.
        let Some(m) = self.link.mind() else {
            return;
        };
        if land_once(&m) {
            for v in within(&m, number(&pounce, "hit_radius", 1.8), AROUND) {
                hit(
                    &m,
                    &v.id,
                    number(&pounce, "damage", 24.0),
                    "pounce",
                    impulse(&m, v.at, 3.0),
                );
                self.wound(&m, &v.id);
            }
        }
        let (machine, context) = KEYS.with(|k| {
            (
                held::<Object>(&m.b, &k.machine),
                held::<Object>(&m.b, &k.context),
            )
        });
        if let Some(mut machine) = machine {
            #[cfg(feature = "npc_ai_tree")]
            if let Some(context) = context {
                MONSTER.with(|k| crate::gs_npc_ai::machine::go_to(machine, &context, &k.land));
            }
            #[cfg(not(feature = "npc_ai_tree"))]
            MONSTER.with(|k| machine.call(&k.go_to, &[context.to_variant(), k.land.to_variant()]));
        }
    }

    /// An attack at a distance: rested, and the target between two of its settings.
    fn in_band(&self, attack: &str, near: f64, far_key: &str, far: f64) -> bool {
        let Some(m) = self.link.mind().filter(|m| ready(m, attack)) else {
            return false;
        };
        let a = self.link.group(attack);
        let d = m.distance();
        d >= number(&a, "min_distance", near) && d <= number(&a, far_key, far)
    }
}

#[godot_api]
impl GSSimMonsterBrain {
    /// The brain it thinks for and that species' settings.
    #[func]
    fn bind(&self, brain: Gd<Object>, cfg: AnyDictionary) {
        crate::calls::hit("GSSimMonsterBrain.bind");
        self.link.bind(&brain, any_dict::read(cfg));
    }

    /// An attack starts: its swings count from none.
    #[func]
    fn begin(&self) {
        crate::calls::hit("GSSimMonsterBrain.begin");
        self.combo.set(0);
    }

    #[func(gd_self)]
    fn leap_entry(this: Gd<Self>, brain: Gd<Object>) -> Callable {
        #[cfg(all(
            feature = "zombie",
            feature = "figure",
            feature = "present",
            feature = "crowd",
            feature = "brain",
            feature = "survivors",
            feature = "threat"
        ))]
        if crate::zz::pack_brain::wrapper(&brain).is_some() {
            return this.callable("enter_leap");
        }
        static ENTRY: Stock = Stock::new("zhm_brain.gd", &["_enter_leap"]);
        if ENTRY.own(&brain) != 0 {
            return brain.callable("_enter_leap");
        }
        this.callable("enter_leap")
    }

    #[func]
    fn enter_action(&self, _context: Variant, id: StringName, anim: i64) {
        let Some(m) = self.link.mind() else { return };
        m.b.clone().set("_landed", &false.to_variant());
        MONSTER.with(|k| shared(&m, &k.hit_victims).clear());
        self.begin();
        act(&m, anim);
        started(&m, &id);
        motion::halt(&m.b);
        m.face_target();
    }

    #[func]
    fn exit_action(&self, _context: Variant) {
        if let Some(m) = self.link.mind() {
            act(&m, -1);
        }
    }

    #[func]
    fn enter_wind(&self, _context: Variant, charge: bool) {
        let Some(m) = self.link.mind() else { return };
        let id = if charge { "charge" } else { "pounce" };
        let group = self.link.group(id);
        let cooldown = if charge {
            number(&group, "cooldown", 13.) + number(&group, "windup", 1.1)
        } else {
            number(&group, "cooldown", 6.)
        };
        started(&m, &StringName::from(id));
        rest(&m, id, cooldown);
        act(&m, if charge { 6 } else { 10 });
        motion::halt(&m.b);
    }

    #[func]
    fn enter_charge(&self, _context: Variant) {
        let Some(m) = self.link.mind() else { return };
        MONSTER.with(|k| shared(&m, &k.hit_victims).clear());
        m.b.clone()
            .set("_locked_dir", &m.toward_target().to_variant());
        act(&m, 7);
    }

    #[func]
    fn enter_leap(&self, _context: Variant) {
        let Some(m) = self.link.mind() else { return };
        #[cfg(all(
            feature = "zombie",
            feature = "figure",
            feature = "present",
            feature = "crowd",
            feature = "brain",
            feature = "survivors",
            feature = "threat"
        ))]
        if crate::zz::pack_brain::launch(&m.b) {
            return;
        }
        let mut brain = m.b.clone();
        MONSTER.with(|k| shared(&m, &k.hit_victims).clear());
        brain.set("_landed", &false.to_variant());
        let target = m.target();
        let toward = flat(target - m.at);
        let direction = if toward.length() > 0.01 {
            toward.normalized()
        } else {
            m.forward()
        };
        brain.set("_locked_target", &target.to_variant());
        brain.set("_locked_dir", &direction.to_variant());
        let speed = number(&self.link.group("pounce"), "speed", 17.);
        let up = FALL * (f64::from(toward.length()) / speed).max(0.25) * 0.5;
        brain.set("_vy", &up.to_variant());
        act(&m, 11);
        if let Some(mut body) = body(&m).and_then(|body| body.try_cast::<CharacterBody3D>().ok()) {
            let mut velocity = body.get_velocity();
            velocity.y = up as f32;
            body.set_velocity(velocity);
        }
    }

    #[func]
    fn has_prey(&self, _context: Variant) -> bool {
        crate::calls::hit("GSSimMonsterBrain.has_prey");
        self.link.mind().is_some_and(|m| npc::has_target(&m.npc))
    }

    #[func]
    fn no_prey(&self, _context: Variant) -> bool {
        crate::calls::hit("GSSimMonsterBrain.no_prey");
        !self.link.mind().is_some_and(|m| npc::has_target(&m.npc))
    }

    /// The close attack named [param attack] in the settings: rested and in reach.
    #[func]
    fn can_bite(&self, _context: Variant, attack: GString) -> bool {
        crate::calls::hit("GSSimMonsterBrain.can_bite");
        self.link.mind().is_some_and(|m| {
            let reach = number(&self.link.group(&attack.to_string()), "reach", 2.0);
            ready(&m, "melee") && m.distance() <= reach
        })
    }

    #[func]
    fn can_sweep(&self, _context: Variant) -> bool {
        crate::calls::hit("GSSimMonsterBrain.can_sweep");
        self.link.mind().is_some_and(|m| {
            let radius = number(&self.link.group("tail_sweep"), "radius", 6.0);
            ready(&m, "sweep") && !within(&m, radius * 0.85, AROUND).is_empty()
        })
    }

    #[func]
    fn can_charge(&self, _context: Variant) -> bool {
        crate::calls::hit("GSSimMonsterBrain.can_charge");
        self.in_band("charge", 10.0, "max_distance", 30.0)
    }

    #[func]
    fn can_roar(&self, _context: Variant) -> bool {
        crate::calls::hit("GSSimMonsterBrain.can_roar");
        self.in_band("roar", 5.0, "range", 16.0)
    }

    #[func]
    fn can_pounce(&self, _context: Variant) -> bool {
        crate::calls::hit("GSSimMonsterBrain.can_pounce");
        self.in_band("pounce", 4.0, "max_distance", 16.0)
    }

    /// Two in reach, or one that is really close.
    #[func]
    fn can_slam(&self, _context: Variant) -> bool {
        crate::calls::hit("GSSimMonsterBrain.can_slam");
        let Some(m) = self.link.mind().filter(|m| ready(m, "slam")) else {
            return false;
        };
        let radius = number(&self.link.group("slam"), "radius", 5.0);
        match within(&m, radius * 0.8, AROUND).len() {
            0 => false,
            1 => m.distance() <= radius * 0.55,
            _ => true,
        }
    }

    #[func]
    fn tick_idle(&self, _context: Variant) {
        crate::calls::hit("GSSimMonsterBrain.tick_idle");
        let Some(m) = self.link.mind() else {
            return;
        };
        act(&m, -1);
        let pace = MONSTER.with(|k| scale(&m, &k.speed_scale));
        m.go_back(self.link.setting("walk_speed", 3.0) * pace);
        self.bleed(&m);
    }

    #[func]
    fn tick_hunt(&self, _context: Variant) {
        crate::calls::hit("GSSimMonsterBrain.tick_hunt");
        let Some(m) = self.link.mind() else {
            return;
        };
        act(&m, -1);
        self.bleed(&m);
        if npc::has_target(&m.npc) {
            m.chase(
                self.link.setting("walk_speed", 3.0),
                self.link.setting("run_speed", 6.0),
                MONSTER.with(|k| scale(&m, &k.speed_scale)),
            );
        }
    }

    /// Stands and plays [param anim]: the stagger after a charge, the landing after a leap.
    #[func]
    fn tick_halt_action(&self, _context: Variant, anim: i64) {
        crate::calls::hit("GSSimMonsterBrain.tick_halt_action");
        if let Some(m) = self.link.mind() {
            motion::halt(&m.b);
            act(&m, anim);
            self.bleed(&m);
        }
    }

    /// Holds still facing the target until [param windup], then lands the effect.
    #[func]
    fn tick_action(&self, _context: Variant, effect: i64, windup: f64) {
        crate::calls::hit("GSSimMonsterBrain.tick_action");
        let Some(m) = self.link.mind() else {
            return;
        };
        motion::halt(&m.b);
        self.bleed(&m);
        let t = m.elapsed();
        if t < windup * TRACKING {
            m.face_target();
        }
        self.land(&m, effect, t, windup);
    }

    /// Before a charge or a pounce: still, and turning after the target.
    #[func]
    fn tick_wind(&self, _context: Variant) {
        crate::calls::hit("GSSimMonsterBrain.tick_wind");
        if let Some(m) = self.link.mind() {
            motion::halt(&m.b);
            m.face_target();
            self.bleed(&m);
        }
    }

    /// Runs straight along the direction locked at the end of the windup; it does not steer, so
    /// sidestepping is the counter.
    #[func]
    fn tick_charge(&self, _context: Variant) {
        crate::calls::hit("GSSimMonsterBrain.tick_charge");
        let Some(m) = self.link.mind() else {
            return;
        };
        let a = self.link.group("charge");
        let dir = MONSTER.with(|k| read::<Vector3>(&m.b, &k.locked_dir));
        motion::steer_toward(
            &m.b,
            m.at + dir * 10.0,
            number(&a, "speed", 13.0),
            m.delta(),
        );
        self.bleed(&m);
        let Some(m) = self.link.mind() else {
            return;
        };
        let mut struck = MONSTER.with(|k| shared(&m, &k.hit_victims));
        let push = dir * number(&a, "knockback", 14.0) as f32;
        for v in within(&m, number(&a, "hit_radius", 2.6), AROUND) {
            if struck.contains_key(&v.id) {
                continue;
            }
            struck.set(&v.id, true);
            hit(&m, &v.id, number(&a, "damage", 60.0), "charge", push);
        }
    }

    /// The leap, or the script's own `_tick_leap` where a subclass has one.
    #[func]
    fn tick_leap(&self, context: Variant) {
        crate::calls::hit("GSSimMonsterBrain.tick_leap");
        let Some(m) = self.link.mind() else {
            return;
        };
        if is_own(&m, TICK_LEAP) {
            #[cfg(all(
                feature = "zombie",
                feature = "figure",
                feature = "present",
                feature = "crowd",
                feature = "brain",
                feature = "survivors",
                feature = "threat"
            ))]
            if crate::zz::pack_brain::leap(&m.b, || self.bleed(&m)) {
                return;
            }
            MONSTER.with(|k| m.b.clone().call(&k.tick_leap, &[context]));
        } else {
            self.leap_here(&m);
        }
    }

    // What the stock script methods of the same names forward to.

    #[func]
    fn leap(&self) {
        crate::calls::hit("GSSimMonsterBrain.leap");
        if let Some(m) = self.link.mind() {
            self.leap_here(&m);
        }
    }

    #[func]
    fn add_bleed(&self, victim: StringName) {
        crate::calls::hit("GSSimMonsterBrain.add_bleed");
        if let Some(m) = self.link.mind() {
            self.wound_here(&m, &victim);
        }
    }

    #[func]
    fn tick_bleeds(&self) {
        crate::calls::hit("GSSimMonsterBrain.tick_bleeds");
        if let Some(m) = self.link.mind() {
            self.bleed_here(&m);
        }
    }

    /// `{id, position, d}` of everybody within [param radius], nearest first; with [param cone] also
    /// in front of the monster by that dot-product floor.
    #[func]
    fn targets_within(&self, radius: f64, cone: f64) -> VarArray {
        crate::calls::hit("GSSimMonsterBrain.targets_within");
        self.link
            .mind()
            .map(|m| rows_within(&m, radius, cone))
            .unwrap_or_default()
    }

    #[func]
    fn hit(&self, victim: StringName, amount: f64, kind: StringName, push: Vector3) {
        crate::calls::hit("GSSimMonsterBrain.hit");
        if let Some(m) = self.link.mind() {
            hit_here(&m, &victim, amount, &kind, push);
        }
    }

    #[func]
    fn afflict(&self, victim: StringName, status: StringName, seconds: f64) {
        crate::calls::hit("GSSimMonsterBrain.afflict");
        if let Some(m) = self.link.mind() {
            afflict_here(&m, &victim, &status, seconds);
        }
    }
}
