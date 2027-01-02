//! Turret rows are shared between traverse, seat input and the wire.
use crate::game_frame::{float, obj};
use crate::stock::Stock;
use godot::prelude::*;
type Obj = Gd<Object>;
const ROW: usize = 11;
static GUNS: Stock = Stock::new(
    "gs_vehicle_mounts.gd",
    &["set_aim", "try_fire", "reload", "muzzle_transform", "aim"],
);
fn index(guns: &Obj, id: &StringName) -> Option<usize> {
    guns.get("_ids")
        .to::<Array<StringName>>()
        .iter_shared()
        .position(|name| name == *id)
}
fn wrap(value: f64) -> f64 {
    use std::f64::consts::{PI, TAU};
    (value + PI).rem_euclid(TAU) - PI
}
pub(crate) fn aim(guns: &mut Obj, seat: &StringName, yaw: f64, pitch: f64) {
    if !GUNS.extends(guns) || GUNS.own(guns) & 1 != 0 {
        guns.call("set_aim", vslice![*seat, yaw, pitch]);
        return;
    }
    if !yaw.is_finite() || !pitch.is_finite() {
        return;
    }
    let seats = guns.get("_seats").to::<Array<StringName>>();
    let arcs = guns.get("_arcs").to::<PackedVector2Array>();
    let mut rows = guns.get("_rows").to::<PackedFloat64Array>();
    let yaw = wrap(yaw);
    let pitch = pitch.clamp(-std::f64::consts::FRAC_PI_2, std::f64::consts::FRAC_PI_2);
    for (i, name) in seats.iter_shared().enumerate() {
        if name != *seat {
            continue;
        }
        let arc = arcs.as_slice()[i];
        let centre = arc.x as f64;
        let limit = arc.y as f64;
        rows[i * ROW + 2] = if centre == 0. {
            yaw
        } else {
            centre + wrap(yaw - centre).clamp(-limit, limit)
        };
        rows[i * ROW + 3] = pitch;
    }
    guns.set("_rows", &rows.to_variant());
}
fn muzzle(guns: &mut Obj, i: usize, id: &StringName, rows: &PackedFloat64Array) -> Transform3D {
    if GUNS.own(guns) & 8 != 0 {
        return guns.call("muzzle_transform", vslice![*id]).to();
    }
    if let Some(muzzle) = guns
        .get("_muzzles")
        .to::<godot::builtin::AnyArray>()
        .get(i)
        .and_then(|v| v.try_to::<Gd<Node3D>>().ok())
        .filter(|n| n.is_inside_tree())
    {
        return muzzle.get_global_transform();
    }
    let hull = obj(guns, "vehicle")
        .and_then(|v| obj(&v, "node"))
        .and_then(|n| n.try_cast::<Node3D>().ok())
        .filter(|n| n.is_inside_tree())
        .map_or(Transform3D::IDENTITY, |n| n.get_global_transform());
    let turn = Basis::from_axis_angle(Vector3::UP, rows[i * ROW] as f32)
        * Basis::from_axis_angle(Vector3::RIGHT, rows[i * ROW + 1] as f32);
    hull * Transform3D::new(turn, Vector3::ZERO)
}
fn reload(guns: &mut Obj, id: &StringName) -> bool {
    let Some(i) = index(guns, id) else {
        return false;
    };
    let mut rows = guns.get("_rows").to::<PackedFloat64Array>();
    let mut ammo = guns.get("_ammo").to::<PackedInt32Array>();
    let weapon = guns.get("_weapons").to::<Array<VarDictionary>>().at(i);
    let capacity = weapon.get("magazine").map_or(0, |v| v.to::<i32>());
    if ammo[i] < 0 || ammo[i] >= capacity || rows[i * ROW + 9] > 0. {
        return false;
    }
    let seconds = weapon.get("reload_s").map_or(0., |v| float(&v));
    if seconds <= 0. {
        ammo[i] = capacity;
        guns.set("_ammo", &ammo.to_variant());
    } else {
        rows[i * ROW + 9] = seconds;
        guns.set("_rows", &rows.to_variant());
        guns.set("_reloading", &true.to_variant());
    }
    true
}
pub(crate) fn fire(guns: &mut Obj, id: &StringName) -> VarDictionary {
    if !GUNS.extends(guns) || GUNS.own(guns) & 2 != 0 {
        return guns.call("try_fire", vslice![*id]).to();
    }
    let Some(i) = index(guns, id) else {
        return VarDictionary::new();
    };
    if !obj(guns, "vehicle").is_some_and(|v| crate::vehicle_people::lives(&v)) {
        return VarDictionary::new();
    }
    let mut rows = guns.get("_rows").to::<PackedFloat64Array>();
    let mut ammo = guns.get("_ammo").to::<PackedInt32Array>();
    let at = i * ROW;
    if rows[at + 8] > 0. || rows[at + 9] > 0. || ammo[i] == 0 {
        return VarDictionary::new();
    }
    let weapon = guns.get("_weapons").to::<Array<VarDictionary>>().at(i);
    let value = |key: &str| weapon.get(key).map_or(0., |v| float(&v));
    let rate = value("rof_rpm");
    rows[at + 8] = if rate > 0. {
        60. / rate + rows[at + 8].min(0.)
    } else {
        0.
    };
    guns.set("_rows", &rows.to_variant());
    if ammo[i] > 0 {
        ammo[i] -= 1;
        guns.set("_ammo", &ammo.to_variant());
        if ammo[i] == 0 {
            if GUNS.own(guns) & 4 != 0 {
                guns.call("reload", vslice![*id]);
            } else {
                reload(guns, id);
            }
        }
    }
    let transform = muzzle(guns, i, id, &rows);
    let seat = guns.get("_seats").to::<Array<StringName>>().at(i);
    let kind = weapon
        .get("kind")
        .map(|v| v.stringify())
        .unwrap_or_default();
    vdict! {"mount_id" => id,"seat" => &seat,"kind" => &kind,"damage" => value("damage"),"splash_m" => value("splash_m"),"speed_mps" => value("speed_mps"),"origin" => transform.origin,"direction" => -transform.basis.col_c().normalized_or_zero(),"transform" => transform}
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct GSSimVehicleMounts {}
#[godot_api]
impl GSSimVehicleMounts {
    #[func(gd_self)]
    fn set_aim(this: Gd<Self>, seat_id: StringName, yaw: f64, pitch: f64) {
        let _entered = crate::stock::entered(&this, "set_aim");
        aim(&mut this.upcast(), &seat_id, yaw, pitch);
    }
    #[func(gd_self)]
    fn try_fire(this: Gd<Self>, mount_id: StringName) -> VarDictionary {
        let _entered = crate::stock::entered(&this, "try_fire");
        fire(&mut this.upcast(), &mount_id)
    }
    #[func(gd_self)]
    fn reload(this: Gd<Self>, mount_id: StringName) -> bool {
        reload(&mut this.upcast(), &mount_id)
    }
    #[func(gd_self)]
    fn muzzle_transform(this: Gd<Self>, mount_id: StringName) -> Transform3D {
        let _entered = crate::stock::entered(&this, "muzzle_transform");
        let mut guns = this.upcast::<Object>();
        let Some(i) = index(&guns, &mount_id) else {
            return Transform3D::IDENTITY;
        };
        let rows = guns.get("_rows").to();
        muzzle(&mut guns, i, &mount_id, &rows)
    }
    #[func(gd_self)]
    fn aim(this: Gd<Self>, mount_id: StringName) -> Vector2 {
        let guns = this.upcast::<Object>();
        let Some(i) = index(&guns, &mount_id) else {
            return Vector2::ZERO;
        };
        let rows = guns.get("_rows").to::<PackedFloat64Array>();
        Vector2::new(rows[i * ROW] as f32, rows[i * ROW + 1] as f32)
    }
}
