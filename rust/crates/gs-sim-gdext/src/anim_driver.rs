//! gs-player-char's animation driver: one frame of the locomotion state, the clip it wants, the
//! clip's own events and every sink under it.
//!
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
mod sinks;
use crate::stock::Stock;
use godot::classes::{CharacterBody2D, CharacterBody3D, Node};
use godot::global::{fposmod, is_equal_approx};
use godot::prelude::*;
use sinks::tell;
use std::rc::Rc;

use crate::names::{held, names, read, write};

type Script = Gd<Object>;

names!(Keys {
    anim_set,
    auto_drive,
    states,
    clip_now = "_clip",
    elapsed = "_elapsed",
    action = "_action",
    action_clip = "_action_clip",
    action_elapsed = "_action_elapsed",
    facing = "_facing",
    make_states = "_make_states",
    is_active,
    state,
    advance,
    clip,
    state_changed,
    clip_event,
    action_finished,
    set_facing,
    is_ready_to_play,
    play,
    advance_to,
    loops,
    speed,
    frames,
    fps,
    footsteps,
    events,
    player,
    body,
    component,
    character = "GSPlayerChar",
    is_crouched,
    is_alive,
    is_bound,
    footstep,
});

thread_local! {
    static KEYS: Rc<Keys> = Rc::new(Keys::default());
}

/// What the timing of a clip needs.
struct Timeline {
    loops: bool,
    length: f64,
}

impl Timeline {
    fn of(clip: &Script, k: &Keys) -> Self {
        let rate: f64 = read::<f64>(clip, &k.fps) * read::<f64>(clip, &k.speed);
        Self {
            loops: read(clip, &k.loops),
            length: read::<i64>(clip, &k.frames) as f64 / rate.max(0.01),
        }
    }

    /// Whether `moment` lies in the window, once a pass for a clip that loops.
    fn crossed(&self, moment: f64, from: f64, to: f64) -> bool {
        if to <= from {
            return false;
        }
        if !self.loops {
            return moment > from && moment <= to;
        }
        if self.length <= 0.0 {
            return false;
        }
        let (a, b) = (fposmod(from, self.length), fposmod(to, self.length));
        if b >= a {
            moment > a && moment <= b
        } else {
            moment > a || moment <= b
        }
    }

    fn finished(&self, elapsed: f64) -> bool {
        !self.loops && elapsed >= self.length
    }

    /// The clip's events between two times, footsteps first.
    fn events(&self, clip: &Script, k: &Keys, from: f64, to: f64) -> Vec<StringName> {
        let mut out = Vec::new();
        if self.length <= 0.0 {
            return out;
        }
        let steps: PackedFloat32Array = read(clip, &k.footsteps);
        for step in steps.as_slice() {
            if self.crossed(f64::from(*step) * self.length, from, to) {
                out.push(k.footstep.clone());
            }
        }
        let named: VarDictionary = read(clip, &k.events);
        for (key, at) in named.iter_shared() {
            if self.crossed(number(&at) * self.length, from, to) {
                out.push(StringName::from(&key.stringify()));
            }
        }
        out
    }
}

/// A number written as either kind.
fn number(of: &Variant) -> f64 {
    of.try_to::<f64>()
        .or_else(|_| of.try_to::<i64>().map(|whole| whole as f64))
        .unwrap_or_default()
}

fn yes(of: &mut Script, method: &StringName) -> bool {
    of.call(method, &[]).try_to().unwrap_or_default()
}

/// Moves the `clip` on: its events, then the sinks. Returns whether it ended.
fn run_on(
    driver: &mut Script,
    k: &Keys,
    clip: &Script,
    elapsed_name: &StringName,
    delta: f64,
) -> bool {
    let from: f64 = read(driver, elapsed_name);
    let now = from + delta;
    write(driver, elapsed_name, now);
    let line = Timeline::of(clip, k);
    for event in line.events(clip, k, from, now) {
        driver.emit_signal(&k.clip_event, &[event.to_variant(), now.to_variant()]);
    }
    tell(driver, k, &k.advance_to, Some(clip), now);
    line.finished(now)
}

