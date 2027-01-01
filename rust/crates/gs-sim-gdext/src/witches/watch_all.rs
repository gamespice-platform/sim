//! `LmGame`'s watching for every player in one call: their gaze, meter and seconds are read off the players, run and
//! written back here; the script only sends the signals for what [`GSSimWitches::watch_all`] answers.

use std::collections::HashMap;
use std::rc::Rc;

use godot::classes::{CollisionObject3D, PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D};
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_witches::{self as witches, Config, Gaze, Level, Player, Watched};

use super::{Caster, GSSimWitches, LAYER_WORLD, Witches, config_of, gv, v3};
use crate::deathrun_port::{CROUCH, Names, Obj, VELOCITY, vec_of};
use crate::names::{held, names, read, write};

/// Floats in `rules`.
const RULES_F: usize = 7;
/// How far a witch's door stands open before anybody walks through it.
const OPEN_ENOUGH: f64 = 0.3;
/// `LmPlayer.EYE_HEIGHT`, and how much of it is left crouched.
const EYE_HEIGHT: f64 = 1.6;
const EYE_CROUCHED: f64 = 0.6;
/// What each further witch who sees a player adds to the nearest one's rate.
const MORE_EYES: f64 = 0.35;

names!(Keys {
    level,
    flashlight,
    opened,
    gaze,
    noise_left,
    voice_left,
    caught_left,
    meter,
    unseen_for,
    seen_by,
    doors,
    position,
    lifts,
    lift_level,
    controller,
    body,
    exclude,
});

/// What a game's own script answers instead of the native step; an invalid Callable where it changes nothing.
#[derive(Clone)]
pub(super) struct Hooks {
    /// `noise_radius(player) -> float`.
    noise: Callable,
    /// `(from, to, player, door slot) -> bool`.
    clear: Callable,
    /// `exposure(player, level, index, seconds) -> float`.
    rate: Callable,
}

impl Default for Hooks {
    fn default() -> Self {
        Self {
            noise: Callable::invalid(),
            clear: Callable::invalid(),
            rate: Callable::invalid(),
        }
    }
}

impl Hooks {
    fn any(&self) -> bool {
        self.noise.is_valid() || self.clear.is_valid() || self.rate.is_valid()
    }

    fn clear_for<'a>(&'a self, player: &'a Obj) -> Option<(&'a Callable, &'a Obj)> {
        self.clear.is_valid().then_some((&self.clear, player))
    }

    /// The game's own rate of each witch for `player` over the native ones.
    fn rates(&self, player: &Obj, level: &Obj, seconds: f64, out: &mut [Watched]) {
        if !self.rate.is_valid() {
            return;
        }
        for (i, w) in out.iter_mut().enumerate() {
            w.rate = self
                .rate
                .callv(&varray![player, level, i as i64, seconds])
                .try_to_relaxed()
                .unwrap_or(0.0);
        }
    }
}

/// What a pass works on while nothing of the object is borrowed: a hook may call back into it.
struct Work {
    levels: HashMap<i64, Rc<Witches>>,
    hooks: Hooks,
    ray: Gd<PhysicsRayQueryParameters3D>,
}

impl Work {
    fn of(this: &Gd<GSSimWitches>) -> Self {
        let own = this.bind();
        let ray = if own.hooks.any() {
            let mut ray = PhysicsRayQueryParameters3D::new_gd();
            ray.set_collision_mask(LAYER_WORLD);
            ray
        } else {
            own.ray.clone()
        };
        Self {
            levels: own.levels.clone(),
            hooks: own.hooks.clone(),
            ray,
        }
    }
}

/// The settings the meter and the noise use, in `LmGame._watch_rules`'s order.
struct Rules {
    hear_range: f64,
    run_speed: f64,
    noise_boost: f64,
    hear_voice: bool,
    decay_delay: f64,
    decay_rate: f64,
    caught_seconds: f64,
}

impl Rules {
    fn of(r: &[f64]) -> Option<Self> {
        (r.len() == RULES_F).then(|| Self {
            hear_range: r[0],
            run_speed: r[1],
            noise_boost: r[2],
            hear_voice: r[3] != 0.0,
            decay_delay: r[4],
            decay_rate: r[5],
            caught_seconds: r[6],
        })
    }
}

