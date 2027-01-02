//! `GSSimViewModelFrame`: fc-weapons' `AwViewModel` for one render frame, whole in one call: the shot's cycle, the pose,
//! the aim, the walls, the hands' lens and what a scope hides. The state stays the view's fields; a script method runs
//! only when a class overrides it or something changed.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use std::cell::OnceCell;
use std::rc::Rc;

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{
    Camera3D, CollisionObject3D, Engine, MeshInstance3D, Node3D, ProjectSettings,
};
use godot::global::{is_same, smoothstep};
use godot::prelude::*;

use crate::game_frame::{float, num, obj};
use crate::gs_core::view_lens;
use crate::gs_weapon::ads;
use crate::names::{alive, names, read, read_array};
use crate::scope_glass::{self, Dials};
use crate::stock::Stock;
use crate::weapon_cycle::GSSimWeaponCycle;
use crate::weapon_fx::aim::GSSimViewAim;
use crate::weapon_fx::reload_step::GSSimViewReloadStep;
#[cfg(feature = "arms")]
use crate::weapon_fx::{pull::GSSimViewPull, push::GSSimViewPush};

type Obj = Gd<Object>;

static VIEW: Stock = Stock::new(
    "aw_view_model.gd",
    &[
        "_advance_wall",
        "_advance_cycle",
        "_set_bolt",
        "_apply_hands_lens",
        "_grip_works_bolt",
        "is_scoped",
        "has_scope",
        "scope_body_active",
        "scope_picture_up",
        "scope_fraction",
        "arms_hidden_by_scope",
        "scope_arms_hide_at",
        "scope_zoom_scale",
        "can_aim",
        "muzzle_transform",
        "scope_style",
        "is_canted",
        "scope_is_lens",
        "aim_fraction",
        "lens_move_share",
        "_wall_exclude",
        "_place_hands",
        "_scope_ocular",
        "scope_lens_scale",
        "scope_clear",
        "aim_fov_scale",
        "scope_offset",
        "scope_ocular_points",
        "_end_cycle",
    ],
);
const ADVANCE_WALL: u32 = 1;
const ADVANCE_CYCLE: u32 = 1 << 1;
const SET_BOLT: u32 = 1 << 2;
const HANDS_LENS: u32 = 1 << 3;
const GRIP_WORKS: u32 = 1 << 4;
const IS_SCOPED: u32 = 1 << 5;
const HAS_SCOPE: u32 = 1 << 6;
const BODY_ACTIVE: u32 = 1 << 7;
const PICTURE_UP: u32 = 1 << 8;
const FRACTION: u32 = 1 << 9;
const ARMS_HIDDEN: u32 = 1 << 10;
const HIDE_AT: u32 = 1 << 11;
const ZOOM_SCALE: u32 = 1 << 12;
const CAN_AIM: u32 = 1 << 13;
const MUZZLE: u32 = 1 << 14;
const STYLE: u32 = 1 << 15;
const IS_CANTED: u32 = 1 << 16;
const IS_LENS: u32 = 1 << 17;
const AIM_FRACTION: u32 = 1 << 18;
const LENS_SHARE: u32 = 1 << 19;
const EXCLUDE: u32 = 1 << 20;
const PLACE_HANDS: u32 = 1 << 21;
const OCULAR: u32 = 1 << 22;
const LENS_SCALE: u32 = 1 << 23;
const CLEAR: u32 = 1 << 24;
const AIM_ZOOM: u32 = 1 << 25;
const OFFSET: u32 = 1 << 26;
const POINTS: u32 = 1 << 27;
const END_CYCLE: u32 = 1 << 28;

/// `AwViewModel.ScopeMode.LENS`: the scope is a lens in its ocular, not a full-screen picture.
const LENS: f64 = 1.0;
/// How far up the aim is when the view is through the scope, and when a bare aim hides the arms.
const SCOPED_AT: f64 = 0.95;
const BARE_ARMS_AT: f64 = 0.7;
/// A cycle's sound, in dB.
const CUE_DB: f64 = -3.0;
/// `aw_view_arms.gd`: how far a hand reaches from its middle.
const HAND_RADIUS: f32 = 0.06;
/// `aw_belt_feed.gd`: rounds drawn, the most a second, and how long the belt stays once still.
const BELT_ROUNDS: f64 = 6.0;
const BELT_RATE: f64 = 14.0;
const BELT_LINGER: f64 = 0.25;
const BELT_WRAP: f64 = 64.0;

names!(Keys {
    ads_rules = "ads_rules",
    aim_fraction = "_aim_fraction",
    animated = "_animated",
    arms = "_arms",
    art = "_art",
    built = "_built",
    crouched = "_crouched",
    dressed = "_dressed",
    glass = "_scope_glass",
    holder = "_holder",
    ocular_memo = "_ocular_memo",
    ocular_row = "_ocular_row",
    ocular_style = "_ocular_style",
    on_floor = "_on_floor",
    speed = "_speed",
    strafe_now = "_strafe_now",
    weapon = "_weapon",
});

thread_local! {
    static KEYS: Rc<Keys> = Rc::new(Keys::default());
}

fn ease(x: f64) -> f64 {
    x * x * (3.0 - 2.0 * x)
}

fn lerp(from: f64, to: f64, by: f64) -> f64 {
    from + (to - from) * by
}

fn truth(v: &Variant) -> bool {
    v.booleanize()
}

/// What the numbers were asked for; they are asked again when it moves.
#[derive(Clone, Default)]
struct Asked {
    rules: i64,
    revision: f64,
    art: i64,
    base: f64,
    dressed: Variant,
}

impl Asked {
    fn same(&self, other: &Self) -> bool {
        self.rules == other.rules
            && self.revision == other.revision
            && self.art == other.art
            && self.base == other.base
            && is_same(&self.dressed, &other.dressed)
    }
}

/// The server's aim rules for the held weapon.
#[derive(Clone)]
struct Numbers {
    asked: Asked,
    enabled: bool,
    view_scale: f64,
    aim_zoom: f64,
    aim_arms: bool,
    fade_start: f64,
    lens_min: f64,
    zoom: f64,
    scales: PackedFloat32Array,
    wall: Variant,
    row: Variant,
}

/// One view for one call: its art, rules and fitted parts, and which getters its class overrides.
struct Look {
    k: Rc<Keys>,
    frame: Gd<GSSimViewModelFrame>,
    view: Gd<Node3D>,
    art: Option<Obj>,
    rules: Option<Obj>,
    dressed: Option<AnyDictionary>,
    own: u32,
    numbers: OnceCell<Numbers>,
    scope: OnceCell<bool>,
    body: OnceCell<bool>,
}

impl Look {
    fn new(frame: &Gd<GSSimViewModelFrame>, view: &Gd<Node3D>) -> Self {
        let k = KEYS.with(Rc::clone);
        Self {
            frame: frame.clone(),
            view: view.clone(),
            art: alive(view, &k.art),
            rules: alive(view, &k.ads_rules),
            dressed: view.get(&k.dressed).try_to().ok(),
            own: VIEW.own(view),
            numbers: OnceCell::new(),
            scope: OnceCell::new(),
            body: OnceCell::new(),
            k,
        }
    }

