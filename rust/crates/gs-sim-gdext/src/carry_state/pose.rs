//! Carry controls and property setters, shared by the model and the figure's native pose step.
// scripts read these properties by their underscore names
#![allow(non_snake_case)]
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]
use super::{GSSimCarryState, GSSimCarryWords};
use crate::finger_ease::GSSimFingerEase;
use godot::builtin::EulerOrder;
use godot::classes::{Object, Script};
use godot::prelude::*;
type Obj = Gd<Object>;

#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimCarryPose {
    base: Base<RefCounted>,
    #[var]
    #[init(val=Some(GSSimCarryState::new_gd()))]
    _state: Option<Gd<GSSimCarryState>>,
    #[var(set = change_explicit)]
    explicit: bool,
    #[var(set = change_raised)]
    raised: bool,
    #[var(set = change_reloading)]
    reloading: bool,
    #[var(set = change_switching)]
    switching: bool,
    #[var(set = change_weight)]
    weight: f64,
    #[var(set = change_aim)]
    aim: f64,
    #[var(set = change_reload)]
    reload: f64,
    #[var(set = change_swap)]
    swap: f64,
    #[var(set = change_wall_pull)]
    wall_pull: f64,
    #[var(set = change_support_grip)]
    #[init(val=Vector3::INF)]
    support_grip: Vector3,

    #[var]
    #[init(val=Vector3::INF)]
    _last_grip: Vector3,
    #[var]
    #[init(val = 0.5)]
    bash_seconds: f64,
    #[var]
    _turns: Array<Quaternion>,
    #[var]
    #[init(val = true)]
    _native_stale: bool,
}

impl GSSimCarryPose {
    fn tell_flags(&mut self) {
        let bits = i64::from(self.raised)
            | i64::from(self.reloading) << 1
            | i64::from(self.switching) << 2
            | i64::from(!self.to_gd().get("style").is_nil()) << 3
            | i64::from(self.explicit) << 4;
        if let Some(state) = self._state.as_mut() {
            state.bind_mut().flags(bits);
        }
    }

    fn tell_eases(&mut self) {
        if let Some(state) = self._state.as_mut() {
            state
                .bind_mut()
                .put(self.weight, self.aim, self.reload, self.swap);
        }
    }

    pub(super) fn style(&mut self, style: Option<Obj>) {
        let id = |style: &Option<Obj>| style.as_ref().map(|s| s.get("id"));
        let mut pose = self.to_gd();
        if id(&style) != id(&pose.get("style").try_to().ok())
            && let Ok(mut ease) = pose.get("_ease").try_to::<Gd<GSSimFingerEase>>()
        {
            ease.bind_mut().restyled();
        }
        pose.set("style", &style.to_variant());
        self.tell_flags();
        self._turns.clear();
        self._native_stale = true;
        if let Some(style) = style {
            for field in [
                "ready_turn",
                "sprint_turn",
                "aim_turn",
                "reload_turn",
                "swap_turn",
            ] {
                let turn = style.get(field).to::<Vector3>() * (std::f32::consts::PI / 180.0);
                self._turns
                    .push(Basis::from_euler(EulerOrder::YXZ, turn).get_quaternion());
            }
        }
    }

    pub(crate) fn choose(&mut self, kind: Variant, styles: VarDictionary) {
        self.explicit = true;
        let style = if let Ok(kind) = kind
            .try_to::<StringName>()
            .or_else(|_| kind.try_to::<GString>().map(|s| StringName::from(&s)))
        {
            stock_style(&kind).and_then(|stock| {
                styles
                    .get(&stock.get("id"))
                    .map_or(Some(stock), |style| style.try_to().ok())
            })
        } else {
            kind.try_to::<Obj>().ok().filter(|s| {
                let mut script = s.get_script();
                while let Some(base) = script {
                    if base
                        .get_path()
                        .to_string()
                        .ends_with("/gs_humanoid_carry.gd")
                    {
                        return true;
                    }
                    script = base.get_base_script();
                }
                false
            })
        };
        self.style(style);
    }
}

#[godot_api]
impl GSSimCarryPose {
    #[func]
    fn change_explicit(&mut self, value: bool) {
        if self.explicit != value {
            self.explicit = value;
            self.tell_flags();
        }
    }
    #[func]
    fn change_raised(&mut self, value: bool) {
        if self.raised != value {
            self.raised = value;
            self.tell_flags();
        }
    }
    #[func]
    fn change_reloading(&mut self, value: bool) {
        if self.reloading != value {
            self.reloading = value;
            self.tell_flags();
        }
    }
    #[func]
    fn change_switching(&mut self, value: bool) {
        if self.switching != value {
            self.switching = value;
            self.tell_flags();
        }
    }
    #[func]
    fn change_weight(&mut self, value: f64) {
        if self.weight != value {
            self.weight = value;
            self.tell_eases();
        }
    }
    #[func]
    fn change_aim(&mut self, value: f64) {
        if self.aim != value {
            self.aim = value;
            self.tell_eases();
        }
    }
    #[func]
    fn change_reload(&mut self, value: f64) {
        if self.reload != value {
            self.reload = value;
            self.tell_eases();
        }
    }
    #[func]
    fn change_swap(&mut self, value: f64) {
        if self.swap != value {
            self.swap = value;
            self.tell_eases();
        }
    }
    #[func]
    fn change_wall_pull(&mut self, value: f64) {
        if self.wall_pull != value {
            self.wall_pull = value;
            if let Some(state) = self._state.as_mut() {
                state.bind_mut().wall(value);
            }
        }
    }
    #[func]
    fn change_support_grip(&mut self, value: Vector3) {
        self.support_grip = value;
        if value.is_finite() {
            self._last_grip = value;
        }
    }

