//! Arena models' completed fittings, sockets and sight geometry.
pub(super) mod art;
pub(crate) mod models;
use super::{aw_sound, fitting, rig_hooks::GSSimRigHooks, zee::dress};
use crate::stock::Stock;
use godot::classes::Script;
use godot::prelude::*;
type Model = Gd<Node3D>;
type Obj = Gd<Object>;
const ART: &str = "res://addons/fc_weapons/art/aw_attachment_art.gd";
const SOCKETS: &str = "res://addons/fc_weapons/art/aw_attachment_sockets.gd";
static VIEW: Stock = Stock::new(
    "aw_view_model.gd",
    &["set_fitting", "_dress", "_fitting_key", "_measure_muzzle"],
);
static WORLD: Stock = Stock::new(
    "aw_world_model_carry.gd",
    &["set_fitting", "_show_scope_housing", "_foregrip_point"],
);
static PROPS: Stock = Stock::new("aw_reload_props.gd", &["restore_own", "use_own"]);
static FIT: Stock = Stock::new("gs_weapon_fitting.gd", &["key", "duplicate_fitting"]);
fn script(path: &str) -> Option<Gd<Script>> {
    godot::tools::try_load::<Script>(path).ok()
}
pub(crate) fn entry(id: &StringName) -> VarDictionary {
    let Some(art) = script(ART) else {
        return VarDictionary::new();
    };
    for source in art
        .get("_sources")
        .to::<VarDictionary>()
        .values_array()
        .iter_shared()
    {
        if let Ok(source) = source.try_to::<Callable>()
            && source.is_valid()
        {
            let row = art::registered(&source, id);
            if !row.is_empty() {
                return row;
            }
        }
    }
    VarDictionary::new()
}

fn sockets(weapon: &Model) -> VarDictionary {
    let Some(script) = script(SOCKETS) else {
        return VarDictionary::new();
    };
    let file = weapon.get_scene_file_path().to_string();
    let name = file.rsplit('/').next().unwrap_or_default();
    let key = StringName::from(name.rsplit_once('.').map_or(name, |(stem, _)| stem));
    aw_sound::table(&script, "SOCKETS")
        .get(&key)
        .map_or_else(VarDictionary::new, |row| crate::any_dict::element(&row))
}

pub(super) fn relative(node: &Model, root: &Model) -> Transform3D {
    let mut xf = Transform3D::IDENTITY;
    let mut at = Some(node.clone().upcast::<Node>());
    while let Some(node) = at {
        if node.instance_id() == root.instance_id() {
            break;
        }
        if let Ok(part) = node.clone().try_cast::<Node3D>() {
            xf = part.get_transform() * xf;
        }
        at = node.get_parent();
    }
    xf
}

fn ensure(weapon: &Model, row: &VarDictionary) {
    for mount in [
        "optic",
        "canted",
        "muzzle",
        "barrel",
        "underbarrel",
        "side",
        "magazine",
        "stock",
        "grip",
        "ammo",
        "warhead",
    ] {
        let Some(at) = row.get(mount).and_then(|v| v.try_to::<Vector3>().ok()) else {
            continue;
        };
        let name = format!("socket_{mount}");
        if dress::child(weapon, &name).is_some() {
            continue;
        }
        let tilt = row
            .get(format!("{mount}_tilt"))
            .map_or(0.0, |v| v.to::<f64>().to_radians() as f32);
        let mut transform = Transform3D::new(Basis::from_axis_angle(Vector3::RIGHT, tilt), at);
        let mut parent = weapon.clone();
        if mount == "magazine"
            && let Some(mag) = row
                .get("mag")
                .and_then(|key| dress::child(weapon, &key.stringify().to_string()))
        {
            transform = relative(&mag, weapon).affine_inverse() * transform;
            parent = mag;
        }
        let mut socket = Node3D::new_alloc();
        socket.set_name(&name);
        parent.add_child(&socket);
        socket.set_transform(transform);
    }
}

