//! `GSSimSampler`: gs-player-controller's device samplers (`GSFpsSampler`, `GSFpsTouchSampler`, `GSTpsSampler`).
//! One call reads the local player's actions, folds the mouse in and fills the command. The scripts keep the
//! bindings, the settings and the events between two samples.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use crate::names::{held, names, read, write};
use crate::stock::Stock;
use godot::classes::{
    Engine, Input, InputEvent, InputEventKey, InputEventMouseMotion, InputEventScreenDrag,
    InputEventScreenTouch, InputEventWithModifiers, InputMap,
};
use godot::global::{Key, wrapf};
use godot::prelude::*;

static FPS: Stock = Stock::new("gs_fps_sampler.gd", &["sample", "look_now", "handle_event"]);
static TOUCH_INPUT: Stock = Stock::new("gs_fps_touch_sampler.gd", &["handle_event"]);

pub(crate) fn touch(sampler: &Obj) -> bool {
    TOUCH_INPUT.extends(sampler)
}

pub(crate) fn screen_width(sampler: &Obj, width: f64) {
    static TOUCH: Stock = Stock::new("gs_fps_touch_sampler.gd", &["set_screen_width"]);
    let mut sampler = sampler.clone();
    if TOUCH.own(&sampler) != 0 {
        sampler.call("set_screen_width", &[width.to_variant()]);
    } else {
        sampler.set("_screen_width", &width.to_variant());
    }
}

fn touch_event(sampler: &mut Obj, event: &Gd<InputEvent>, can_stick: bool) {
    KEYS.with(|k| {
        if read::<bool>(sampler, &k.suspended) {
            return;
        }
        if let Ok(touch) = event.clone().try_cast::<InputEventScreenTouch>() {
            take_touch(k, sampler, &touch);
        } else if let Ok(drag) = event.clone().try_cast::<InputEventScreenDrag>() {
            take_drag(k, sampler, &drag);
        } else {
            take_event(k, sampler, event, can_stick);
        }
    });
}

pub(crate) fn mouse_motion(mut sampler: Obj, event: Gd<InputEvent>) {
    let overridden = if TOUCH_INPUT.extends(&sampler) {
        TOUCH_INPUT.own(&sampler) != 0
    } else {
        !FPS.extends(&sampler) || FPS.own(&sampler) & 4 != 0
    };
    if overridden {
        sampler.call("handle_event", &[event.to_variant()]);
        return;
    }
    let can_stick = sampler.get("shift_can_stick").booleanize();
    if touch(&sampler) {
        touch_event(&mut sampler, &event, can_stick);
    } else {
        KEYS.with(|k| take_event(k, &mut sampler, &event, can_stick));
    }
}
static TOUCH: Stock = Stock::new("gs_fps_touch_sampler.gd", &["sample"]);

/// One sample per physics frame, shared by all the ticks the clock produces.
pub(crate) fn sample_command(mut sampler: Obj, delta: f64) -> Option<Obj> {
    let touch = TOUCH.extends(&sampler);
    if !FPS.extends(&sampler)
        || (touch && TOUCH.own(&sampler) != 0)
        || (!touch && FPS.own(&sampler) & 1 != 0)
    {
        return sampler.call("sample", &[delta.to_variant()]).try_to().ok();
    }
    let mut command_class = crate::fc_tick::global("GSFpsCommand")?;
    let command = command_class.call("new", &[]).try_to::<Obj>().ok()?;
    if let Ok(native) = sampler.get("native_sampler").try_to::<Gd<GSSimSampler>>() {
        if touch {
            native.bind().sample_touch(sampler, command.clone(), delta);
        } else {
            native.bind().sample(sampler, command.clone(), delta);
        }
    }
    Some(command)
}

/// Fold the outstanding mouse motion before the camera and before a sway turn.
pub(crate) fn look_now(mut sampler: Obj) -> Variant {
    if !FPS.extends(&sampler) || FPS.own(&sampler) & 2 != 0 {
        return sampler.call("look_now", &[]);
    }
    if let Ok(native) = sampler.get("native_sampler").try_to::<Gd<GSSimSampler>>() {
        return native.bind().look_now(sampler).to_variant();
    }
    KEYS.with(|k| {
        Vector2::new(
            read::<f64>(&sampler, &k.yaw) as f32,
            read::<f64>(&sampler, &k.pitch) as f32,
        )
        .to_variant()
    })
}

