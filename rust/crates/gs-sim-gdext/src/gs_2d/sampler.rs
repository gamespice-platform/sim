//! `GS2DSampler`: the devices into this tick's command, and the touch edges it reads from.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use godot::classes::{
    DisplayServer, INode, Input, InputEvent, InputEventScreenDrag, InputEventScreenTouch, InputMap,
    Node, Node2D,
};
use godot::prelude::*;

use crate::names::{held, names, read};
use crate::stock::Stock;

static HUNGRY: Stock = Stock::new("hungry_input.gd", &[]);
static SAMPLER: Stock = Stock::new("gs_2d_sampler.gd", &["sample"]);

names!(Keys {
    suspended,
    move_left,
    move_right,
    move_up,
    move_down,
    action_button,
    alt_button,
    boost_button,
    split_button,
    eject_button,
    use_pointer,
    max_reach,
    origin = "_origin",
    touching = "_touching",
    touch_position = "_touch_position",
    sample,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// This tick's command: a game's own `sample` when it has one, the devices otherwise.
pub(super) fn sample(sampler: &mut Gd<Object>, delta: f64) -> Option<Gd<Object>> {
    if SAMPLER.extends(sampler) && SAMPLER.own(sampler) == 0 {
        return read_devices(&sampler.clone().try_cast::<Node>().ok()?);
    }
    KEYS.with(|keys| {
        if !sampler.has_method(&keys.sample) {
            return None;
        }
        sampler
            .call(&keys.sample, &[delta.to_variant()])
            .try_to()
            .ok()
    })
}

/// `None` only when the command script itself cannot be made.
fn read_devices(node: &Gd<Node>) -> Option<Gd<Object>> {
    KEYS.with(|keys| {
        let at = node.clone().upcast::<Object>();
        let mut command = super::command::empty()?;
        if read::<bool>(&at, &keys.suspended) || !node.is_inside_tree() {
            return Some(command);
        }
        let input = Input::singleton();
        let actions = InputMap::singleton();
        let movement = input.get_vector(
            &read::<StringName>(&at, &keys.move_left),
            &read::<StringName>(&at, &keys.move_right),
            &read::<StringName>(&at, &keys.move_up),
            &read::<StringName>(&at, &keys.move_down),
        );
        // `GS2DCommand.BUTTON_ACTION`, `_ALT`, `_BOOST`, `_SPLIT` and `_EJECT`, in bit order.
        let mut held_buttons = 0i64;
        for (bit, key) in [
            &keys.action_button,
            &keys.alt_button,
            &keys.boost_button,
            &keys.split_button,
            &keys.eject_button,
        ]
        .into_iter()
        .enumerate()
        {
            let action: StringName = read(&at, key);
            if !action.is_empty() && actions.has_action(&action) && input.is_action_pressed(&action)
            {
                held_buttons |= 1 << bit;
            }
        }
        let max_reach: f64 = read(&at, &keys.max_reach);
        let origin = held::<Node2D>(&at, &keys.origin)
            .filter(|origin| read::<bool>(&at, &keys.use_pointer) && origin.is_inside_tree());
        let (aim, reach) = match origin {
            // Without a pointer the aim is the movement direction, so a game that switches between the two has no
            // special case for which one is live.
            None => {
                let aim = movement.normalized_or_zero();
                (aim, if aim == Vector2::ZERO { 0.0 } else { max_reach })
            }
            Some(origin) => match pointer(&at, &origin, keys) {
                None => (Vector2::ZERO, 0.0),
                Some(target) => {
                    let offset = target - origin.get_global_position();
                    let aim = if offset.length_squared() > 0.000001 {
                        offset.normalized()
                    } else {
                        Vector2::ZERO
                    };
                    (aim, f64::from(offset.length()).min(max_reach))
                }
            },
        };
        command.set("move", &movement.to_variant());
        command.set("aim", &aim.to_variant());
        command.set("reach", &reach.to_variant());
        command.set("buttons", &held_buttons.to_variant());
        super::command::sanitise(&mut command, max_reach);
        Some(command)
    })
}

/// Where the pointer is in the world. The canvas transform already has the camera's position and zoom in it.
fn pointer(at: &Gd<Object>, origin: &Gd<Node2D>, keys: &Keys) -> Option<Vector2> {
    if read::<bool>(at, &keys.touching) {
        let touch: Vector2 = read(at, &keys.touch_position);
        return Some(origin.get_canvas_transform().affine_inverse() * touch);
    }
    if DisplayServer::singleton().get_name() == "headless" {
        return None;
    }
    origin.get_viewport()?;
    Some(origin.get_global_mouse_position())
}

#[derive(GodotClass)]
#[class(base=Node,init,tool)]
pub struct GSSim2DSamplerNode {
    base: Base<Node>,
}
#[godot_api]
impl INode for GSSim2DSamplerNode {
    fn unhandled_input(&mut self, event: Gd<InputEvent>) {
        let mut sampler = self.to_gd().upcast::<Object>();
        let _free = self.base_mut();
        let hungry = HUNGRY.extends(&sampler);
        if !hungry && !sampler.get("touch_as_pointer").booleanize() {
            return;
        }
        let (pressed, position) = if hungry {
            ("_touching_screen", "_touch_at")
        } else {
            ("_touching", "_touch_position")
        };
        if let Ok(touch) = event.clone().try_cast::<InputEventScreenTouch>() {
            sampler.set(pressed, &touch.is_pressed().to_variant());
            sampler.set(position, &touch.get_position().to_variant());
        } else if let Ok(drag) = event.try_cast::<InputEventScreenDrag>() {
            sampler.set(position, &drag.get_position().to_variant());
        }
    }
}

#[godot_api]
impl GSSim2DSamplerNode {
    /// The stock `GS2DSampler.sample`, for a game's own `sample` that calls its `super`.
    #[func(gd_self)]
    fn read_devices(this: Gd<Self>) -> Option<Gd<Object>> {
        read_devices(&this.upcast())
    }
}
