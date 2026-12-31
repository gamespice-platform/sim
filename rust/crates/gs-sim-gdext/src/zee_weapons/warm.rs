//! `GSSimZeeWarm`: the start of `ZeeWeaponViewWarm`, the warm-up of first-person weapon views under the loading cover.

mod prepare;
mod tick;
use godot::builtin::AnyArray;
use godot::classes::{Camera3D, Node, Node3D, Script, Time};
use godot::prelude::*;

const VIEW_MODEL: &str = "res://addons/zee_weapons/view/zee_view_model.gd";
/// What the spare copies from the live view model.
const LOOK: [&str; 14] = [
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
];

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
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
    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)]
    fn begin(
        this: Gd<Self>,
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
        warm.set("_gate", &gate.to_variant());
        warm.set("_gate_warms", &gate.has_method("warm_up").to_variant());
        let progress =
            godot::tools::try_load::<Script>("res://addons/gs_core/loading/gs_load_progress.gd")
                .ok();
        warm.set("_progress", &progress.to_variant());
        warm.set("_slice_msec", &slice_msec.max(1).to_variant());
        let mut script: Gd<Script> = load(VIEW_MODEL);
        let Ok(mut spare) = script.call("new", &[]).try_to::<Gd<Node3D>>() else {
            return false;
        };
        for field in &LOOK {
            let value = live.get(*field);
            spare.set(*field, &value);
        }
        spare.set_name("WeaponViewWarm");
        spare.set_visible(false);
        warm.set("_spare", &spare.to_variant());
        camera.add_child(&spare);
        warm.set("_threaded", &threaded.to_variant());
        if threaded {
            prepare::request(&warm, &arts);
        }
        warm.set(
            "_began_msec",
            &(Time::singleton().get_ticks_msec() as i64).to_variant(),
        );
        if arts.is_empty() {
            tick::to_play(&mut warm);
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
            tick::report(&warm);
        }
        if !later.is_empty() {
            let mut live = live;
            warm.set("_live", &live.to_variant());
            let equipped = this.callable("equipped").bindv(&varray![&warm]);
            live.connect("model_ready", &equipped);
        }
        let tick = this.callable("frame").bindv(&varray![&warm]);
        if let Some(mut tree) = warm.get_tree_or_null() {
            tree.connect("process_frame", &tick);
        }
        true
    }

    #[func]
    fn equipped(&self, id: StringName, _weapon: Option<Gd<Node3D>>, warm: Gd<Node>) {
        let Some(art) = crate::gs_weapon::zee::table()
            .and_then(|rows| rows.get(&id))
            .and_then(|v| v.try_to::<Gd<Object>>().ok())
        else {
            return;
        };
        let path = art.get("model_path").to::<GString>();
        if !path.is_empty() {
            warm.get("_equipped").to::<VarDictionary>().set(&path, true);
        }
    }

    #[func(gd_self)]
    fn frame(this: Gd<Self>, mut warm: Gd<Node>) {
        tick::frame(&this, &mut warm);
    }

    /// The steps of [method frame] one at a time.
    #[func]
    fn build_view(mut warm: Gd<Node>, art: Gd<Object>) {
        prepare::build(&mut warm, art);
    }

    #[func]
    fn report(warm: Gd<Node>) {
        tick::report(&warm);
    }

    #[func]
    fn to_play(mut warm: Gd<Node>) {
        tick::to_play(&mut warm);
    }

    #[func(gd_self)]
    fn play(this: Gd<Self>, mut warm: Gd<Node>) {
        if let Ok(mut gate) = warm.get("_gate").try_to::<Gd<Object>>() {
            tick::play(&this, &mut warm, &mut gate);
        }
    }
}
