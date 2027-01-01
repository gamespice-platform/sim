//! A mobile overlay's frame, touch ownership and button edges. The sampler
//! remains the source of commands for both the stick and drag-look.
use super::GSSimAimAssist;
use crate::{
    game_frame::{num, obj},
    hud_piece::{ink, touch},
    stock::Stock,
};
use godot::classes::{Control, InputEvent, InputEventScreenDrag, InputEventScreenTouch};
use godot::prelude::*;
mod draw;
mod input;
mod sensors;
pub(crate) use draw::draw;
pub(crate) use input::input;
type Obj = Gd<Object>;

/// Hides a game's overlay while a menu, the chat or the cover has the screen. Written on a change only.
pub(crate) fn pause(touch: &Obj, busy: bool) {
    if let Some(mut controls) = obj(touch, "controls")
        && flag(&controls, "paused") != busy
    {
        controls.set("paused", &busy.to_variant());
    }
}
static MOBILE: Stock = Stock::new(
    "gs_mobile_controls.gd",
    &[
        "_input",
        "_draw",
        "_process",
        "_sampler_ignores",
        "is_held",
        "takes",
        "_sync_hold",
        "_turn",
        "_forward",
    ],
);
static FIRE: Stock = Stock::new("gs_mobile_autofire.gd", &["update", "reset"]);
static GYRO: Stock = Stock::new("gs_mobile_gyro.gd", &["is_running", "take"]);
static ASSIST: Stock = Stock::new("gs_mobile_aim_assist.gd", &["step"]);
static SAMPLER: Stock = Stock::new("gs_fps_touch_sampler.gd", &["hold"]);

pub(crate) fn stock(node: &Gd<impl Inherits<Object>>, mask: u32) -> bool {
    MOBILE.extends(node) && MOBILE.own(node) & mask == 0
}

fn flag(obj: &Obj, name: &str) -> bool {
    obj.get(name).booleanize()
}
fn int(obj: &Obj, name: &str) -> i64 {
    obj.get(name).to::<i64>()
}

pub(crate) fn held(controls: &mut Obj, id: &StringName) -> bool {
    if !stock(controls, 16) {
        return controls.call("is_held", vslice![*id]).booleanize();
    }
    stock_held(controls, id)
}

fn stock_held(controls: &Obj, id: &StringName) -> bool {
    if *id == "fire" && obj(controls, "autofire").is_some_and(|fire| flag(&fire, "firing")) {
        return true;
    }
    if !flag(controls, "touch") {
        return false;
    }
    let Some(mut buttons) = obj(controls, "buttons").and_then(|b| b.try_cast::<Control>().ok())
    else {
        return false;
    };
    if !touch::BUTTONS.extends(&buttons) || touch::BUTTONS.own(&buttons) & 16 != 0 {
        return buttons.call("is_held", vslice![*id]).booleanize();
    }
    touch::pressed(&buttons, id)
}

pub(crate) fn takes(controls: &mut Obj, event: &Gd<InputEvent>) -> bool {
    if !stock(controls, 32) {
        return controls.call("takes", vslice![*event]).booleanize();
    }
    flag(controls, "touch")
        && (event.is_class("InputEventScreenTouch") || event.is_class("InputEventScreenDrag"))
}

fn update(fire: &mut Obj, delta: f64, kind: i64, enabled: bool) -> bool {
    if !enabled || kind != 1 {
        if FIRE.own(fire) & 2 != 0 {
            fire.call("reset", &[]);
        } else {
            fire.set("firing", &false.to_variant());
            fire.set("_on_enemy_s", &0f64.to_variant());
            fire.set("_pulse_left", &0f64.to_variant());
        }
        return false;
    }
    let elapsed = num(fire, "_on_enemy_s") + delta.max(0.);
    fire.set("_on_enemy_s", &elapsed.to_variant());
    let firing = if elapsed < num(fire, "reaction_s") {
        false
    } else if flag(fire, "automatic") {
        true
    } else {
        let mut remaining = num(fire, "_pulse_left") - delta;
        let mut firing = flag(fire, "firing");
        if remaining <= 0. {
            firing = !firing;
            remaining = num(fire, "pulse_s");
        }
        fire.set("_pulse_left", &remaining.to_variant());
        firing
    };
    fire.set("firing", &firing.to_variant());
    firing
}

