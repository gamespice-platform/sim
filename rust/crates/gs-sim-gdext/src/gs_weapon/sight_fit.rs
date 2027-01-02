//! The sight line through a gun's own marks or its fitted optic, and the resulting aim hold.
use super::{ads, aw_sound, rig_hooks::GSSimRigHooks};
use crate::stock::Stock;
use godot::classes::{Camera3D, Script};
use godot::prelude::*;
type Obj = Gd<Object>;
type Model = Gd<Node3D>;
const AW: &str = "res://addons/fc_weapons/view/aw_sight_fit.gd";
const ZEE: &str = "res://addons/zee_weapons/view/zee_sight_fit.gd";
const OWN: &str = "res://addons/zee_weapons/view/zee_own_sight.gd";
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

fn own(
    weapon: &Model,
    holder: &Model,
    forward: Vector3,
    rear_t: f32,
    key: &GString,
    zee: bool,
) -> VarDictionary {
    let f = forward.normalized_or_zero();
    if f == Vector3::ZERO || f.y.abs() > 0.5 {
        return VarDictionary::new();
    }
    let Some(script) = script(if zee {
        OWN
    } else {
        "res://addons/fc_weapons/view/aw_own_sight.gd"
    }) else {
        return VarDictionary::new();
    };
    let mut cache = script.get("_cache").to::<VarDictionary>();
    let key = if key.is_empty() {
        GString::new()
    } else {
        GString::from(format!("{key}|{f}").as_str())
    };
    let value = cache.get(&key).map_or_else(
        || {
            #[cfg(feature = "present")]
            let found = crate::sight_mesh::GSSimSightMesh::new_gd()
                .bind()
                .own_sight(super::measure::points(weapon, holder), f);
            #[cfg(not(feature = "present"))]
            let found = if zee {
                VarDictionary::new()
            } else {
                script
                    .clone()
                    .call("_profile", vslice![weapon, holder, f])
                    .to::<VarDictionary>()
            };
            if !key.is_empty() {
                cache.set(&key, &found);
            }
            found
        },
        |row| row.to::<VarDictionary>(),
    );
    if value.is_empty() {
        return value;
    }
    let side = Vector3::UP.cross(f).normalized_or_zero();
    let at =
        side * value.at("s").to::<f64>() as f32 + Vector3::UP * value.at("y").to::<f64>() as f32;
    let front = value.at("front_t").to::<f64>() as f32;
    let back = value.at("back_t").to::<f64>() as f32;
    let rear = rear_t.min(front - 0.05);
    vdict! {"rear"=>at+f*rear,"front"=>at+f*front,"back"=>at+f*back,"kind"=>&value.at("kind"),"post"=>value.contains_key("post"),"own"=>true}
}
fn line_key(fit: &Gd<Script>, art: &Obj, weapon: &Model, holder: &Model, basis: Basis) -> GString {
    if !fit.get("line_cache").booleanize()
        || art.get("model_path").to::<GString>().is_empty()
        || !weapon.is_inside_tree()
        || !holder.is_inside_tree()
    {
        return GString::new();
    }
    let placed = super::aw_dress::relative(weapon, holder);
    let fields = [
        art.get("model_path"),
        art.get("model_forward"),
        placed.to_variant(),
        basis.to_variant(),
        art.get("aim_eye_relief"),
        art.get("aim_offset"),
        art.get("sight_own"),
        art.get("iron_sight"),
    ];
    GString::from(fields.map(|v| v.stringify().to_string()).join("|").as_str())
}
fn zee_key(weapon: &Model, holder: &Model, forward: Vector3) -> VarArray {
    let mut out = varray![forward];
    let mut pending = vec![weapon.clone().upcast::<Node>()];
    while let Some(node) = pending.pop() {
        pending.extend(node.get_children().iter_shared());
        let Ok(mesh) = node.try_cast::<godot::classes::MeshInstance3D>() else {
            continue;
        };
        let Some(resource) = mesh.get_mesh() else {
            continue;
        };
        out.push(&resource.to_variant());
        out.push(&super::aw_dress::relative(&mesh.clone().upcast(), holder).to_variant());
        for i in 0..resource.get_surface_count() {
            out.push(&mesh.get_active_material(i).to_variant());
        }
    }
    out
}
fn zee_measure(
    fit: &mut Gd<Script>,
    weapon: &Model,
    holder: &Model,
    forward: Vector3,
) -> VarDictionary {
    let key = zee_key(weapon, holder, forward);
    let mut cache = fit.get("_measured").to::<VarDictionary>();
    if let Some(value) = cache.get(&key) {
        return value.to::<VarDictionary>().duplicate_deep();
    }
    if fit.get("defer_measure").booleanize() && fit.get("sight_job").booleanize() {
        let mut job =
            super::measure::job::GSSimSightJob::start(weapon.clone().upcast(), holder, forward);
        job.bind_mut().step(0);
        fit.get("deferred")
            .to::<VarArray>()
            .push(&varray![&key, &job].to_variant());
        return VarDictionary::new();
    }
    let line = super::measure::line(weapon, holder, forward);
    cache.set(&key, &line);
    line.duplicate_deep()
}
fn dot(line: &VarDictionary, forward: Vector3, radius: f32) -> Model {
    use godot::classes::{MeshInstance3D, SphereMesh, StandardMaterial3D};
    let mut root = Node3D::new_alloc();
    root.set_name("OwnSight");
    let mut dot = MeshInstance3D::new_alloc();
    dot.set_name("SightDot");
    let mut sphere = SphereMesh::new_gd();
    sphere.set_radius(radius);
    sphere.set_height(radius * 2.);
    sphere.set_radial_segments(12);
    sphere.set_rings(6);
    dot.set_mesh(&sphere);
    let mut mat = StandardMaterial3D::new_gd();
    mat.set("shading_mode", &0i64.to_variant());
    mat.set("transparency", &1i64.to_variant());
    mat.set_albedo(Color::from_rgba(0.75, 1., 0.35, 0.0));
    dot.set_material_override(&mat);
    dot.set_position(
        line.at("front").to::<Vector3>()
            - forward.normalized_or_zero() * radius * 1.2
            - Vector3::UP * radius,
    );
    dot.set_visible(false);
    root.add_child(&dot);
    root
}
fn grow_window(weapon: &Model, holder: &Model, rear: Vector3, aim: Transform3D) {
    let Some(socket) = super::zee::dress::child(weapon, "socket_optic") else {
        return;
    };
    for found in socket
        .find_children_ex("*_glass")
        .type_("MeshInstance3D")
        .owned(false)
        .done()
        .iter_shared()
    {
        let Ok(glass) = found.try_cast::<godot::classes::MeshInstance3D>() else {
            continue;
        };
        let Some(mesh) = glass.get_mesh() else {
            continue;
        };
        let Some(parent) = glass
            .get_parent()
            .and_then(|node| node.try_cast::<Node3D>().ok())
        else {
            continue;
        };
        let mut part = glass.clone().upcast::<Node>();
        while let Some(p) = part.get_parent() {
            if p.instance_id() == socket.instance_id() {
                break;
            }
            part = p;
        }
        let Ok(mut node) = part.try_cast::<Node3D>() else {
            continue;
        };
        if !node.has_meta("aw_fitted_size") {
            let stock = node.get_transform();
            node.set_meta("aw_fitted_size", &stock.to_variant());
        }
        let fitted = node.get_meta("aw_fitted_size").to::<Transform3D>();
        node.set_transform(fitted);
        let seen = aim
            * super::aw_dress::relative(&parent, holder)
            * (glass.get_transform() * mesh.get_aabb());
        let half = seen.size.x.min(seen.size.y) * 0.5;
        let t = 1.7f32.to_radians().tan();
        let at = -(aim * rear).z;
        let grow = (t * at / (half - t * (-seen.center().z - at)).max(0.0001)).clamp(1., 2.2);
        let about = Transform3D::new(
            Basis::IDENTITY.scaled(Vector3::ONE * grow),
            rear * (1. - grow),
        );
        let up = super::aw_dress::relative(&node.clone().upcast(), holder)
            * node.get_transform().affine_inverse();
        let grown = up.affine_inverse() * about * up * node.get_transform();
        node.set_transform(grown);
        return;
    }
}
fn grow_dot(weapon: &Model, holder: &Model, aim: Transform3D) {
    let eye = aim.affine_inverse().origin;
    for found in weapon
        .find_children_ex("reticle")
        .type_("MeshInstance3D")
        .owned(false)
        .done()
        .iter_shared()
    {
        let Ok(mut dot) = found.try_cast::<godot::classes::MeshInstance3D>() else {
            continue;
        };
        let Some(mesh) = dot.get_mesh() else { continue };
        let Some(parent) = dot
            .get_parent()
            .and_then(|node| node.try_cast::<Node3D>().ok())
        else {
            continue;
        };
        let own = mesh.get_aabb();
        let box_ = super::aw_dress::relative(&parent, holder) * own;
        let seen = 2.0
            * (box_.size.x.min(box_.size.y) * 0.5 / box_.center().distance_to(eye).max(0.001))
                .atan()
                .to_degrees();
        let grow = (0.4 / seen.max(0.001)).clamp(1., 4.);
        let basis = Basis::IDENTITY.scaled(Vector3::new(grow, grow, 1.0));
        dot.set_transform(Transform3D::new(basis, own.center() - basis * own.center()));
    }
}

