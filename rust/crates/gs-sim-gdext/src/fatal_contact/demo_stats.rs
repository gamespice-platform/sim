//! `GSSimFcDemoStats`: where real players stand and how they aim, for `fc_demo_stats.gd` while a server records. After
//! each human's tick one place sample and, with an enemy in view, one engagement sample are kept.
//!
//! The recordings stay GameSpice Bot Record's: its recorder is asked to begin and to end an episode, and a sample goes
//! straight into the episode's own take. No borrow is held across a script call.

use crate::fc_tick::{recording, who};
use crate::names::{held, names, read, read_dict, write};
use godot::global::wrapf;
use godot::prelude::*;
use std::cell::RefCell;
use std::collections::HashMap;

type Obj = Gd<Object>;

/// Sight: cosine of the cone an enemy must be inside, range in metres, and seconds out of view that end an engagement.
const VIEW_COS: f64 = 0.7;
const VIEW_RANGE: f64 = 60.0;
const LOST_GRACE: f64 = 0.5;
/// The longest an engagement is kept, seconds.
const ENGAGE_MAX: f64 = 10.0;
/// Chest height of the body the sight line was drawn for, and that body's height; scaled to the body in use.
const CHEST: f64 = 1.25;
const LEGACY_HEIGHT: f64 = 1.8;
/// `GSWeaponCommand.BUTTON_ATTACK`.
const ATTACK: i64 = 1;
/// The recorder's channels of one player.
const PLACE: i32 = 0;
const ENGAGE: i32 = 1;

names!(Keys {
    // The statistics'.
    game,
    recorder,
    tick_rate,
    place_span,
    places,
    engagements,
    _extended,
    _fight_until,
    _map,
    _plays,
    _sync_map,
    // The recorder's.
    sample,
    // The game's.
    map,
    mode,
    combat,
    trace,
    _players,
    // A player's.
    player_id,
    team,
    controller,
    state,
    health,
    alive,
    bot,
    position,
    velocity,
    yaw,
    pitch,
    // A command's.
    buttons,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// One player's look at one enemy.
#[derive(Clone)]
struct Engagement {
    target: i64,
    started: i64,
    unseen: i64,
    fired: bool,
    foe_at: Vector3,
    yaw: f64,
    pitch: f64,
}

/// The open episodes of the play statistics.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcDemoStats {
    engaged: RefCell<HashMap<i64, Engagement>>,
    /// The tick each player's place episode began.
    placed: RefCell<HashMap<i64, i64>>,
}

/// The statistics' native half while their script is the game's own: one that extends it is asked for everything.
pub(crate) fn stock(stats: &Obj) -> Option<Gd<GSSimFcDemoStats>> {
    KEYS.with(|k| {
        let own = stats.get(&k._extended).try_to::<bool>().is_ok_and(|v| !v);
        own.then(|| held(stats, &k._plays)).flatten()
    })
}

/// Whether the stock statistics record.
pub(crate) fn on(stats: &Obj) -> bool {
    KEYS.with(|k| held::<Object>(stats, &k.recorder).is_some_and(|r| recording(&r)))
}

/// `FcDemoStats.after_reads` of the stock statistics: only a human's turn is read, while they record.
pub(crate) fn reads(stats: &Obj, player: &Obj) -> bool {
    on(stats) && KEYS.with(|k| !player.has_meta(&k.bot))
}

/// A new map starts the statistics over, once.
pub(crate) fn follow_map(stats: &mut Obj) {
    KEYS.with(|k| {
        let map = held::<Object>(stats, &k.game).and_then(|game| held::<Object>(&game, &k.map));
        let known = held::<Object>(stats, &k._map).map(|map| map.instance_id());
        if map.is_some_and(|map| Some(map.instance_id()) != known) {
            stats.call(&k._sync_map, &[]);
        }
    });
}

#[godot_api]
impl GSSimFcDemoStats {
    /// After player `id` simulated `tick` with `motion` and `fire`.
    #[func]
    pub(crate) fn after(
        &self,
        mut stats: Obj,
        id: i64,
        player: Obj,
        motion: Variant,
        fire: Variant,
        tick: i64,
    ) {
        crate::calls::hit("GSSimFcDemoStats.after");
        if !on(&stats) {
            return;
        }
        follow_map(&mut stats);
        KEYS.with(|k| {
            if !player.has_meta(&k.bot) {
                self.turn(&mut stats, id, &player, &[motion, fire], tick, k);
            }
        });
    }

    /// Whether player `id` has an engagement open.
    #[func]
    fn engaged(&self, id: i64) -> bool {
        crate::calls::hit("GSSimFcDemoStats.engaged");
        self.engaged.borrow().contains_key(&id)
    }

    /// Player `id` hit `victim`: whether that ends its engagement.
    #[func]
    fn struck(&self, id: i64, victim: i64) -> bool {
        crate::calls::hit("GSSimFcDemoStats.struck");
        let mut engaged = self.engaged.borrow_mut();
        let ends = engaged.get(&id).is_some_and(|e| e.target == victim);
        if ends {
            engaged.remove(&id);
        }
        ends
    }

    #[func]
    #[allow(clippy::too_many_arguments)] // The arguments are the script API.
    fn hit(
        &self,
        attacker: i64,
        victim: i64,
        _amount: f64,
        _point: Vector3,
        _head: bool,
        lethal: bool,
        stats: Obj,
    ) {
        let Some(mut game) = crate::game_frame::obj(&stats, "game") else {
            return;
        };
        let Some(mut recorder) = crate::game_frame::obj(&stats, "recorder") else {
            return;
        };
        let until =
            who::tick(&mut game) + (3. * crate::game_frame::num(&stats, "tick_rate")) as i64;
        let mut times = stats
            .get("_fight_until")
            .try_to::<VarDictionary>()
            .unwrap_or_default();
        times.set(attacker, until);
        times.set(victim, until);
        if self.struck(attacker, victim) {
            let outcome = if lethal { "kill" } else { "hit" };
            #[cfg(feature = "demo_take")]
            crate::demo_take::recorder::end(&mut recorder, subject(attacker, ENGAGE), outcome, "");
            #[cfg(not(feature = "demo_take"))]
            recorder.call("end", vslice![subject(attacker, ENGAGE), outcome]);
        }
    }

    /// Forgets every open episode; the recorder drops its own.
    #[func]
    fn clear(&self) {
        crate::calls::hit("GSSimFcDemoStats.clear");
        self.engaged.borrow_mut().clear();
        self.placed.borrow_mut().clear();
    }
}

/// What one player's samples read.
struct Turn<'a> {
    k: &'a Keys,
    recorder: Obj,
    game: Obj,
    id: i64,
    player: &'a Obj,
    state: Obj,
    tick: i64,
    rate: f64,
}

