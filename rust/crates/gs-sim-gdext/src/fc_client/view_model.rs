//! `GSSimFcHands`: the weapon in your own hands, per frame, for Fatal Contact (`game/fc_player_render_state.gd`): whether
//! it is drawn, the pose it is driven to, the aim and the zoom. Nothing is bound across a script call.

use crate::names::names;
use crate::roster_tick::{field, put};
use godot::prelude::*;
use std::cell::Cell;
use std::rc::Rc;

names!(Names {
    // The player.
    _aim_fov_scale, _view_fov_scale, _scope_breath, weapons, health, alive, camera, current, third_person, chase_view,
    hands_covered, aim_held, sway_moves_aim, script,
    scope_prefs = "FcScopePrefs", scope_body_class = "FcScopeBody",
    // Its rig and view model.
    view_model, visible, drive_view, aim, aim_fov_scale, view_fov_scale, scope_breath_angles, scope_body, scope_mode,
    scope_body_active, is_scoped, scope_is_lens,
    // What the eye drew.
    yaw, pitch, horizontal_speed, is_grounded, is_crouched, is_wall_running,
    // The scope scripts.
    apply, body, tell_full_screen,
});

thread_local! {
    static NAMES: Rc<Names> = Rc::new(Names::default());
    /// The view model last told that its scope has no body of its own.
    static TOLD: Cell<i64> = const { Cell::new(0) };
}

/// The scope that fills the screen, `GSWeaponScopeView.FULL`.
const FULL_SCOPE: i64 = 2;

type Script = Gd<Object>;

fn ask<T: FromGodot>(of: &Script, name: &StringName) -> Option<T> {
    of.clone().call(name, &[]).try_to().ok()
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
    let bare = on
        && hands.has_method(&k.scope_body_active)
        && ask(hands, &k.is_scoped).unwrap_or(false)
        && ask(hands, &k.scope_is_lens).unwrap_or(false)
        && !ask(hands, &k.scope_body_active).unwrap_or(false);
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

/// `FcPlayer._present_view_model`: `drawn` is the state the eye was drawn at.
pub(crate) fn present(player: &Script, drawn: &Script) {
    let k = NAMES.with(Rc::clone);
    let mut player = player.clone();
    put(&mut player, &k._aim_fov_scale, 1.0);
    put(&mut player, &k._view_fov_scale, 1.0);
    put(&mut player, &k._scope_breath, Vector2::ZERO);
    let Some(mut weapons) = field::<Script>(&player, &k.weapons) else {
        return;
    };
    let Some(mut hands) = ask::<Script>(&weapons, &k.view_model) else {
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
    let lean = if ask(drawn, &k.is_wall_running).unwrap_or(false) {
        0.0
    } else {
        f64::NAN
    };
    weapons.call(
        &k.drive_view,
        &[
            turned.to_variant(),
            ask::<f64>(drawn, &k.horizontal_speed)
                .unwrap_or(0.0)
                .to_variant(),
            ask(drawn, &k.is_grounded).unwrap_or(false).to_variant(),
            ask(drawn, &k.is_crouched).unwrap_or(false).to_variant(),
            lean.to_variant(),
        ],
    );
    // Dead or watching somebody else, nobody is aiming. The lens zooms from the player's own field of view, so a zoom
    // never compounds.
    let aiming = yes(&player, &k.aim_held) && alive && looking;
    hands.call(&k.aim, &[aiming.to_variant()]);
    if let Some(script) = field::<Script>(&player, &k.script) {
        if let Some(mut prefs) = field::<Script>(&script, &k.scope_prefs) {
            prefs.call(&k.apply, &[hands.to_variant()]);
        }
        if let Some(mut prefs) = field::<Script>(&script, &k.scope_body_class) {
            scope_body(&mut hands, &mut prefs, &k);
        }
    }
    let zoom: f64 = ask(&hands, &k.aim_fov_scale).unwrap_or(1.0);
    let view_zoom: f64 = ask(&hands, &k.view_fov_scale).unwrap_or(1.0);
    put(&mut player, &k._aim_fov_scale, zoom);
    put(&mut player, &k._view_fov_scale, view_zoom);
    if !yes(&player, &k.sway_moves_aim) {
        let breath: Vector2 = ask(&hands, &k.scope_breath_angles).unwrap_or_default();
        put(&mut player, &k._scope_breath, breath);
    }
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