#[allow(clippy::too_many_arguments)] // Takes the values its script callers hold.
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
            let measured = zee_measure(fit, weapon, holder, forward);
            line.set(
                "back",
                &measured.get("back").unwrap_or_else(|| dressed.at("rear")),
            );
            line.extend_dictionary(dressed, true);
        } else if own {
            let relief = art.get("aim_eye_relief").to::<f64>() as f32;
            let rear = basis.inverse()
                * (Vector3::FORWARD * relief - art.get("aim_offset").to::<Vector3>());
            if art.get("sight_written").booleanize() {
                let measured = zee_measure(fit, weapon, holder, forward);
                line = vdict! {"rear"=>rear,"front"=>rear+forward.normalized_or_zero()*0.2,"back"=>&measured.get("back").unwrap_or_else(||rear.to_variant())};
            } else {
                line = self::own(
                    weapon,
                    holder,
                    forward,
                    rear.dot(forward.normalized_or_zero()),
                    &art.get("model_path").to(),
                    true,
                );
            }
        }
        if !line.is_empty() {
            return Some((line, false));
        }
        if !iron {
            return None;
        }
        return Some((zee_measure(fit, weapon, holder, forward), true));
    }
    let key = line_key(fit, art, weapon, holder, basis);
    let mut cache = fit.get("_lines").to::<VarDictionary>();
    let found = cache.get(&key).unwrap_or_else(|| {
        let mut line = super::measure::marked(weapon, holder, forward);
        if line.is_empty() && own {
            let rear = basis.inverse()
                * (Vector3::FORWARD * art.get("aim_eye_relief").to::<f64>() as f32
                    - art.get("aim_offset").to::<Vector3>());
            line = self::own(
                weapon,
                holder,
                forward,
                rear.dot(forward.normalized_or_zero()),
                &art.get("model_path").to(),
                false,
            );
        }
        let built = line.is_empty() && iron;
        if built {
            line = super::measure::line(weapon, holder, forward);
        }
        varray![&line, built].to_variant()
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
        let cut = crate::any_dict::element(&art.get("ads_cut"));
        if cut.contains_key("past") {
            back.z = back.z.min(
                cut.get("z")
                    .map_or(0.0, |v| crate::game_frame::float(&v) as f32),
            );
        }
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
        line = super::measure::ring(line, ring);
        sight = super::iron::build(&line, forward).to_variant();
    } else if dot > 0.0 && line.get("post").is_some_and(|v| v.booleanize()) {
        let radius = (relief + span) * dot.to_radians().tan() / scale;
        sight = self::dot(&line, forward, radius as f32).to_variant();
    }
    let aim = Transform3D::new(basis, Vector3::FORWARD * relief as f32 - basis * rear);
    if fitted {
        grow_window(&weapon, &holder, rear, aim);
        grow_dot(&weapon, &holder, aim);
    }
    Some(vdict! {"line"=>&line,"aim"=>aim,"sight"=>&sight})
}

