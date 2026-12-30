//! Small per-frame work of Fatal Contact's client and side loops.

use godot::classes::Time;
use godot::prelude::*;

use super::{as_object, int, object};

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcClientBits {}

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
    fn gate_jump(&self, setup: Gd<Object>, movement: Variant) {
        crate::calls::hit("GSSimFcClientBits.gate_jump");
        let on = object(&setup, "presentation")
            .and_then(|p| object(&p, "settings"))
            .is_none_or(|mut s| {
                s.call(
                    "get_bool",
                    &[
                        StringName::from("respawn_jump_gate").to_variant(),
                        true.to_variant(),
                    ],
                )
                .booleanize()
            });
        let mut player = object(&setup, "player");
        let asks = |name: &str, method: &str| {
            object(&setup, name).is_some_and(|mut o| o.call(method, &[]).booleanize())
        };
        let away = player.as_mut().is_some_and(|p| {
            !p.call("is_alive", &[]).booleanize()
                || asks("killcam", "is_playing")
                || asks("killview", "is_active")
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

    /// fc_effects.gd: one tick of the effect clouds and what they do to movement speed.
    #[func]
    fn effects(&self, effects: Gd<Object>, probe: Option<Gd<Object>>, speed_writes: Variant) {
        crate::calls::hit("GSSimFcClientBits.effects");
        let (Some(mut manager), Some(mut game)) =
            (object(&effects, "manager"), object(&effects, "game"))
        else {
            return;
        };
        let mut probe = probe;
        let mut lap = match probe {
            Some(_) => Time::singleton().get_ticks_usec() as i64,
            None => 0,
        };
        let mut mark = |name: &str, since: &mut i64| {
            if let Some(p) = probe.as_mut() {
                *since = int(&p.call(
                    "lap",
                    &[StringName::from(name).to_variant(), since.to_variant()],
                ));
            }
        };
        let tick = game.call("current_tick", &[]);
        manager.call("advance", &[tick]);
        mark("ef_advance", &mut lap);
        if let Some(mut speeds) = object(&effects, "_speeds") {
            let ids = game.call("player_ids", &[]);
            speeds.call(
                "apply",
                &[game.to_variant(), manager.to_variant(), ids, speed_writes],
            );
        }
        mark("ef_move", &mut lap);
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