fn take(gyro: &mut Obj, sensitivity: f64, invert: bool) -> Vector2 {
    let mut value = gyro.get("_pending").to::<Vector2>() * sensitivity as f32;
    gyro.set("_pending", &Vector2::ZERO.to_variant());
    if invert {
        value.y = -value.y;
    }
    value
}

fn turn(controls: &mut Obj, sampler: &mut Obj, yaw: f64, pitch: f64) {
    if MOBILE.own(controls) & 128 != 0 {
        controls.call("_turn", vslice![yaw, pitch]);
        return;
    }
    let turned = num(sampler, "yaw") + yaw;
    let wrapped = turned - 360. * ((turned + 180.) / 360.).floor();
    let heading = if (wrapped - 180.).abs() < 0.0018 {
        -180.
    } else {
        wrapped
    };
    let Some(tunables) = obj(sampler, "tunables") else {
        return;
    };
    let at = (num(sampler, "pitch") + pitch)
        .clamp(num(&tunables, "pitch_min"), num(&tunables, "pitch_max"));
    sampler.set("yaw", &heading.to_variant());
    sampler.set("pitch", &at.to_variant());
}

fn hold(sampler: &mut Obj, bit: i64, on: bool) {
    if !SAMPLER.extends(sampler) || SAMPLER.own(sampler) != 0 {
        sampler.call("hold", vslice![bit, on]);
        return;
    }
    let before = int(sampler, "_held");
    let next = if on { before | bit } else { before & !bit };
    sampler.set("_held", &next.to_variant());
}

fn sync(controls: &mut Obj, id: &StringName) {
    if MOBILE.own(controls) & 64 != 0 {
        controls.call("_sync_hold", vslice![*id]);
        return;
    }
    if let Some(mut sampler) = obj(controls, "_touch_sampler")
        && let Some(bit) = controls.get("_hold_bits").to::<VarDictionary>().get(id)
    {
        hold(&mut sampler, bit.to(), held(controls, id));
    }
}

fn button(controls: &mut Obj, id: &StringName, down: bool) {
    sync(controls, id);
    controls.emit_signal(
        if down {
            "button_pressed"
        } else {
            "button_released"
        },
        vslice![*id],
    );
}

/// The game's touch layer over the overlay, when gs-sim knows what its crosshair is on without a `crosshair_fn`.
fn game_layer(controls: &Obj) -> Option<Obj> {
    let parent = controls.clone().try_cast::<Node>().ok()?.get_parent()?;
    let layer = parent.upcast::<Object>();
    #[cfg(all(feature = "seek", feature = "brain"))]
    if crate::prophunt::touch::asks(&layer) {
        return Some(layer);
    }
    let _ = layer;
    None
}

/// What the crosshair is on, for a layer [`game_layer`] found.
fn game_crosshair(layer: &mut Obj) -> i64 {
    #[cfg(all(feature = "seek", feature = "brain"))]
    if crate::prophunt::touch::asks(layer) {
        return crate::prophunt::touch::crosshair(layer);
    }
    let _ = layer;
    0
}

