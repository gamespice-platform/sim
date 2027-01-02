//! The bodies behind a weapon view's cached lookups and per-event steps. A game still overrides the script method; the stock one is this.

use godot::classes::{Node, Timer};
use godot::prelude::*;

static SIGHT: crate::stock::Stock = crate::stock::Stock::new(
    "aw_view_model.gd",
    &[
        "cycle_zoom",
        "can_cycle_sight",
        "is_canted",
        "has_scope",
        "_build_canted_view",
    ],
);

fn canted(view: &Gd<Node3D>, dressed: &VarDictionary) -> bool {
    if SIGHT.own(view) & 4 != 0 {
        return view.clone().call("is_canted", &[]).booleanize();
    }
    !view.get("_frame").is_nil()
        && dressed.contains_key("canted")
        && godot::global::is_same(&view.get("_canted_in"), &view.get("_dressed"))
}

fn can_cycle(view: &Gd<Node3D>, dressed: &VarDictionary) -> bool {
    let Ok(art) = view.get("_art").try_to::<Gd<Object>>() else {
        return false;
    };
    if dressed.contains_key("canted") || dressed.contains_key("zooms") || canted(view, dressed) {
        return true;
    }
    if SIGHT.own(view) & 8 != 0 {
        return view.clone().call("has_scope", &[]).booleanize();
    }
    let flag = |name: &str| dressed.get(name).is_some_and(|v| v.booleanize());
    !view.get("_frame").is_nil()
        && (flag("scoped") || (art.get("aim_scoped").booleanize() && !flag("replaced")))
}

fn build_canted(view: &mut Gd<Node3D>, mut dressed: VarDictionary, on: bool) {
    if SIGHT.own(view) & 16 != 0 {
        view.call("_build_canted_view", vslice![on]);
        return;
    }
    view.set(
        "_canted_in",
        &if on {
            dressed.to_variant()
        } else {
            Variant::nil()
        },
    );
    view.set("_build_key", &GString::new().to_variant());
    if let Ok(mut sight) = view.get("_sight").try_to::<Gd<Node3D>>() {
        sight.queue_free();
        view.set("_sight", &Variant::nil());
    }
    let line = dressed
        .get("line")
        .unwrap_or_else(|| VarDictionary::new().to_variant());
    if on {
        let row = dressed
            .get("canted")
            .and_then(|v| v.try_to::<VarDictionary>().ok())
            .unwrap_or_default();
        let mut mine = row
            .get("line")
            .unwrap_or_else(|| line.clone())
            .to::<VarDictionary>()
            .duplicate_shallow();
        if !mine.is_empty() {
            mine.set("scoped", false)
        }
        dressed.set("line", &mine);
    }
    let art = view.get("_art");
    view.call("_fit_sight", &[art]);
    dressed.set("line", &line);
    if on {
        let roll = Basis::from_axis_angle(Vector3::BACK, std::f32::consts::FRAC_PI_4);
        let aim = view.get("_sight_aim").to::<Transform3D>();
        view.set(
            "_sight_aim",
            &(Transform3D::new(roll, Vector3::ZERO) * aim).to_variant(),
        );
    }
}

pub(crate) fn stock_style(view: &mut Gd<Node3D>) -> VarDictionary {
    let Ok(art) = view.get("_art").try_to::<Gd<Object>>() else {
        return VarDictionary::new();
    };
    let mut style = art.get("scope_style").to::<VarDictionary>();
    let Some(ocular) = view.get("_dressed").to::<VarDictionary>().get("ocular") else {
        return style;
    };
    if ocular.try_to::<godot::builtin::AnyArray>().is_err()
        || ocular.to::<godot::builtin::AnyArray>().is_empty()
    {
        return style;
    }
    if art.to_variant() != view.get("_style_art")
        || !godot::global::is_same(&ocular, &view.get("_style_ocular"))
    {
        view.set("_style_art", &art.to_variant());
        view.set("_style_ocular", &ocular);
        style = style.duplicate_shallow();
        style.set("ocular", &ocular);
        view.set("_style", &style.to_variant());
    }
    view.get("_style").to()
}