fn scale(mount: &str, row: &VarDictionary, part: &VarDictionary) -> Vector3 {
    let num = |key: &str, base: f32| row.get(key).map_or(base, |v| v.to::<f64>() as f32);
    let dim = |key: &str, base: Vector2| row.get(key).map_or(base, |v| v.to::<Vector2>()) / base;
    let optic = num("optic_scale", 1.0);
    match mount {
        "optic" | "canted" => {
            Vector3::ONE
                * if part
                    .get("aim")
                    .is_some_and(|v| v.stringify().to_string() == "scoped")
                {
                    num("scope_scale", optic)
                } else {
                    optic
                }
        }
        "side" => Vector3::ONE * num("side_scale", optic.min(1.0)),
        "magazine" if !part.get("true_size").is_some_and(|v| v.booleanize()) => {
            let size = dim("mag_size", Vector2::new(0.030, 0.034));
            Vector3::new(size.x, 1.0, size.y)
        }
        "grip" => {
            let size = dim("grip_size", Vector2::new(0.030, 0.048));
            Vector3::new(size.x, 1.0, size.y)
        }
        "stock" => {
            let size = dim("stock_size", Vector2::new(0.036, 0.045));
            Vector3::new(size.x.clamp(0.7, 1.5), size.y.clamp(0.7, 1.5), 1.0)
        }
        "barrel" => {
            let fit = row
                .get("barrel_fit")
                .map_or(Vector3::new(0.01, 0.2, 0.2), |v| v.to::<Vector3>());
            let whole = part.get("whole_barrel").is_some_and(|v| v.booleanize());
            let width = if whole {
                (fit.x / 0.0116).max(1.0)
            } else {
                fit.x / 0.01
            };
            Vector3::new(width, width, (if whole { fit.z } else { fit.y }) / 0.2)
        }
        _ => Vector3::ONE,
    }
}

fn socket(weapon: &Model, mount: &StringName, axis: Vector3) -> Option<Model> {
    let found = dress::socket(weapon, mount);
    if found.is_some() || *mount != "canted" {
        return found;
    }
    let optic = dress::child(weapon, "socket_optic")?;
    let mut parent = optic.get_parent()?;
    let mut node = Node3D::new_alloc();
    node.set_name("socket_canted");
    parent.add_child(&node);
    node.set_transform(Transform3D::new(
        Basis::from_axis_angle(axis, std::f32::consts::FRAC_PI_4),
        optic.get_position() + axis.cross(Vector3::UP) * 0.03,
    ));
    Some(node)
}

fn hide(
    weapon: &Model,
    part: &Model,
    entry: &VarDictionary,
    hidden: &mut VarArray,
    mount: &str,
    state: &mut VarDictionary,
) {
    for key in ["hides", "replaces"] {
        let Some(names) = entry.get(key) else {
            continue;
        };
        for name in crate::any_dict::array(names.to()).iter_shared() {
            let Some(mut old) = dress::child(weapon, &name.stringify().to_string()) else {
                continue;
            };
            old.set_visible(false);
            hidden.push(&old.to_variant());
            if key == "replaces" {
                state.set("replaced", true);
            } else if mount == "magazine" {
                state.set("magazine", part);
            }
        }
    }
}

fn line(
    weapon: &Model,
    part: &Model,
    axis: Vector3,
    mount: &str,
    entry: &VarDictionary,
    state: &mut VarDictionary,
) {
    let aim = entry
        .get("aim")
        .map_or_else(StringName::default, |v| v.to());
    let scoped = aim == "scoped";
    let zoom = entry.get("zoom").map_or(0.0, |v| v.to::<f64>());
    if mount == "optic"
        && let Some(levels) = entry.get("zooms")
    {
        state.set("zooms", &levels);
    }
    if mount == "canted" {
        state.set("canted", &vdict! {"zoom"=>zoom});
    }
    if aim.is_empty() {
        return;
    }
    let Some(glass) = part
        .find_children_ex("*_glass")
        .type_("MeshInstance3D")
        .owned(false)
        .done()
        .get(0)
        .and_then(|n| n.try_cast::<Node3D>().ok())
    else {
        return;
    };
    let box_ = dress::bounds(&glass, weapon);
    let middle = box_.position + box_.size * 0.5;
    let centre = middle - axis * middle.dot(axis);
    let (near, far) = dress::ends(box_, axis);
    let rear = centre + axis * near;
    let line = vdict! {"rear"=>rear,"front"=>centre+axis*far,"scoped"=>scoped && mount!="canted"};
    if mount == "canted" {
        state.at("canted").to::<VarDictionary>().set("line", &line);
        return;
    }
    state.set("line", &line);
    state.set("scoped", scoped);
    state.set("zoom", zoom);
    if scoped {
        let span = box_.size - (box_.size * axis).abs();
        let radius = [(axis.x, span.x), (axis.y, span.y), (axis.z, span.z)]
            .into_iter()
            .filter(|(a, _)| a.abs() < 0.5)
            .map(|(_, v)| v)
            .fold(f32::INFINITY, f32::min);
        state.set(
            "ocular",
            &varray![rear.x, rear.y, rear.z, (radius * 0.5).max(0.006)],
        );
    }
}