/// How far off a witch hears somebody at `speed`: his steps, less crouched, and a door, a use or a voice for a moment.
fn noise(cfg: &Config, rules: &Rules, speed: f64, crouching: bool, left: f64, voice: f64) -> f64 {
    let mut radius = 0.0;
    if speed > 0.3 {
        radius = rules.hear_range * (speed / rules.run_speed.max(0.1)).clamp(0.0, 1.0);
        if crouching {
            radius *= cfg.crouch_exposure * 0.6;
        }
    }
    if left > 0.0 {
        radius = radius.max(rules.hear_range * rules.noise_boost);
    }
    if voice > 0.0 && rules.hear_voice {
        radius = radius.max(rules.hear_range);
    }
    radius
}

/// What the witches perceive of `player`, with `noise_left` and `voice_left` as given; none without a controller.
fn seen_as(
    names: &Names,
    keys: &Keys,
    cfg: &Config,
    rules: Option<&Rules>,
    player: &Obj,
    left: [f64; 2],
) -> Option<Player> {
    let values = names.values(player)?;
    let f = values.as_slice();
    let crouching = f[CROUCH] > 0.5;
    let hspeed = f64::from(Vector2::new(f[VELOCITY] as f32, f[VELOCITY + 2] as f32).length());
    let eye = EYE_HEIGHT * if crouching { EYE_CROUCHED } else { 1.0 };
    Some(Player {
        noise: rules.map_or(0.0, |r| noise(cfg, r, hspeed, crouching, left[0], left[1])),
        hspeed,
        caught_left: read(player, &keys.caught_left),
        flashlight: read(player, &keys.flashlight),
        crouching,
        level: read(player, &keys.level),
        target: vec_of(f) + Vec3::new(0.0, eye as f32, 0.0),
    })
}

/// The player's own body and the doors he opened, which stop none of the rays at him.
fn passes(keys: &Keys, player: &Obj, level: &Obj) -> Array<Rid> {
    let mut rids = Array::new();
    if let Ok(body) = player.clone().try_cast::<CollisionObject3D>() {
        rids.push(body.get_rid());
    }
    let opened: VarDictionary = read(player, &keys.opened);
    if opened.is_empty() {
        return rids;
    }
    let doors: VarDictionary = read(level, &keys.doors);
    for id in opened.keys_array().iter_shared() {
        let body = doors
            .get(&id)
            .and_then(|door| door.try_to::<VarDictionary>().ok())
            .and_then(|door| door.get("body"))
            .and_then(|body| body.try_to::<Gd<CollisionObject3D>>().ok());
        if let Some(body) = body {
            let rid = body.get_rid();
            if rid.is_valid() {
                rids.push(rid);
            }
        }
    }
    rids
}

pub(super) fn part<T: FromGodot + Default>(of: &VarDictionary, key: &str) -> T {
    of.get(key)
        .and_then(|v| v.try_to_relaxed::<T>().ok())
        .unwrap_or_default()
}

/// Witch `i`'s look at a player as `LmPlayer.gaze` keeps it; none before her first.
pub(super) fn gaze_at(all: &VarDictionary, i: usize) -> Option<Gaze> {
    let s = all.get(i as i64)?.try_to::<VarDictionary>().ok()?;
    if s.is_empty() {
        return None;
    }
    Some(Gaze {
        head: part(&s, "head"),
        notice: part(&s, "notice"),
        alert: part(&s, "alert"),
        hold: part(&s, "hold"),
        at: v3(part(&s, "at")),
        mode: part(&s, "mode"),
        t: part(&s, "t"),
        heard: part(&s, "heard"),
        stall: part(&s, "stall"),
        cool: part(&s, "cool"),
        pos: v3(part(&s, "pos")),
        face: part(&s, "face"),
    })
}