    #[func]
    pub(crate) fn set_class(&mut self, kind: Variant) {
        let styles = self.to_gd().get("class_styles").to();
        self.choose(kind, styles);
    }
    #[func]
    fn _set_style(&mut self, style: Option<Obj>) {
        self.style(style);
    }
    #[func]
    pub(crate) fn fired(&mut self) {
        let bolt = self
            .to_gd()
            .get("style")
            .try_to::<Obj>()
            .ok()
            .map_or(0.0, |style| style.get("bolt").to());
        if let Some(state) = self._state.as_mut() {
            state.bind_mut().fired(bolt);
        }
    }
    #[func]
    pub(crate) fn bashed(&mut self) {
        if let Some(state) = self._state.as_mut() {
            state.bind_mut().bashed(self.bash_seconds);
        }
    }
    #[func]
    pub(crate) fn set_kick(&mut self, strength: f64, roll: f64, seconds: f64) {
        if let Some(state) = self._state.as_mut() {
            state.bind_mut().set_kick(strength, roll, seconds);
        }
    }
}

#[godot_api(secondary)]
impl GSSimCarryWords {
    #[func]
    fn for_class(&self, kind: StringName) -> Option<Obj> {
        stock_style(&kind)
    }
}

pub(crate) fn stock_style(kind: &StringName) -> Option<Obj> {
    let mut script =
        godot::tools::try_load::<Script>("res://addons/gs_player_char/nodes/gs_humanoid_carry.gd")
            .ok()?;
    let mut style = script.call("new", &[]).try_to::<Obj>().ok()?;
    let class = kind.to_string().to_lowercase();
    let id = match class.as_str() {
        "rifle" | "assault" | "carbine" | "ar" | "lmg" => "rifle",
        "smg" => "smg",
        "shotgun" => "shotgun",
        "sniper" | "marksman" | "dmr" => "sniper",
        "heavy" | "minigun" => "heavy",
        "launcher" => "launcher",
        "pistol" | "handgun" | "revolver" => "pistol",
        _ => return None,
    };
    let name = StringName::from(id);
    style.set("id", &name.to_variant());
    let kicks = script
        .get_script_constant_map()
        .get("KICKS")?
        .to::<VarDictionary>();
    if let Some(kick) = kicks.get(&name) {
        let kick = kick.to::<Vector3>();
        style.set("kick", &kick.x.to_variant());
        style.set("kick_climb", &kick.y.to_variant());
        style.set("body_kick", &kick.z.to_variant());
    }
    let mut vector =
        |field: &str, x: f32, y: f32, z: f32| style.set(field, &Vector3::new(x, y, z).to_variant());
    match id {
        "smg" => {
            vector("ready_turn", -8., 16., 0.);
            vector("aim_grip", 0.08, 0.91, -0.12);
            vector("support", 0., -0.03, -0.22);
            style.set("crouch_lift", &20.0f64.to_variant());
        }
        "shotgun" => {
            vector("ready_grip", 0.12, 0.85, -0.06);
            vector("aim_grip", 0.08, 0.91, -0.02);
        }
        "sniper" => {
            vector("ready_grip", 0.11, 0.79, -0.10);
            vector("ready_turn", -2., 8., 0.);
            vector("sprint_grip", 0.13, 0.77, -0.28);
            vector("sprint_turn", 0., 14., -4.);
            vector("aim_grip", 0.11, 0.78, -0.04);
            vector("support", 0., -0.03, -0.34);
            style.set("bolt", &0.9f64.to_variant());
            style.set("crouch_lift", &30.0f64.to_variant());
        }
        "heavy" | "launcher" => {
            if id == "launcher" {
                vector("ready_grip", 0.20, 0.78, -0.12);
                vector("aim_grip", 0.19, 0.82, -0.12);
            } else {
                vector("ready_grip", 0.10, 1.06, -0.04);
                vector("aim_grip", 0.09, 1.10, -0.04);
            }
            vector("ready_turn", -4., 4., 0.);
            vector("aim_turn", 0., 2., 0.);
            vector("sprint_grip", 0.14, 0.66, -0.22);
            vector("sprint_turn", -30., 30., -15.);
            vector("support", 0., -0.05, -0.34);
            vector("reload_grip", 0.12, 0.76, -0.28);
            vector("reload_turn", -2., 15., 35.);
            style.set("follow", &0.6f64.to_variant());
        }
        "pistol" => {
            vector("ready_grip", 0.06, 0.76, -0.30);
            vector("ready_turn", -35., 5., 0.);
            vector("aim_grip", 0.07, 0.90, -0.46);
            vector("aim_turn", 0., 0., 0.);
            vector("sprint_grip", 0.25, 0.60, -0.14);
            vector("sprint_turn", -65., 0., 0.);
            vector("reload_grip", 0.08, 1.12, -0.30);
            vector("reload_turn", 5., 10., 20.);
            vector("swap_grip", 0.24, 0.58, -0.14);
            vector("swap_turn", -65., 0., 0.);
            vector("support", -0.04, -0.02, -0.01);
            vector("walk_sway", 0.008, 0.010, 2.);
            vector("run_sway", 0.020, 0.018, 4.);
            style.set("follow", &0.4f64.to_variant());
        }
        _ => style.set("crouch_lift", &25.0f64.to_variant()),
    }
    Some(style)
}