names!(Keys {
    actions,
    tunables,
    yaw,
    pitch,
    look_rate,
    look_scale,
    suspended,
    mouse_delta = "_mouse_delta",
    previous_buttons = "_previous_buttons",
    latched = "_latched",
    polled_frame = "_polled_frame",
    sprint_on = "_sprint_on",
    sprint_raw = "_sprint_raw",
    mouse_sensitivity,
    mouse_sensitivity_x,
    mouse_sensitivity_y,
    invert_look_y,
    pitch_min,
    pitch_max,
    sprint_toggle,
    move_ = "move",
    buttons,
    look_finger = "_look_finger",
    look_elapsed = "_look_elapsed",
    move_finger = "_move_finger",
    move_current = "_move_current",
    move_origin = "_move_origin",
    stick_radius,
    dead_zone,
    held = "_held",
    tapped = "_tapped",
    move_forward,
    move_back,
    move_left,
    move_right,
    jump,
    crouch,
    sprint,
    aim,
    attack,
    use_action,
    swap_shoulder,
    look_left,
    look_right,
    look_up,
    look_down,
    stick_sensitivity,
    invert_pitch,
    mouse = "_mouse",
    last_buttons = "_last_buttons",
    pressed,
    released,
    look,
    missing = "_missing",
    note_missing = "_note_missing",
    shift_checked_frame = "_shift_checked_frame",
    ignore_fn,
    screen_width = "_screen_width",
    move_zone,
    look_last = "_look_last",
    look_start = "_look_start",
    look_travel = "_look_travel",
    look_sensitivity,
    tap_time,
    tap_slop,
    tap_button,
});

thread_local! { static KEYS: Keys = Keys::default(); }

type Obj = Gd<Object>;

/// `GSFpsCommand`'s sprint bit.
const SPRINT: i64 = 1 << 2;

/// `GSFpsSampler.actions`' button roles and their `GSFpsCommand` bits.
const BUTTONS: [(&str, i64); 5] = [
    ("jump", 1),
    ("crouch", 1 << 1),
    ("sprint", SPRINT),
    ("walk", 1 << 3),
    ("noclip", 1 << 4),
];

/// The input singletons, taken once a sample.
pub(crate) struct Pad {
    input: Gd<Input>,
    map: Gd<InputMap>,
}

impl Pad {
    pub(crate) fn new() -> Self {
        Self {
            input: Input::singleton(),
            map: InputMap::singleton(),
        }
    }

    /// The action bound to a role, or `None` where the role is unbound or the project lacks the action.
    fn bound(&self, actions: &AnyDictionary, role: &str) -> Option<StringName> {
        let named = actions.get(role)?;
        let action = named
            .try_to::<StringName>()
            .or_else(|_| named.try_to::<GString>().map(|s| StringName::from(&s)))
            .ok()?;
        (!action.is_empty() && self.map.has_action(&action)).then_some(action)
    }

    fn strength(&self, actions: &AnyDictionary, role: &str) -> f64 {
        self.bound(actions, role)
            .map_or(0.0, |a| f64::from(self.input.get_action_strength(&a)))
    }

    /// `positive` minus `negative`.
    fn axis(&self, actions: &AnyDictionary, positive: &str, negative: &str) -> f64 {
        self.strength(actions, positive) - self.strength(actions, negative)
    }
}

/// The view's angles, turned and kept in range.
struct View {
    yaw: f64,
    pitch: f64,
    inverted: bool,
    low: f64,
    high: f64,
}

impl View {
    fn of(k: &Keys, sampler: &Obj, tunables: &Obj) -> Self {
        Self {
            yaw: read(sampler, &k.yaw),
            pitch: read(sampler, &k.pitch),
            inverted: read(tunables, &k.invert_look_y),
            low: read(tunables, &k.pitch_min),
            high: read(tunables, &k.pitch_max),
        }
    }

