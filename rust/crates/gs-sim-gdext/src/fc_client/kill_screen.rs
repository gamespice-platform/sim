//! `GSSimFcKillScreen`: one frame of the killer's own screen over a replay camera (`game/fc_kill_pov_view.gd`): the
//! lens held out of walls and kicked with the killer's recoil, their gun driven from the recorded floats, the arms
//! fitted to it, crosshair and ammunition. The script keeps what makes or swaps things: `_hold_gun` (another gun),
//! `_fire` (the rounds fired since the last frame) and `_say_ammo` (the text). Nothing is bound across a script call.

use super::arms::Dress;
use crate::kill_lens::{GSSimKillLens, kick};
use crate::killview_roster::names;
use crate::roster_tick::{field, put};
use crate::view_follow::GSSimViewFollow;
use godot::classes::{Camera3D, CanvasItem, Node};
use godot::prelude::*;
use std::rc::Rc;

names! {
    // The screen and its hooks.
    world_mask, visible, hands, arms, recoil, crosshair, kill_weapon,
    _depth, _pose, _own_lean, _has_min_depth, _has_draw_depth, _gun_id, _gun_other,
    _hold_gun, _fire, _say_ammo, _camera, _start, _end, _weapon_in,
    // The view a replay hands over each frame, and its camera's mark (`FcKillPov.REPLAY_META`).
    camera, aux, behind, fc_replay_camera,
    // The view model.
    _id, aim, drive, _process, arms_hidden_by_scope, aim_fov_scale,
    // The arms.
    tick, shown, _arms,
    // The recoil.
    _seq, _clock, _recoil, _offset, _recovery, scale,
    // The crosshair.
    fov_degrees, set_aim, set_spread, flash_hit,
}

thread_local! {
    static NAMES: Rc<Names> = Rc::new(Names::new());
}

type Script = Gd<Object>;

// The recorded floats (GSKillViewRing).
const WEAPON: usize = 0;
const ADS: usize = 1;
const FIRE_SEQ: usize = 2;
const MAG: usize = 4;
const RESERVE: usize = 5;
const SPREAD: usize = 6;
const HITS: usize = 7;
const FLAGS: usize = 10;
const SPEED: usize = 11;
const AUX: usize = 12;
const GROUNDED: i64 = 1;
const CROUCHED: i64 = 2;
/// Seconds between looks at whether the shown gun is still the art table's: an addon group may mount mid-kill.
const HOLD_CHECK: f64 = 0.5;
/// Most ticks spent fitting one rig in a frame (GSPlayerViewArms shows one past its own FIT_TICKS).
const FIT_TICKS_MOST: usize = 8;

fn ask<T: FromGodot>(of: &Script, name: &StringName, args: &[Variant]) -> Option<T> {
    of.clone().call(name, args).try_to().ok()
}

