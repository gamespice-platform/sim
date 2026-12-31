//! The sight line through a gun's own marks or its fitted optic, and the resulting aim hold.
use super::{ads, aw_sound, rig_hooks::GSSimRigHooks};
use crate::stock::Stock;
use godot::classes::{Camera3D, Script};
use godot::prelude::*;
type Obj = Gd<Object>;
type Model = Gd<Node3D>;
const AW: &str = "res://addons/fc_weapons/view/aw_sight_fit.gd";
const ZEE: &str = "res://addons/zee_weapons/view/zee_sight_fit.gd";
const IRON: &str = "res://addons/gs_weapon/view/gs_weapon_iron_sight.gd";
const OWN: &str = "res://addons/zee_weapons/view/zee_own_sight.gd";
const STOCK: &str = "res://addons/fc_weapons/view/aw_ads_stock.gd";
const DESCRIBE: &str = "res://addons/fc_weapons/view/aw_view_describe.gd";
const RULES: &str = "res://addons/fc_weapons/content/aw_ads_rules.gd";
const ZEE_RULES: &str = "res://addons/zee_weapons/content/zee_ads_rules.gd";
static FIRST: Stock = Stock::new(
    "aw_view_model.gd",
    &["_fit_sight", "_fit_sight_line", "_cut_sight", "_apply_aim"],
);
static SECOND: Stock = Stock::new("zee_view_model_aim.gd", &["_fit_sight", "_apply_aim"]);
fn script(path: &str) -> Option<Gd<Script>> {
    godot::tools::try_load::<Script>(path).ok()
}

fn measured(
    fit: &mut Gd<Script>,
    art: &Obj,
    weapon: &Model,
    holder: &Model,
    basis: Basis,
    forward: Vector3,
    dressed: &VarDictionary,
    zee: bool,
) -> Option<(VarDictionary, bool)> {
    let own = art.get("sight_own").booleanize();
    let iron = art.get("iron_sight").booleanize();
    if zee {
        let mut line = super::measure::marked(weapon, holder, forward);
        if !line.is_empty() {
            line.extend_dictionary(dressed, true);
        } else if !dressed.is_empty() {
            let measured = fit
                .call("measure", &vslice![weapon, holder, forward])
                .to::<VarDictionary>();
            line.set(
                "back",
                measured.get("back").unwrap_or_else(|| dressed.at("rear")),
            );
            line.extend_dictionary(dressed, true);
        } else if own {
            let relief = art.get("aim_eye_relief").to::<f64>() as f32;
            let rear = basis.inverse()
                * (Vector3::FORWARD * relief - art.get("aim_offset").to::<Vector3>());
            if art.get("sight_written").booleanize() {
                let measured = fit
                    .call("measure", &vslice![weapon, holder, forward])
                    .to::<VarDictionary>();
                line = vdict! {"rear"=>rear,"front"=>rear+forward.normalized_or_zero()*0.2,"back"=>measured.get("back").unwrap_or_else(||rear.to_variant())};
            } else {
                line = script(OWN)?
                    .call(
                        "measure",
                        &vslice![
                            weapon,
                            holder,
                            forward,
                            rear.dot(forward.normalized_or_zero()),
                            art.get("model_path")
                        ],
                    )
                    .to();
            }
        }
        if !line.is_empty() {
            return Some((line, false));
        }
        if !iron {
            return None;
        }
        return Some((
            fit.call("measure", &vslice![weapon, holder, forward]).to(),
            true,
        ));
    }
    let key = fit
        .call("_line_key", &vslice![art, weapon, holder, basis])
        .to::<GString>();
    let mut cache = fit.get("_lines").to::<VarDictionary>();
    let found = cache.get(&key).unwrap_or_else(|| {
        let mut line = super::measure::marked(weapon, holder, forward);
        if line.is_empty() && own {
            line = fit
                .call("_own_line", &vslice![art, weapon, holder, basis])
                .to();
        }
        let built = line.is_empty() && iron;
        if built {
            line = super::measure::line(weapon, holder, forward);
        }
        varray![line, built].to_variant()
    });
    if !key.is_empty() {
        cache.set(&key, &found);
    }
    let found = found.to::<VarArray>();
    let mut line = found.at(0).to::<VarDictionary>().duplicate_shallow();
    let mut built = found.at(1).booleanize();
    if line.get("marked").is_some_and(|v| v.booleanize()) {
        line.extend_dictionary(dressed, true);
    } else if !dressed.is_empty() && !line.is_empty() {
        line.extend_dictionary(dressed, true);
        line.set("post", false);
        built = false;
    }
    if !dressed.is_empty() && !dressed.get("scoped").is_some_and(|v| v.booleanize()) {
        if line.is_empty() {
            line = dressed.duplicate_shallow();
            let rear = line.at("rear").to::<Vector3>();
            let axis = forward.normalized_or_zero();
            let back = super::measure::back(weapon, holder, axis);
            line.set("back", rear + axis * (back - rear.dot(axis)).min(0.0));
            built = false;
        }
        line.set("fitted", true);
    }
    Some((line, built))
}

