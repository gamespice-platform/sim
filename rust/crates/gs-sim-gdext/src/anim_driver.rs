//! gs-player-char's animation driver: one frame of the locomotion state, the clip it wants, the
//! clip's own events and every sink under it.
//!
//! The state machine and the sinks stay the game's to replace: this calls `advance` on the first and
//! `is_ready_to_play`, `play` and `advance_to` on the second. Nothing here is bound across a call into a script.

use godot::classes::{CharacterBody2D, CharacterBody3D, Node};
use godot::global::{fposmod, is_equal_approx};
use godot::prelude::*;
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

/// The sinks under the driver that can play now.
fn ready(driver: &Script, k: &Keys) -> Vec<Script> {
    let Ok(node) = driver.clone().try_cast::<Node>() else {
        return Vec::new();
    };
    node.get_children()
        .iter_shared()
        .map(|child| child.upcast::<Object>())
        .filter(|child| child.has_method(&k.is_ready_to_play))
        .filter(|child| yes(&mut child.clone(), &k.is_ready_to_play))
        .collect()
}

fn tell(driver: &Script, k: &Keys, method: &StringName, clip: Option<&Script>, elapsed: f64) {
    for mut sink in ready(driver, k) {
        sink.call(method, &[clip.cloned().to_variant(), elapsed.to_variant()]);
    }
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
    let before = states.call(&k.state, &[]);
    let after = states.call(&k.advance, &[motion.to_variant(), delta.to_variant()]);
    if after != before {
        driver.emit_signal(&k.state_changed, &[before, after.clone()]);
    }
    // An action plays over the locomotion, not instead of it: a reload at a run still has legs.
    if read::<StringName>(driver, &k.action) != StringName::default() {
        advance_action(driver, &k, delta);
    }
    let wanted: Option<Script> = set.call(&k.clip, &[after]).try_to().ok().flatten();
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
            driver.call(&k.set_facing, &[angle.to_variant()]);
        }
    }
}

/// The motion of the player's own body, as the state machine reads it.
fn motion_of(driver: &mut Script, k: &Keys) -> VarDictionary {
    let mut motion = VarDictionary::new();
    if !yes(driver, &k.is_bound) {
        return motion;
    }
    let Some(mut player) = driver
        .call(&k.player, &[])
        .try_to::<Option<Script>>()
        .ok()
        .flatten()
    else {
        return motion;
    };
    let body = player.call(&k.body, &[]);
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
    let character = player.call(&k.component, &[k.character.to_variant()]);
    if let Some(mut character) = character.try_to::<Option<Script>>().ok().flatten()
        && character.has_method(&k.is_crouched)
    {
        motion.set("crouched", yes(&mut character, &k.is_crouched));
    }
    motion.set(
        "alive",
        !yes(&mut player, &k.is_bound) || yes(&mut player, &k.is_alive),
    );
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
        if !read::<bool>(&driver, &k.auto_drive) || !yes(&mut driver, &k.is_active) {
            return;
        }
        let motion = motion_of(&mut driver, &k);
        drive(&mut driver, &motion, delta);
    }
}
