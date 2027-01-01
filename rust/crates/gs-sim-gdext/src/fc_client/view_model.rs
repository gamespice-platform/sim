//! `GSSimFcHands`: the weapon in your own hands, per frame, for Fatal Contact (`game/fc_player_render_state.gd`): whether
//! it is drawn, the pose it is driven to, the aim and the zoom. Nothing is bound across a script call.

use crate::game_frame::float;
use crate::gs_weapon::view_hooks::GSSimWeaponViewHooks;
use crate::names::{alive, names};
use crate::roster_tick::{field, put};
use crate::view_frame;
use godot::prelude::*;
use std::cell::Cell;
use std::rc::Rc;

names!(Names {
    // The player.
    _aim_fov_scale, _view_fov_scale, _scope_breath, weapons, health, alive, camera, current, third_person, chase_view,
    hands_covered, aim_held, sway_moves_aim, script,
    scope_prefs = "FcScopePrefs", scope_body_class = "FcScopeBody",
    // Its rig and view model.
    _view, visible, _aim_held, scope_body, scope_mode,
    // Its pose.
    _pose, breathing, _breath_time, rules, scope_sway, feel,
    // What the eye drew.
    yaw, pitch, is_wall_running,
    // The scope scripts.
    body, tell_full_screen, mode, walk_clear, scope_walk_clear, ads_rules, _art, id,
});

thread_local! {
    static NAMES: Rc<Names> = Rc::new(Names::default());
    /// The view model last told that its scope has no body of its own.
    static TOLD: Cell<i64> = const { Cell::new(0) };
}

/// The scope that fills the screen, `GSWeaponScopeView.FULL`.
const FULL_SCOPE: i64 = 2;
/// The scope as a lens on a normal screen, `GSWeaponScopeView.LENS`.
const LENS_SCOPE: i64 = 1;

/// `aw_pose_breath.gd`'s `HZ` and `VIEW_DEGREES`.
const BREATH_HZ: f64 = 0.23;
const VIEW_DEGREES: f64 = 0.35;

type Script = Gd<Object>;

fn ask<T: FromGodot>(of: &Script, name: &StringName) -> Option<T> {
    of.clone().call(name, &[]).try_to_relaxed().ok()
}

fn yes(of: &Script, name: &StringName) -> bool {
    field(of, name).unwrap_or(false)
}

/// A scoped lens view that wants the gun's own scope but has none would hide the gun behind a bare lens: that view is the
/// full-screen scope instead. The script is told when it starts.
fn scope_body(hands: &mut Script, prefs: &mut Script, k: &Names) {
    if hands.get(&k.scope_body).is_nil() {
        return;
    }
    let on = yes(prefs, &k.body);
    put(hands, &k.scope_body, on);
    let bare = on && view_frame::bare_lens(hands);
    let id = hands.instance_id().to_i64();
    if bare {
        put(hands, &k.scope_mode, FULL_SCOPE);
        if TOLD.replace(id) != id {
            prefs.call(&k.tell_full_screen, &[hands.to_variant()]);
        }
    } else if TOLD.get() == id {
        TOLD.set(0);
    }
}

/// The player's scope settings onto the view model: `gs_weapon_scope_prefs.gd`'s `apply`, with the mode the server's ADS
/// rules pin for this weapon when they do (`AwAdsRules.resolve_scope_mode`).
fn scope_choice(hands: &mut Script, prefs: &Script, k: &Names) {
    if let Some(clear) = field::<f64>(prefs, &k.walk_clear) {
        put(hands, &k.scope_walk_clear, clear);
    }
    let Some(wanted) = field::<i64>(prefs, &k.mode) else {
        return;
    };
    let forced = alive::<Object>(hands, &k.ads_rules)
        .zip(alive::<Object>(hands, &k._art))
        .and_then(|(rules, art)| {
            let id = field::<StringName>(&art, &k.id)?;
            let rule = GSSimWeaponViewHooks::value_for(rules, id, "scope_mode".into());
            Some(float(&rule) as i64)
        })
        .unwrap_or(0);
    let mode = if forced > 0 {
        forced
    } else {
        wanted.clamp(LENS_SCOPE, FULL_SCOPE)
    };
    put(hands, &k.scope_mode, mode);
}