    fn ask(&self, name: &str) -> Variant {
        self.view.clone().call(name, &[])
    }

    fn fitted(&self, key: &str) -> Option<Variant> {
        self.dressed.as_ref().and_then(|d| d.get(&key.to_variant()))
    }

    fn fitted_num(&self, key: &str) -> f64 {
        self.fitted(key).map_or(0.0, |v| float(&v))
    }

    fn fitted_flag(&self, key: &str) -> bool {
        self.fitted(key).is_some_and(|v| truth(&v))
    }

    fn art_num(&self, name: &str) -> f64 {
        self.art.as_ref().map_or(0.0, |art| num(art, name))
    }

    fn aim(&self) -> f64 {
        float(&self.view.get(&self.k.aim_fraction))
    }

    // --- The rules ---

    fn numbers(&self) -> &Numbers {
        self.numbers.get_or_init(|| {
            let own = self.fitted_num("zoom");
            let asked = Asked {
                rules: self.rules.as_ref().map_or(0, |r| r.instance_id().to_i64()),
                revision: self.rules.as_ref().map_or(0.0, |r| num(r, "revision")),
                art: self.art.as_ref().map_or(0, |a| a.instance_id().to_i64()),
                base: if own > 0.0 {
                    own
                } else {
                    self.art_num("aim_zoom")
                },
                dressed: self.view.get(&self.k.dressed),
            };
            let kept = self.frame.bind().numbers.clone();
            let keeps = self
                .rules
                .as_ref()
                .is_none_or(|r| truth(&r.get("cache_values")));
            if let Some(kept) = kept
                && keeps
                && kept.asked.same(&asked)
            {
                return kept;
            }
            let made = self.ask_numbers(asked);
            self.frame.clone().bind_mut().numbers = Some(made.clone());
            made
        })
    }

    fn ask_numbers(&self, asked: Asked) -> Numbers {
        let base = asked.base;
        let mut made = Numbers {
            asked,
            enabled: true,
            view_scale: 2.0,
            aim_zoom: 1.0,
            aim_arms: true,
            fade_start: 0.6,
            lens_min: 0.3,
            zoom: base,
            scales: PackedFloat32Array::new(),
            wall: Variant::nil(),
            row: VarArray::new().to_variant(),
        };
        let Some(art) = &self.art else {
            made.wall = if ads::stock_view_wall(&self.view) {
                ads::default_wall(false).to_variant()
            } else {
                self.ask("_wall_numbers")
            };
            return made;
        };
        made.scales = ads::scales(&self.view, art, self.rules.as_ref());
        let Some(rules) = &self.rules else {
            made.wall = if ads::stock_view_wall(&self.view) {
                ads::default_wall(false).to_variant()
            } else {
                self.ask("_wall_numbers")
            };
            return made;
        };
        let id = art.get("id");
        let key = id.to::<StringName>();
        made.wall = if ads::stock_view_wall(&self.view) {
            ads::wall(rules, &key)
        } else {
            self.ask("_wall_numbers")
        };
        if ads::stock(rules) {
            let rule = |name: &str| ads::rule(rules, &key, name);
            made.enabled = truth(&rule("enabled"));
            made.view_scale = float(&rule("view_scale"));
            made.aim_zoom = float(&rule("aim_zoom"));
            made.aim_arms = truth(&rule("aim_arms"));
            made.fade_start = float(&rule("scope_fade_start"));
            made.lens_min = float(&rule("scope_lens_min"));
            made.row = ads::view_row(rules, &key);
            made.zoom = ads::zoom(rules, &key, base);
            return made;
        }
        let mut rules = rules.clone();
        let mut rule = |name: &str| rules.call(name, std::slice::from_ref(&id));
        made.enabled = truth(&rule("enabled_for"));
        made.view_scale = float(&rule("view_scale_for"));
        made.aim_zoom = float(&rule("aim_zoom_for"));
        made.aim_arms = truth(&rule("aim_arms_for"));
        made.fade_start = float(&rule("scope_fade_start_for"));
        made.lens_min = float(&rule("scope_lens_min_for"));
        made.row = rule("view_row_for");
        made.zoom = float(&rules.call("zoom_for", &[id.clone(), base.to_variant()]));
        made
    }

    // --- The scope: each getter as an override sees it, and the stock answer under it ---

    fn is_canted(&self) -> bool {
        if self.own & IS_CANTED != 0 {
            return truth(&self.ask("is_canted"));
        }
        self.stock_canted()
    }

    fn stock_canted(&self) -> bool {
        self.fitted("canted").is_some()
            && is_same(
                &self.view.get("_canted_in"),
                &self.view.get(&self.k.dressed),
            )
    }

    fn has_scope(&self) -> bool {
        if self.own & HAS_SCOPE != 0 {
            return truth(&self.ask("has_scope"));
        }
        self.stock_has_scope()
    }

    fn stock_has_scope(&self) -> bool {
        *self.scope.get_or_init(|| {
            let Some(art) = &self.art else {
                return false;
            };
            if self.is_canted() {
                return false;
            }
            self.fitted_flag("scoped")
                || (truth(&art.get("aim_scoped")) && !self.fitted_flag("replaced"))
        })
    }

    fn is_scoped(&self) -> bool {
        if self.own & IS_SCOPED != 0 {
            return truth(&self.ask("is_scoped"));
        }
        self.stock_scoped()
    }

    fn stock_scoped(&self) -> bool {
        self.has_scope() && self.aim() >= SCOPED_AT
    }

    fn is_lens(&self) -> bool {
        if self.own & IS_LENS != 0 {
            return truth(&self.ask("scope_is_lens"));
        }
        self.stock_lens()
    }

    fn stock_lens(&self) -> bool {
        float(&self.view.get("scope_mode")) == LENS && self.has_scope()
    }

    /// The optic's own ocular, empty without one.
    fn fitted_ocular(&self) -> Option<(Variant, bool)> {
        let own = self.fitted("ocular")?;
        let empty = own.try_to::<AnyArray>().map_or(true, |a| a.is_empty());
        Some((own, empty))
    }

    /// The view's ocular, described again by the script only when the style is another one.
    fn ocular(&self) -> AnyArray {
        if self.ocular_moved() {
            if self.own & OCULAR != 0 {
                self.ask("_scope_ocular");
            } else {
                crate::gs_weapon::view_hooks::ocular(&mut self.view.clone());
            }
        }
        read_array(&self.view, &self.k.ocular_memo)
    }

    fn ocular_moved(&self) -> bool {
        if self.own & STYLE != 0 {
            return true;
        }
        let Some(art) = &self.art else {
            return true;
        };
        let drawn = self.view.get(&self.k.ocular_style);
        match self.fitted_ocular() {
            Some((own, false)) => {
                obj(&self.view.clone().upcast(), "_style_art").as_ref() != Some(art)
                    || !is_same(&own, &self.view.get("_style_ocular"))
                    || !is_same(&self.view.get("_style"), &drawn)
            }
            _ => !is_same(&art.get("scope_style"), &drawn),
        }
    }