fn frame(controls: &mut Gd<Control>, delta: f64) {
    let node = &mut controls.clone().upcast::<Object>();
    let (Some(mut sampler), Some(prefs), Some(rules)) = (
        obj(node, "sampler"),
        obj(node, "effective"),
        obj(node, "rules"),
    ) else {
        return;
    };
    let live_fn = node.get("live_fn").to::<Callable>();
    // `live` is absent on an addon older than the field.
    let on = node.get("live").try_to_relaxed::<bool>().unwrap_or(true);
    let live =
        on && !flag(node, "paused") && (!live_fn.is_valid() || live_fn.call(&[]).booleanize());
    let touch = flag(node, "touch");
    let mut turned = Vector2::ZERO;
    if touch && let Some(mut gyro) = obj(node, "gyro") {
        let hooks = GYRO.own(&gyro);
        let running = if !GYRO.extends(&gyro) || hooks & 1 != 0 {
            gyro.call("is_running", &[]).booleanize()
        } else {
            int(&gyro, "state") == 5
        };
        if running {
            let sensitivity = num(&prefs, "gyro_sensitivity");
            let invert = flag(&prefs, "gyro_invert_y");
            turned = if !GYRO.extends(&gyro) || hooks & 2 != 0 {
                gyro.call("take", vslice![sensitivity, invert]).to()
            } else {
                take(&mut gyro, sensitivity, invert)
            };
            if live && turned != Vector2::ZERO {
                turn(node, &mut sampler, turned.x.into(), turned.y.into());
            }
        }
    }
    let steering = int(node, "_move_finger") != -1
        || int(node, "_look_finger") != -1
        || turned != Vector2::ZERO;
    if flag(&prefs, "aim_assist") && live && steering {
        let target = node.get("targets_fn").to::<Callable>();
        let eye = node.get("eye_fn").to::<Callable>();
        if target.is_valid()
            && eye.is_valid()
            && let Some(mut assist) = obj(node, "aim_assist")
        {
            let targets = target.call(&[]).to::<PackedVector3Array>();
            let eye = eye.call(&[]).to::<Vector3>();
            let yaw = num(&sampler, "yaw");
            let pitch = num(&sampler, "pitch");
            let strength = num(&rules, "aim_strength");
            let aimed = if !ASSIST.extends(&assist) || ASSIST.own(&assist) != 0 {
                assist
                    .call("step", vslice![eye, yaw, pitch, targets, strength, delta])
                    .to::<Vector2>()
            } else {
                GSSimAimAssist {}.step(assist, eye, yaw, pitch, targets, strength, delta)
            };
            turn(
                node,
                &mut sampler,
                f64::from(aimed.x) - yaw,
                f64::from(aimed.y) - pitch,
            );
        }
    }
    let Some(mut fire) = obj(node, "autofire") else {
        return;
    };
    let crosshair = node.get("crosshair_fn").to::<Callable>();
    let mut own = if crosshair.is_valid() {
        None
    } else {
        game_layer(node)
    };
    let enabled = flag(&prefs, "autofire") && live && (crosshair.is_valid() || own.is_some());
    let target = if !enabled {
        0
    } else if let Some(layer) = &mut own {
        game_crosshair(layer)
    } else {
        crosshair.call(&[]).to::<i64>()
    };
    let was = flag(&fire, "firing");
    if !FIRE.extends(&fire) || FIRE.own(&fire) & 1 != 0 {
        fire.call("update", vslice![delta, target, enabled]);
    } else {
        update(&mut fire, delta, target, enabled);
    }
    if was != flag(&fire, "firing") {
        sync(node, &StringName::from("fire"));
        if touch {
            controls.queue_redraw();
        }
    }
}

pub(crate) fn process(controls: &mut Gd<Control>, delta: f64) {
    frame(controls, delta)
}

#[derive(GodotClass)]
#[class(base=RefCounted, init)]
pub struct GSSimMobileControls {}

#[godot_api]
impl GSSimMobileControls {
    #[func]
    fn menu_hit(at: Vector2, button: Gd<Control>) -> bool {
        button.is_visible() && button.get_global_rect().contains_point(at)
    }
    #[func]
    fn takes(controls: Obj, event: Gd<InputEvent>) -> bool {
        flag(&controls, "touch")
            && (event.is_class("InputEventScreenTouch") || event.is_class("InputEventScreenDrag"))
    }
    #[func]
    fn held(controls: Obj, id: StringName) -> bool {
        stock_held(&controls, &id)
    }
    #[func]
    fn sync(mut controls: Obj, id: StringName) {
        let _entered = crate::stock::entered(&controls, "_sync_hold");
        sync(&mut controls, &id)
    }
    #[func]
    fn button(id: StringName, mut controls: Obj, down: bool) {
        button(&mut controls, &id, down)
    }
    #[func]
    fn release_holds(controls: Obj) {
        if let Some(mut sampler) = obj(&controls, "_touch_sampler") {
            for (_, bit) in controls
                .get("_hold_bits")
                .to::<VarDictionary>()
                .iter_shared()
            {
                hold(&mut sampler, bit.to(), false);
            }
        }
    }
    #[func]
    fn drop_fingers(mut controls: Obj) {
        input::drop_fingers(&mut controls)
    }
    #[func]
    fn autofire(mut fire: Obj, delta: f64, kind: i64, enabled: bool) -> bool {
        update(&mut fire, delta, kind, enabled)
    }
    #[func]
    fn take_gyro(mut gyro: Obj, sensitivity: f64, invert: bool) -> Vector2 {
        take(&mut gyro, sensitivity, invert)
    }
}