fn keep_gaze(all: &mut VarDictionary, i: usize, s: &Gaze) {
    let held = all
        .get(i as i64)
        .and_then(|v| v.try_to::<VarDictionary>().ok());
    let fresh = held.is_none();
    let mut d = held.unwrap_or_default();
    d.set("head", s.head);
    d.set("notice", s.notice);
    d.set("alert", s.alert);
    d.set("hold", s.hold);
    d.set("at", gv(s.at));
    d.set("mode", i64::from(s.mode));
    d.set("t", s.t);
    d.set("heard", s.heard);
    d.set("stall", s.stall);
    d.set("cool", s.cool);
    d.set("pos", gv(s.pos));
    d.set("face", s.face);
    if fresh {
        all.set(i as i64, &d);
    }
}

/// The meter after a tick in which `out` looked: true when it filled and he is caught.
fn fill(keys: &Keys, rules: &Rules, player: &mut Obj, out: &[Watched], delta: f64) -> bool {
    let mut best: f64 = 0.0;
    let mut seen = 0i64;
    for w in out.iter().filter(|w| w.rate > 0.0) {
        seen += 1;
        best = best.max(w.rate);
    }
    let mut meter: f64 = read(player, &keys.meter);
    write(player, &keys.seen_by, seen);
    if seen > 0 {
        meter += best * (1.0 + MORE_EYES * (seen - 1) as f64) * delta;
        write(player, &keys.unseen_for, 0.0);
    } else {
        let unseen = read::<f64>(player, &keys.unseen_for) + delta;
        write(player, &keys.unseen_for, unseen);
        if unseen >= rules.decay_delay {
            meter = (meter - rules.decay_rate * delta).max(0.0);
        }
    }
    let caught = meter >= 1.0;
    if caught {
        meter = 1.0;
        write(player, &keys.caught_left, rules.caught_seconds.max(0.01));
    }
    write(player, &keys.meter, meter);
    caught
}

/// The rays at one player on one level.
fn caster<'a>(
    space: Option<&Gd<PhysicsDirectSpaceState3D>>,
    ray: &'a mut Gd<PhysicsRayQueryParameters3D>,
    base: &'a Array<Rid>,
    level: &'a Witches,
    asked: Option<(&'a Callable, &'a Obj)>,
) -> Caster<'a> {
    Caster {
        space: space.cloned(),
        ray,
        base,
        doors: &level.doors,
        set_for: None,
        casts: 0,
        asked,
    }
}

/// The bodies of the doors `level`'s witches hold open at `seconds`.
fn witch_doors(cfg: &Config, level: &Witches, seconds: f64) -> Vec<Rid> {
    level
        .loops
        .iter()
        .enumerate()
        .filter_map(|(i, l)| {
            let pose = witches::witch_pose(
                l,
                i,
                seconds,
                cfg.speed_scale,
                cfg.head_sweep,
                cfg.door_seconds,
            );
            let slot = usize::try_from(pose.door).ok()?;
            (pose.open > OPEN_ENOUGH)
                .then(|| level.doors.get(slot).copied())
                .flatten()
        })
        .filter(|rid| rid.is_valid())
        .collect()
}

fn level_of<'a>(levels: &'a HashMap<i64, Rc<Witches>>, node: &Obj) -> Option<&'a Witches> {
    levels.get(&node.instance_id().to_i64()).map(Rc::as_ref)
}

#[godot_api(secondary)]
impl GSSimWitches {
    /// A game's own [param noise] (`noise_radius`), [param clear] (from, to, player, door slot) and [param rate]
    /// (`exposure`), asked instead of the native step; an empty Callable keeps the native one.
    #[func]
    fn set_hooks(&mut self, noise: Callable, clear: Callable, rate: Callable) {
        crate::calls::hit("GSSimWitches.set_hooks");
        self.hooks = Hooks { noise, clear, rate };
    }