impl GSSimFcDemoStats {
    fn turn(
        &self,
        stats: &mut Obj,
        id: i64,
        player: &Obj,
        commands: &[Variant; 2],
        tick: i64,
        k: &Keys,
    ) -> Option<()> {
        let mut recorder = held::<Object>(stats, &k.recorder)?;
        if !living(player, k) {
            self.lose(&mut recorder, id, k);
            return Some(());
        }
        let mut turn = Turn {
            k,
            recorder,
            game: held(stats, &k.game)?,
            id,
            player,
            state: held(&held::<Object>(player, &k.controller)?, &k.state)?,
            tick,
            rate: read(stats, &k.tick_rate),
        };
        let until = read_dict(stats, &k._fight_until)
            .get(&id.to_variant())
            .and_then(|until| until.try_to::<i64>().ok());
        let engaged = self.engaged.borrow().contains_key(&id);
        self.place(stats, &mut turn, engaged || until.is_some_and(|t| tick < t));
        self.engage(stats, &mut turn, commands)
    }

    /// A dead player's episodes are over.
    fn lose(&self, recorder: &mut Obj, id: i64, _k: &Keys) {
        let engaged = self.engaged.borrow_mut().remove(&id).is_some();
        if engaged {
            #[cfg(feature = "demo_take")]
            crate::demo_take::recorder::cancel(recorder, subject(id, ENGAGE));
            #[cfg(not(feature = "demo_take"))]
            recorder.call(&k.cancel, &[subject(id, ENGAGE)]);
        }
        let placed = self.placed.borrow_mut().remove(&id).is_some();
        if placed {
            #[cfg(feature = "demo_take")]
            crate::demo_take::recorder::end(recorder, subject(id, PLACE), "died", "");
            #[cfg(not(feature = "demo_take"))]
            recorder.call(&k.end, &[subject(id, PLACE), "died".to_variant()]);
        }
    }

