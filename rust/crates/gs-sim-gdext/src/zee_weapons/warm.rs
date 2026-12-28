//! `GSSimZeeWarm`: the start of `ZeeWeaponViewWarm`, the warm-up of first-person weapon views under the loading cover.

use godot::builtin::AnyArray;
use godot::classes::{Camera3D, Node, Node3D, Script, Time};
use godot::prelude::*;

const VIEW_MODEL: &str = "res://addons/zee_weapons/view/zee_view_model.gd";
/// What the spare copies from the live view model.
const LOOK: [&str; 16] = [
    "feel_rules",
    "ads_rules",
    "feel",
    "view_layer",
    "finish_materials",
    "finish_metal",
    "finish_metal_roughness",
    "finish_polymer_roughness",
    "finish_wood_roughness",
    "finish_lift",
    "finish_grain",
    "finish_grain_scale",
    "finish_detail",
    "finish_detail_scale",
    "name",
    "visible",
];

#[derive(GodotClass)]
#[class(base = RefCounted, no_init)]
pub struct GSSimZeeWarm {}

#[godot_api]
impl GSSimZeeWarm {
    /// Whether a warm is worth the frames: it draws nothing headless, and an open gate has no cover.
    #[func]
    fn wanted(gate: Option<Gd<Object>>, headless: bool) -> bool {
        crate::calls::hit("GSSimZeeWarm.wanted");
        let Some(mut gate) = gate else {
            return false;
        };
        !headless && !gate.call("is_open", &[]).booleanize()
    }

    /// `ZeeWeaponViewWarm.begin` once it is wanted: puts `warm` under `camera` with a spare like `live` and starts it on
    /// `arts`, then `later`. False when there is nothing to build.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn begin(
        mut warm: Gd<Node>,
        gate: Gd<Object>,
        mut camera: Gd<Camera3D>,
        live: Gd<Node3D>,
        arts: AnyArray,
        threaded: bool,
        slice_msec: i64,
        later: AnyArray,
    ) -> bool {
        crate::calls::hit("GSSimZeeWarm.begin");
        if arts.is_empty() && later.is_empty() {
            return false;
        }
        if !warm.is_inside_tree() {
            camera.add_child(&warm);
        }
        warm.set("_camera", &camera.to_variant());
        warm.set("_arts", &arts.to_variant());
        warm.set("_later", &later.to_variant());
        warm.call("_attach", &[gate.to_variant()]);
        warm.set("_slice_msec", &slice_msec.max(1).to_variant());
        let mut script: Gd<Script> = load(VIEW_MODEL);
        let Ok(mut spare) = script.call("new", &[]).try_to::<Gd<Node3D>>() else {
            return false;
        };
        // The last two rows of LOOK are the spare's own, not copied.
        for field in &LOOK[..LOOK.len() - 2] {
            let value = live.get(*field);
            spare.set(*field, &value);
        }
        spare.set_name("WeaponViewWarm");
        spare.set_visible(false);
        warm.set("_spare", &spare.to_variant());
        camera.add_child(&spare);
        warm.set("_threaded", &threaded.to_variant());
        if threaded {
            let held = warm.get("_arts");
            warm.call("_request_models", &[held]);
        }
        warm.set(
            "_began_msec",
            &Time::singleton().get_ticks_msec().to_variant(),
        );
        if arts.is_empty() {
            warm.call("_to_play", &[]);
        } else {
            let mut gate = gate;
            warm.set("_holding", &true.to_variant());
            gate.call(
                "hold",
                &[
                    StringName::from("weapons").to_variant(),
                    "Preparing weapons".to_variant(),
                ],
            );
            warm.call("_report", &[]);
        }
        let tick = Callable::from_object_method(&warm, "_tick");
        if let Some(mut tree) = warm.get_tree_or_null() {
            tree.connect("process_frame", &tick);
        }
        true
    }
}