fn decorate(part: &mut Model, row: &VarDictionary) {
    super::optic::decorate(part, row);
    if let Some(beam) = row.get("beam").and_then(|v| v.try_to::<Vector3>().ok())
        && let Some(laser) = crate::weapon_fx::laser::GSSimLaserSight::create(beam)
    {
        part.add_child(&laser);
    }
}

pub(super) fn apply(
    weapon: Option<Model>,
    fit: Option<Obj>,
    forward: Vector3,
    before: VarDictionary,
) -> VarDictionary {
    dress::clear(&before);
    let mut parts = VarArray::new();
    let mut hidden = VarArray::new();
    let mut state = vdict! {"parts"=>&parts,"hidden"=>&hidden,"magazine"=>&Variant::nil(),"reach"=>0.0,"scoped"=>false,"zoom"=>0.0,"line"=>&VarDictionary::new(),"replaced"=>false,"ocular"=>&VarArray::new()};
    let (Some(weapon), Some(fit)) = (weapon, fit) else {
        return state;
    };
    let row = sockets(&weapon);
    ensure(&weapon, &row);
    let axis = forward.normalized_or_zero();
    let mounted = dress::mounted(&fit);
    let covered = dress::child(&weapon, "socket_barrel").is_some()
        && mounted.iter().any(|(mount, id)| {
            *mount == "barrel"
                && entry(id)
                    .get("whole_barrel")
                    .is_some_and(|v| v.booleanize())
        });
    for (mount, id) in mounted {
        if mount == "muzzle" && covered {
            continue;
        }
        // A copy: a registered source may hand out its own stored row, and this gun's `replaces` is added below.
        let mut data = entry(&id).duplicate_shallow();
        if mount == "canted" && !data.is_empty() {
            state.set(
                "canted",
                &vdict! {"zoom"=>data.get("zoom").map_or(0.0,|v|v.to::<f64>())},
            );
        }
        let Some(mut socket) = socket(&weapon, &mount, axis) else {
            continue;
        };
        let Some(path) = data.get("path") else {
            continue;
        };
        let Some(mut part) = super::mount::merged(&path, false) else {
            continue;
        };
        socket.add_child(&part);
        let mut offset = part.get_position();
        offset.y += data.get("overlap").map_or(0.0, |v| v.to::<f64>() as f32);
        part.set_position(offset);
        let slot = mount.to_string();
        if matches!(
            slot.as_str(),
            "optic" | "canted" | "stock" | "side" | "grip" | "barrel" | "magazine"
        ) && !(slot == "magazine" && data.get("true_size").is_some_and(|v| v.booleanize()))
        {
            part.set_scale(scale(&slot, &row, &data));
        }
        parts.push(&part.to_variant());
        decorate(&mut part, &data);
        if mount == "optic"
            && let Some(replaces) = row.get("replaces")
        {
            data.set("replaces", &replaces);
        }
        hide(&weapon, &part, &data, &mut hidden, &slot, &mut state);
        if mount == "muzzle" || data.get("whole_barrel").is_some_and(|v| v.booleanize()) {
            state.set("reach", dress::ends(dress::bounds(&part, &weapon), axis).1);
        }
        line(&weapon, &part, axis, &slot, &data, &mut state);
    }
    state
}

fn key(fit: Option<&Obj>) -> GString {
    let Some(fit) = fit else {
        return GString::new();
    };
    if !FIT.extends(fit) || FIT.own(fit) & 1 != 0 {
        return fit.clone().call("key", &[]).to();
    }
    let text = dress::mounted(fit)
        .into_iter()
        .map(|(mount, id)| format!("{mount}={id}"))
        .collect::<Vec<_>>()
        .join(",");
    GString::from(&text)
}

pub(crate) fn set(model: &mut Obj, fit: Option<Obj>, world: bool) {
    let hook = if world { &WORLD } else { &VIEW };
    if !hook.extends(model) || hook.own(model) & 1 != 0 {
        model.call("set_fitting", vslice![fit]);
        return;
    }
    stock(model, fit, world)
}

