//! Small per-frame work of Fatal Contact's client and side loops.

use godot::builtin::AnyDictionary;
use godot::prelude::*;

use super::{as_object, int, object};
use crate::stock::Stock;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcClientBits {}

static SETTINGS: Stock = Stock::new("gs_settings_manager.gd", &["get_bool", "get_value"]);

/// `GSSettingsManager.get_bool`: the chosen value; one that is clamped or that nobody chose is the script's to answer.
fn setting(settings: &mut Gd<Object>, name: &str, fallback: bool) -> bool {
    let key = StringName::from(name).to_variant();
    let has = |table: &str| {
        let table = settings.get(table).try_to::<AnyDictionary>().ok()?;
        table.get(&key)
    };
    if SETTINGS.own(settings) == 0
        && SETTINGS.extends(settings)
        && has("_clamps").is_none()
        && let Some(value) = has("_values")
        && !value.is_nil()
    {
        return value.booleanize();
    }
    let asked = settings.call("get_bool", &[key, fallback.to_variant()]);
    asked.booleanize()
}

fn call_if_parented(node: &mut Gd<Object>) {
    let parent = node.call("get_parent", &[]);
    if !parent.is_nil() {
        parent.call("remove_child", &[node.to_variant()]);
    }
}

#[godot_api]
impl GSSimFcClientBits {
    /// fc_client_setup.gd: the jump key held through a death does not jump at the respawn.
    #[func]
    pub(crate) fn gate_jump(&self, setup: Gd<Object>, movement: Variant) {
        crate::calls::hit("GSSimFcClientBits.gate_jump");
        let on = object(&setup, "presentation")
            .and_then(|p| object(&p, "settings"))
            .is_none_or(|mut s| setting(&mut s, "respawn_jump_gate", true));
        let mut player = object(&setup, "player");
        let asks = |name: &str, method: &str| {
            object(&setup, name).is_some_and(|mut o| o.call(method, &[]).booleanize())
        };
        let away = player.as_mut().is_some_and(|p| {
            !super::who::living(p) || asks("killcam", "is_playing") || asks("killview", "is_active")
        });
        if let Some(mut keys) = object(&setup, "_fire_keys") {
            keys.call(
                "gate",
                &[
                    movement,
                    away.to_variant(),
                    (on && player.is_some()).to_variant(),
                ],
            );
        }
    }

    /// fc_game_idle.gd: the post-outcome tallies of one native pass.
    #[func]
    pub(super) fn count_posts(&self, mut game: Gd<Object>, posted: PackedInt64Array) {
        crate::calls::hit("GSSimFcClientBits.count_posts");
        for (name, n) in [
            "post_outcome_fast_count",
            "post_outcome_full_count",
            "post_outcome_shots",
        ]
        .into_iter()
        .zip(posted.as_slice())
        {
            let total = int(&game.get(name)) + n;
            game.set(name, &total.to_variant());
        }
    }

    /// fc_kill_pov_view.gd: the recorded shots of this frame on the killer's own gun.
    #[func]
    fn fire(&self, mut view: Gd<Object>, aux: PackedFloat32Array, cam: Variant, delta: f64) {
        crate::calls::hit("GSSimFcClientBits.fire");
        let Some(mut recoil) = object(&view, "recoil") else {
            return;
        };
        let shots = recoil.call("shots", &[aux.to_variant(), delta.to_variant()]);
        for i in 0..int(&shots.call("size", &[])) {
            if !view.get("_gun_other").booleanize() {
                let outcome = shots.call("get", &[i.to_variant()]);
                let gun = view.get("_gun_id");
                view.call("_fired", &[gun, outcome, cam.clone()]);
            }
        }
    }

    /// fc_kill_pov_view.gd: the replayed screen torn down, its rig, arms and effects parked for the next kill.
    #[func]
    fn end_view(&self, mut view: Gd<Object>, kill_pov: Gd<Object>) {
        crate::calls::hit("GSSimFcClientBits.end_view");
        if let Some(mut hands) = object(&view, "hands") {
            let reached = Callable::from_object_method(&view, "_on_hands");
            if hands.has_signal("hands_reached") && hands.is_connected("hands_reached", &reached) {
                hands.disconnect("hands_reached", &reached);
            }
            view.call("_park_rig", &[hands.to_variant()]);
        }
        view.set("hands", &Variant::nil());
        if let Some(mut arms) = object(&view, "arms") {
            // Outside the tree, as a spare rig waits (the view's _exit_tree frees it).
            call_if_parented(&mut arms);
            arms.set("visible", &false.to_variant());
            // Drop the grip so the next kill refits (and stays hidden until fitted) instead of reusing a stale fit.
            arms.call("set_held", &[Variant::nil()]);
            let key = view.get("_arms_key");
            view.call("_park_arms", &[key, arms.to_variant()]);
        }
        view.set("arms", &Variant::nil());
        view.set("_arms_key", &GString::new().to_variant());
        view.set("_grip", &Variant::nil());
        if let Some(mut screen) = object(&view, "_screen") {
            screen.call("reset", &[]);
        }
        if let Some(mut flashes) = object(&view, "flashes") {
            flashes.call("stop_flashes", &[]);
            call_if_parented(&mut flashes);
            let spare = as_object(&view.get("_spare_fx")).is_some();
            if spare || !view.call("is_inside_tree", &[]).booleanize() {
                flashes.call("queue_free", &[]);
            } else {
                view.call("add_child", &[flashes.to_variant()]);
                view.set("_spare_fx", &flashes.to_variant());
            }
        }
        view.set("flashes", &Variant::nil());
        for (name, spare) in [("crosshair", "_spare_crosshair"), ("label", "_spare_label")] {
            if let Some(mut node) = object(&view, name) {
                node.set("visible", &false.to_variant());
                view.set(spare, &node.to_variant());
            }
            view.set(name, &Variant::nil());
        }
        let camera = view.get("_camera");
        kill_pov
            .clone()
            .call("mark_replay_camera", &[camera, false.to_variant()]);
        view.set("_camera", &Variant::nil());
    }
}