/// Moves the one-shot under way on by `delta`, and ends it.
#[cfg(feature = "playlot")]
pub(crate) fn step_action(driver: &mut Script, delta: f64) {
    let k = KEYS.with(Rc::clone);
    advance_action(driver, &k, delta);
}

fn advance_action(driver: &mut Script, k: &Keys, delta: f64) {
    let Some(clip) = held::<Object>(driver, &k.action_clip) else {
        write(driver, &k.action, StringName::default());
        return;
    };
    if !run_on(driver, k, &clip, &k.action_elapsed, delta) {
        return;
    }
    let was: StringName = read(driver, &k.action);
    write(driver, &k.action, StringName::default());
    driver.set(&k.action_clip, &Variant::nil());
    write(driver, &k.action_elapsed, 0.0);
    driver.emit_signal(&k.action_finished, &[was.to_variant(), false.to_variant()]);
}

fn drive(driver: &mut Script, motion: &VarDictionary, delta: f64) {
    let k = KEYS.with(Rc::clone);
    let Some(mut set) = held::<Object>(driver, &k.anim_set) else {
        return;
    };
    if held::<Object>(driver, &k.states).is_none() {
        driver.call(&k.make_states, &[]);
    }
    let Some(mut states) = held::<Object>(driver, &k.states) else {
        return;
    };
    let (before, after) = advance(&mut states, &k, motion, delta);
    if after != before {
        driver.emit_signal(&k.state_changed, &[before, after.clone()]);
    }
    // An action plays over the locomotion, not instead of it: a reload at a run still has legs.
    if read::<StringName>(driver, &k.action) != StringName::default() {
        advance_action(driver, &k, delta);
    }
    let wanted = lookup(&mut set, &k, after);
    let playing = held::<Object>(driver, &k.clip_now);
    if wanted != playing {
        write(driver, &k.clip_now, wanted.clone());
        write(driver, &k.elapsed, 0.0);
        tell(driver, &k, &k.play, wanted.as_ref(), 0.0);
    } else if let Some(clip) = playing {
        run_on(driver, &k, &clip, &k.elapsed, delta);
    }
    if let Some(angle) = motion.get("facing") {
        let angle = number(&angle);
        if !is_equal_approx(angle, read(driver, &k.facing)) {
            if DRIVER.own(driver) & 1 != 0 {
                driver.call(&k.set_facing, &[angle.to_variant()]);
            } else {
                sinks::facing(driver, angle);
            }
        }
    }
}

static DRIVER: Stock = Stock::new("gs_player_anim_driver.gd", &["set_facing"]);
static COMPONENT: Stock = Stock::new(
    "gs_player_component.gd",
    &["is_active", "is_bound", "player"],
);
static PLAYER: Stock = Stock::new(
    "gs_player.gd",
    &[
        "body",
        "component",
        "is_bound",
        "is_alive",
        "record",
        "roster",
    ],
);
static CHARACTER: Stock = Stock::new("gs_player_char.gd", &["is_crouched"]);
static ROSTER: Stock = Stock::new("gs_player_roster.gd", &["get_record"]);
static SET: Stock = Stock::new("gs_player_anim_set.gd", &["clip", "_ensure_built"]);
#[cfg(feature = "figure")]
static STATE: Stock = Stock::new("gs_animation_locomotion.gd", &["state", "advance"]);