pub(crate) fn ocular(view: &mut Gd<Node3D>) -> VarArray {
    static STYLE: crate::stock::Stock =
        crate::stock::Stock::new("aw_view_model.gd", &["scope_style"]);
    let style = if STYLE.own(view) == 0 {
        stock_style(view)
    } else {
        view.call("scope_style", &[]).to::<VarDictionary>()
    };
    if !godot::global::is_same(&style.to_variant(), &view.get("_ocular_style")) {
        view.set("_ocular_style", &style.to_variant());
        let mut memo = VarArray::new();
        if let Some(row) = style
            .get("ocular")
            .and_then(|v| v.try_to::<godot::builtin::AnyArray>().ok())
            && row.len() >= 4
        {
            let component = |i: usize| crate::game_frame::float(&row.at(i));
            let radius = component(3);
            if radius > 0.0 {
                let centre = Vector3::new(
                    component(0) as f32,
                    component(1) as f32,
                    component(2) as f32,
                );
                memo = varray![centre, radius];
            }
        }
        view.set("_ocular_memo", &memo.to_variant());
        let row = GSSimWeaponViewHooks::ocular_row(memo.clone(), style, 0.46);
        view.set("_ocular_row", &row.to_variant());
        return memo;
    }
    view.get("_ocular_memo").to()
}

