//! Loops of small addon scripts: playing teams, log fields and node walks.
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;

#[derive(GodotClass)]
#[class(no_init, base = RefCounted)]
pub struct GSSimListRules;

#[godot_api]
impl GSSimListRules {
    /// The defs of `teams` that play, in declared order.
    #[func]
    fn playing(teams: AnyArray) -> VarArray {
        crate::calls::hit("GSSimListRules.playing");
        teams
            .iter_shared()
            .filter(|team| {
                team.try_to::<Gd<Object>>()
                    .is_ok_and(|team| team.get("playing").booleanize())
            })
            .collect()
    }

    /// The `id` of every object in `defs`.
    #[func]
    fn ids(defs: AnyArray) -> Array<StringName> {
        crate::calls::hit("GSSimListRules.ids");
        defs.iter_shared()
            .filter_map(|def| def.try_to::<Gd<Object>>().ok())
            .map(|def| def.get("id").to::<StringName>())
            .collect()
    }

    /// The first 2D or 3D collision object directly under `node`, or null.
    #[func]
    fn collision_child(node: Gd<godot::classes::Node>) -> Option<Gd<godot::classes::Node>> {
        crate::calls::hit("GSSimListRules.collision_child");
        node.get_children().iter_shared().find(|child| {
            child.is_class("CollisionObject2D") || child.is_class("CollisionObject3D")
        })
    }

    /// `node` or its nearest parent whose script is or extends `script`, or null.
    #[func]
    fn nearest_running(
        node: Option<Gd<godot::classes::Node>>,
        script: Gd<godot::classes::Script>,
    ) -> Option<Gd<godot::classes::Node>> {
        crate::calls::hit("GSSimListRules.nearest_running");
        let mut at = node;
        while let Some(found) = at {
            let mut of = found.get_script();
            while let Some(running) = of {
                if running == script {
                    return Some(found);
                }
                of = running.get_base_script();
            }
            at = found.get_parent();
        }
        None
    }

    /// `GSLog.format_fields`: `key=value` pairs by key, quoted only where needed.
    #[func]
    fn log_fields(fields: AnyDictionary) -> GString {
        crate::calls::hit("GSSimListRules.log_fields");
        let fields = crate::any_dict::read(fields);
        let mut keys = fields.keys_array();
        keys.sort_unstable();
        let mut out = String::new();
        for key in keys.iter_shared() {
            let value = fields.get(&key).unwrap_or_default().stringify().to_string();
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(&key.stringify().to_string());
            out.push('=');
            if value.is_empty() || value.contains([' ', '=']) {
                out.push('"');
                out.push_str(&value.replace('"', "\\\""));
                out.push('"');
            } else {
                out.push_str(&value);
            }
        }
        GString::from(out.as_str())
    }
}