    fn body_active(&self) -> bool {
        if self.own & BODY_ACTIVE != 0 {
            return truth(&self.ask("scope_body_active"));
        }
        self.stock_body_active()
    }

    fn stock_body_active(&self) -> bool {
        *self.body.get_or_init(|| {
            if !truth(&self.view.get("scope_body")) || !self.is_lens() {
                return false;
            }
            let own = self.fitted_ocular().is_some_and(|(_, empty)| !empty);
            (own || !self.fitted_flag("replaced")) && !self.ocular().is_empty()
        })
    }

    fn fraction(&self) -> f64 {
        if self.own & FRACTION != 0 {
            return float(&self.ask("scope_fraction"));
        }
        self.stock_fraction()
    }

    fn stock_fraction(&self) -> f64 {
        if !self.has_scope() {
            return 0.0;
        }
        smoothstep(self.numbers().fade_start, 1.0, self.aim())
    }

    fn picture_up(&self) -> bool {
        if self.own & PICTURE_UP != 0 {
            return truth(&self.ask("scope_picture_up"));
        }
        self.stock_picture_up()
    }

    fn stock_picture_up(&self) -> bool {
        self.has_scope() && (truth(&self.view.get("_gun_covered")) || self.fraction() >= 0.5)
    }

    fn hide_at(&self) -> f64 {
        if self.own & HIDE_AT != 0 {
            return float(&self.ask("scope_arms_hide_at"));
        }
        self.stock_hide_at()
    }

    fn stock_hide_at(&self) -> f64 {
        let set = float(&self.view.get("scope_arms_hide_override"));
        if set >= 0.0 {
            return set;
        }
        let own = self
            .art
            .as_ref()
            .map_or(-1.0, |art| num(art, "scope_arms_hide"));
        if own >= 0.0 {
            return own;
        }
        float(&self.view.get("scope_arms_hide"))
    }

    fn arms_hidden(&self) -> bool {
        if self.own & ARMS_HIDDEN != 0 {
            return truth(&self.ask("arms_hidden_by_scope"));
        }
        self.stock_arms_hidden()
    }

    fn stock_arms_hidden(&self) -> bool {
        if self.art.is_none() || !self.has_scope() {
            return self.bare_aim() && self.aim() >= BARE_ARMS_AT && !self.numbers().aim_arms;
        }
        self.aim() >= self.hide_at() || (self.body_active() && self.fraction() > 0.0)
    }

    /// Aimed over open sights, with rules to say how that looks.
    fn bare_aim(&self) -> bool {
        self.aim() > 0.0 && self.rules.is_some() && self.art.is_some() && !self.has_scope()
    }

    fn zoom_scale(&self) -> f64 {
        if self.own & ZOOM_SCALE != 0 {
            return float(&self.ask("scope_zoom_scale"));
        }
        self.stock_zoom_scale()
    }

    fn stock_zoom_scale(&self) -> f64 {
        if self.art.is_none() {
            return 1.0;
        }
        if self.is_canted() {
            let sight = self
                .fitted("canted")
                .and_then(|v| v.try_to::<AnyDictionary>().ok());
            let zoom = sight.and_then(|d| d.get(&"zoom".to_variant()));
            let zoom = zoom.map_or(0.0, |v| float(&v));
            return if zoom > 0.0 { zoom } else { 1.0 };
        }
        let numbers = self.numbers();
        let steps = numbers.scales.as_slice();
        let Some(last) = steps.len().checked_sub(1) else {
            return numbers.zoom;
        };
        let level = float(&self.view.get("_zoom_level")).max(0.0) as usize;
        f64::from(steps[level.min(last)])
    }

    fn aim_zoom(&self) -> f64 {
        if self.art.is_none() {
            return 1.0;
        }
        lerp(1.0, self.zoom_scale(), ease(self.aim()))
    }

    fn can_aim(&self) -> bool {
        if self.own & CAN_AIM != 0 {
            return truth(&self.ask("can_aim"));
        }
        self.stock_can_aim()
    }

    fn stock_can_aim(&self) -> bool {
        self.art
            .as_ref()
            .is_some_and(|art| truth(&art.get("aim_enabled")))
            && self.numbers().enabled
    }

    fn camera(&self) -> Option<Gd<Camera3D>> {
        self.view.get_parent()?.try_cast::<Camera3D>().ok()
    }

    fn helper(&self, name: &str) -> Option<Obj> {
        obj(&self.view.clone().upcast(), name)
    }

    fn put(&self, name: &str, value: &Variant) {
        self.view.clone().set(name, value);
    }

    // --- The shot's cycle ---

    fn cycle(&self, delta: f64) {
        let at = float(&self.view.get("_cycle_t"));
        if at < 0.0 {
            return;
        }
        let Some(art) = self.art.as_ref().filter(|_| self.helper("_seq").is_none()) else {
            self.end_cycle();
            return;
        };
        let at = at + delta;
        self.put("_cycle_t", &at.to_variant());
        let wait = float(&self.view.get("_cycle_wait"));
        let f = (at - wait) / float(&self.view.get("_cycle_len"));
        let style: StringName = art.get("cycle_style").try_to_relaxed().unwrap_or_default();
        let works = if self.own & GRIP_WORKS != 0 {
            truth(&self.ask("_grip_works_bolt"))
        } else {
            self.grip_works(art, &style)
        };
        let heard = float(&self.view.get("_cycle_heard")) as i64;
        let s = GSSimWeaponCycle::work(style.clone(), num(art, "bolt_lift"), works, f, heard);
        let &[back, lift, cant, cue] = s.as_slice() else {
            return;
        };
        if self.own & SET_BOLT != 0 {
            let to = [back.to_variant(), lift.to_variant()];
            self.view.clone().call("_set_bolt", &to);
        } else {
            self.set_bolt(back, lift);
        }
        if cant >= 0.0 {
            self.put("_cycle_cant", &cant.to_variant());
        }
        if cue >= 0.0 {
            let cue = cue as i64;
            self.put("_cycle_heard", &(cue + 1).to_variant());
            let sound = match (style.to_string().as_str(), cue) {
                ("pump", 0) => "pump_back",
                ("pump", _) => "pump_fwd",
                (_, 0) => "bolt_back",
                _ => "bolt_fwd",
            };
            let named = StringName::from(sound).to_variant();
            let args = [named, CUE_DB.to_variant()];
            self.view.clone().emit_signal("cycle_cue", &args);
        }
        if f >= 1.0 {
            self.end_cycle();
        }
    }

    /// `AwViewModel._end_cycle`: the part home and the gun level again.
    fn end_cycle(&self) {
        if self.own & END_CYCLE != 0 {
            self.ask("_end_cycle");
            return;
        }
        self.put("_cycle_t", &(-1.0f64).to_variant());
        for name in ["_cycle_back", "_cycle_lift", "_cycle_cant", "_bolt_w"] {
            self.put(name, &0.0f64.to_variant());
        }
        self.put("_cycle_shift", &Vector3::ZERO.to_variant());
    }