fn stock(model: &mut Obj, fit: Option<Obj>, world: bool) {
    let fit = fit.and_then(|mut fit| {
        if !FIT.extends(&fit) || FIT.own(&fit) & 2 != 0 {
            return fit.call("duplicate_fitting", &[]).try_to().ok();
        }
        fitting::duplicate(&fit, &fit.get("_fitted").to())
    });
    model.set("_fitting", &fit.to_variant());
    let (Ok(weapon), Ok(art)) = (
        model.get("_weapon").try_to::<Model>(),
        model.get("_art").try_to::<Obj>(),
    ) else {
        return;
    };
    let forward = art.get("model_forward").to::<Vector3>();
    if world {
        let state = apply(
            Some(weapon.clone()),
            fit.clone(),
            forward,
            model.get("_dressed").to(),
        );
        model.set("_dressed", &state.to_variant());
        if let Ok(mut gun) = model.clone().try_cast::<Node3D>() {
            crate::aw_world_ticks::lost(&mut gun);
        }
        if let Ok(mut gun) = model.clone().try_cast::<Node3D>() {
            super::aw_build::shadows(&mut gun);
        }
        super::mount::show(model, true);
        super::mount::lift(model);
        let point = if fit.as_ref().is_some_and(|f| {
            f.get("_fitted")
                .to::<VarDictionary>()
                .contains_key(&StringName::from("underbarrel"))
        }) && let Some(socket) = dress::child(&weapon, "socket_underbarrel")
            && let Ok(holder) = model.get("_holder").try_to::<Model>()
        {
            let box_ = dress::bounds(&socket, &holder);
            if box_.size != Vector3::ZERO {
                box_.position + box_.size * 0.5
            } else {
                Vector3::INF
            }
        } else {
            Vector3::INF
        };
        if let Ok(mut gun) = model.clone().try_cast::<Node3D>() {
            let point = if point.is_finite() {
                point
            } else {
                super::aw_build::support_point(&mut gun, &art)
            };
            if model.get("_support_local") != point.to_variant() {
                super::aw_build::support(&mut gun, &art, point);
            }
        }
        return;
    }
    let own = VIEW.own(model);
    let current: GString = if own & 4 != 0 {
        model.call("_fitting_key", &[]).to()
    } else {
        key(fit.as_ref())
    };
    if model.get("_worn_key") == current.to_variant() {
        return;
    }
    if super::hand_cache::key(model, &art).to_variant() != model.get("_build_key") {
        model.set("_build_key", &GString::new().to_variant());
    }
    if own & 2 != 0 {
        model.call("_dress", &[]);
    } else {
        let mut props = model.get("_props").try_to::<Obj>().ok();
        if let Some(props) = props.as_mut() {
            if PROPS.own(props) & 1 != 0 {
                props.call("restore_own", &[]);
            } else if let Ok(mut own) = props.get("_own").try_to::<Model>()
                && own.is_instance_valid()
            {
                own.set_transform(props.get("_own_local").to());
                own.set_visible(true);
            }
        }
        let state = apply(Some(weapon), fit, forward, model.get("_dressed").to());
        model.set("_dressed", &state.to_variant());
        if let Some(props) = props.as_mut() {
            let mag = model
                .clone()
                .try_cast::<Node3D>()
                .ok()
                .and_then(|mut view| crate::reload_seq::own_magazine(&mut view));
            let rest = mag
                .as_ref()
                .and_then(|own| {
                    model
                        .get("_holder")
                        .try_to::<Model>()
                        .ok()
                        .map(|holder| relative(own, &holder))
                })
                .unwrap_or(Transform3D::IDENTITY);
            if PROPS.own(props) & 2 != 0 {
                props.call("use_own", vslice![mag, rest]);
            } else {
                props.set("_own", &mag.to_variant());
                if let Some(own) = mag {
                    let centre = dress::bounds(&own, &own).center();
                    props.set("_own_local", &own.get_transform().to_variant());
                    props.set("_own_centre", &centre.to_variant());
                    props.set(
                        "_own_seat",
                        &Transform3D::new(rest.basis, rest.basis * (-centre)).to_variant(),
                    );
                }
            }
        }
        model.set("_worn_key", &current.to_variant());
        super::hand_setup::forget(model);
        for part in state.at("parts").to::<VarArray>().iter_shared() {
            if let Ok(node) = part.try_to::<Gd<Node>>() {
                super::materials::on_top(model, node, false);
            }
        }
        super::mount::show(model, false);
    }
    let muzzle: Vector3 = if own & 8 != 0 {
        model.call("_measure_muzzle", vslice![art]).to()
    } else {
        measure(model, &art)
    };
    model.set("_muzzle", &muzzle.to_variant());
    if let Ok(mut sight) = model.get("_sight").try_to::<Model>() {
        sight.queue_free();
        model.set("_sight", &Variant::nil());
    }
    super::sight_fit::sight(model, &art, false);
    let aim = model.get("_aim_fraction").to::<f64>().clamp(0., 1.);
    super::sight_fit::aim(model, aim * aim * (3. - 2. * aim), false);
}