fn fit(
    art: &Obj,
    weapon: Option<Model>,
    holder: Model,
    dressed: VarDictionary,
    near: f64,
    dot: f64,
    zee: bool,
) -> Option<VarDictionary> {
    let weapon = weapon?;
    let fitted =
        !zee && !dressed.is_empty() && !dressed.get("scoped").is_some_and(|v| v.booleanize());
    if !art.get("aim_enabled").booleanize()
        || !fitted
            && (art.get("aim_scoped").booleanize()
                || !(art.get("iron_sight").booleanize() || art.get("sight_own").booleanize()))
    {
        return None;
    }
    let forward = art.get("model_forward").to::<Vector3>();
    let scale = art.get("view_scale").to::<f64>();
    let basis = crate::weapon_fx::aim::orientation(forward).scaled(Vector3::ONE * scale as f32);
    let mut script = script(if zee { ZEE } else { AW })?;
    let (mut line, built) = measured(
        &mut script,
        art,
        &weapon,
        &holder,
        basis,
        forward,
        &dressed,
        zee,
    )?;
    if line.is_empty() {
        return None;
    }
    let rear = line.at("rear").to::<Vector3>();
    let front = line.at("front").to::<Vector3>();
    let mut back = line.at("back").to::<Vector3>();
    if !zee {
        back = super::sight_fit::script(STOCK)?
            .call("aimed_back", &vslice![back, art.get("ads_cut")])
            .to();
    }
    let behind = ((basis * back).z - (basis * rear).z).max(0.0) as f64;
    let mut stand = art.get("aim_eye_relief").to::<f64>();
    if fitted {
        let relief = art.get("fitted_eye_relief").to::<f64>();
        stand = if relief > 0.0 {
            relief
        } else {
            stand.min(0.42)
        };
    }
    let relief = stand.max(behind + near);
    let span = ((basis * front).z - (basis * rear).z).abs() as f64;
    let mut sight = Variant::nil();
    if built {
        let ring = ((relief + span) * 4.8f64.to_radians().tan() / scale).clamp(0.02, 0.12);
        let mut iron = super::sight_fit::script(IRON)?;
        line = super::measure::ring(line, ring);
        sight = iron.call("build", &vslice![line, forward]);
    } else if dot > 0.0 && line.get("post").is_some_and(|v| v.booleanize()) {
        let radius = (relief + span) * dot.to_radians().tan() / scale;
        sight = script.call("_dot", &vslice![line, forward, radius]);
    }
    let aim = Transform3D::new(basis, Vector3::FORWARD * relief as f32 - basis * rear);
    if fitted {
        script.call("_grow_window", &vslice![weapon, holder, rear, aim]);
        script.call("_grow_dot", &vslice![weapon, holder, aim]);
    }
    Some(vdict! {"line"=>line,"aim"=>aim,"sight"=>sight})
}

pub(super) fn line(view: &mut Obj, art: &Obj, zee: bool) {
    if !zee && FIRST.own(view) & 2 != 0 {
        view.call("_fit_sight_line", &vslice![art]);
        return;
    }
    view.set("_sight_line", &VarDictionary::new().to_variant());
    let weapon = view.get("_weapon").try_to::<Model>().ok();
    let Ok(holder) = view.get("_holder").try_to::<Model>() else {
        return;
    };
    if !zee {
        view.set("_ring_fade", &(-1.0f64).to_variant());
        view.get("_rear_rings").to::<Array<Gd<Node3D>>>().clear();
        if let Some(mut stock) = script(STOCK) {
            let split = stock.call("split", &vslice![weapon, art.get("ads_cut")]);
            view.set("_ads_stock", &split);
            if view.get("_reveal").booleanize() && !split.is_nil() {
                view.call("_reveal_caps", &vslice![weapon]);
            }
        }
    }
    let near = view
        .clone()
        .try_cast::<Node>()
        .ok()
        .and_then(|node| node.get_parent())
        .and_then(|parent| parent.try_cast::<Camera3D>().ok())
        .map_or(0.05, |camera| camera.get_near() as f64)
        + 0.05;
    let id = art.get("id").to::<StringName>();
    let dot = if let Ok(rules) = view.get("ads_rules").try_to::<Obj>() {
        ads::rule(&rules, &id, "sight_dot").to::<f64>()
    } else {
        script(if zee { ZEE_RULES } else { RULES })
            .and_then(|script| aw_sound::table(&script, "SPECS").get("sight_dot"))
            .and_then(|row| crate::any_dict::element(&row).get("default"))
            .map_or(0.0, |value| value.to())
    };
    let dressed = view
        .get("_dressed")
        .to::<VarDictionary>()
        .get("line")
        .map_or_else(VarDictionary::new, |v| v.to());
    let Some(result) = fit(art, weapon, holder, dressed, near, dot, zee) else {
        return;
    };
    view.set("_sight_line", &result.at("line"));
    view.set("_sight_aim", &result.at("aim"));
    view.set("_sight", &result.at("sight"));
    if !zee && let Some(mut describe) = script(DESCRIBE) {
        let rings = describe
            .call("iron_sight_pieces", &[result.at("sight")])
            .to::<Array<Gd<Node3D>>>();
        let mut prior = view.get("_rear_rings").to::<Array<Gd<Node3D>>>();
        for ring in rings.iter_shared() {
            prior.push(&ring);
        }
    }
}