    /// One sample of where the player stands. An episode is cut at `place_span`, so it reaches the store in its life.
    fn place(&self, stats: &mut Obj, turn: &mut Turn, fighting: bool) {
        let k = turn.k;
        let mut started = self.placed.borrow().get(&turn.id).copied();
        let span: f64 = read(stats, &k.place_span);
        if started.is_some_and(|from| (turn.tick - from) as f64 / turn.rate >= span) {
            #[cfg(feature = "demo_take")]
            crate::demo_take::recorder::end(
                &mut turn.recorder,
                subject(turn.id, PLACE),
                "span",
                "",
            );
            #[cfg(not(feature = "demo_take"))]
            turn.recorder
                .call(&k.end, vslice![subject(turn.id, PLACE), "span"]);
            started = None;
        }
        if started.is_none() {
            let key = if team_mode(&turn.game, k) {
                format!("t{}", read::<i64>(turn.player, &k.team))
            } else {
                "all".to_owned()
            };
            if !turn.begin(PLACE, "place", &key) {
                return;
            }
            count(stats, &k.places);
            self.placed.borrow_mut().insert(turn.id, turn.tick);
        }
        let at: Vector3 = read(&turn.state, &k.position);
        let speed: Vector3 = read(&turn.state, &k.velocity);
        turn.sample(
            PLACE,
            [at.x, at.y, at.z, if fighting { 1.0 } else { 0.0 }].into(),
            [Vector2::new(speed.x, speed.z).length()].into(),
        );
    }

    /// One sample of how the player aims at the enemy it has in view.
    fn engage(&self, stats: &mut Obj, turn: &mut Turn, commands: &[Variant; 2]) -> Option<()> {
        let k = turn.k;
        let at: Vector3 = read(&turn.state, &k.position);
        let eye = at + Vector3::new(0.0, who::eye_height() as f32, 0.0);
        let chest = Vector3::new(0.0, (CHEST * who::body()[1] / LEGACY_HEIGHT) as f32, 0.0);
        let [motion, fire] = commands;
        let fire: Option<Obj> = fire.try_to().ok();
        let aim = aim_of(fire.as_ref(), motion);
        let (yaw, pitch): (f64, f64) = (read(&turn.state, &k.yaw), read(&turn.state, &k.pitch));
        let open = self.engaged.borrow().get(&turn.id).cloned();
        let mut look = if let Some(look) = open {
            look
        } else {
            let target = turn.enemy_in_view(eye, aim, chest)?;
            if !turn.begin(ENGAGE, "engage", "all") {
                return None;
            }
            count(stats, &k.engagements);
            Engagement {
                target,
                started: turn.tick,
                unseen: 0,
                fired: false,
                foe_at: Vector3::ZERO,
                yaw,
                pitch,
            }
        };
        let foe = read_dict(&turn.game, &k._players)
            .get(&look.target.to_variant())
            .and_then(|foe| foe.try_to::<Obj>().ok())
            .filter(|foe| living(foe, k))
            .and_then(|foe| feet(&foe, k));
        let Some(foe) = foe else {
            self.leave(turn);
            return Some(());
        };
        let foe = foe + chest;
        let to = foe - eye;
        let seen = f64::from(to.length()) <= VIEW_RANGE
            && f64::from(unit(to).dot(aim)) >= VIEW_COS
            && turn.sees(eye, foe);
        look.unseen = if seen { 0 } else { look.unseen + 1 };
        look.fired |= fire.is_some_and(|f| read::<i64>(&f, &k.buttons) & ATTACK != 0);
        let error = f64::from(aim.angle_to(unit(to))).to_degrees();
        let moved = if look.foe_at == Vector3::ZERO {
            0.0
        } else {
            f64::from((foe - look.foe_at).length()) * turn.rate
        };
        look.foe_at = foe;
        let tracking = if moved > 0.5 { error } else { -1.0 };
        let turned = [
            wrapf(yaw - look.yaw, -180.0, 180.0) as f32,
            (pitch - look.pitch) as f32,
        ];
        (look.yaw, look.pitch) = (yaw, pitch);
        let fired = if look.fired { 1.0 } else { 0.0 };
        let kept = turn.sample(
            ENGAGE,
            [error as f32, fired, tracking as f32].into(),
            turned.into(),
        );
        // A shot between two kept samples is held until one is kept.
        look.fired &= !kept;
        if look.unseen as f64 / turn.rate >= LOST_GRACE
            || (turn.tick - look.started) as f64 / turn.rate >= ENGAGE_MAX
        {
            self.leave(turn);
        } else {
            self.engaged.borrow_mut().insert(turn.id, look);
        }
        Some(())
    }

    /// The engagement came to nothing.
    fn leave(&self, turn: &mut Turn) {
        self.engaged.borrow_mut().remove(&turn.id);
        #[cfg(feature = "demo_take")]
        crate::demo_take::recorder::cancel(&mut turn.recorder, subject(turn.id, ENGAGE));
        #[cfg(not(feature = "demo_take"))]
        turn.recorder
            .call(&turn.k.cancel, vslice![subject(turn.id, ENGAGE)]);
    }
}

