//! The action buttons and each kind's round-robin cursor.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use crate::{game_frame::obj, stock::Stock};
use godot::{
    classes::{InputEvent, InputMap},
    prelude::*,
};
type Obj = Gd<Object>;
static INPUT: Stock = Stock::new("gs_avatar_action_input.gd", &["request"]);
static ACTIONS: Stock = Stock::new("gs_avatar_actions.gd", &["next", "allows"]);
static RULES: Stock = Stock::new("gs_avatar_app_rules.gd", &["allows_kind"]);
/// The entry the key plays now, honouring a class's own `next`.
fn next(actions: &mut Obj, kind: &StringName) -> VarDictionary {
    if !ACTIONS.extends(actions) || ACTIONS.own(actions) & 1 != 0 {
        return actions.call("next", vslice![*kind]).to();
    }
    stock_next(actions, kind)
}
/// `GSAvatarActions.next` itself. It never asks the script's `next`, so an override may call `super.next()`.
fn stock_next(actions: &mut Obj, kind: &StringName) -> VarDictionary {
    let hooks = ACTIONS.own(actions);
    let allowed = if hooks & 2 != 0 {
        actions.call("allows", vslice![*kind]).booleanize()
    } else {
        obj(actions, "rules").is_none_or(|mut rules| {
            if !RULES.extends(&rules) || RULES.own(&rules) != 0 {
                return rules.call("allows_kind", vslice![*kind]).booleanize();
            }
            rules.get("actions_enabled").booleanize()
                && rules
                    .get("_kind_enabled")
                    .to::<VarDictionary>()
                    .get(kind)
                    .is_none_or(|v| v.booleanize())
        })
    };
    if !allowed {
        return VarDictionary::new();
    }
    let lists = actions.get("_equipped").to::<VarDictionary>();
    let Some(entries) = lists
        .get(kind)
        .and_then(|a| a.try_to::<godot::builtin::AnyArray>().ok())
        .filter(|a| !a.is_empty())
    else {
        return VarDictionary::new();
    };
    let mut cursor = actions.get("_cursor").to::<VarDictionary>();
    let index = cursor.get(kind).map_or(0, |i| i.to::<i64>() as usize) % entries.len();
    cursor.set(kind, (index + 1) as i64);
    entries.at(index).to()
}
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimAvatarActionNode {
    base: Base<Node>,
}
#[godot_api]
impl GSSimAvatarActionNode {
    /// The body of `GSAvatarActions.next`.
    #[func]
    fn next_entry(actions: Gd<Object>, kind: StringName) -> VarDictionary {
        crate::calls::hit("GSSimAvatarActionNode.next_entry");
        let mut actions = actions;
        stock_next(&mut actions, &kind)
    }
}
#[godot_api]
impl INode for GSSimAvatarActionNode {
    fn unhandled_input(&mut self, event: Gd<InputEvent>) {
        let mut node = self.to_gd().upcast::<Object>();
        if !node.get("enabled").booleanize() || event.is_echo() {
            return;
        }
        let _free = self.base_mut();
        for (action, kind) in [
            ("gs_avatar_emote", "emote"),
            ("gs_avatar_pose", "pose"),
            ("gs_avatar_gesture", "gesture"),
        ] {
            if !InputMap::singleton().has_action(action) || !event.is_action_pressed(action) {
                continue;
            }
            let kind = StringName::from(kind);
            if INPUT.own(&node) != 0 {
                node.call("request", vslice![kind]);
            } else if let Some(mut actions) = obj(&node, "actions") {
                let entry = next(&mut actions, &kind);
                if !entry.is_empty() {
                    node.emit_signal("action_requested", vslice![entry]);
                }
            }
            if let Some(mut viewport) = node.clone().cast::<Node>().get_viewport() {
                viewport.set_input_as_handled();
            }
            return;
        }
    }
}