    fn grip_works(&self, art: &Obj, style: &StringName) -> bool {
        let at = art.get("cycle_at").try_to::<Vector3>().unwrap_or_default();
        num(art, "bolt_lift") != 0.0
            && *style == "bolt"
            && f64::from(at.length_squared()) > 0.000_001
    }

    /// Draws the bolt, slide or pump [param back] (0..1) and turns its handle [param lift] (below 0: it follows the draw).
    fn set_bolt(&self, back: f64, lift: f64) {
        let back = back.max(float(&self.view.get("_bolt_hold")));
        let Some(art) = &self.art else {
            return;
        };
        let travel = num(art, "bolt_travel");
        let named = art.get("bolt_node").stringify().to_string();
        let weapon: Option<Gd<Node3D>> = alive(&self.view, &self.k.weapon);
        let (Some(weapon), true) = (weapon, travel > 0.0 && !named.is_empty()) else {
            return;
        };
        let kept = self
            .helper("_cycle_part")
            .and_then(|p| p.try_cast::<Node3D>().ok());
        let worked: StringName = read(&self.view, &StringName::from("_worked"));
        let part = GSSimWeaponCycle::worked_part(weapon, kept, worked);
        self.put("_cycle_part", &part.to_variant());
        let holder: Option<Gd<Node3D>> = alive(&self.view, &self.k.holder);
        let (Some(mut part), Some(holder)) = (part, holder) else {
            return;
        };
        if !part.has_meta("aw_bolt_rest") {
            let rest = part.get_transform().to_variant();
            part.set_meta("aw_bolt_rest", &rest);
        }
        let rest = part.get_meta("aw_bolt_rest").try_to().unwrap_or_default();
        let point = |name: &str| art.get(name).try_to::<Vector3>().unwrap_or_default();
        let points = [point("bolt_axis"), point("bolt_pivot"), point("cycle_at")];
        let turn = num(art, "bolt_lift");
        let points = PackedVector3Array::from(points);
        let shift =
            GSSimWeaponCycle::draw_part(part, holder, rest, points, travel, turn, back, lift);
        self.put("_cycle_shift", &shift.to_variant());
        let drawn = back.clamp(0.0, 1.0);
        self.put("_cycle_back", &drawn.to_variant());
        let lifted = if turn == 0.0 {
            0.0
        } else if lift < 0.0 {
            (drawn * 4.0).clamp(0.0, 1.0)
        } else {
            lift.clamp(0.0, 1.0)
        };
        self.put("_cycle_lift", &lifted.to_variant());
    }

    /// Cants the gun while its bolt or pump is worked at the hip.
    fn cant(&self) {
        let amount = float(&self.view.get("_cycle_cant"));
        let Some(art) = self.art.as_ref().filter(|_| amount > 0.001) else {
            return;
        };
        let pump = art.get("cycle_style").stringify() == "pump";
        if self.aim() > 0.0 || (num(art, "bolt_lift") == 0.0 && !pump) {
            return;
        }
        let node = self.helper("_aim_node");
        let Some(mut node) = node.and_then(|n| n.try_cast::<Node3D>().ok()) else {
            return;
        };
        static ART: Stock = Stock::new("aw_weapon_visual.gd", &["view_transform"]);
        let about = if ART.own(art) != 0 {
            art.clone()
                .call("view_transform", &[])
                .try_to::<Transform3D>()
                .unwrap_or_default()
                .origin
        } else {
            art.get("view_offset").try_to().unwrap_or_default()
        };
        let canted = GSSimWeaponCycle::cant(pump, amount, about, node.get_transform());
        node.set_transform(canted);
    }

    // --- The aim, the walls and the lens ---

    fn advance_aim(&self, delta: f64) {
        let Some(mut aimer) = self.aimer() else {
            return;
        };
        let ocular = if self.body_active() {
            self.view.get(&self.k.ocular_row)
        } else {
            VarArray::new().to_variant()
        };
        let ocular = ocular
            .try_to::<AnyArray>()
            .unwrap_or_else(|_| crate::any_dict::no_array());
        let rules = self
            .numbers()
            .row
            .try_to::<AnyArray>()
            .unwrap_or_else(|_| crate::any_dict::no_array());
        let can_aim = self.can_aim();
        let scoped = self.has_scope();
        aimer
            .bind_mut()
            .advance(self.view.clone(), delta, can_aim, scoped, ocular, rules);
        self.cant();
    }

    fn aimer(&self) -> Option<Gd<GSSimViewAim>> {
        self.view.get("_aimer").try_to().ok()
    }

    fn excluded(&self) -> Array<Rid> {
        if self.own & EXCLUDE != 0 {
            return self.ask("_wall_exclude").try_to().unwrap_or_default();
        }
        let mut excluded = self
            .view
            .get("_wall_excluded")
            .try_to::<Array<Rid>>()
            .unwrap_or_default();
        if excluded.is_empty() {
            let mut parent = self.view.get_parent();
            while let Some(node) = parent {
                parent = node.get_parent();
                if let Ok(body) = node.try_cast::<CollisionObject3D>() {
                    excluded.push(body.get_rid());
                    break;
                }
            }
        }
        excluded
    }

    fn muzzle(&self) -> Vector3 {
        if self.own & MUZZLE != 0 {
            let at = self.ask("muzzle_transform").try_to::<Transform3D>();
            return at.unwrap_or_default().origin;
        }
        let weapon: Option<Gd<Node3D>> = alive(&self.view, &self.k.weapon);
        match weapon {
            Some(weapon) => {
                let tip = self.view.get("_muzzle").try_to::<Vector3>();
                weapon.get_global_transform() * tip.unwrap_or_default()
            }
            None => self.view.get_global_position(),
        }
    }

    /// Pushes and tilts the gun off the wall ahead of it.
    fn wall(&self, delta: f64) {
        let animated: Option<Gd<Node3D>> = alive(&self.view, &self.k.animated);
        let (Some(pusher), Some(animated), Some(mut wall), Some(feel)) = (
            self.helper("_pusher"),
            animated,
            self.helper("_wall"),
            self.helper("feel_rules"),
        ) else {
            return;
        };
        let retract = num(&feel, "wall_retract");
        let armed = alive::<Node3D>(&self.view, &self.k.weapon).is_some();
        let looks = retract > 0.0
            && armed
            && self.view.is_inside_tree()
            && !(self.aim() > 0.0 && self.body_active());
        let shown = if self.own & AIM_FRACTION != 0 {
            float(&self.ask("aim_fraction"))
        } else {
            smoothstep(0.0, 1.0, self.aim())
        };
        let share = match self.aimer() {
            _ if self.own & LENS_SHARE != 0 => float(&self.ask("lens_move_share")),
            Some(aimer) => aimer.bind().lens_share(self.view.clone()),
            None => 1.0,
        };
        let numbers = self.numbers();
        let pose = PackedFloat64Array::from([
            f64::from(looks),
            numbers.view_scale,
            retract,
            num(&feel, "wall_tilt"),
            shown,
            share,
            float(&self.view.get(&self.k.speed)),
            float(&self.view.get(&self.k.strafe_now)),
            delta,
        ]);
        let rest = animated.get_global_position();
        let muzzle = if looks { self.muzzle() } else { Vector3::ZERO };
        #[cfg(feature = "arms")]
        if let Ok(mut pusher) = pusher.try_cast::<GSSimViewPush>() {
            let next = pusher.bind_mut().advance(
                self.view.clone(),
                wall_row(&wall),
                numbers.wall.try_to().unwrap_or_default(),
                pose,
                muzzle,
                self.excluded(),
                wall.get("bound_first").booleanize(),
            );
            put_wall_row(&mut wall, next.as_slice());
        }
        if num(&wall, "amount") > 0.0 {
            self.off_near_plane(rest);
        }
    }