pub(super) fn cut(view: &mut Obj, art: &Obj, zee: bool) {
    if !zee && FIRST.own(view) & 4 != 0 {
        view.call("_cut_sight", &vslice![art]);
        return;
    }
    let Some(mut fit) = script(if zee { ZEE } else { AW }) else {
        return;
    };
    let roots = if zee {
        let mut roots = VarArray::new();
        roots.push(&view.get("_weapon"));
        if let Some(parts) = view.get("_dressed").to::<VarDictionary>().get("parts") {
            for part in parts.to::<VarArray>().iter_shared() {
                roots.push(&part);
            }
        }
        roots.to_variant()
    } else {
        view.call("_cut_roots", &[])
    };
    let target = view.call("_aim_target", &[]);
    let red = fit.call(
        "cut",
        &vslice![
            art,
            view.get("ads_rules"),
            roots,
            view.get("_holder"),
            target,
            view.get("_sight_line")
        ],
    );
    if !zee {
        view.call("_place_sight", &[red]);
        return;
    }
    if let Ok(red) = red.try_to::<Model>() {
        if let Ok(mut sight) = view.get("_sight").try_to::<Model>() {
            sight.add_child(&red);
        } else {
            view.set("_sight", &red.to_variant());
        }
    }
    if let Ok(sight) = view.get("_sight").try_to::<Model>()
        && let Ok(mut holder) = view.get("_holder").try_to::<Model>()
    {
        holder.add_child(&sight);
        super::materials::on_top(view, sight.upcast(), true);
    }
}

pub(super) fn sight(view: &mut Obj, art: &Obj, zee: bool) {
    let stock = if zee { &SECOND } else { &FIRST };
    if !stock.extends(view) || stock.own(view) & 1 != 0 {
        view.call("_fit_sight", &vslice![art]);
        return;
    }
    line(view, art, zee);
    cut(view, art, zee);
}

pub(super) fn aim(view: &mut Obj, f: f64, zee: bool) {
    if (if zee {
        SECOND.own(view) & 2
    } else {
        FIRST.own(view) & 8
    }) != 0
    {
        view.call("_apply_aim", &vslice![f]);
        return;
    }
    let Ok(node) = view.clone().try_cast::<Node3D>() else {
        return;
    };
    if zee {
        if let Ok(core) = view
            .get("_view")
            .try_to::<Gd<crate::zee_weapons::view::GSSimZeeView>>()
        {
            core.bind().apply(node, f);
        }
    } else if let Ok(mut aimer) = view
        .get("_aimer")
        .try_to::<Gd<crate::weapon_fx::aim::GSSimViewAim>>()
    {
        #[cfg(feature = "net_history")]
        let body = crate::view_frame::native(view).is_some_and(|frame| {
            crate::view_frame::GSSimViewModelFrame::scope_body_active(frame, node.clone())
        });
        #[cfg(not(feature = "net_history"))]
        let body = view.call("scope_body_active", &[]).booleanize();
        let ocular = if body {
            view.get("_ocular_row").to()
        } else {
            crate::any_dict::no_array()
        };
        aimer.bind_mut().apply(node, f, ocular);
    }
}

#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn fit_sight(
        art: Obj,
        weapon: Option<Model>,
        holder: Model,
        dressed: VarDictionary,
        near: f64,
        dot: f64,
        zee: bool,
    ) -> VarDictionary {
        fit(&art, weapon, holder, dressed, near, dot, zee).unwrap_or_default()
    }
    #[func]
    fn model_sight(mut view: Obj, art: Obj, zee: bool) {
        sight(&mut view, &art, zee)
    }
    #[func]
    fn model_sight_line(mut view: Obj, art: Obj) {
        line(&mut view, &art, false)
    }
    #[func]
    fn model_sight_cut(mut view: Obj, art: Obj) {
        cut(&mut view, &art, false)
    }
}