    fn turn(&mut self, right: f64, down: f64) {
        self.yaw = wrapf(self.yaw - right, -180.0, 180.0);
        self.pitch += if self.inverted { down } else { -down };
        self.pitch = self.pitch.max(self.low).min(self.high);
    }

    /// Folds in the mouse motion waiting on the sampler and clears it.
    fn fold_mouse(&mut self, k: &Keys, sampler: &mut Obj, tunables: &Obj) -> bool {
        let moved: Vector2 = read(sampler, &k.mouse_delta);
        if moved == Vector2::ZERO {
            return false;
        }
        let scale: f64 = read(sampler, &k.look_scale);
        let scale = if scale.is_finite() {
            scale.clamp(0.01, 1.0)
        } else {
            1.0
        };
        let sensitivity = read::<f64>(tunables, &k.mouse_sensitivity) * scale;
        self.turn(
            f64::from(moved.x) * sensitivity * read::<f64>(tunables, &k.mouse_sensitivity_x),
            f64::from(moved.y) * sensitivity * read::<f64>(tunables, &k.mouse_sensitivity_y),
        );
        write(sampler, &k.mouse_delta, Vector2::ZERO);
        true
    }

    fn store(&self, k: &Keys, to: &mut Obj) {
        write(to, &k.yaw, self.yaw);
        write(to, &k.pitch, self.pitch);
    }
}

/// With `GSFpsTunables.sprint_toggle`, the sprint key's presses are a latch that standing still clears.
fn toggled(k: &Keys, sampler: &mut Obj, tunables: &Obj, buttons: i64, still: bool) -> i64 {
    if !read::<bool>(tunables, &k.sprint_toggle) {
        write(sampler, &k.sprint_on, false);
        write(sampler, &k.sprint_raw, false);
        return buttons;
    }
    let raw = buttons & SPRINT != 0;
    let mut on: bool = read(sampler, &k.sprint_on);
    if raw && !read::<bool>(sampler, &k.sprint_raw) {
        on = !on;
    }
    if still {
        on = false;
    }
    write(sampler, &k.sprint_raw, raw);
    write(sampler, &k.sprint_on, on);
    if on {
        buttons | SPRINT
    } else {
        buttons & !SPRINT
    }
}

fn first_person(k: &Keys, sampler: &mut Obj, command: &mut Obj, delta: f64) {
    if read::<bool>(sampler, &k.suspended) {
        let yaw: f64 = read(sampler, &k.yaw);
        let pitch: f64 = read(sampler, &k.pitch);
        write(command, &k.yaw, yaw);
        write(command, &k.pitch, pitch);
        write(sampler, &k.previous_buttons, 0_i64);
        write(sampler, &k.latched, 0_i64);
        return;
    }
    let Some(tunables) = held::<Object>(sampler, &k.tunables) else {
        return;
    };
    let Ok(actions) = sampler.get(&k.actions).try_to::<AnyDictionary>() else {
        return;
    };
    let pad = Pad::new();

    let mut view = View::of(k, sampler, &tunables);
    view.fold_mouse(k, sampler, &tunables);
    if delta > 0.0 {
        let right = pad.axis(&actions, "look_right", "look_left");
        let down = pad.axis(&actions, "look_down", "look_up");
        if right != 0.0 || down != 0.0 {
            let rate: f64 = read(sampler, &k.look_rate);
            view.turn(right * rate * delta, down * rate * delta);
        }
    }
    view.store(k, sampler);
    view.store(k, command);

    // Clamped, not normalised: a half-pressed stick stays half speed, and only the diagonal is cut.
    let raw = Vector2::new(
        pad.axis(&actions, "right", "left") as f32,
        pad.axis(&actions, "forward", "back") as f32,
    );
    write(command, &k.move_, raw.limit_length(Some(1.0)));

    // Held, or latched since the last sample, or pressed this frame where the event was not forwarded. That last
    // one is asked once a frame, so a frame of several ticks gives the press to the first.
    let engine = Engine::singleton();
    let frame = if engine.is_in_physics_frame() {
        engine.get_physics_frames() as i64
    } else {
        -1 - engine.get_process_frames() as i64
    };
    let poll = frame != read::<i64>(sampler, &k.polled_frame);
    write(sampler, &k.polled_frame, frame);
    let mut buttons = read::<i64>(sampler, &k.latched);
    for (role, bit) in BUTTONS {
        if buttons & bit != 0 {
            continue;
        }
        let Some(action) = pad.bound(&actions, role) else {
            continue;
        };
        if pad.input.is_action_pressed(&action)
            || (poll && pad.input.is_action_just_pressed(&action))
        {
            buttons |= bit;
        }
    }
    write(sampler, &k.latched, 0_i64);
    let buttons = toggled(k, sampler, &tunables, buttons, raw == Vector2::ZERO);
    write(command, &k.buttons, buttons);
    write(sampler, &k.previous_buttons, buttons);
}