    /// Keeps a pushed gun and the hands on it in front of the camera's near plane.
    fn off_near_plane(&self, rest: Vector3) {
        let (Some(camera), Some(puller)) = (self.camera(), self.helper("_puller")) else {
            return;
        };
        let arms: Option<Gd<Node3D>> = alive(&self.view, &self.k.arms);
        let hand = arms.map_or(f64::INFINITY, |arms| nearest_hand(&arms, &camera));
        #[cfg(feature = "arms")]
        if let Ok(mut puller) = puller.try_cast::<GSSimViewPull>() {
            puller
                .bind_mut()
                .keep_off_plane(self.view.clone(), rest, hand);
        }
    }

    /// The wall push, then the pull out of what the gun is still in; true while a part of it is in the world.
    fn wall_and_pull(&self, delta: f64) -> bool {
        let animated: Option<Gd<Node3D>> = alive(&self.view, &self.k.animated);
        let rest = animated.map_or(Vector3::ZERO, |a| a.get_global_position());
        if self.own & ADVANCE_WALL != 0 {
            let args = [delta.to_variant()];
            self.view.clone().call("_advance_wall", &args);
        } else {
            self.wall(delta);
        }
        let Some(puller) = self.helper("_puller") else {
            return false;
        };
        #[cfg(feature = "arms")]
        if let Ok(mut puller) = puller.try_cast::<GSSimViewPull>() {
            return puller.bind_mut().advance(
                self.view.clone(),
                delta,
                rest,
                self.aim() > 0.0 && self.body_active(),
                self.excluded(),
            );
        }
        false
    }

    /// The hands' lens. Aimed over open sights the gun loses the lens's push, which drew it thin, and is magnified about
    /// the view axis; a shoulder tube keeps the push, or its back end fills the sight picture.
    fn lens(&self) {
        let hands = float(&self.view.get("hands_fov"));
        let comp = float(&self.view.get("hands_depth_comp"));
        let mut view = self.view.clone();
        view_lens::place(&mut view, self.camera().as_ref(), hands, comp, 0.0);
        let Some(art) = self.art.as_ref().filter(|_| self.bare_aim()) else {
            return;
        };
        let near = ease(self.aim());
        let zoom = lerp(1.0, self.numbers().aim_zoom, near);
        let s = view.get_scale();
        let (x, y) = (f64::from(s.x) * zoom, f64::from(s.y) * zoom);
        view.set_scale(Vector3::new(x as f32, y as f32, s.z));
        let cut = art.get("ads_cut").try_to::<AnyDictionary>();
        if !cut.is_ok_and(|d| d.contains_key(&"tube".to_variant())) {
            let mut at = view.get_position();
            at.z = (f64::from(at.z) * (1.0 - near)) as f32;
            view.set_position(at);
        }
    }

    /// The live lens in the scope's ocular.
    fn glass(&self, drawn: bool) {
        let glass: Option<Gd<Node3D>> = alive(&self.view, &self.k.glass);
        let Some(mut glass) = glass else {
            return;
        };
        // Not while a fitted optic replaced the scope: an update shows the baked lens and eyecup again at the hip.
        if truth(&self.view.get("_own_scope_off")) {
            return;
        }
        let Some(mut script) = self.helper("_glass_script") else {
            return;
        };
        let dials = Dials {
            live_from: num(&script, "live_from"),
            test_frame: num(&script, "test_frame") as i64,
        };
        let (body, around) = (self.body_active(), self.fraction());
        let shown = scope_glass::shown_through(&mut glass, drawn, body, around, dials);
        let camera = self.camera();
        let (zoom, aim) = (self.zoom_scale(), self.aim());
        let bare = scope_glass::update(&mut glass, camera.clone(), zoom, shown, aim, dials);
        if let Some(mut bare) = bare {
            let made = if script
                .clone()
                .try_cast::<godot::classes::Script>()
                .is_ok_and(|s| s.get_path().to_string().ends_with("/aw_scope_glass.gd"))
            {
                scope_environment(&mut script, camera)
            } else {
                script.call("_lens_environment", &[camera.to_variant()])
            };
            bare.set("environment", &made);
        }
    }

    /// What is drawn: the gun, a thrown weapon's pin, the live lens and the arms.
    fn show(&self, pose: Option<&Obj>, delta: f64) {
        let scoped = self.is_scoped();
        let up = self.picture_up();
        // The gun goes when the scope's picture is half up: the view model draws over the HUD, so a gun kept for the
        // lens view covers its glass. The scope body view keeps it: the lens is drawn into its ocular.
        let gun = self.body_active() || !(scoped || up);
        if let Some(mut animated) = alive::<Node3D>(&self.view, &self.k.animated) {
            animated.set_visible(gun);
        }
        if let Some(art) = &self.art {
            self.pin(art, pose, delta);
        }
        self.glass(gun && self.view.is_visible_in_tree());
        if let Some(mut arms) = alive::<Node3D>(&self.view, &self.k.arms) {
            arms.set_visible(!(scoped || up || self.arms_hidden()));
        }
    }

    /// A thrown weapon is gone from the hand from its release until the next, pin back in, is taken up from below.
    fn pin(&self, art: &Obj, pose: Option<&Obj>, delta: f64) {
        if art.get("pose").stringify() != "thrown" {
            return;
        }
        let weapon: Option<Gd<Node3D>> = alive(&self.view, &self.k.weapon);
        let native = self.helper("_pin").and_then(|pin| obj(&pin, "_native"));
        let (Some(weapon), Some(native)) = (weapon, native) else {
            return;
        };
        let out = pose.is_some_and(thrown_out);
        let held = !(truth(&self.view.get("_spent")) || out);
        #[cfg(feature = "present")]
        if let Ok(mut native) = native.try_cast::<crate::grenade_pin::GSSimGrenadePin>() {
            native.bind_mut().follow(weapon, held, delta);
        }
    }
}

/// `AwWeaponPose.thrown_out`.
fn thrown_out(pose: &Obj) -> bool {
    let action = num(pose, "_action");
    let out = pose.get("_throw_out").try_to::<Vector2>();
    let out = out.unwrap_or_default();
    action < 1.0 && action >= f64::from(out.x) && action < f64::from(out.y)
}