fn advance(
    states: &mut Script,
    k: &Keys,
    motion: &VarDictionary,
    delta: f64,
) -> (Variant, Variant) {
    #[cfg(feature = "figure")]
    if STATE.own(states) == 0 {
        let before = states.get("_state");
        let Some(mut mind) =
            held::<crate::animation::locomotion::GSSimLocomotion>(states, &"_mind".into())
        else {
            return (before.clone(), before);
        };
        let threshold = |name: &str| read::<f64>(states, &name.into());
        let after = mind.bind_mut().advance(
            motion.to_variant().to(),
            delta,
            f64::NAN,
            threshold("run_speed"),
            threshold("run_exit_speed"),
            threshold("move_speed"),
            threshold("move_exit_speed"),
            threshold("air_grace"),
            threshold("jump_speed"),
            threshold("land_time"),
            threshold("land_threshold"),
            threshold("land_stride_speed"),
        );
        write(states, &"_state".into(), after.clone());
        return (before, after.to_variant());
    }
    let before = states.call(&k.state, &[]);
    let after = states.call(&k.advance, &[motion.to_variant(), delta.to_variant()]);
    (before, after)
}

fn lookup(set: &mut Script, k: &Keys, id: Variant) -> Option<Script> {
    if SET.own(set) != 0 {
        return set.call(&k.clip, &[id]).try_to().ok();
    }
    let mut clips: VarDictionary = read(set, &"_by_id".into());
    if !read::<bool>(set, &"_built".into())
        || clips.len() != crate::names::read_array(set, &"clips".into()).len()
    {
        set.call("_ensure_built", &[]);
        clips = read(set, &"_by_id".into());
    }
    let fallback: StringName = read(set, &"fallback".into());
    clips
        .get(&id)
        .or_else(|| {
            if fallback != StringName::default() {
                clips.get(&fallback)
            } else {
                None
            }
        })?
        .try_to()
        .ok()
}

fn character(node: &Gd<Node>) -> Option<Script> {
    for child in node.get_children().iter_shared() {
        if CHARACTER.extends(&child) {
            return Some(child.upcast());
        }
        if !PLAYER.extends(&child)
            && let Some(found) = character(&child)
        {
            return Some(found);
        }
    }
    None
}

fn alive(player: &mut Script, k: &Keys) -> bool {
    if PLAYER.own(player) & 60 != 0 {
        return !yes(player, &k.is_bound) || yes(player, &k.is_alive);
    }
    if !read::<bool>(player, &"_bound".into()) {
        return true;
    }
    let Some(mut roster) = held::<Object>(player, &"_roster".into()) else {
        return false;
    };
    let key = player.get("player_key");
    let record = if ROSTER.own(&roster) != 0 {
        roster.call("get_record", &[key])
    } else {
        crate::any_dict::read(crate::names::read_dict(&roster, &"_records".into()))
            .get(&key)
            .unwrap_or_default()
    };
    record
        .try_to::<Script>()
        .is_ok_and(|rec| read(&rec, &"alive".into()))
}

/// The motion of the player's own body, as the state machine reads it.
fn motion_of(driver: &mut Script, k: &Keys) -> VarDictionary {
    let mut motion = VarDictionary::new();
    let Some(mut player) = (if COMPONENT.own(driver) & 6 != 0 {
        if !yes(driver, &k.is_bound) {
            return motion;
        }
        driver.call(&k.player, &[]).try_to().ok()
    } else {
        held::<Object>(driver, &"_player".into())
    }) else {
        return motion;
    };
    let mut body = player.get("_body");
    if PLAYER.own(&player) & 1 != 0 || body.try_to::<Script>().is_err() {
        body = player.call(&k.body, &[]);
    }
    if let Ok(body) = body.try_to::<Gd<CharacterBody3D>>() {
        let v = body.get_velocity();
        motion.set("speed", f64::from(Vector2::new(v.x, v.z).length()));
        motion.set("vertical", f64::from(v.y));
        motion.set("on_floor", body.is_on_floor());
    } else if let Ok(body) = body.try_to::<Gd<CharacterBody2D>>() {
        let v = body.get_velocity();
        motion.set("speed", f64::from(v.x.abs()));
        // The screen's Y grows downward; the state machine thinks in world terms.
        motion.set("vertical", -f64::from(v.y));
        motion.set("on_floor", body.is_on_floor());
        motion.set("facing", heading(v, read(driver, &k.facing)));
    }
    let character = if PLAYER.own(&player) & 2 != 0 {
        player
            .call(&k.component, &[k.character.to_variant()])
            .try_to()
            .ok()
    } else {
        player
            .clone()
            .try_cast::<Node>()
            .ok()
            .and_then(|p| character(&p))
    };
    if let Some(mut character) = character
        && character.has_method(&k.is_crouched)
    {
        let crouched = if CHARACTER.own(&character) != 0 {
            yes(&mut character, &k.is_crouched)
        } else {
            read(&character, &"_crouched".into())
        };
        motion.set("crouched", crouched);
    }
    motion.set("alive", alive(&mut player, k));
    motion
}