/// The virtual stick's deflection, as a move vector.
fn stick(k: &Keys, sampler: &Obj) -> Vector2 {
    if read::<i64>(sampler, &k.move_finger) == -1 {
        return Vector2::ZERO;
    }
    let offset =
        read::<Vector2>(sampler, &k.move_current) - read::<Vector2>(sampler, &k.move_origin);
    let deflection = f64::from(offset.length()) / read::<f64>(sampler, &k.stick_radius);
    let dead: f64 = read(sampler, &k.dead_zone);
    if deflection <= dead {
        return Vector2::ZERO;
    }
    // Rescaled from the dead zone, so the first travel past it is a slow walk. Screen y grows downward.
    let scaled = ((deflection - dead) / (1.0 - dead)).min(1.0) as f32;
    let direction = offset.normalized_or_zero();
    Vector2::new(direction.x, -direction.y) * scaled
}

fn is_shift(key: &Gd<InputEventKey>) -> bool {
    key.get_keycode() == Key::SHIFT || key.get_physical_keycode() == Key::SHIFT
}

/// Whether an event other than Shift's own says Shift is up.
pub(crate) fn says_shift_up(event: &Gd<InputEvent>) -> bool {
    let Ok(modified) = event.clone().try_cast::<InputEventWithModifiers>() else {
        return false;
    };
    !modified.is_shift_pressed()
        && !event
            .clone()
            .try_cast::<InputEventKey>()
            .is_ok_and(|key| is_shift(&key))
}

/// Whether the engine holds `action` and one of its bindings is Shift.
fn held_on_shift(pad: &mut Pad, action: &StringName) -> bool {
    !action.is_empty()
        && pad.map.has_action(action)
        && pad.input.is_action_pressed(action)
        && pad
            .map
            .action_get_events(action)
            .iter_shared()
            .any(|bound| {
                bound
                    .try_cast::<InputEventKey>()
                    .is_ok_and(|key| is_shift(&key))
            })
}

/// Tells the engine Shift is up when `action` hangs on it. The caller has checked `says_shift_up`.
pub(crate) fn release_shift(pad: &mut Pad, action: &StringName) -> bool {
    if !held_on_shift(pad, action) {
        return false;
    }
    let mut key = InputEventKey::new_gd();
    key.set_keycode(Key::SHIFT);
    key.set_physical_keycode(Key::SHIFT);
    key.set_pressed(false);
    pad.input.parse_input_event(&key);
    true
}

/// `GSFpsSampler.handle_event`: mouse motion waits for the next sample, a press latches its button.
fn take_event(k: &Keys, sampler: &mut Obj, event: &Gd<InputEvent>, can_stick: bool) {
    // Before the suspended test: a menu is where a Shift released elsewhere is first noticed.
    if can_stick && says_shift_up(event) {
        let frame = Engine::singleton().get_process_frames() as i64;
        if read::<i64>(sampler, &k.shift_checked_frame) != frame {
            write(sampler, &k.shift_checked_frame, frame);
            if let Ok(actions) = sampler.get(&k.actions).try_to::<AnyDictionary>() {
                let mut pad = Pad::new();
                for named in actions.values_array().iter_shared() {
                    let action = named
                        .try_to::<StringName>()
                        .or_else(|_| named.try_to::<GString>().map(|s| StringName::from(&s)));
                    if action.is_ok_and(|a| release_shift(&mut pad, &a)) {
                        break;
                    }
                }
            }
        }
    }
    if read::<bool>(sampler, &k.suspended) {
        return;
    }
    if let Ok(motion) = event.clone().try_cast::<InputEventMouseMotion>() {
        let waiting: Vector2 = read(sampler, &k.mouse_delta);
        write(sampler, &k.mouse_delta, waiting + motion.get_relative());
        return;
    }
    if !event.is_pressed() || event.is_echo() {
        return;
    }
    let Ok(actions) = sampler.get(&k.actions).try_to::<AnyDictionary>() else {
        return;
    };
    let pad = Pad::new();
    let before: i64 = read(sampler, &k.latched);
    let mut latched = before;
    for (role, bit) in BUTTONS {
        if pad
            .bound(&actions, role)
            .is_some_and(|action| event.is_action_pressed(&action))
        {
            latched |= bit;
        }
    }
    if latched != before {
        write(sampler, &k.latched, latched);
    }
}