fn tell(of: &Script, name: &StringName, args: &[Variant]) {
    of.clone().call(name, args);
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcKillScreen {
    dress: Dress,
    follow: Option<Gd<GSSimViewFollow>>,
    lens: Option<Gd<GSSimKillLens>>,
    /// The kill's named weapon and the recorded one the shown gun was chosen for.
    gun: Option<(StringName, f32)>,
    since_check: f64,
    hits: Option<f32>,
    said: Option<(i64, i64, bool)>,
}

#[godot_api]
impl GSSimFcKillScreen {
    /// Takes the glove cuff script and the fit the live view's arms share.
    #[func]
    fn setup(&mut self, cuff: Script, follow: Gd<GSSimViewFollow>) {
        crate::calls::hit("GSSimFcKillScreen.setup");
        self.dress.set_cuff(cuff);
        self.follow = Some(follow);
    }

    /// The next kill starts from its own eye, gun and counts.
    #[func]
    fn reset(&mut self) {
        crate::calls::hit("GSSimFcKillScreen.reset");
        if let Some(lens) = &mut self.lens {
            lens.bind_mut().rest();
        }
        self.gun = None;
        self.since_check = 0.0;
        self.hits = None;
        self.said = None;
    }

    /// A replay's `present_fn`, with the kill view bound behind it: one frame of the killer's screen, and an empty `view`
    /// ends it. The script starts a kill on a new camera and ends one; nothing else of it runs here.
    #[func(gd_self)]
    fn present(this: Gd<Self>, view: AnyDictionary, screen: Gd<Node>) {
        crate::calls::hit("GSSimFcKillScreen.present");
        let n = NAMES.with(Rc::clone);
        let script: Script = screen.clone().upcast();
        if view.is_empty() {
            tell(&script, &n._end, &[]);
            return;
        }
        let of = |key: &StringName| view.get(key).unwrap_or_default();
        let Ok(mut cam) = of(&n.camera).try_to::<Gd<Camera3D>>() else {
            return;
        };
        let mut aux = of(&n.aux)
            .try_to::<PackedFloat32Array>()
            .unwrap_or_default();
        if aux.len() < AUX {
            aux.resize(AUX);
        }
        let behind = of(&n.behind).try_to::<bool>().unwrap_or(false);
        // The replay's own crosshair gives way to the killer's.
        if let Ok(mut own) = of(&n.crosshair).try_to::<Gd<CanvasItem>>()
            && own.is_visible()
        {
            own.set_visible(false);
        }
        if field::<Gd<Camera3D>>(&script, &n._camera).as_ref() != Some(&cam) {
            let weapon = aux.as_slice()[WEAPON].to_variant();
            let weapon = script.clone().call(&n._weapon_in, &[weapon]);
            tell(&script, &n._start, &[cam.to_variant(), weapon]);
        }
        cam.set_meta(&n.fc_replay_camera, &true.to_variant());
        let delta = screen.get_process_delta_time();
        Self::frame(this, script, cam, aux, behind, delta);
    }

    /// Draws one frame of `screen` on `cam` from the recorded `aux`; `behind` hides the screen and keeps it stepped.
    #[func(gd_self)]
    fn frame(
        this: Gd<Self>,
        screen: Script,
        cam: Gd<Camera3D>,
        aux: PackedFloat32Array,
        behind: bool,
        delta: f64,
    ) {
        crate::calls::hit("GSSimFcKillScreen.frame");
        if aux.len() < AUX {
            return;
        }
        let n = NAMES.with(Rc::clone);
        let mask = field(&screen, &n.world_mask).unwrap_or(0);
        let mut lens = this
            .clone()
            .bind_mut()
            .lens
            .get_or_insert_with(GSSimKillLens::new_gd)
            .clone();
        lens.bind_mut().clear(cam.clone(), mask, delta);
        let shown = !behind;
        put(&mut screen.clone(), &n.visible, shown);
        for part in [&n.hands, &n.arms] {
            if let Some(mut part) = field::<Script>(&screen, part) {
                put(&mut part, &n.visible, shown);
            }
        }
        let a = aux.as_slice();
        hold_gun(&this, &n, &screen, a, delta);
        let other = field(&screen, &n._gun_other).unwrap_or(false);
        if let Some(hands) = field::<Script>(&screen, &n.hands) {
            move_hands(&n, &screen, &hands, &cam, &aux, delta);
            if let Some(arms) = field::<Script>(&screen, &n.arms) {
                move_arms(&this, &n, &screen, &hands, &arms, a[SPEED], delta);
            }
            if shown {
                let punch = settle(&n, &screen, delta);
                kick(
                    cam.clone(),
                    punch,
                    ask(&hands, &n.aim_fov_scale, &[]).unwrap_or(1.0),
                );
            }
        }
        hud(&this, &n, &screen, a, f64::from(cam.get_fov()), other);
    }
}

/// Has the script choose, swap or equip the gun when the kill's weapon changed, the view model holds another, or it is
/// time to look at the art table again.
fn hold_gun(this: &Gd<GSSimFcKillScreen>, n: &Names, screen: &Script, a: &[f32], delta: f64) {
    let key = (
        field::<StringName>(screen, &n.kill_weapon).unwrap_or_default(),
        a[WEAPON],
    );
    let mut this = this.clone();
    let due = {
        let mut me = this.bind_mut();
        me.since_check += delta;
        me.since_check >= HOLD_CHECK || me.gun.as_ref() != Some(&key)
    };
    let id = field::<StringName>(screen, &n._gun_id).unwrap_or_default();
    let strange = !id.is_empty()
        && field::<Script>(screen, &n.hands)
            .is_some_and(|hands| field::<StringName>(&hands, &n._id).as_ref() != Some(&id));
    if !due && !strange {
        return;
    }
    {
        let mut me = this.bind_mut();
        me.gun = Some(key);
        me.since_check = 0.0;
    }
    tell(screen, &n._hold_gun, &[a[WEAPON].to_variant()]);
}

fn move_hands(
    n: &Names,
    screen: &Script,
    hands: &Script,
    cam: &Gd<Camera3D>,
    aux: &PackedFloat32Array,
    delta: f64,
) {
    let a = aux.as_slice();
    tell(hands, &n.aim, &[(a[ADS] > 0.5).to_variant()]);
    let flags = a[FLAGS] as i64;
    let look = cam.get_global_rotation();
    let turned = Vector2::new(
        f64::from(look.y).to_degrees() as f32,
        f64::from(look.x).to_degrees() as f32,
    );
    let grounded = flags & GROUNDED != 0 || a[SPEED] == 0.0;
    let args = [
        turned.to_variant(),
        a[SPEED].to_variant(),
        grounded.to_variant(),
        (flags & CROUCHED != 0).to_variant(),
    ];
    tell(hands, &n.drive, &args);
    if let Some(mut recoil) = field::<Script>(screen, &n.recoil) {
        if field::<f64>(&recoil, &n._seq) == Some(f64::from(a[FIRE_SEQ])) {
            let clock = field::<f64>(&recoil, &n._clock).unwrap_or(0.0);
            put(&mut recoil, &n._clock, clock + delta.max(0.0));
        } else {
            tell(
                screen,
                &n._fire,
                &[aux.to_variant(), cam.to_variant(), delta.to_variant()],
            );
        }
    }
    // Its whole frame, late art and smoothing included: its own processing is off, or the pose would step twice.
    tell(hands, &n._process, &[delta.to_variant()]);
}

fn move_arms(
    this: &Gd<GSSimFcKillScreen>,
    n: &Names,
    screen: &Script,
    hands: &Script,
    arms: &Script,
    speed: f32,
    delta: f64,
) {
    let follow = this.bind().follow.clone();
    if let Some(follow) = follow {
        follow.bind().fit_rig(
            arms.clone(),
            Some(hands.clone()),
            field(screen, &n._depth).unwrap_or(1.0),
            &field::<StringName>(screen, &n._pose).unwrap_or_default(),
            field(screen, &n._own_lean).unwrap_or(0.0),
            field(screen, &n._has_min_depth).unwrap_or(false),
            field(screen, &n._has_draw_depth).unwrap_or(false),
        );
    }
    let drawn = field(hands, &n.visible).unwrap_or(false)
        && !ask(hands, &n.arms_hidden_by_scope, &[]).unwrap_or(false);
    put(&mut arms.clone(), &n.visible, drawn);
    let step = [speed.to_variant(), delta.to_variant()];
    tell(arms, &n.tick, &step);
    // The rig holds its sleeves back a few ticks from a new grip while the gun draws at once: those ticks are spent in
    // the frame the grip arrives.
    if let Some(figure) = field::<Script>(arms, &n._arms)
        && field(arms, &n.shown).unwrap_or(false)
    {
        for _ in 0..FIT_TICKS_MOST {
            if field(&figure, &n.visible).unwrap_or(true) {
                break;
            }
            tell(arms, &n.tick, &step);
        }
    }
    this.clone().bind_mut().dress.follow_layer(arms, hands);
    this.bind().dress.turn_cuffs(arms);
}

/// Settles the replay camera's recoil by `delta`; the offset to add to it, in degrees.
fn settle(n: &Names, screen: &Script, delta: f64) -> Vector2 {
    let Some(recoil) = field::<Script>(screen, &n.recoil) else {
        return Vector2::ZERO;
    };
    let Some(mut state) = field::<Script>(&recoil, &n._recoil) else {
        return Vector2::ZERO;
    };
    let mut offset = field::<Vector2>(&state, &n._offset).unwrap_or(Vector2::ZERO);
    if delta > 0.0 && offset != Vector2::ZERO {
        let recovery = field::<f64>(&state, &n._recovery).unwrap_or(0.0).max(0.0);
        offset *= (-recovery * delta).exp() as f32;
        if offset.length() < 0.001 {
            offset = Vector2::ZERO;
        }
        put(&mut state, &n._offset, offset);
    }
    let shown = offset
        * field::<f64>(&recoil, &n.scale)
            .unwrap_or(1.0)
            .clamp(0.0, 5.0) as f32;
    if shown.is_finite() {
        shown
    } else {
        Vector2::ZERO
    }
}

fn hud(this: &Gd<GSSimFcKillScreen>, n: &Names, screen: &Script, a: &[f32], fov: f64, other: bool) {
    let mut this = this.clone();
    if let Some(mut cross) = field::<Script>(screen, &n.crosshair) {
        put(&mut cross, &n.fov_degrees, fov);
        tell(&cross, &n.set_aim, &[a[ADS].to_variant()]);
        tell(&cross, &n.set_spread, &[a[SPREAD].to_variant()]);
        let was = this.bind_mut().hits.replace(a[HITS]);
        if was.is_some_and(|was| was >= 0.0 && was != a[HITS]) {
            tell(&cross, &n.flash_hit, &[]);
        }
    }
    let any = (a[MAG] > 0.0 || a[RESERVE] > 0.0) && !other;
    let now = (a[MAG] as i64, a[RESERVE] as i64, any);
    if this.bind().said == Some(now) {
        return;
    }
    this.bind_mut().said = Some(now);
    tell(
        screen,
        &n._say_ammo,
        &[now.0.to_variant(), now.1.to_variant(), any.to_variant()],
    );
}
