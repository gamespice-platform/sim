//! Fatal Contact's live HUD. The followed body, view model and current weapon
//! are read once for the frame. A subclass can still replace a presentation hook.
use crate::hud_widgets::GSSimHudNode;
use crate::game_frame::{num, obj};
use crate::net_glue::{flag, whole};
use crate::stock::Stock;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::Control;
use godot::prelude::*;
type Obj = Gd<Object>;
mod feedback;
mod gear;
mod glance;
pub(crate) mod loadout;
mod objectives;
mod overlays;
#[cfg(feature = "radar")]
mod radar;
mod strip;
mod studio;
mod thermal;
pub(crate) static HUD: Stock = Stock::new(
    "fc_hud.gd",
    &[
        "_present",
        "match_view",
        "present_blind",
        "present_body",
        "present_gear",
        "present_abilities",
        "present_throw_meter",
        "_present_prompt",
        "_present_points",
        "_step_aside_for_swing",
    ],
);
static BASE: Stock = Stock::new(
    "fc_hud_base.gd",
    &[
        "make_room",
        "make_scope_room",
        "_advance_popups",
        "_build_feedback",
    ],
);
static LABELS: Stock = Stock::new("fc_hud_labels.gd", &["_live"]);
static BUILD: Stock = Stock::new("fc_hud_build.gd", &["arrange_around_radar", "_dim_radar"]);
static GAME: Stock = Stock::new("fc_game.gd", &["displayed_mode"]);
static FEED: Stock = Stock::new("fc_hud_glance.gd", &["advance"]);
static SCOPE: Stock = Stock::new("aw_scope_overlay.gd", &["follow", "bind_camera"]);
static CROSS: Stock = Stock::new("gs_crosshair.gd", &["set_aim"]);
static MODEL: Stock = Stock::new(
    "aw_view_model.gd",
    &["aim_fraction", "swing_playing", "scope_fraction"],
);
fn child(node: &Obj, key: &str) -> Option<Gd<Control>> {
    node.get(key)
        .try_to::<Gd<Control>>()
        .ok()
        .filter(Gd::is_instance_valid)
}
fn show(node: &Obj, key: &str, visible: bool) {
    if let Some(mut control) = child(node, key) {
        control.set_visible(visible);
    }
}
fn alpha(control: &mut Gd<Control>, value: f64) {
    let mut colour = control.get_modulate();
    if colour.a != value as f32 {
        colour.a = value as f32;
        control.set_modulate(colour);
    }
}
fn player(hud: &Obj) -> Option<Obj> {
    if LABELS.own(hud) != 0 && !hud.clone().call("_live", &[]).booleanize() {
        return None;
    }
    obj(hud, "player")
}
fn mode(game: &Obj) -> Option<Obj> {
    if GAME.own(game) != 0 {
        return game.clone().call("displayed_mode", &[]).try_to().ok();
    }
    obj(game, "shown_mode").or_else(|| obj(game, "mode"))
}
pub(crate) fn source(hud: &Obj, name: &StringName) -> Option<Variant> {
    if !HUD.extends(hud) {
        return None;
    }
    if *name == "_throw_value" {
        return Some(hud.get("_throw_fill"));
    }
    if *name == "_spread_value" {
        return Some(
            player(hud)
                .as_ref()
                .map_or(0., crate::script_answers::spread_degrees)
                .to_variant(),
        );
    }
    if *name == "_alive_value" {
        return Some(
            player(hud)
                .as_ref()
                .is_some_and(crate::fc_client::figure::stock::alive)
                .to_variant(),
        );
    }
    None
}
struct Frame {
    hud: Obj,
    game: Option<Obj>,
    player: Option<Obj>,
    alive: bool,
    hands: Option<Obj>,
    arsenal: Option<Obj>,
    keys: AnyDictionary,
    touch: bool,
    own: u32,
}
impl Frame {
    fn read(hud: &Obj) -> Self {
        let player = player(hud);
        let alive = player
            .as_ref()
            .is_some_and(crate::fc_client::figure::stock::alive);
        let hands = player
            .as_ref()
            .and_then(|body| obj(body, "weapons"))
            .and_then(|rig| crate::fc_client::figure::stock::view_model(&rig));
        let arsenal = player.as_ref().and_then(|body| obj(body, "arsenal"));
        Self {
            hud: hud.clone(),
            game: obj(hud, "game"),
            player,
            alive,
            hands,
            arsenal,
            keys: hud.get("keys").to(),
            touch: flag(hud, "_touch_hud"),
            own: HUD.own(hud),
        }
    }
    fn key(&self, key: &str) -> GString {
        self.keys
            .get(&StringName::from(key))
            .map_or_else(GString::new, |v| v.stringify())
    }
    fn live(&self) -> bool {
        self.player.is_some()
    }
    fn scoped(&self) -> f64 {
        let Some(view) = &self.hands else { return 0. };
        #[cfg(all(feature = "world_hold", feature = "net_history"))]
        if MODEL.own(view) & 4 == 0
            && let Some(scope) = crate::view_frame::scope(view, true)
        {
            return scope.shown;
        }
        view.clone().call("scope_fraction", &[]).to()
    }
    fn aim(&self) -> f64 {
        let Some(view) = &self.hands else { return 0. };
        if MODEL.own(view) & 1 != 0 {
            return view.clone().call("aim_fraction", &[]).to();
        }
        let a = num(view, "_aim_fraction").clamp(0., 1.);
        a * a * (3. - 2. * a)
    }
    fn swing(&self) -> bool {
        let Some(hands) = &self.hands else {
            return false;
        };
        if MODEL.own(hands) & 2 != 0 {
            return hands.clone().call("swing_playing", &[]).booleanize();
        }
        obj(hands, "_pose").is_some_and(|pose| {
            num(&pose, "_action") < 1.
                && obj(&pose, "tunables").is_some_and(|tuning| {
                    godot::global::is_same(&pose.get("_action_keys"), &tuning.get("swing_keys"))
                })
        })
    }
    fn sight(&mut self, control: &Gd<Control>) {
        let fraction = self.scoped();
        let up = fraction > 0.;
        let mut scope = child(&self.hud, "scope");
        let over = up
            && scope
                .as_ref()
                .is_some_and(|s| whole(&s.clone().upcast(), "mode") == 2);
        let fade = if over { 1. - fraction } else { 1. };
        let full = over && fade <= 0.01;
        self.hud.set("_scope_hud", &fade.to_variant());
        self.hud.set("_scope_full", &full.to_variant());
        for name in [
            "strip",
            "portraits",
            "feed",
            "slots",
            "abilities",
            "medal_row",
            "slide_label",
        ] {
            if let Some(mut piece) = child(&self.hud, name) {
                alpha(&mut piece, fade);
            }
        }
        show(&self.hud, "strip", !full && self.game.is_some());
        show(&self.hud, "portraits", false);
        show(&self.hud, "feed", !full);
        if BASE.own(&self.hud) & 2 != 0 {
            self.hud.call("make_scope_room", vslice![up]);
        } else {
            feedback::scope_room(control, &mut self.hud, up);
        }
        if let Some(scope) = scope.as_mut() {
            if let Some(hands) = &self.hands {
                if SCOPE.own(scope) & 1 != 0 {
                    scope.call("follow", vslice![*hands]);
                } else {
                    crate::gs_weapon::scope_lens::GSSimScopeLens::follow_arena(
                        scope.clone(),
                        hands.clone(),
                    );
                }
                if whole(&scope.clone().upcast(), "mode") == 1
                    && let Some(camera) = self.player.as_ref().and_then(|p| obj(p, "camera"))
                {
                    let layer = whole(hands, "view_layer");
                    let mask = if (1..=32).contains(&layer) {
                        1i64 << (layer - 1)
                    } else {
                        0
                    };
                    if SCOPE.own(scope) & 2 != 0 {
                        scope.call("bind_camera", vslice![camera, mask]);
                    } else {
                        scope.set("_source", &camera.to_variant());
                        scope.set("_hide_mask", &mask.to_variant());
                        scope.set("_down_view", &0i64.to_variant());
                    }
                }
            } else {
                scope.set("fraction", &0.0f64.to_variant());
            }
            if up {
                overlays::fill(control, scope);
            }
        }
        if let Some(mut cross) = child(&self.hud, "crosshair") {
            cross.set_visible(!up && (flag(&self.hud, "_crosshair_hides") || self.alive));
            if flag(&self.hud, "_crosshair_fades") {
                let aim = if up { 0. } else { self.aim() };
                if CROSS.own(&cross) != 0 {
                    cross.call("set_aim", vslice![aim]);
                } else {
                    cross.set("_aim", &aim.to_variant());
                }
            }
        }
    }
    fn body(&mut self, control: &Gd<Control>, delta: f64) {
        self.sight(control);
        overlays::hurt(self, control);
        gear::throw_meter(self, delta);
        gear::abilities(self);
        gear::prompt(self);
        if self.own & 512 != 0 {
            self.hud.call("_step_aside_for_swing", vslice![self.hands]);
        } else if self.swing() {
            show(&self.hud, "abilities", false);
            show(&self.hud, "slide_label", false);
        }
        feedback::present(self, delta);
    }
}
#[godot_api(secondary)]
impl GSSimHudNode {
    #[func(gd_self)]
    fn present_body(this: Gd<Self>) {
        let control = this.upcast::<Control>();
        let mut frame = Frame::read(&control.clone().upcast());
        frame.body(&control, control.get_process_delta_time());
    }
    /// The crosshair takes the player camera's field of view.
    #[func(gd_self)]
    fn match_camera(this: Gd<Self>) {
        let node = this.upcast::<Object>();
        match_camera(&node, player(&node).as_ref());
    }
    #[func(gd_self)]
    fn present_blind(this: Gd<Self>, delta: f64) {
        let control = this.upcast::<Control>();
        crate::game_hud::blind(&control, player(&control.clone().upcast()).as_ref(), delta);
    }
    #[func(gd_self)]
    fn present_gear(this: Gd<Self>) {
        gear::present(&mut Frame::read(&this.upcast()));
    }
    #[func(gd_self)]
    fn present_throw_meter(this: Gd<Self>, delta: f64, live: bool) -> f64 {
        let _entered = crate::stock::entered(&this, "present_throw_meter");
        let mut frame = Frame::read(&this.upcast());
        frame.alive &= live;
        gear::throw_meter(&mut frame, delta)
    }
    #[func(gd_self)]
    fn present_abilities(this: Gd<Self>, state: Option<Obj>, tunables: Option<Obj>) {
        let _entered = crate::stock::entered(&this, "present_abilities");
        let mut frame = Frame::read(&this.upcast());
        if let Some(mut bar) = child(&frame.hud, "abilities") {
            gear::buttons(&mut frame, &mut bar, state.zip(tunables));
        }
    }
    #[func(gd_self)]
    fn make_room(this: Gd<Self>) {
        let control = this.upcast::<Control>();
        feedback::room(&control, &mut control.clone().upcast());
    }
    #[func(gd_self)]
    fn make_scope_room(this: Gd<Self>, scoped: bool) {
        let control = this.upcast::<Control>();
        feedback::scope_room(&control, &mut control.clone().upcast(), scoped);
    }
}