/// A finger down takes the stick or the look, whichever half it lands on; a short still look is a tap.
fn take_touch(k: &Keys, sampler: &mut Obj, touch: &Gd<InputEventScreenTouch>) {
    let finger = i64::from(touch.get_index());
    if !touch.is_pressed() {
        if finger == read::<i64>(sampler, &k.move_finger) {
            write(sampler, &k.move_finger, -1_i64);
        } else if finger == read::<i64>(sampler, &k.look_finger) {
            let button: i64 = read(sampler, &k.tap_button);
            if button != 0
                && read::<f64>(sampler, &k.look_elapsed) <= read::<f64>(sampler, &k.tap_time)
                && read::<f64>(sampler, &k.look_travel) <= read::<f64>(sampler, &k.tap_slop)
            {
                let tapped = read::<i64>(sampler, &k.tapped) | button;
                write(sampler, &k.tapped, tapped);
            }
            write(sampler, &k.look_finger, -1_i64);
        }
        return;
    }
    let at = touch.get_position();
    let ignore = sampler
        .get(&k.ignore_fn)
        .try_to::<Callable>()
        .unwrap_or_else(|_| Callable::invalid());
    if ignore.is_valid() && crate::hud_piece::touch::contains(&ignore, at) {
        return;
    }
    let edge = read::<f64>(sampler, &k.screen_width) * read::<f64>(sampler, &k.move_zone);
    if f64::from(at.x) < edge {
        if read::<i64>(sampler, &k.move_finger) == -1 {
            write(sampler, &k.move_finger, finger);
            write(sampler, &k.move_origin, at);
            write(sampler, &k.move_current, at);
        }
    } else if read::<i64>(sampler, &k.look_finger) == -1 {
        write(sampler, &k.look_finger, finger);
        write(sampler, &k.look_last, at);
        write(sampler, &k.look_start, at);
        write(sampler, &k.look_travel, 0.0_f64);
        write(sampler, &k.look_elapsed, 0.0_f64);
    }
}

fn take_drag(k: &Keys, sampler: &mut Obj, drag: &Gd<InputEventScreenDrag>) {
    let at = drag.get_position();
    if !at.is_finite() || !drag.get_relative().is_finite() {
        return;
    }
    let finger = i64::from(drag.get_index());
    if finger == read::<i64>(sampler, &k.move_finger) {
        write(sampler, &k.move_current, at);
    } else if finger == read::<i64>(sampler, &k.look_finger) {
        let moved = at - read::<Vector2>(sampler, &k.look_last);
        write(sampler, &k.look_last, at);
        let travel = read::<f64>(sampler, &k.look_travel) + f64::from(moved.length());
        write(sampler, &k.look_travel, travel);
        let Some(tunables) = held::<Object>(sampler, &k.tunables) else {
            return;
        };
        // The fold multiplies by the mouse's sensitivity; this takes it back out.
        let scale = read::<f64>(sampler, &k.look_sensitivity)
            / read::<f64>(&tunables, &k.mouse_sensitivity).max(0.0001);
        let waiting: Vector2 = read(sampler, &k.mouse_delta);
        write(sampler, &k.mouse_delta, waiting + moved * scale as f32);
    }
}