fn float(of: &Gd<Object>, name: &str) -> f64 {
    of.get(name).try_to_relaxed::<f64>().unwrap_or(0.0)
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimWeaponViewHooks {}

#[godot_api]
impl GSSimWeaponViewHooks {
    /// `AwAdsRules.value_for`: a key's effective value, resolved once per revision and weapon.
    #[func]
    pub(crate) fn value_for(mut rules: Gd<Object>, id: StringName, key: GString) -> Variant {
        crate::calls::hit("GSSimWeaponViewHooks.value_for");
        super::ads::value(&mut rules, &id, &key)
    }

    #[func]
    fn set_def_row(rules: Gd<Object>, id: StringName, row: Variant) {
        super::ads::stock_set_row(&rules, &id, &row)
    }

    #[func]
    fn view_row(rules: Gd<Object>, id: StringName) -> Variant {
        crate::calls::hit("GSSimWeaponViewHooks.view_row");
        super::ads::stock_view_row(&rules, &id)
    }

    #[func]
    fn zee_view_row(rules: Gd<Object>, id: StringName) -> Variant {
        super::ads::stock_view_row(&rules, &id)
    }

    #[func]
    fn aim_row(rules: Gd<Object>, id: StringName) -> Variant {
        super::ads::stock_aim_row(&rules, &id)
    }

    #[func]
    fn wall_row(rules: Gd<Object>, id: StringName) -> Variant {
        super::ads::stock_wall(&rules, &id)
    }

    #[func]
    pub(crate) fn can_cycle_sight(mut view: Gd<Node3D>) -> bool {
        if !SIGHT.extends(&view) || SIGHT.own(&view) & 2 != 0 {
            return view.call("can_cycle_sight", &[]).booleanize();
        }
        Self::stock_can_cycle_sight(view)
    }

    #[func]
    fn stock_can_cycle_sight(view: Gd<Node3D>) -> bool {
        can_cycle(&view, &view.get("_dressed").to())
    }

    #[func]
    pub(crate) fn cycle_zoom(mut view: Gd<Node3D>) -> i64 {
        if !SIGHT.extends(&view) || SIGHT.own(&view) & 1 != 0 {
            return view.call("cycle_zoom", &[]).to();
        }
        Self::stock_cycle_zoom(view)
    }

    #[func]
    fn stock_cycle_zoom(mut view: Gd<Node3D>) -> i64 {
        let level = view.get("_zoom_level").to::<i64>();
        if !Self::can_cycle_sight(view.clone()) {
            return level;
        }
        let Ok(art) = view.get("_art").try_to::<Gd<Object>>() else {
            return level;
        };
        let rules = view.get("ads_rules").try_to::<Gd<Object>>().ok();
        let count = super::ads::scales(&view, &art, rules.as_ref()).len() as i64;
        let dressed = view.get("_dressed").to::<VarDictionary>();
        let next = if canted(&view, &dressed) {
            build_canted(&mut view, dressed, false);
            0
        } else if dressed.contains_key("canted") && level >= count - 1 {
            build_canted(&mut view, dressed, true);
            return level;
        } else if count <= 1 {
            0
        } else {
            (level + 1) % count
        };
        view.set("_zoom_level", &next.to_variant());
        next
    }

    #[func]
    fn zoom_scales(view: Gd<Node3D>) -> PackedFloat32Array {
        let Ok(art) = view.get("_art").try_to::<Gd<Object>>() else {
            return PackedFloat32Array::new();
        };
        let rules = view.get("ads_rules").try_to::<Gd<Object>>().ok();
        super::ads::stock_scales(&view, &art, rules.as_ref())
    }

    #[func]
    fn scope_style(mut view: Gd<Node3D>) -> VarDictionary {
        stock_style(&mut view)
    }

    #[func]
    fn scope_ocular(mut view: Gd<Node3D>) -> VarArray {
        ocular(&mut view)
    }

    /// The ocular row `GSSimViewAim` reads: centre, radius and the lens circle's share; empty without an ocular.
    #[func]
    pub(crate) fn ocular_row(memo: VarArray, style: VarDictionary, circle: f64) -> VarArray {
        crate::calls::hit("GSSimWeaponViewHooks.ocular_row");
        let mut out = VarArray::new();
        if memo.is_empty() {
            return out;
        }
        out.push(&memo.at(0));
        out.push(
            &memo
                .at(1)
                .try_to_relaxed::<f64>()
                .unwrap_or(0.0)
                .to_variant(),
        );
        let share = style
            .get("lens_circle")
            .and_then(|v| v.try_to_relaxed::<f64>().ok())
            .unwrap_or(circle);
        out.push(&share.to_variant());
        out
    }

    /// `AwSharedMeshPool._arm`: makes the trim clock once and runs it while trimming is on.
    #[func]
    fn arm_trim(mut pool: Gd<Node>) {
        crate::calls::hit("GSSimWeaponViewHooks.arm_trim");
        if !pool.is_inside_tree() {
            return;
        }
        let mut clock = match pool.get("_clock").try_to::<Gd<Timer>>() {
            Ok(clock) => clock,
            Err(_) => {
                let mut made = Timer::new_alloc();
                made.connect("timeout", &Callable::from_object_method(&pool, "trim"));
                pool.add_child(&made);
                pool.set("_clock", &made.to_variant());
                made
            }
        };
        let seconds = pool.get("trim_secs").try_to_relaxed::<f64>().unwrap_or(0.0);
        if seconds > 0.0 {
            clock.call("start", &[seconds.to_variant()]);
        } else {
            clock.stop();
        }
    }

    /// `AwShotFx._launch_waiting`: lets every due case out of the port where the gun is now. True when one left.
    #[func]
    pub(crate) fn launch_waiting(mut fx: Gd<Object>) -> bool {
        crate::calls::hit("GSSimWeaponViewHooks.launch_waiting");
        let waited = float(&fx, "_waited");
        if waited < float(&fx, "_next_due") {
            return false;
        }
        let mut next = f64::INFINITY;
        let Ok(mut waiting) = fx.get("_waiting").try_to::<Array<VarDictionary>>() else {
            return false;
        };
        let Ok(mut shells) = fx.get("_shells").try_to::<Array<VarDictionary>>() else {
            return false;
        };
        let native = fx.get("_native_shells");
        let mut launched = false;
        let mut write = 0;
        for read in 0..waiting.len() {
            let held = waiting.at(read);
            let due = held
                .get("due")
                .and_then(|v| v.try_to_relaxed::<f64>().ok())
                .unwrap_or(0.0);
            if due > waited {
                next = next.min(due);
                waiting.set(write, &held);
                write += 1;
                continue;
            }
            let Some(mut shell) = held
                .get("shell")
                .and_then(|v| v.try_to::<VarDictionary>().ok())
            else {
                continue;
            };
            let Some(node) = shell.get("node").and_then(|v| v.try_to::<Gd<Node>>().ok()) else {
                continue;
            };
            let mut port = Transform3D::new(Basis::IDENTITY, Vector3::INF);
            if let Some(follow) = held.get("follow").and_then(|v| v.try_to::<Callable>().ok())
                && follow.is_valid()
            {
                port = crate::gs_weapon::follow(&follow).unwrap_or(port);
            }
            if !port.origin.is_finite() || native.is_nil() {
                crate::shell_flight::retire(&fx, node);
                continue;
            }
            let turned = port.basis.orthonormalized();
            let velocity = held
                .get("vel")
                .and_then(|v| v.try_to::<Vector3>().ok())
                .unwrap_or_default();
            shell.set("pos", port.origin);
            shell.set("vel", turned * velocity);
            shell.set("basis", turned);
            shell.set("delay", 0.0);
            shells.push(&shell);
            let row = [
                "node",
                "pos",
                "vel",
                "gravity",
                "spin",
                "basis",
                "delay",
                "drawn",
                "life_size",
            ]
            .map(|key| shell.get(key).unwrap_or_default());
            #[cfg(feature = "present")]
            if let Ok(mut cases) = native.try_to::<Gd<crate::shells::GSSimShells>>() {
                cases.bind_mut().push(
                    row[0].to(),
                    row[1].to(),
                    row[2].to(),
                    row[3].to(),
                    row[4].to(),
                    row[5].to(),
                    row[6].to(),
                    row[7].to(),
                    row[8].to(),
                );
            } else {
                native.call("push", &row);
            }
            #[cfg(not(feature = "present"))]
            native.call("push", &row);
            launched = true;
        }
        waiting.resize(write, &VarDictionary::new());
        fx.set("_next_due", &next.to_variant());
        launched
    }
}