    /// The doors each of [param players] walks through on [param levels]`[i]`: his own opened ones and those a witch
    /// holds open at [param seconds], the same clock on every machine. Written to his body's exclusions, with
    /// `lift_level` the level when it has lifts. [param config] is `watch`'s. A level in [param own] (instance id ->
    /// `Array[RID]`, from a game's own `witch_doors`) holds those open instead.
    #[func]
    pub(crate) fn open_doors(
        &self,
        players: Array<Gd<Object>>,
        levels: Array<Gd<Object>>,
        config: PackedFloat64Array,
        seconds: f64,
        own: VarDictionary,
    ) {
        crate::calls::hit("GSSimWitches.open_doors");
        let Some(cfg) = config_of(config.as_slice()) else {
            godot_error!("GSSimWitches.open_doors: config of the wrong length");
            return;
        };
        let keys = Keys::default();
        // Everybody on a level has the same witch doors.
        let mut held_open: HashMap<i64, Vec<Rid>> = HashMap::new();
        for (mut player, node) in players.iter_shared().zip(levels.iter_shared()) {
            let lifts: VarDictionary = read(&node, &keys.lifts);
            let lift = (!lifts.is_empty()).then(|| node.clone());
            player.set(&keys.lift_level, &lift.to_variant());
            let Some(mut body) = held::<Object>(&player, &keys.controller)
                .and_then(|controller| held::<Object>(&controller, &keys.body))
            else {
                continue;
            };
            let mut rids = passes(&keys, &player, &node);
            let id = node.instance_id().to_i64();
            let open = held_open.entry(id).or_insert_with(|| {
                match own.get(id).and_then(|v| v.try_to::<Array<Rid>>().ok()) {
                    Some(rids) => rids.iter_shared().filter(|rid| rid.is_valid()).collect(),
                    None => level_of(&self.levels, &node)
                        .map(|level| witch_doors(&cfg, level, seconds))
                        .unwrap_or_default(),
                }
            });
            for rid in open.iter() {
                if !rids.contains(*rid) {
                    rids.push(*rid);
                }
            }
            body.set(&keys.exclude, &rids.to_variant());
        }
    }

    /// Every witch on [param levels]`[i]` (a registered level's node) looks for [param players]`[i]`, and his noise, gaze
    /// and meter move. [param config] is `watch`'s, [param rules] `LmGame._watch_rules`. Answers pairs, in the order
    /// they happened: a player's index with the witch who began to listen to him, or with -1 when he was caught.
    /// Without [param fills] they only listen and look: the meter stays.
    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn watch_all(
        mut this: Gd<Self>,
        players: Array<Gd<Object>>,
        levels: Array<Gd<Object>>,
        config: PackedFloat64Array,
        rules: PackedFloat64Array,
        seconds: f64,
        delta: f64,
        space: Option<Gd<PhysicsDirectSpaceState3D>>,
        fills: bool,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimWitches.watch_all");
        let mut told = PackedInt32Array::new();
        let (Some(cfg), Some(rules)) = (config_of(config.as_slice()), Rules::of(rules.as_slice()))
        else {
            godot_error!("GSSimWitches.watch_all: config or rules of the wrong length");
            return told;
        };
        let names = Names::new();
        let keys = Keys::default();
        let mut work = Work::of(&this);
        let (mut states, mut out) = {
            let mut own = this.bind_mut();
            (
                std::mem::take(&mut own.states),
                std::mem::take(&mut own.out),
            )
        };
        for (index, (mut player, node)) in
            players.iter_shared().zip(levels.iter_shared()).enumerate()
        {
            let Some(level) = level_of(&work.levels, &node) else {
                continue;
            };
            let left = [&keys.noise_left, &keys.voice_left]
                .map(|key| (read::<f64>(&player, key) - delta).max(0.0));
            let Some(mut who) = seen_as(&names, &keys, &cfg, Some(&rules), &player, left) else {
                continue;
            };
            write(&mut player, &keys.noise_left, left[0]);
            write(&mut player, &keys.voice_left, left[1]);
            if work.hooks.noise.is_valid() {
                who.noise = work
                    .hooks
                    .noise
                    .callv(&varray![&player])
                    .try_to_relaxed()
                    .unwrap_or(0.0);
            }
            let mut gaze: VarDictionary = read(&player, &keys.gaze);
            states.clear();
            states.extend((0..level.loops.len()).map(|i| gaze_at(&gaze, i)));
            let base = passes(&keys, &player, &node);
            witches::watch(
                &cfg,
                &Level {
                    origin: v3(read(&node, &keys.position)),
                    loops: &level.loops,
                },
                &who,
                &states,
                seconds,
                delta,
                &mut caster(
                    space.as_ref(),
                    &mut work.ray,
                    &base,
                    level,
                    work.hooks.clear_for(&player),
                ),
                &mut out,
            );
            for (i, w) in out.iter().enumerate() {
                keep_gaze(&mut gaze, i, &w.state);
                if w.listened {
                    told.push(index as i32);
                    told.push(i as i32);
                }
            }
            if fills {
                work.hooks.rates(&player, &node, seconds, &mut out);
                if fill(&keys, &rules, &mut player, &out, delta) {
                    told.push(index as i32);
                    told.push(-1);
                }
            }
        }
        let mut own = this.bind_mut();
        own.states = states;
        own.out = out;
        drop(own);
        told
    }