#[derive(GodotClass)]
#[class(init, base=RefCounted)]
pub struct GSSimSampler {
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimSampler {
    /// `GSFpsSampler.handle_event`: one input event, folded into what the next sample takes.
    #[func]
    fn handle_event(&self, mut sampler: Obj, event: Option<Gd<InputEvent>>, can_stick: bool) {
        crate::calls::hit("GSSimSampler.handle_event");
        if let Some(event) = event {
            KEYS.with(|k| take_event(k, &mut sampler, &event, can_stick));
        }
    }

    /// `GSFpsTouchSampler.handle_event`: fingers here, every other event as `handle_event`.
    #[func]
    pub(crate) fn handle_touch_event(
        &self,
        mut sampler: Obj,
        event: Option<Gd<InputEvent>>,
        can_stick: bool,
    ) {
        crate::calls::hit("GSSimSampler.handle_touch_event");
        let Some(event) = event else {
            return;
        };
        touch_event(&mut sampler, &event, can_stick);
    }

    /// `GSFpsSampler.release_stuck_shift` for one action of the game's own.
    #[func]
    fn release_stuck_shift(
        &self,
        event: Option<Gd<InputEvent>>,
        action: StringName,
        can_stick: bool,
    ) -> bool {
        crate::calls::hit("GSSimSampler.release_stuck_shift");
        can_stick
            && event.is_some_and(|e| says_shift_up(&e))
            && release_shift(&mut Pad::new(), &action)
    }

    /// Fills one tick's `GSFpsCommand` from the devices and takes what waited on the sampler.
    #[func]
    fn sample(&self, mut sampler: Obj, mut command: Obj, delta: f64) {
        crate::calls::hit("GSSimSampler.sample");
        KEYS.with(|k| first_person(k, &mut sampler, &mut command, delta));
    }

    /// `sample` for `GSFpsTouchSampler`: the fingers' stick replaces the move and their buttons are added.
    #[func]
    fn sample_touch(&self, mut sampler: Obj, mut command: Obj, delta: f64) {
        crate::calls::hit("GSSimSampler.sample_touch");
        KEYS.with(|k| {
            if read::<i64>(&sampler, &k.look_finger) != -1 {
                let elapsed = read::<f64>(&sampler, &k.look_elapsed) + delta;
                write(&mut sampler, &k.look_elapsed, elapsed);
            }
            first_person(k, &mut sampler, &mut command, delta);
            if read::<bool>(&sampler, &k.suspended) {
                return;
            }
            let moved = stick(k, &sampler);
            write(&mut command, &k.move_, moved);
            // A tap lasts exactly one command.
            let buttons = read::<i64>(&command, &k.buttons)
                | read::<i64>(&sampler, &k.held)
                | read::<i64>(&sampler, &k.tapped);
            write(&mut command, &k.buttons, buttons);
            write(&mut sampler, &k.tapped, 0_i64);
        });
    }

    /// The touch sampler's stick as a move vector, for its debug lines.
    #[func]
    fn stick(&self, sampler: Obj) -> Vector2 {
        crate::calls::hit("GSSimSampler.stick");
        KEYS.with(|k| stick(k, &sampler))
    }

    /// Folds the mouse motion since the last sample into the view and returns (yaw, pitch) in degrees.
    #[func]
    fn look_now(&self, mut sampler: Obj) -> Vector2 {
        crate::calls::hit("GSSimSampler.look_now");
        KEYS.with(|k| {
            if !read::<bool>(&sampler, &k.suspended)
                && let Some(tunables) = held::<Object>(&sampler, &k.tunables)
            {
                let mut view = View::of(k, &sampler, &tunables);
                if view.fold_mouse(k, &mut sampler, &tunables) {
                    view.store(k, &mut sampler);
                }
            }
            Vector2::new(
                read::<f64>(&sampler, &k.yaw) as f32,
                read::<f64>(&sampler, &k.pitch) as f32,
            )
        })
    }

    /// The sprint toggle alone, on a command built by hand.
    #[func]
    fn toggle_sprint(&self, mut sampler: Obj, mut command: Obj, moved: Vector2) {
        crate::calls::hit("GSSimSampler.toggle_sprint");
        KEYS.with(|k| {
            let Some(tunables) = held::<Object>(&sampler, &k.tunables) else {
                return;
            };
            let buttons: i64 = read(&command, &k.buttons);
            let buttons = toggled(k, &mut sampler, &tunables, buttons, moved == Vector2::ZERO);
            write(&mut command, &k.buttons, buttons);
        });
    }

    /// Fills one tick's `GSPlayerIntent` for `GSTpsSampler`. An action the project lacks reads as released, and the
    /// sampler's `_note_missing` hears of it.
    #[func]
    fn sample_tps(&self, mut sampler: Obj, mut intent: Obj, delta: f64) {
        crate::calls::hit("GSSimSampler.sample_tps");
        KEYS.with(|k| {
            let pad = Pad::new();
            let mut missing: Vec<StringName> = Vec::new();
            let mut action = |key: &StringName| -> Option<StringName> {
                let name: StringName = read(&sampler, key);
                if pad.map.has_action(&name) {
                    return Some(name);
                }
                missing.push(name);
                None
            };
            let mut strength = |key: &StringName| -> f64 {
                action(key).map_or(0.0, |a| f64::from(pad.input.get_action_strength(&a)))
            };
            let moved = Vector2::new(
                (strength(&k.move_right) - strength(&k.move_left)) as f32,
                (strength(&k.move_forward) - strength(&k.move_back)) as f32,
            );
            let turned = Vector2::new(
                (strength(&k.look_right) - strength(&k.look_left)) as f32,
                (strength(&k.look_down) - strength(&k.look_up)) as f32,
            );
            // `GSPlayerIntent.Btn`.
            let mut buttons = 0_i64;
            for (key, bit) in [
                (&k.jump, 1),
                (&k.crouch, 1 << 1),
                (&k.sprint, 1 << 2),
                (&k.aim, 1 << 8),
                (&k.attack, 1 << 5),
                (&k.use_action, 1 << 4),
                (&k.swap_shoulder, 1 << 11),
            ] {
                if action(key).is_some_and(|a| pad.input.is_action_pressed(&a)) {
                    buttons |= bit;
                }
            }

            let before: i64 = read(&sampler, &k.last_buttons);
            write(&mut intent, &k.move_, moved);
            write(&mut intent, &k.buttons, buttons);
            write(&mut intent, &k.pressed, buttons & !before);
            write(&mut intent, &k.released, before & !buttons);
            write(&mut sampler, &k.last_buttons, buttons);

            // Mouse motion gathers between ticks and is taken whole.
            let mouse: Vector2 = read(&sampler, &k.mouse);
            write(&mut sampler, &k.mouse, Vector2::ZERO);
            let mut look = mouse * read::<f64>(&sampler, &k.mouse_sensitivity) as f32
                + turned * read::<f64>(&sampler, &k.stick_sensitivity) as f32 * delta as f32;
            if read::<bool>(&sampler, &k.invert_pitch) {
                look.y = -look.y;
            }
            write(&mut intent, &k.look, look);

            if missing.is_empty() {
                return;
            }
            let Ok(noted) = sampler.get(&k.missing).try_to::<AnyDictionary>() else {
                return;
            };
            missing.retain(|name| !noted.contains_key(name));
            for name in missing {
                static TPS: Stock = Stock::new("gs_tps_sampler.gd", &["_note_missing"]);
                if TPS.own(&sampler) != 0 {
                    sampler.call(&k.note_missing, &[name.to_variant()]);
                } else {
                    sampler
                        .get(&k.missing)
                        .to::<VarDictionary>()
                        .set(&name, true);
                }
            }
        });
    }
}

#[derive(GodotClass)]
#[class(base = Node, init)]
pub struct GSSimTpsSamplerNode {
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimTpsSamplerNode {
    fn unhandled_input(&mut self, event: Gd<InputEvent>) {
        let Ok(motion) = event.try_cast::<InputEventMouseMotion>() else {
            return;
        };
        if Input::singleton().get_mouse_mode() != godot::classes::input::MouseMode::CAPTURED {
            return;
        }
        let mut sampler = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        KEYS.with(|k| {
            let mouse = read::<Vector2>(&sampler, &k.mouse);
            write(&mut sampler, &k.mouse, mouse + motion.get_relative());
        });
    }
}