impl Turn<'_> {
    /// Opens an episode of `kind`; the recorder says no to a subject, a kind or a full key it does not record.
    fn begin(&mut self, channel: i32, kind: &str, key: &str) -> bool {
        #[cfg(feature = "demo_take")]
        return crate::demo_take::recorder::begin(
            &mut self.recorder,
            subject(self.id, channel),
            kind,
            key,
            VarDictionary::new(),
        );
        #[cfg(not(feature = "demo_take"))]
        {
            let args = [
                subject(self.id, channel),
                kind.to_variant(),
                key.to_variant(),
            ];
            let begun = self.recorder.call(&self.k.begin, &args);
            begun
                .try_to::<Obj>()
                .is_ok_and(|begun| read(&begun, &self.k.ok))
        }
    }

    /// Offers one tick to the open episode: whether its frame was kept.
    fn sample(
        &mut self,
        channel: i32,
        observation: PackedFloat32Array,
        action: PackedFloat32Array,
    ) -> bool {
        let of = subject(self.id, channel);
        #[cfg(feature = "demo_take")]
        if let Some(mut take) = super::ride_watch::take_in(&self.recorder, &of) {
            return take.bind_mut().offer(observation, action, self.tick) == 1;
        }
        let args = [
            of,
            observation.to_variant(),
            action.to_variant(),
            self.tick.to_variant(),
        ];
        self.recorder.call(&self.k.sample, &args).booleanize()
    }

    /// The living enemy nearest the middle of the view with nothing in between.
    fn enemy_in_view(&self, eye: Vector3, aim: Vector3, chest: Vector3) -> Option<i64> {
        let k = self.k;
        let teams = team_mode(&self.game, k);
        let team: i64 = read(self.player, &k.team);
        let (mut best, mut best_dot) = (None, VIEW_COS);
        for other in read_dict(&self.game, &k._players)
            .values_array()
            .iter_shared()
        {
            let Ok(other) = other.try_to::<Obj>() else {
                continue;
            };
            if other.instance_id() == self.player.instance_id()
                || !living(&other, k)
                || (teams && read::<i64>(&other, &k.team) == team)
            {
                continue;
            }
            let Some(at) = feet(&other, k) else {
                continue;
            };
            let to = at + chest - eye;
            if f64::from(to.length()) > VIEW_RANGE {
                continue;
            }
            let dot = f64::from(unit(to).dot(aim));
            if dot > best_dot && self.sees(eye, eye + to) {
                best_dot = dot;
                best = Some(read(&other, &k.player_id));
            }
        }
        best
    }

    /// Whether the game's shots would pass between the two points; the trace is the map's or the game's own.
    fn sees(&self, from: Vector3, to: Vector3) -> bool {
        held::<Object>(&self.game, &self.k.combat)
            .and_then(|combat| held::<Object>(&combat, &self.k.trace))
            .is_none_or(|mut trace| crate::gs_combat::resolve::visible(&mut trace, from, to))
    }
}

fn subject(id: i64, channel: i32) -> Variant {
    Vector2i::new(id as i32, channel).to_variant()
}

fn count(stats: &mut Obj, name: &StringName) {
    let had: i64 = read(stats, name);
    write(stats, name, had + 1);
}

fn living(player: &Obj, k: &Keys) -> bool {
    held::<Object>(player, &k.health).is_some_and(|health| read(&health, &k.alive))
}

fn feet(player: &Obj, k: &Keys) -> Option<Vector3> {
    let controller = held::<Object>(player, &k.controller)?;
    let state = held::<Object>(&controller, &k.state)?;
    Some(crate::fps_state::read(&state, "position"))
}

/// Script's `normalized`: zero stays zero.
fn unit(v: Vector3) -> Vector3 {
    v.try_normalized().unwrap_or(Vector3::ZERO)
}

/// Whether the game's mode has sides.
fn team_mode(game: &Obj, k: &Keys) -> bool {
    held::<Object>(game, &k.mode).is_some_and(|mode| who::team_mode(&mode))
}

/// Where the shot's command looks, else the walk's.
fn aim_of(fire: Option<&Obj>, motion: &Variant) -> Vector3 {
    let motion: Option<Obj> = motion.try_to().ok();
    fire.or(motion.as_ref())
        .map_or(Vector3::FORWARD, who::command_aim)
}