/// `GSPlayerSpriteFacing.angle_of`: the last heading when standing still.
fn heading(velocity: Vector2, previous: f64) -> f64 {
    if f64::from(velocity.length_squared()) < 0.0001 {
        return previous;
    }
    let pi = std::f64::consts::PI;
    godot::global::wrapf(f64::from(velocity.y.atan2(velocity.x)), -pi, pi)
}

/// Runs a `GSPlayerAnimDriver`.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimAnimDrive {}

#[godot_api]
impl GSSimAnimDrive {
    /// One frame from `motion`, whatever the caller knows.
    #[func]
    fn drive(&self, mut driver: Gd<Object>, motion: VarDictionary, delta: f64) {
        crate::calls::hit("GSSimAnimDrive.drive");
        drive(&mut driver, &motion, delta);
    }

    /// One frame from the player's own body, unless the game drives it.
    #[func]
    fn frame(&self, mut driver: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimAnimDrive.frame");
        let k = KEYS.with(Rc::clone);
        let active = if COMPONENT.own(&driver) != 0 {
            yes(&mut driver, &k.is_active)
        } else {
            held::<Object>(&driver, &"_player".into()).is_some_and(|player| {
                !read::<bool>(&driver, &"local_only".into()) || read(&player, &"is_local".into())
            })
        };
        if !read::<bool>(&driver, &k.auto_drive) || !active {
            return;
        }
        let motion = motion_of(&mut driver, &k);
        drive(&mut driver, &motion, delta);
    }

    #[func]
    fn play(&self, mut sink: Script, clip: Option<Script>, elapsed: f64) {
        crate::calls::hit("GSSimAnimDrive.play");
        if let Some(clip) = clip {
            sinks::play(&mut sink, &clip, elapsed)
        }
    }
    #[func]
    fn advance_to(&self, mut sink: Script, clip: Option<Script>, elapsed: f64) {
        crate::calls::hit("GSSimAnimDrive.advance_to");
        if let Some(clip) = clip {
            sinks::advance(&mut sink, &clip, elapsed)
        }
    }
    #[func]
    fn set_facing(&self, mut driver: Script, angle: f64) {
        crate::calls::hit("GSSimAnimDrive.set_facing");
        if !is_equal_approx(angle, read(&driver, &"_facing".into())) {
            sinks::facing(&mut driver, angle)
        }
    }
    #[func]
    fn turn(&self, mut visual: Script, angle: f64) {
        crate::calls::hit("GSSimAnimDrive.turn");
        sinks::turn(&mut visual, angle)
    }
    #[func]
    fn draw(&self, mut visual: Script) {
        crate::calls::hit("GSSimAnimDrive.draw");
        sinks::draw(&mut visual)
    }
}

#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimAnimDriveNode {
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimAnimDriveNode {
    fn process(&mut self, delta: f64) {
        let parent = self.base().get_parent();
        let Some(parent) = parent else { return };
        let _free = self.base_mut();
        GSSimAnimDrive {}.frame(parent.upcast(), delta);
    }
}