pub(super) fn muzzle_reach(art: &Obj, fit: &Obj) -> f64 {
    let Some((_, id)) = dress::mounted(fit)
        .into_iter()
        .find(|(slot, _)| *slot == "muzzle")
    else {
        return 0.0;
    };
    let Some(path) = entry(&id).get("path") else {
        return 0.0;
    };
    reach_of(art, &path.stringify())
}
fn reach_of(art: &Obj, path: &GString) -> f64 {
    if path.is_empty() {
        return 0.0;
    }
    let model = art.get("model_path").to::<GString>();
    let forward = art.get("model_forward").to::<Vector3>();
    let key = GString::from(format!("{model}|{path}|{forward}").as_str());
    let Some(class) = script("res://addons/fc_weapons/view/aw_attachment_dress.gd") else {
        return 0.0;
    };
    let mut cache = class.get("_reach_cache").to::<VarDictionary>();
    if let Some(hit) = cache.get(&key) {
        return hit.to();
    }
    let bare = model
        .to_string()
        .starts_with("res://addons/fc_weapons/assets/");
    let reach = measure_reach(&model, path, forward, bare);
    if let Some(value) = reach {
        cache.set(&key, value);
    }
    reach.unwrap_or_default()
}
/// How far the attachment at `path` stands past the model's muzzle. `bare` reads the sockets from their table alone,
/// without loading the model. None when a model is missing.
fn measure_reach(model: &GString, path: &GString, forward: Vector3, bare: bool) -> Option<f64> {
    let weapon = if bare {
        let mut root = Node3D::new_alloc();
        root.set("scene_file_path", &model.to_variant());
        root
    } else {
        super::model_cache::instance(&model.to_variant(), false)?
    };
    ensure(&weapon, &sockets(&weapon));
    let reach = if let Some(mut socket) = dress::child(&weapon, "socket_muzzle") {
        super::model_cache::instance(&path.to_variant(), false).map(|part| {
            socket.add_child(&part);
            f64::from(dress::ends(dress::bounds(&part, &weapon), forward.normalized_or_zero()).1)
        })
    } else {
        Some(0.0)
    };
    weapon.free();
    reach
}
pub(super) fn measure(model: &Obj, art: &Obj) -> Vector3 {
    let socket = art.get("muzzle_socket").to::<Vector3>();
    if socket.is_finite() {
        return socket;
    }
    let forward = art.get("model_forward").to::<Vector3>();
    let mut distance = art.get("muzzle_distance").to::<f64>();
    if distance <= 0.0 {
        distance = super::model_cache::distance(&art.get("model_path"), forward, false);
    }
    let reach = model
        .get("_dressed")
        .to::<VarDictionary>()
        .get("reach")
        .map_or(0.0, |v| v.to::<f64>());
    forward.normalized_or_zero() * distance.max(reach) as f32
        + art.get("muzzle_offset").to::<Vector3>()
}

#[godot_api(secondary)]
impl GSSimRigHooks {
    /// An attachment's reach measured now, past the cache; `by_row` takes the sockets from the table, not the model.
    #[func]
    fn reach_measured(art: Obj, path: GString, by_row: bool) -> f64 {
        measure_reach(
            &art.get("model_path").to(),
            &path,
            art.get("model_forward").to(),
            by_row,
        )
        .unwrap_or_default()
    }

    #[func]
    fn arena_attachment(id: StringName) -> VarDictionary {
        script("res://addons/fc_weapons/content/aw_attachment_pack.gd")
            .map_or_else(VarDictionary::new, |source| art::arena(&source, &id))
    }

    #[func]
    fn zee_attachment(id: StringName) -> VarDictionary {
        art::zee(&id)
    }

    #[func]
    fn modern_attachment(id: StringName) -> VarDictionary {
        art::modern(&id)
    }

    #[func]
    fn aw_dress(
        weapon: Option<Model>,
        fit: Option<Obj>,
        forward: Vector3,
        before: VarDictionary,
    ) -> VarDictionary {
        apply(weapon, fit, forward, before)
    }
    #[func]
    fn aw_fitting(mut model: Obj, fit: Option<Obj>, world: bool) {
        stock(&mut model, fit, world)
    }
    #[func]
    fn muzzle_reach(art: Option<Obj>, fit: Option<Obj>) -> f64 {
        art.zip(fit)
            .map_or(0.0, |(art, fit)| muzzle_reach(&art, &fit))
    }
    #[func]
    fn reach_of_part(art: Obj, path: GString) -> f64 {
        reach_of(&art, &path)
    }
    #[func]
    fn aw_measure_muzzle(model: Obj, art: Obj) -> Vector3 {
        measure(&model, &art)
    }
}