/// `FcPlayer._present_view_model`: `drawn` is the state the eye was drawn at.
pub(crate) fn present(player: &Script, drawn: &Script) {
    let k = NAMES.with(Rc::clone);
    let mut player = player.clone();
    put(&mut player, &k._aim_fov_scale, 1.0);
    put(&mut player, &k._view_fov_scale, 1.0);
    put(&mut player, &k._scope_breath, Vector2::ZERO);
    let Some(rig) = field::<Script>(&player, &k.weapons) else {
        return;
    };
    let Some(mut hands) = field::<Script>(&rig, &k._view) else {
        return;
    };
    let alive = field::<Script>(&player, &k.health).is_some_and(|h| yes(&h, &k.alive));
    let looking = field::<Script>(&player, &k.camera).is_some_and(|c| yes(&c, &k.current));
    // Nothing in the hands of somebody who is dead, watching someone else, or seen from behind.
    let shown = alive
        && looking
        && !yes(&player, &k.third_person)
        && !yes(&player, &k.chase_view)
        && !yes(&player, &k.hands_covered);
    if yes(&hands, &k.visible) != shown {
        put(&mut hands, &k.visible, shown);
    }
    let turned = Vector2::new(
        field::<f64>(drawn, &k.yaw).unwrap_or(0.0) as f32,
        field::<f64>(drawn, &k.pitch).unwrap_or(0.0) as f32,
    );
    // Not a number: the strafe speed is not told and the rig keeps its last.
    static WALL: crate::stock::Stock =
        crate::stock::Stock::new("gs_fps_state.gd", &["is_wall_running"]);
    let wall = if WALL.extends(drawn) && WALL.own(drawn) == 0 {
        drawn
            .get("_f")
            .try_to::<PackedFloat64Array>()
            .ok()
            .and_then(|row| row.get(22))
            .is_some_and(|time| time >= 0.0)
    } else {
        ask(drawn, &k.is_wall_running).unwrap_or(false)
    };
    let strafe = if wall { 0.0 } else { f64::NAN };
    let stance = crate::script_answers::stance(drawn);
    crate::gs_weapon::aw_view::drive_rig(
        rig,
        turned,
        stance.speed,
        stance.grounded,
        stance.crouched,
        strafe,
    );
    // Dead or watching somebody else, nobody is aiming. The lens zooms from the player's own field of view, so a zoom
    // never compounds.
    let aiming = yes(&player, &k.aim_held) && alive && looking;
    put(&mut hands, &k._aim_held, aiming);
    if let Some(script) = field::<Script>(&player, &k.script) {
        if let Some(prefs) = field::<Script>(&script, &k.scope_prefs) {
            scope_choice(&mut hands, &prefs, &k);
        }
        if let Some(mut prefs) = field::<Script>(&script, &k.scope_body_class) {
            scope_body(&mut hands, &mut prefs, &k);
        }
    }
    let Some(eye) = view_frame::eye(&hands) else {
        return;
    };
    put(&mut player, &k._aim_fov_scale, eye.aim_zoom);
    put(&mut player, &k._view_fov_scale, eye.view_zoom);
    if !yes(&player, &k.sway_moves_aim) {
        let pose = field::<Script>(&hands, &k._pose);
        let breath = pose.map_or(Vector2::ZERO, |pose| view_breath(&pose, eye.scoped, &k));
        put(&mut player, &k._scope_breath, breath);
    }
}

/// `AwWeaponPose.view_breath`: how far the breath turns a scoped view, in degrees.
fn view_breath(pose: &Script, scoped: f64, k: &Names) -> Vector2 {
    let strength = scoped.clamp(0.0, 1.0);
    if strength == 0.0 || !yes(pose, &k.breathing) {
        return Vector2::ZERO;
    }
    let sway: f64 = field::<Script>(pose, &k.rules)
        .and_then(|rules| field(&rules, &k.scope_sway))
        .unwrap_or(0.0);
    let feel: f64 = field(pose, &k.feel).unwrap_or(0.0);
    let by = VIEW_DEGREES * strength * sway.clamp(0.0, 2.0) * feel.max(0.0);
    let t = field::<f64>(pose, &k._breath_time).unwrap_or(0.0) * std::f64::consts::TAU * BREATH_HZ;
    let wave = Vector2::new(
        ((t * 0.83 + 1.3).sin() * 0.7 + (t * 1.9).sin() * 0.3) as f32,
        (t.sin() * 0.75 + (t * 2.3 + 0.6).sin() * 0.25) as f32,
    );
    let out = wave * by as f32;
    if out.is_finite() { out } else { Vector2::ZERO }
}

/// See the module text.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcHands {}

#[godot_api]
impl GSSimFcHands {
    /// Gives a view model this machine's scope-body choice; `prefs` is the script holding it (fc_scope_body.gd).
    #[func]
    fn scope_body(&self, mut hands: Gd<Object>, mut prefs: Gd<Object>) {
        crate::calls::hit("GSSimFcHands.scope_body");
        scope_body(&mut hands, &mut prefs, &NAMES.with(Rc::clone));
    }

    /// Presents `player`'s own weapon from `drawn`, for a body that presents itself.
    #[func]
    fn view_model(&self, player: Gd<Object>, drawn: Gd<Object>) {
        crate::calls::hit("GSSimFcHands.view_model");
        present(&player, &drawn);
    }
}