pub(super) fn line(view: &mut Obj, art: &Obj, zee: bool) {
    if !zee && FIRST.own(view) & 2 != 0 {
        view.call("_fit_sight_line", vslice![*art]);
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
        let split = weapon.as_ref().and_then(|root| {
            super::stock_cut::split(
                &root.clone().upcast(),
                &crate::any_dict::element(&art.get("ads_cut")),
            )
        });
        view.set("_ads_stock", &split.to_variant());
        if view.get("_reveal").booleanize()
            && split.is_some()
            && let Some(root) = weapon.as_ref()
        {
            super::materials::reveal_caps(view, root.clone().upcast());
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
    if !zee && let Ok(sight) = result.at("sight").try_to::<Model>() {
        let mut rings = view.get("_rear_rings").to::<Array<Model>>();
        for name in ["Rear", "Front"] {
            if let Some(part) = sight
                .get_node_or_null(name)
                .and_then(|node| node.try_cast::<Node3D>().ok())
            {
                rings.push(&part);
            }
        }
    }
}

static AW_CUT: Stock = Stock::new(
    "aw_view_model.gd",
    &["_cut_roots", "_aim_target", "_place_sight"],
);
static ZEE_CUT: Stock = Stock::new("zee_view_model.gd", &["_aim_target"]);
static AW_RULES: Stock = Stock::new("aw_ads_rules.gd", &["red_dot_for", "sight_cut_for"]);
static ZEE_RULESET: Stock = Stock::new("zee_ads_rules.gd", &["red_dot_for", "sight_cut_for"]);
fn target(view: &mut Obj, art: &Obj, zee: bool) -> Transform3D {
    let changed = if zee {
        ZEE_CUT.own(view) != 0
    } else {
        AW_CUT.own(view) & 2 != 0
    };
    if changed {
        return view.call("_aim_target", &[]).to();
    }
    if !view.get("_sight_line").to::<VarDictionary>().is_empty() {
        return view.get("_sight_aim").to();
    }
    super::appearance::transform(art, "aim", zee)
}
fn degrees(roots: &VarArray, holder: &Model, aim: Transform3D) -> f64 {
    let inv = aim.affine_inverse();
    let axis = (inv.basis * Vector3::FORWARD).normalized_or_zero();
    for root in roots.iter_shared() {
        let Ok(root) = root.try_to::<Gd<Node>>() else {
            continue;
        };
        for found in root
            .find_children_ex("*_glass")
            .type_("MeshInstance3D")
            .owned(false)
            .done()
            .iter_shared()
        {
            let Ok(glass) = found.try_cast::<godot::classes::MeshInstance3D>() else {
                continue;
            };
            let Some(mesh) = glass.get_mesh() else {
                continue;
            };
            let bounds =
                super::aw_dress::relative(&glass.clone().upcast(), holder) * mesh.get_aabb();
            let away = (bounds.center() - inv.origin).dot(axis);
            if away > 0.0 {
                let mut widths = bounds.size.to_array();
                widths.sort_by(f32::total_cmp);
                return (widths[1] * 0.5 * 0.95 / away).atan().to_degrees() as f64;
            }
        }
    }
    0.7
}
fn red(rules: &mut Obj, id: &StringName, zee: bool) -> VarDictionary {
    let hooks = if zee { &ZEE_RULESET } else { &AW_RULES };
    if !hooks.extends(rules) || hooks.own(rules) & 1 != 0 {
        return rules.call("red_dot_for", vslice![*id]).to();
    }
    let value = |key: &str| ads::rule(rules, id, key);
    let colour = Color::from_html(&value("red_dot_color").stringify()).unwrap_or(Color::WHITE);
    let mut row = vdict! {"window"=>&value("red_dot_window"),"size"=>&value("red_dot_size"),"brightness"=>&value("red_dot_brightness"),"color"=>colour,"on"=>value("red_dot").booleanize()};
    if !zee {
        row.set("hip", value("red_dot_hip").booleanize());
    }
    row
}
/// The hole along the aim hold: its cone, the red dot's row, and whether a red dot is drawn in it.
fn opening(
    art: &Obj,
    rules: Option<Obj>,
    roots: &VarArray,
    holder: &Model,
    aim: Transform3D,
    line: &VarDictionary,
    zee: bool,
) -> Option<(VarDictionary, VarDictionary, bool)> {
    let fitted = !zee && line.get("fitted").is_some_and(|v| v.booleanize());
    if !art.get("aim_enabled").booleanize() || art.get("aim_scoped").booleanize() && !fitted {
        return None;
    }
    let weapon = roots.get(0)?.try_to::<Gd<Node>>().ok()?;
    let id = art.get("id").to::<StringName>();
    let default = rules.is_none();
    let mut rules = rules.or_else(|| {
        script(if zee { ZEE_RULES } else { RULES })?
            .call("new", &[])
            .try_to()
            .ok()
    })?;
    let mut red = red(&mut rules, &id, zee);
    let is_red = art.get("sight_red_dot").booleanize() || red.at("on").booleanize();
    let marks = line.get("marked").is_some_and(|v| v.booleanize());
    let post = line.get("post").is_some_and(|v| v.booleanize()) || !zee && marks;
    let hooks = if zee { &ZEE_RULESET } else { &AW_RULES };
    let mut angle = if default {
        script(if zee { ZEE_RULES } else { RULES })
            .and_then(|s| aw_sound::table(&s, "SPECS").get("sight_cut"))
            .and_then(|v| crate::any_dict::element(&v).get("default"))
            .map_or(0.0, |v| v.to())
    } else if hooks.own(&rules) & 2 != 0 {
        rules.call("sight_cut_for", vslice![id]).to()
    } else {
        crate::game_frame::float(&ads::rule(&rules, &id, "sight_cut"))
    };
    if fitted {
        if angle > 0.0 {
            angle = degrees(roots, holder, aim);
        }
    } else if is_red {
        angle = crate::game_frame::float(&red.at("window"));
        if zee {
            let limit = art.get("sight_window").to::<f64>();
            if limit > 0.0 {
                angle = angle.min(limit);
                red.set("window", angle);
            }
        }
    } else if !zee && (marks || line.get("own").is_some_and(|v| v.booleanize())) {
        let override_ = crate::game_frame::float(&ads::rule(&rules, &id, "iron_cut"));
        if override_ >= 0.0 {
            angle = override_;
        }
    }
    let through = is_red || fitted;
    let front = if post && !through {
        line.get("front").and_then(|v| v.try_to().ok())
    } else {
        None
    };
    let mut cone = super::cut::cone(aim, angle, front, zee);
    if cone.is_empty() {
        return None;
    }
    if !zee && marks && !through {
        let past = crate::game_frame::float(&ads::rule(&rules, &id, "iron_cut_past"));
        if past >= 0.0 {
            let axis = cone.at("axis").to::<Vector3>();
            let start = (line.at("rear").to::<Vector3>() - cone.at("eye").to::<Vector3>()).dot(axis)
                as f64
                + past;
            cone.set("start", start);
        }
    }
    if !through {
        cone = super::cut::front(cone, &weapon, holder, 0.55);
    }
    let dot = is_red && !fitted;
    cone.set("red", dot);
    Some((cone, red, dot))
}
fn aperture(
    art: &Obj,
    rules: Option<Obj>,
    roots: &VarArray,
    holder: &Model,
    aim: Transform3D,
    line: &VarDictionary,
    zee: bool,
) -> Option<Model> {
    let (cone, red, dot) = opening(art, rules, roots, holder, aim, line, zee)?;
    let done = super::cut::apply(roots, holder, &cone, zee);
    if !dot {
        return None;
    }
    let depth = if done.at("removed").to::<i64>() > 0 {
        done.at("far").to::<f64>()
    } else {
        art.get("aim_eye_relief").to::<f64>() / art.get("view_scale").to::<f64>().max(0.01)
    };
    Some(super::red::build(&cone, depth, &red, zee))
}

pub(super) fn cut(view: &mut Obj, art: &Obj, zee: bool) {
    if !zee && FIRST.own(view) & 4 != 0 {
        view.call("_cut_sight", vslice![*art]);
        return;
    }
    let Ok(holder) = view.get("_holder").try_to::<Model>() else {
        return;
    };
    let dressed = crate::any_dict::element(&view.get("_dressed"));
    let roots = if !zee && AW_CUT.own(view) & 1 != 0 {
        view.call("_cut_roots", &[]).to()
    } else {
        super::cut::roots(view.get("_weapon").try_to().ok(), &dressed, zee)
    };
    let target = target(view, art, zee);
    let line = crate::any_dict::element(&view.get("_sight_line"));
    let red = aperture(
        art,
        view.get("ads_rules").try_to().ok(),
        &roots,
        &holder,
        target,
        &line,
        zee,
    )
    .to_variant();
    if !zee && AW_CUT.own(view) & 4 != 0 {
        view.call("_place_sight", &[red]);
        return;
    }
    if !zee {
        view.set("_sight_plugs", &super::cut::plugs(&roots).to_variant());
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
        super::materials::on_top(view, sight.upcast(), zee);
    }
}

pub(super) fn sight(view: &mut Obj, art: &Obj, zee: bool) {
    let stock = if zee { &SECOND } else { &FIRST };
    if !stock.extends(view) || stock.own(view) & 1 != 0 {
        view.call("_fit_sight", vslice![*art]);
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
        view.call("_apply_aim", vslice![f]);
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
    fn sight_own(
        weapon: Model,
        holder: Model,
        forward: Vector3,
        rear: f64,
        key: GString,
        zee: bool,
    ) -> VarDictionary {
        own(&weapon, &holder, forward, rear as f32, &key, zee)
    }
    #[func]
    fn sight_dot(line: VarDictionary, forward: Vector3, radius: f64) -> Model {
        dot(&line, forward, radius as f32)
    }
    #[func]
    fn sight_window(weapon: Model, holder: Model, rear: Vector3, aim: Transform3D) {
        grow_window(&weapon, &holder, rear, aim)
    }
    #[func]
    fn sight_reticle(weapon: Model, holder: Model, aim: Transform3D) {
        grow_dot(&weapon, &holder, aim)
    }
    #[func]
    fn sight_key(art: Obj, weapon: Model, holder: Model, basis: Basis) -> GString {
        script(AW).map_or_else(GString::new, |fit| {
            line_key(&fit, &art, &weapon, &holder, basis)
        })
    }
    #[func]
    fn sight_zee_key(weapon: Model, holder: Model, forward: Vector3) -> VarArray {
        zee_key(&weapon, &holder, forward)
    }
    #[func]
    fn sight_zee_measure(weapon: Model, holder: Model, forward: Vector3) -> VarDictionary {
        script(ZEE).map_or_else(VarDictionary::new, |mut fit| {
            zee_measure(&mut fit, &weapon, &holder, forward)
        })
    }
    #[func]
    fn sight_aperture(
        art: Option<Obj>,
        rules: Option<Obj>,
        roots: VarArray,
        holder: Model,
        aim: Transform3D,
        line: VarDictionary,
        zee: bool,
    ) -> Option<Model> {
        aperture(&art?, rules, &roots, &holder, aim, &line, zee)
    }
    /// The cone `sight_aperture` cuts, or an empty dictionary when it cuts nothing.
    #[func]
    fn sight_cone_for(
        art: Option<Obj>,
        rules: Option<Obj>,
        roots: VarArray,
        holder: Model,
        aim: Transform3D,
        line: VarDictionary,
        zee: bool,
    ) -> VarDictionary {
        art.and_then(|art| opening(&art, rules, &roots, &holder, aim, &line, zee))
            .map_or_else(VarDictionary::new, |(cone, _, _)| cone)
    }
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
        let _entered = crate::stock::entered(&view, "_fit_sight");
        sight(&mut view, &art, zee)
    }
    #[func]
    fn model_sight_line(mut view: Obj, art: Obj) {
        let _entered = crate::stock::entered(&view, "_fit_sight_line");
        line(&mut view, &art, false)
    }
    #[func]
    fn model_sight_cut(mut view: Obj, art: Obj) {
        let _entered = crate::stock::entered(&view, "_cut_sight");
        cut(&mut view, &art, false)
    }
}
