//! The client's own per-frame checks: facing the spawn's way on a respawn, covering the shell's HUD in a replay.

use godot::classes::{CanvasItem, Node};
use godot::prelude::*;

use super::{as_object, object};
use crate::stock::Stock;

static PRESENTATION: Stock = Stock::new("fc_presentation.gd", &["_hear_local_gear"]);
const HEAR: u32 = 1;

/// Fatal Contact client frame work that reads only its own view.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcClientFrame {
    /// The shell's faded widgets, each with the alpha it had.
    faded: Vec<(InstanceId, f32)>,
}

#[godot_api]
impl GSSimFcClientFrame {
    /// Everybody on the map steps: a body not followed yet has its change signals connected to the presentation,
    /// once, and its gear class set now.
    #[func]
    pub(crate) fn keep_walkers(&self, mut presentation: Gd<Object>, bodies: AnyArray) {
        crate::calls::hit("GSSimFcClientFrame.keep_walkers");
        let Some(mut steps) = object(&presentation, "steps") else {
            return;
        };
        #[cfg(feature = "audio")]
        crate::audio_nodes::follow::walkers(&mut steps, &bodies);
        #[cfg(not(feature = "audio"))]
        steps.call("keep", &[bodies.to_variant()]);
        if PRESENTATION.own(&presentation) & HEAR == 0 {
            let body = object(&presentation, "_camera_player");
            let local = body.map_or_else(Variant::nil, |body| body.to_variant());
            steps.set("local_body", &local);
        } else {
            presentation.call("_hear_local_gear", &[]);
        }
        let wear = Callable::from_object_method(&presentation, "_wear");
        let armour = Callable::from_object_method(&presentation, "_wear_armour");
        for v in bodies.iter_shared() {
            let Some(mut player) = as_object(&v) else {
                continue;
            };
            if !player.has_signal("mirror_weapon_changed") {
                continue;
            }
            let bound = varray![&v].upcast_any_array();
            if !player.is_connected("mirror_weapon_changed", &wear) {
                player.connect("mirror_weapon_changed", &wear.bindv(&bound));
            }
            // By name: an older gs-weapon has no held_changed.
            if let Some(mut arsenal) = object(&player, "arsenal")
                && arsenal.has_signal("held_changed")
                && !arsenal.is_connected("held_changed", &wear)
            {
                arsenal.connect("held_changed", &wear.bindv(&bound));
            }
            if let Some(mut health) = object(&player, "health")
                && !health.is_connected("armour_changed", &armour)
            {
                health.connect("armour_changed", &armour.bindv(&bound));
            }
            presentation.call("_wear", &[v]);
        }
    }

    /// Back from the dead at a spawn: the sampler looks the way the spawn faces.
    #[func]
    pub(crate) fn face_a_respawn(&self, mut client: Gd<Object>, reach: f64) {
        crate::calls::hit("GSSimFcClientFrame.face_a_respawn");
        if client.get("_offline").booleanize() {
            return;
        }
        let (Some(mut player), Some(mut sampler), Some(game)) = (
            object(&client, "player"),
            object(&client, "_sampler"),
            object(&client, "game"),
        ) else {
            return;
        };
        let Some(controller) = object(&player, "controller") else {
            return;
        };
        let alive = super::who::living(&mut player);
        let came_back = alive && !client.get("_was_alive").booleanize();
        client.set("_was_alive", &alive.to_variant());
        if !came_back {
            return;
        }
        let (Some(map), Some(state)) = (object(&game, "map"), object(&controller, "state")) else {
            return;
        };
        let at = state
            .get("position")
            .try_to::<Vector3>()
            .unwrap_or(Vector3::ZERO);
        let Ok(spawns) = map.get("spawns").try_to::<AnyArray>() else {
            return;
        };
        let mut nearest = f64::INFINITY;
        let mut yaw = f64::NAN;
        for spawn in spawns.iter_shared() {
            let Ok(spawn) = spawn.try_to::<Transform3D>() else {
                continue;
            };
            let away = f64::from(spawn.origin.distance_to(at));
            if away < nearest {
                nearest = away;
                yaw = f64::from(spawn.basis.get_euler().y).to_degrees();
            }
        }
        if nearest < reach {
            crate::script_answers::look_at(&mut sampler, yaw, 0.0);
        }
    }

    /// While a replay is on screen the `gs_hud_cover` widgets are faded, and get the alpha each had back after it.
    #[func]
    pub(crate) fn cover_shell_hud(&mut self, client: Gd<Node>, replay: bool) {
        crate::calls::hit("GSSimFcClientFrame.cover_shell_hud");
        if !replay {
            for (id, alpha) in self.faded.drain(..) {
                // By id: a widget freed in the replay is gone.
                if let Ok(mut was) = Gd::<CanvasItem>::try_from_instance_id(id) {
                    let mut tint = was.get_modulate();
                    tint.a = alpha;
                    was.set_modulate(tint);
                }
            }
            return;
        }
        let tree = client.get_tree();
        // Asked every frame of a replay; with no shell widget in the tree no group array is built.
        if !tree.has_group("gs_hud_cover") {
            return;
        }
        for node in tree.get_nodes_in_group("gs_hud_cover").iter_shared() {
            let Ok(mut item) = node.try_cast::<CanvasItem>() else {
                continue;
            };
            let id = item.instance_id();
            if self.faded.iter().any(|(had, _)| *had == id) {
                continue;
            }
            let mut tint = item.get_modulate();
            self.faded.push((id, tint.a));
            tint.a = 0.0;
            item.set_modulate(tint);
        }
    }
}