/// How far in front of the camera the nearer hand is; infinite with no hands placed.
fn nearest_hand(arms: &Gd<Node3D>, camera: &Gd<Camera3D>) -> f64 {
    let mut near = f64::INFINITY;
    let Ok(hands) = arms.get("last_hands").try_to::<AnyDictionary>() else {
        return near;
    };
    let eye = camera.get_global_transform().affine_inverse();
    let from = arms.get_global_transform();
    for side in ["left", "right"] {
        let hand = hands
            .get(&side.to_variant())
            .and_then(|v| v.try_to::<Vector3>().ok());
        if let Some(hand) = hand {
            near = near.min(f64::from(-(eye * (from * hand)).z - HAND_RADIUS));
        }
    }
    near
}

/// `AwWallSlam.packed`.
fn wall_row(wall: &Obj) -> PackedFloat64Array {
    let normal = wall.get("normal_local").try_to::<Vector3>();
    let normal = normal.unwrap_or_default();
    let pair = |name: &str| wall.get(name).try_to::<Vector2>().unwrap_or_default();
    let (lean, target) = (pair("lean"), pair("_lean_target"));
    PackedFloat64Array::from([
        num(wall, "lateral"),
        num(wall, "amount"),
        num(wall, "velocity"),
        f64::from(normal.x),
        f64::from(normal.y),
        f64::from(normal.z),
        num(wall, "facing"),
        num(wall, "closing"),
        num(wall, "_closing_target"),
        num(wall, "_lateral_target"),
        f64::from(lean.x),
        f64::from(lean.y),
        f64::from(target.x),
        f64::from(target.y),
        num(wall, "_lean_gain"),
    ])
}

/// `AwWallSlam.unpack`; a row of another length changes nothing.
fn put_wall_row(wall: &mut Obj, row: &[f64]) {
    let Ok(row) = <&[f64; 15]>::try_from(row) else {
        return;
    };
    for (name, value) in [
        ("lateral", row[0]),
        ("amount", row[1]),
        ("velocity", row[2]),
        ("facing", row[6]),
        ("closing", row[7]),
        ("_closing_target", row[8]),
        ("_lateral_target", row[9]),
        ("_lean_gain", row[14]),
    ] {
        wall.set(name, &value.to_variant());
    }
    let normal = Vector3::new(row[3] as f32, row[4] as f32, row[5] as f32);
    wall.set("normal_local", &normal.to_variant());
    let lean = Vector2::new(row[10] as f32, row[11] as f32);
    wall.set("lean", &lean.to_variant());
    let target = Vector2::new(row[12] as f32, row[13] as f32);
    wall.set("_lean_target", &target.to_variant());
}

/// `AwBeltFeed`: places each round on its way from the box to the gun.
pub(crate) fn place_belt(belt: &Obj) {
    let end = |name: &str| belt.get(name).try_to::<Vector3>().unwrap_or_default();
    let (from, to) = (end("_from"), end("_to"));
    let phase = num(belt, "_phase");
    let Ok(rounds) = belt.get("_rounds").try_to::<AnyArray>() else {
        return;
    };
    for (i, round) in rounds.iter_shared().enumerate() {
        let Ok(mut round) = round.try_to::<Gd<MeshInstance3D>>() else {
            continue;
        };
        let t = ((i as f64 + phase) / BELT_ROUNDS).rem_euclid(1.0);
        let mut at = from.lerp(to, t as f32);
        let sag = (t * std::f64::consts::PI).sin() * 0.025 * (1.0 - t);
        at.y = (f64::from(at.y) - sag) as f32;
        round.set_position(at);
        let grow = (t.min(1.0 - t) * 12.0).clamp(0.0, 1.0);
        round.set_scale(Vector3::ONE * grow.max(0.001) as f32);
        round.set_visible(grow > 0.0);
    }
}

/// `AwBeltFeed.advance`: runs the belt on to the rounds fired; it goes a moment after it stops.
pub(crate) fn advance_belt(belt: &mut Obj, delta: f64) {
    let (phase, target) = (num(belt, "_phase"), num(belt, "_target"));
    if phase < target {
        let phase = (phase + BELT_RATE * delta).min(target);
        belt.set("_phase", &phase.to_variant());
        belt.set("_still", &0.0.to_variant());
        place_belt(belt);
        return;
    }
    let still = num(belt, "_still") + delta;
    belt.set("_still", &still.to_variant());
    if still >= BELT_LINGER && truth(&belt.get("visible")) {
        belt.set("visible", &false.to_variant());
    }
    if target > BELT_WRAP {
        belt.set("_phase", &(phase - BELT_WRAP).to_variant());
        belt.set("_target", &(target - BELT_WRAP).to_variant());
    }
}

/// The native frame of an `AwViewModel`; None for any other view model.
fn scope_environment(script: &mut Obj, camera: Option<Gd<Camera3D>>) -> Variant {
    let Some(camera) = camera else {
        return Variant::nil();
    };
    let Some(source) = camera
        .get_environment()
        .or_else(|| camera.get_world_3d()?.get_environment())
    else {
        return Variant::nil();
    };
    let share = script.get("share_environment").booleanize();
    if share
        && script.get("_env_source") == source.to_variant()
        && !script.get("_env_lens").is_nil()
    {
        return script.get("_env_lens");
    }
    let Some(mut env) = source.duplicate_resource_ex().done_or_null() else {
        return Variant::nil();
    };
    for key in [
        "ssao_enabled",
        "ssil_enabled",
        "ssr_enabled",
        "sdfgi_enabled",
        "volumetric_fog_enabled",
    ] {
        env.set(key, &false.to_variant());
    }
    if share {
        script.set("_env_source", &source.to_variant());
        script.set("_env_lens", &env.to_variant());
    }
    env.to_variant()
}

pub(crate) fn native(view: &Obj) -> Option<Gd<GSSimViewModelFrame>> {
    view.get("_frame").try_to().ok()
}

fn look_at(view: &Obj) -> Option<Look> {
    let frame = native(view)?;
    let view = view.clone().try_cast::<Node3D>().ok()?;
    Some(Look::new(&frame, &view))
}

pub(crate) struct Scope {
    pub(crate) shown: f64,
    pub(crate) style: Variant,
    pub(crate) zoom: f64,
    pub(crate) scale: f64,
    pub(crate) clear: f64,
    pub(crate) points: Option<[Vector3; 2]>,
    pub(crate) offset: Vector2,
}

pub(crate) fn scope(view: &Obj, arena: bool) -> Option<Scope> {
    if !VIEW.extends(view) {
        return None;
    }
    let look = look_at(view)?;
    let shown = look.fraction();
    let style = if look.own & STYLE != 0 {
        look.ask("scope_style")
    } else {
        crate::gs_weapon::view_hooks::stock_style(&mut look.view.clone()).to_variant()
    };
    let zoom = if look.own & AIM_ZOOM != 0 {
        float(&look.ask("aim_fov_scale"))
    } else {
        look.aim_zoom()
    };
    let scale = if look.own & LENS_SCALE != 0 {
        float(&look.ask("scope_lens_scale"))
    } else if !look.has_scope() {
        1.0
    } else {
        lerp(look.numbers().lens_min, 1.0, ease(look.aim()))
    };
    let walk = num(view, "scope_walk_speed");
    let clear = if look.own & CLEAR != 0 {
        float(&look.ask("scope_clear"))
    } else if !look.has_scope() || walk <= 0.0 {
        0.0
    } else {
        num(view, "scope_walk_clear") * smoothstep(0.3, walk, num(view, "_speed"))
    };
    let points = if !arena {
        None
    } else if look.own & POINTS != 0 {
        look.ask("scope_ocular_points")
            .try_to::<AnyDictionary>()
            .ok()
            .and_then(|d| {
                Some([
                    d.get(&"centre".to_variant())?.to(),
                    d.get(&"edge".to_variant())?.to(),
                ])
            })
    } else {
        ocular_points(&look, &look.view)
    };
    let offset = if !arena || points.is_some() {
        Vector2::ZERO
    } else if look.own & OFFSET != 0 {
        look.ask("scope_offset").to()
    } else {
        obj(view, "_pose").map_or(Vector2::ZERO, crate::pose_frame::scope_offset)
    };
    Some(Scope {
        shown,
        style,
        zoom,
        scale,
        clear,
        points,
        offset,
    })
}