    /// How fast each witch of [param level] fills [param player]'s meter at [param seconds], per second; 0 for one who
    /// cannot see him. Changes nothing.
    #[func(gd_self)]
    pub(crate) fn rates_at(
        this: Gd<Self>,
        player: Gd<Object>,
        level: Gd<Object>,
        config: PackedFloat64Array,
        seconds: f64,
        space: Option<Gd<PhysicsDirectSpaceState3D>>,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimWitches.rates_at");
        let names = Names::new();
        let keys = Keys::default();
        let mut work = Work::of(&this);
        let (Some(cfg), Some(here)) =
            (config_of(config.as_slice()), level_of(&work.levels, &level))
        else {
            return PackedFloat64Array::new();
        };
        let Some(who) = seen_as(&names, &keys, &cfg, None, &player, [0.0; 2]) else {
            return PackedFloat64Array::new();
        };
        let gaze: VarDictionary = read(&player, &keys.gaze);
        let base = passes(&keys, &player, &level);
        let view = Level {
            origin: v3(read(&level, &keys.position)),
            loops: &here.loops,
        };
        let mut rays = caster(
            space.as_ref(),
            &mut work.ray,
            &base,
            here,
            work.hooks.clear_for(&player),
        );
        (0..here.loops.len())
            .map(|i| {
                let state = gaze_at(&gaze, i);
                witches::exposure(&cfg, &view, i, &who, state.as_ref(), seconds, &mut rays)
            })
            .collect()
    }

    /// [method watch_all]'s meters alone, for a game that does the listening itself: each witch's rate
    /// ([method rates_at], the game's own `exposure`) fills them. Answers the indices of those caught.
    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn fill_all(
        this: Gd<Self>,
        players: Array<Gd<Object>>,
        levels: Array<Gd<Object>>,
        config: PackedFloat64Array,
        rules: PackedFloat64Array,
        seconds: f64,
        delta: f64,
        space: Option<Gd<PhysicsDirectSpaceState3D>>,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimWitches.fill_all");
        let mut caught = PackedInt32Array::new();
        let Some(rules) = Rules::of(rules.as_slice()) else {
            godot_error!("GSSimWitches.fill_all: rules of the wrong length");
            return caught;
        };
        let keys = Keys::default();
        let hooks = this.bind().hooks.clone();
        for (index, (mut player, level)) in
            players.iter_shared().zip(levels.iter_shared()).enumerate()
        {
            let rates = Self::rates_at(
                this.clone(),
                player.clone(),
                level.clone(),
                config.clone(),
                seconds,
                space.clone(),
            );
            let mut out: Vec<Watched> = rates
                .as_slice()
                .iter()
                .map(|&rate| Watched {
                    rate,
                    ..Watched::default()
                })
                .collect();
            hooks.rates(&player, &level, seconds, &mut out);
            if fill(&keys, &rules, &mut player, &out, delta) {
                caught.push(index as i32);
            }
        }
        caught
    }

    /// How far off a witch hears [param player] right now, in metres.
    #[func]
    pub(crate) fn noise_of(
        &self,
        player: Gd<Object>,
        config: PackedFloat64Array,
        rules: PackedFloat64Array,
    ) -> f64 {
        crate::calls::hit("GSSimWitches.noise_of");
        let keys = Keys::default();
        let (Some(cfg), Some(rules)) = (config_of(config.as_slice()), Rules::of(rules.as_slice()))
        else {
            return 0.0;
        };
        let left = [&keys.noise_left, &keys.voice_left].map(|key| read::<f64>(&player, key));
        seen_as(&Names::new(), &keys, &cfg, Some(&rules), &player, left).map_or(0.0, |p| p.noise)
    }
}