fn match_camera(hud: &Obj, player: Option<&Obj>) {
    if let Some(mut cross) = child(hud, "crosshair")
        && let Some(camera) = player.and_then(|p| obj(p, "camera"))
    {
        cross.set("fov_degrees", &camera.get("fov"));
    }
}

pub(crate) fn frame(control: Gd<Control>, delta: f64) {
    let mut node = control.clone().upcast::<Object>();
    if HUD.own(&node) & 1 != 0 {
        node.call("_present", vslice![delta]);
        return;
    }
    let mut frame = Frame::read(&node);
    if frame.own & 2 != 0 {
        node.call("match_view", &[]);
    } else {
        match_camera(&node, frame.player.as_ref());
    }
    if frame.own & 4 != 0 {
        node.call("present_blind", vslice![delta]);
    } else {
        crate::game_hud::blind(&control, frame.player.as_ref(), delta);
    }
    if frame.own & 8 != 0 {
        node.call("present_body", &[]);
    } else {
        frame.body(&control, delta);
    }
    if let Some(mut feed) = child(&node, "feed") {
        if FEED.own(&feed) != 0 {
            feed.call("advance", vslice![delta]);
        } else {
            feedback::feed(&mut feed, delta);
        }
    }
    if frame.own & 16 != 0 {
        node.call("present_gear", &[]);
    } else {
        gear::present(&mut frame);
    }
    if let Some(mut radar) = child(&node, "radar") {
        #[cfg(feature = "radar")]
        radar::present(&mut radar, &frame);
        #[cfg(not(feature = "radar"))]
        radar.call("present", vslice![frame.game, frame.player]);
        if radar.is_visible() != flag(&node, "_around_radar") {
            #[cfg(feature = "radar")]
            radar::arrange(&mut node, &mut radar);
            #[cfg(not(feature = "radar"))]
            node.call("arrange_around_radar", &[]);
        }
    }
    if BASE.own(&node) & 1 != 0 {
        node.call("make_room", &[]);
    } else {
        feedback::room(&control, &mut node);
    }
    crate::calls::hit("GSSimFcHud.frame");
}