/// How a view model's sight changes the eye this frame.
pub(crate) struct Eye {
    /// `AwViewModel.aim_fov_scale`.
    pub(crate) aim_zoom: f64,
    /// `AwViewModel.view_fov_scale`: a lens scope zooms its own picture, not the whole view.
    pub(crate) view_zoom: f64,
    /// `AwViewModel.scope_fraction`.
    pub(crate) scoped: f64,
}

/// None without a native frame.
pub(crate) fn eye(view: &Obj) -> Option<Eye> {
    let look = look_at(view)?;
    let aim_zoom = look.aim_zoom();
    Some(Eye {
        aim_zoom,
        view_zoom: if look.is_lens() { 1.0 } else { aim_zoom },
        scoped: look.fraction(),
    })
}

/// The scope body's ocular centre and a point on its edge, in global space; None while the body is not drawn.
fn ocular_points(look: &Look, view: &Gd<Node3D>) -> Option<[Vector3; 2]> {
    let holder: Gd<Node3D> = alive(view, &look.k.holder)?;
    let animated: Gd<Node3D> = alive(view, &look.k.animated)?;
    if !look.body_active() || !holder.is_inside_tree() || !animated.is_visible() {
        return None;
    }
    let ocular = look.ocular();
    let mut row = ocular.iter_shared();
    let centre = row.next()?.try_to::<Vector3>().ok()?;
    let radius = row.next()?;
    let held = holder.get_global_transform();
    let edge = centre + Vector3::new(float(&radius) as f32, 0.0, 0.0);
    Some([held * centre, held * edge])
}

/// `AwViewModel.scope_ocular_points`' centre.
pub(crate) fn ocular_centre(view: &Obj) -> Option<Vector3> {
    let node = view.clone().try_cast::<Node3D>().ok()?;
    ocular_points(&look_at(view)?, &node).map(|points| points[0])
}

/// `AwViewModel.has_scope`; None for any other view model.
pub(crate) fn has_scope(view: &Obj) -> Option<bool> {
    look_at(view).map(|look| look.has_scope())
}

/// `AwViewModel.arms_hidden_by_scope`; None for any other view model.
pub(crate) fn arms_hidden(view: &Obj) -> Option<bool> {
    look_at(view).map(|look| look.arms_hidden())
}

/// Whether the view is a scoped lens with no scope body drawn round it.
pub(crate) fn bare_lens(view: &Obj) -> bool {
    look_at(view).is_some_and(|look| look.is_scoped() && look.is_lens() && !look.body_active())
}

