//! Fit the hand around the weapon's measured handle and the grenade's curved body.
use super::GSSimViewFollow;
use super::{dict, float, object};
use crate::stock::Stock;
use godot::classes::{Geometry2D, Node3D};
use godot::prelude::*;
type Obj = Gd<Object>;
static MODEL: Stock = Stock::new(
    "aw_view_model_core.gd",
    &["art_hand_grip", "art_clear_box"],
);
static HAND: Stock = Stock::new("gs_player_view_arms_state.gd", &["hand_life_size"]);
const INDEX: Vector3 = Vector3::new(0.042, 0.025, 0.021);
fn tooth(name: &str) -> StringName {
    StringName::from(name)
}
pub(super) fn art(model: &mut Obj) -> VarDictionary {
    if !MODEL.extends(model) || MODEL.own(model) & 1 != 0 {
        return crate::any_dict::element(&model.call("art_hand_grip", &[]));
    }
    stock_art(model)
}
/// The weapon's `hand_grip` row with the pose, the world way the drawn gun points and the handle's half width.
fn stock_art(model: &Obj) -> VarDictionary {
    let (Some(art), Some(gun)) = (object(model, "_art"), super::node3(model, "_weapon")) else {
        return VarDictionary::new();
    };
    let mut out = crate::any_dict::element(&art.get("hand_grip")).duplicate_shallow();
    let b = gun.get_global_basis().orthonormalized();
    let pose = art.get("pose").to::<StringName>();
    let radius = model.get(if pose == "thrown" {
        "_fore_radius"
    } else {
        "_grip_radius"
    });
    let mut axis = art.get("hand_axis").to::<Vector3>();
    if axis.length() <= 0.001 {
        axis = art.get("model_forward").to();
    }
    let axis = axis.normalized_or_zero();
    out.set("pose", &pose);
    out.set("radius", &radius);
    out.set("forward", (b * axis).normalized_or_zero());
    let mut up = b.col_b();
    if pose == "melee" {
        let back = Vector3::FORWARD - axis * Vector3::FORWARD.dot(axis);
        up = if back.length() > 0.001 {
            (b * back).normalized_or_zero()
        } else {
            -b.col_c()
        };
    }
    out.set("up", up);
    out
}
pub(super) fn box_of(model: &mut Obj) -> Aabb {
    if !MODEL.extends(model) || MODEL.own(model) & 2 != 0 {
        return model
            .call("art_clear_box", &[])
            .try_to()
            .unwrap_or_default();
    }
    object(model, "_art")
        .and_then(|art| art.get("clear_box").try_to().ok())
        .unwrap_or_default()
}
fn life(rig: &Obj) -> f64 {
    if !HAND.extends(rig) || HAND.own(rig) != 0 {
        return rig.clone().call("hand_life_size", &[]).to();
    }
    float(rig, "held_scale") * float(rig, "hand_size") * float(rig, "hand_scale") / 0.5
}
fn trigger(curl: &Obj, angles: Vector3, out: f32) -> Vector3 {
    let first = angles.x.min(float(curl, "trigger_first") as f32);
    let mut hook = float(curl, "trigger_hook") as f32;
    let target = out + float(curl, "trigger_past") as f32;
    while hook > 40.0 {
        let tip = INDEX.x * first.to_radians().sin()
            + INDEX.y * (first + hook).to_radians().sin()
            + INDEX.z * (first + hook * 1.5).to_radians().sin();
        if tip <= target {
            break;
        }
        hook -= 2.0;
    }
    Vector3::new(first, hook, hook * 0.5)
}
fn bend(curl: &Obj, lengths: Vector2, out: f32) -> Vector3 {
    let mut first = float(curl, "first_most") as f32;
    let least = float(curl, "first_least") as f32;
    let second = float(curl, "second_most") as f32;
    while first >= least {
        let across = (out - lengths.x * first.to_radians().sin()) / lengths.y;
        let angle = 180.0 - across.clamp(-1.0, 1.0).asin().to_degrees();
        if across.abs() <= 0.97 && angle - first <= second {
            return Vector3::new(first, angle - first, (185.0 - angle).clamp(4.0, 70.0));
        }
        first -= 2.0;
    }
    Vector3::new(80., 10., 70.)
}
fn around(up: f32, lengths: Vector3, centre: Vector2, reach: f32) -> Vector3 {
    let mut at = Vector2::new(up, 0.0);
    let mut turned = 0.0f32;
    let mut out = [0.0; 3];
    let mut geo = Geometry2D::singleton();
    for (i, length) in lengths.to_array().into_iter().enumerate() {
        let mut angle = 100.0f32;
        let mut to = at;
        while angle >= 0.0 {
            let a = (turned + angle).to_radians();
            to = at + Vector2::new(a.cos(), a.sin()) * length;
            if geo
                .get_closest_point_to_segment(centre, at, to)
                .distance_to(centre)
                >= reach.min(at.distance_to(centre)) - 0.0005
            {
                break;
            }
            angle -= 1.0;
        }
        out[i] = angle.max(0.0);
        turned += out[i];
        at = to;
    }
    Vector3::new(out[0], out[1], out[2])
}
pub(super) fn bare(curl: &Obj, kind: Variant) -> Variant {
    for (name, twin) in crate::any_dict::element(&curl.get("FITTED")).iter_shared() {
        if twin == kind {
            return name;
        }
    }
    kind
}
pub(super) fn fit(curl: &Obj, rig: &Obj, kind: &StringName, radius: f64) -> Option<StringName> {
    if float(curl, "amount") <= 0.0 || radius <= 0.0 {
        return None;
    }
    let twin = dict(curl, "FITTED")
        .get(kind)?
        .try_to_relaxed::<StringName>()
        .ok()?;
    let poses = dict(rig, "hand_poses");
    let own = poses.get(kind)?.try_to::<VarDictionary>().ok()?;
    let firing = own.get(&tooth("firing"))?.try_to::<VarDictionary>().ok()?;
    let basis = rig.clone().try_cast::<Node3D>().ok()?.get_global_basis();
    let size = life(rig)
        * f64::from(basis.col_b().length())
        * firing
            .get(&tooth("size"))
            .and_then(|v| super::num(&v))
            .unwrap_or(1.0);
    if size <= 0.0 {
        return None;
    }
    let round = *kind == "grenade";
    let widest = float(curl, if round { "round_widest" } else { "widest" });
    let half = (radius / size).max(float(curl, "narrowest")).min(widest) as f32;
    let mut fitted = if let Some(row) = poses.get(&twin) {
        row.to::<VarDictionary>()
            .at(&tooth("firing"))
            .to::<VarDictionary>()
    } else {
        let mut copy = own.duplicate_shallow();
        let hand = firing.duplicate_shallow();
        copy.set(&tooth("firing"), &hand);
        rig.get("hand_poses").call("set", vslice![twin, copy]);
        hand
    };
    if fitted
        .get(&tooth("half"))
        .and_then(|v| super::num(&v))
        .is_some_and(|old| (old - half as f64).abs() < 0.0003)
    {
        return Some(twin);
    }
    fitted.set(&tooth("half"), half);
    let palm = float(curl, "palm") as f32;
    let finger = float(curl, "finger") as f32;
    if round {
        let up = float(curl, "round_up") as f32;
        fitted.extend_dictionary(&crate::any_dict::element(&curl.get("round_hold")), true);
        fitted.set(
            &tooth("centre"),
            Vector3::new(float(curl, "round_thumbward") as f32, up, palm + half),
        );
        for (name, row) in crate::any_dict::element(&curl.get("ROUND")).iter_shared() {
            let row = row.to::<VarArray>();
            fitted.set(
                &name,
                around(
                    row.at(0).to::<f64>() as f32,
                    row.at(1).to(),
                    Vector2::new(up, palm + half),
                    half + finger,
                ),
            );
        }
        return Some(twin);
    }
    let centre = |row: &VarDictionary| {
        row.get(&tooth("centre"))
            .map_or(Vector3::new(0., 0.066, 0.026), |v| v.to())
    };
    let mut at = centre(&fitted);
    at.z = palm + half;
    at.y = centre(&firing).y
        + (half - float(curl, "wide_from") as f32).max(0.0) * float(curl, "wide_deeper") as f32;
    fitted.set(&tooth("centre"), at);
    for (name, length) in crate::any_dict::element(&curl.get("SEGMENTS")).iter_shared() {
        fitted.set(&name, bend(curl, length.to(), at.z + half + finger));
    }
    let index = firing
        .get(&tooth("index"))
        .map_or(Vector3::new(22., 48., 18.), |v| v.to());
    fitted.set(&tooth("index"), trigger(curl, index, at.z));
    Some(twin)
}
#[godot_api(secondary)]
impl GSSimViewFollow {
    /// `AwViewModelCore.art_hand_grip`.
    #[func]
    fn grip_art(model: Obj) -> VarDictionary {
        stock_art(&model)
    }
    #[func]
    fn grip_fit(curl: Obj, rig: Option<Obj>, kind: StringName, radius: f64) -> StringName {
        rig.and_then(|rig| fit(&curl, &rig, &kind, radius))
            .unwrap_or(kind)
    }
    #[func]
    fn grip_bare(curl: Obj, kind: StringName) -> StringName {
        bare(&curl, kind.to_variant()).to()
    }
    #[func]
    fn grip_bend(curl: Obj, lengths: Vector2, out: f64) -> Vector3 {
        bend(&curl, lengths, out as f32)
    }
    #[func]
    fn grip_trigger(curl: Obj, angles: Vector3, out: f64) -> Vector3 {
        trigger(&curl, angles, out as f32)
    }
    #[func]
    fn grip_around(up: f64, lengths: Vector3, centre: Vector2, reach: f64) -> Vector3 {
        around(up as f32, lengths, centre, reach as f32)
    }
}