#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct GSSimViewModelFrame {
    numbers: Option<Numbers>,
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimViewModelFrame {
    #[func]
    fn aw_scope_environment(mut script: Obj, camera: Option<Gd<Camera3D>>) -> Variant {
        crate::calls::hit("GSSimViewModelFrame.aw_scope_environment");
        scope_environment(&mut script, camera)
    }

    /// `AwViewModel._process`: the reload and the switch between two ticks, then `advance`.
    #[func(gd_self)]
    pub(crate) fn frame(this: Gd<Self>, view: Gd<Node3D>, delta: f64) {
        crate::calls::hit("GSSimViewModelFrame.frame");
        GSSimViewReloadStep::smooth(view.clone());
        Self::advance(this, view, delta);
    }

    /// `AwViewModel.advance`: one frame of the view, [param delta] seconds long.
    #[func(gd_self)]
    fn advance(this: Gd<Self>, view: Gd<Node3D>, delta: f64) {
        crate::calls::hit("GSSimViewModelFrame.advance");
        let k = KEYS.with(Rc::clone);
        if Engine::singleton().is_editor_hint() || !truth(&view.get(&k.built)) {
            return;
        }
        let me: Obj = view.clone().upcast();
        if let Some(mut belt) = obj(&me, "_belt") {
            advance_belt(&mut belt, delta);
        }
        let mut aimer = view.get("_aimer").try_to::<Gd<GSSimViewAim>>().ok();
        let carried = aimer.as_mut().map_or(Vector3::ZERO, |aimer| {
            aimer.bind_mut().carried(view.clone(), delta)
        });
        let strafe = f64::from(carried.z);
        view.clone().set(&k.strafe_now, &strafe.to_variant());

        if VIEW.own(&view) & ADVANCE_CYCLE != 0 {
            view.clone().call("_advance_cycle", &[delta.to_variant()]);
        } else {
            Look::new(&this, &view).cycle(delta);
        }
        let look = Look::new(&this, &view);
        let mut pose = obj(&me, "_pose");
        if let Some(pose) = &mut pose {
            let motion = crate::pose_frame::motion(
                Vector2::new(carried.x, carried.y),
                float(&view.get(&k.speed)),
                truth(&view.get(&k.on_floor)),
                truth(&view.get(&k.crouched)),
                strafe,
            );
            crate::pose_frame::advance(pose, delta, &motion);
        }
        look.advance_aim(delta);
        if let (Some(aimer), Some(pose)) = (&mut aimer, &mut pose) {
            let offset = crate::pose_frame::offset(pose, true);
            aimer
                .bind()
                .rest(view.clone(), offset, num(pose, "_deploy"));
        }
        let in_world = look.wall_and_pull(delta);
        if let Some(overlay) = obj(&me, "_overlay").and_then(|node| node.try_cast::<Node>().ok()) {
            let on = in_world && view.is_visible_in_tree();
            crate::weapon_fx::overlay::update_pass(&overlay, on, look.camera());
        } else if truth(&view.get("_reveal")) && truth(&view.get("_reveal_on")) != in_world {
            crate::gs_weapon::materials::reveal(&mut view.clone(), in_world);
        }
        if look.own & PLACE_HANDS != 0 {
            look.ask("_place_hands");
        } else {
            crate::view_hands::place_hands(view.clone());
        }
        if look.own & HANDS_LENS != 0 {
            look.ask("_apply_hands_lens");
        } else {
            look.lens();
        }
        if let Some(aimer) = aimer.as_mut().filter(|_| obj(&me, "_sight").is_some()) {
            aimer.bind().track(view.clone());
        }
        look.show(pose.as_ref(), delta);
    }

    /// `AwViewModel._advance_cycle`: a shot's bolt, slide or pump, one frame on.
    #[func(gd_self)]
    fn cycle(this: Gd<Self>, view: Gd<Node3D>, delta: f64) {
        crate::calls::hit("GSSimViewModelFrame.cycle");
        Look::new(&this, &view).cycle(delta);
    }

    /// `AwViewModel._set_bolt`.
    #[func(gd_self)]
    fn set_bolt(this: Gd<Self>, view: Gd<Node3D>, back: f64, lift: f64) {
        crate::calls::hit("GSSimViewModelFrame.set_bolt");
        Look::new(&this, &view).set_bolt(back, lift);
    }

    /// `AwViewModel._advance_wall`.
    #[func(gd_self)]
    fn wall(this: Gd<Self>, view: Gd<Node3D>, delta: f64) {
        crate::calls::hit("GSSimViewModelFrame.wall");
        Look::new(&this, &view).wall(delta);
    }

    /// `AwViewModel._apply_hands_lens`.
    #[func(gd_self)]
    fn lens(this: Gd<Self>, view: Gd<Node3D>) {
        crate::calls::hit("GSSimViewModelFrame.lens");
        Look::new(&this, &view).lens();
    }

    #[func(gd_self)]
    fn is_canted(this: Gd<Self>, view: Gd<Node3D>) -> bool {
        crate::calls::hit("GSSimViewModelFrame.is_canted");
        Look::new(&this, &view).stock_canted()
    }

    #[func(gd_self)]
    fn has_scope(this: Gd<Self>, view: Gd<Node3D>) -> bool {
        crate::calls::hit("GSSimViewModelFrame.has_scope");
        Look::new(&this, &view).stock_has_scope()
    }

    #[func(gd_self)]
    pub(crate) fn is_scoped(this: Gd<Self>, view: Gd<Node3D>) -> bool {
        crate::calls::hit("GSSimViewModelFrame.is_scoped");
        Look::new(&this, &view).stock_scoped()
    }

    #[func(gd_self)]
    fn scope_is_lens(this: Gd<Self>, view: Gd<Node3D>) -> bool {
        crate::calls::hit("GSSimViewModelFrame.scope_is_lens");
        Look::new(&this, &view).stock_lens()
    }

    #[func(gd_self)]
    pub(crate) fn scope_body_active(this: Gd<Self>, view: Gd<Node3D>) -> bool {
        crate::calls::hit("GSSimViewModelFrame.scope_body_active");
        Look::new(&this, &view).stock_body_active()
    }

    #[func(gd_self)]
    fn scope_fraction(this: Gd<Self>, view: Gd<Node3D>) -> f64 {
        crate::calls::hit("GSSimViewModelFrame.scope_fraction");
        Look::new(&this, &view).stock_fraction()
    }

    #[func(gd_self)]
    fn scope_picture_up(this: Gd<Self>, view: Gd<Node3D>) -> bool {
        crate::calls::hit("GSSimViewModelFrame.scope_picture_up");
        Look::new(&this, &view).stock_picture_up()
    }

    #[func(gd_self)]
    fn scope_arms_hide_at(this: Gd<Self>, view: Gd<Node3D>) -> f64 {
        crate::calls::hit("GSSimViewModelFrame.scope_arms_hide_at");
        Look::new(&this, &view).stock_hide_at()
    }

    #[func(gd_self)]
    fn arms_hidden_by_scope(this: Gd<Self>, view: Gd<Node3D>) -> bool {
        crate::calls::hit("GSSimViewModelFrame.arms_hidden_by_scope");
        Look::new(&this, &view).stock_arms_hidden()
    }

    #[func(gd_self)]
    fn scope_zoom_scale(this: Gd<Self>, view: Gd<Node3D>) -> f64 {
        crate::calls::hit("GSSimViewModelFrame.scope_zoom_scale");
        Look::new(&this, &view).stock_zoom_scale()
    }

    #[func(gd_self)]
    fn can_aim(this: Gd<Self>, view: Gd<Node3D>) -> bool {
        crate::calls::hit("GSSimViewModelFrame.can_aim");
        Look::new(&this, &view).stock_can_aim()
    }

    /// `AwViewModel.scope_lens_scale`.
    #[func(gd_self)]
    fn scope_lens_scale(this: Gd<Self>, view: Gd<Node3D>) -> f64 {
        crate::calls::hit("GSSimViewModelFrame.scope_lens_scale");
        let look = Look::new(&this, &view);
        if !look.has_scope() {
            return 1.0;
        }
        lerp(look.numbers().lens_min, 1.0, ease(look.aim()))
    }

    /// `AwViewModel.aim_fov_scale`.
    #[func(gd_self)]
    pub(crate) fn aim_fov_scale(this: Gd<Self>, view: Gd<Node3D>) -> f64 {
        crate::calls::hit("GSSimViewModelFrame.aim_fov_scale");
        Look::new(&this, &view).aim_zoom()
    }

    /// The ocular's centre and a point on its edge, in global space; empty while the scope body is not drawn.
    #[func(gd_self)]
    fn ocular_points(this: Gd<Self>, view: Gd<Node3D>) -> PackedVector3Array {
        crate::calls::hit("GSSimViewModelFrame.ocular_points");
        ocular_points(&Look::new(&this, &view), &view)
            .map_or_else(PackedVector3Array::new, PackedVector3Array::from)
    }

    /// `AwBeltFeed.advance`.
    #[func]
    fn belt_advance(mut belt: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimViewModelFrame.belt_advance");
        advance_belt(&mut belt, delta);
    }

    /// `AwBeltFeed._place`.
    #[func]
    fn belt_place(belt: Gd<Object>) {
        crate::calls::hit("GSSimViewModelFrame.belt_place");
        place_belt(&belt);
    }
}

/// Keep the view's own process priority and pause mode. Only a completed late mount
/// needs to re-enter the art loader.
#[derive(GodotClass)]
#[class(base = Node3D, init)]
pub struct GSSimAwViewNode {
    base: Base<Node3D>,
}

#[godot_api]
impl INode3D for GSSimAwViewNode {
    fn process(&mut self, delta: f64) {
        let mut view = self.to_gd().upcast::<Node3D>();
        let _free = self.base_mut();
        if let Some(art) = obj(&view.clone().upcast(), "_late_art") {
            let pending = ProjectSettings::singleton()
                .get_setting("gs_cloud/late_groups/pending")
                .try_to_relaxed::<bool>()
                .unwrap_or(false);
            if !pending {
                view.set("_late_art", &Variant::nil());
                crate::gs_weapon::hand_model::late(&mut view, art);
            }
        }
        if let Some(frame) = native(&view.clone().upcast()) {
            GSSimViewModelFrame::frame(frame, view, delta);
        }
    }
}

pub(crate) fn set_reload_bolt(view: &mut Gd<Node3D>, back: f64, lift: f64) {
    if VIEW.own(view) & SET_BOLT != 0 || !VIEW.extends(view) {
        view.call("_set_bolt", &[back.to_variant(), lift.to_variant()]);
    } else if let Some(frame) = native(&view.clone().upcast()) {
        Look::new(&frame, view).set_bolt(back, lift);
    }
}
