//! A profile's art overrides and recoil parameters for a newly selected weapon.
use super::rig_hooks::GSSimRigHooks;
use crate::stock::Stock;
use godot::classes::{Resource, Script};
use godot::prelude::*;
type Obj = Gd<Object>;
static AW: Stock = Stock::new("aw_weapon_visual.gd", &["with_overrides", "_parse_keys"]);
static ZEE: Stock = Stock::new("zee_weapon_art.gd", &["with_overrides", "_parse_keys"]);
static AW_VIEW: Stock = Stock::new("aw_view_model.gd", &["set_kick_params"]);
static ZEE_VIEW: Stock = Stock::new("zee_view_model.gd", &["set_kick_params"]);
static AW_KICK: Stock = Stock::new("aw_weapon_pose_tunables.gd", &["apply_kick"]);
static ZEE_KICK: Stock = Stock::new("zee_weapon_pose_tunables.gd", &["apply_kick"]);

fn values(row: &Variant) -> Option<VarArray> {
    row.try_to::<godot::builtin::AnyArray>()
        .ok()
        .map(crate::any_dict::array)
}

fn vector(row: &Variant) -> Option<Vector3> {
    if let Ok(v) = row.try_to::<Vector3>() {
        return Some(v);
    }
    let row = values(row)?;
    if row.len() != 3 {
        return None;
    }
    let part = |i| crate::game_frame::float(&row.at(i)) as f32;
    Some(Vector3::new(part(0), part(1), part(2)))
}

fn keys(value: &Variant) -> VarArray {
    let Some(rows) = values(value) else {
        return VarArray::new();
    };
    let mut keys = VarArray::new();
    for row in rows.iter_shared() {
        let Some(row) = values(&row).filter(|row| row.len() == 3) else {
            return VarArray::new();
        };
        let listed = |i| values(&row.at(i)).and_then(|_| vector(&row.at(i)));
        let (Some(pos), Some(turn)) = (listed(1), listed(2)) else {
            return VarArray::new();
        };
        keys.push(&varray![crate::game_frame::float(&row.at(0)), pos, turn].to_variant());
    }
    // One key is no movement: the scripts keep the table's own keys then.
    if keys.len() < 2 {
        return VarArray::new();
    }
    keys
}

fn named(name: &str, zee: bool) -> Option<Variant> {
    let path = if zee {
        "res://addons/zee_weapons/view/zee_weapon_pose.gd"
    } else {
        "res://addons/fc_weapons/view/aw_weapon_pose.gd"
    };
    let key = format!("RELOAD_KEYS_{}", name.to_uppercase());
    let mut script = godot::tools::try_load::<Script>(path).ok();
    while let Some(base) = script {
        if let Some(value) = base.get_script_constant_map().get(key.as_str())
            && !value.is_nil()
        {
            return Some(value);
        }
        script = base.get_base_script();
    }
    None
}

pub(super) fn overrides(art: &mut Obj, row: Variant) -> Option<Obj> {
    let stock = if ZEE.extends(art) { &ZEE } else { &AW };
    if !stock.extends(art) || stock.own(art) & 1 != 0 {
        return art.call("with_overrides", &[row]).try_to().ok();
    }
    apply(art, row)
}

fn apply(art: &Obj, row: Variant) -> Option<Obj> {
    let row = crate::any_dict::element(&row);
    if row.is_empty() {
        return Some(art.clone());
    }
    let zee = ZEE.extends(art);
    let mut out = art
        .clone()
        .try_cast::<Resource>()
        .ok()?
        .duplicate_resource_ex()
        .done_or_null()?
        .upcast::<Object>();
    for (key, value) in row.iter_shared() {
        let field = key.stringify().to_string();
        match field.as_str() {
            "hands" => out.set(
                "hands",
                &(crate::game_frame::float(&value) as i64).to_variant(),
            ),
            "world_scale" | "fore_along" | "fore_up" | "grip_along" | "grip_up"
            | "muzzle_distance" | "hand_scale" | "forearm_scale" | "scope_arms_hide"
            | "max_lean" | "eject_speed" => out.set(
                field.as_str(),
                &crate::game_frame::float(&value).to_variant(),
            ),
            "support_grip"
            | "grip_socket"
            | "muzzle_socket"
            | "sprint_offset"
            | "sprint_rotation"
            | "sprint_world_offset"
            | "sprint_world_rotation"
            | "belt_offset"
            | "eject_port" => {
                if let Some(v) = vector(&value) {
                    out.set(field.as_str(), &v.to_variant());
                }
            }
            "clear_box" if !zee => {
                if let Ok(box_) = value.try_to::<Aabb>() {
                    out.set("clear_box", &box_.to_variant());
                } else if let Some(row) = values(&value).filter(|row| row.len() == 6) {
                    let part = |i| crate::game_frame::float(&row.at(i)) as f32;
                    out.set(
                        "clear_box",
                        &Aabb::new(
                            Vector3::new(part(0), part(1), part(2)),
                            Vector3::new(part(3), part(4), part(5)),
                        )
                        .to_variant(),
                    );
                }
            }
            "belt_feed" => out.set("belt_feed", &value.booleanize().to_variant()),
            "reload_class" => {
                if let Some(row) = named(&value.stringify().to_string(), zee) {
                    out.set("reload_keys", &row);
                }
            }
            "reload" if value.get_type() == VariantType::DICTIONARY => {
                let mut merged = crate::any_dict::element(&out.get("reload")).duplicate_deep();
                merged.extend_dictionary(&crate::any_dict::element(&value), true);
                out.set("reload", &merged.to_variant());
            }
            "reload_keys" => {
                let parsed = keys(&value);
                if !parsed.is_empty() {
                    out.set("reload_keys", &parsed.to_variant());
                }
            }
            _ => {}
        }
    }
    Some(out)
}

fn tune(tunables: &mut Obj, params: &VarDictionary) {
    let Some(mut script) = tunables.get_script() else {
        return;
    };
    let Some(base) = script.call("new", &[]).try_to::<Obj>().ok() else {
        return;
    };
    for (name, field) in super::aw_sound::table(&script, "KICK_PARAMS").iter_shared() {
        let field = field.stringify().to_string();
        let value = params
            .get(&name)
            .or_else(|| params.get(&name.stringify()))
            .filter(|v| matches!(v.get_type(), VariantType::FLOAT | VariantType::INT))
            .map(|v| crate::game_frame::float(&v))
            .filter(|n| n.is_finite());
        let value = value.map_or_else(|| base.get(field.as_str()), |v| v.to_variant());
        tunables.set(field.as_str(), &value);
    }
}

pub(super) fn kick(view: &mut Obj, params: &VarDictionary) {
    let zee = ZEE_VIEW.extends(view);
    let hook = if zee { &ZEE_VIEW } else { &AW_VIEW };
    if !hook.extends(view) || hook.own(view) != 0 {
        view.call("set_kick_params", &[params.to_variant()]);
        return;
    }
    let Some(mut tunables) = view
        .get("_pose")
        .try_to::<Obj>()
        .ok()
        .and_then(|pose| pose.get("tunables").try_to::<Obj>().ok())
    else {
        return;
    };
    let hook = if zee { &ZEE_KICK } else { &AW_KICK };
    if !hook.extends(&tunables) || hook.own(&tunables) != 0 {
        tunables.call("apply_kick", &[params.to_variant()]);
        return;
    }
    tune(&mut tunables, params);
}

#[cfg(feature = "world_hold")]
static FIRST_ART: Stock = Stock::new(
    "aw_weapon_visual.gd",
    &[
        "view_transform",
        "aim_transform",
        "world_transform",
        "magazine_transform",
        "orientation",
        "_transform",
    ],
);
#[cfg(feature = "world_hold")]
static SECOND_ART: Stock = Stock::new(
    "zee_weapon_art.gd",
    &[
        "view_transform",
        "aim_transform",
        "world_transform",
        "magazine_transform",
        "orientation",
        "_transform",
    ],
);
#[cfg(feature = "world_hold")]
pub(super) fn transform(art: &Obj, which: &str, zee: bool) -> Transform3D {
    hold(art, which, zee, false)
}
#[cfg(feature = "world_hold")]
fn hold(art: &Obj, which: &str, zee: bool, stock: bool) -> Transform3D {
    let hooks = if zee { &SECOND_ART } else { &FIRST_ART };
    let (name, offset, rotation, scale, bit) = match which {
        "aim" => (
            "aim_transform",
            "aim_offset",
            "aim_rotation",
            "view_scale",
            2,
        ),
        "world" => (
            "world_transform",
            "world_offset",
            "world_rotation",
            "world_scale",
            4,
        ),
        "magazine" => (
            "magazine_transform",
            "magazine_offset",
            "magazine_rotation",
            "magazine_scale",
            8,
        ),
        _ => (
            "view_transform",
            "view_offset",
            "view_rotation",
            "view_scale",
            1,
        ),
    };
    let own = hooks.own(art);
    if !stock && (!hooks.extends(art) || own & bit != 0) {
        return art.clone().call(name, &[]).to();
    }
    if own & 32 != 0 {
        return art
            .clone()
            .call(
                "_transform",
                &[art.get(offset), art.get(rotation), art.get(scale)],
            )
            .to();
    }
    if own & 16 != 0 {
        let basis = art.clone().call("orientation", &[]).to::<Basis>()
            * crate::weapon_fx::aim::degrees(art.get(rotation).to());
        return Transform3D::new(
            crate::weapon_fx::aim::scaled(basis, art.get(scale).to()),
            art.get(offset).to(),
        );
    }
    let basis = crate::weapon_fx::aim::orientation(art.get("model_forward").to())
        * crate::weapon_fx::aim::degrees(art.get(rotation).to());
    Transform3D::new(
        crate::weapon_fx::aim::scaled(basis, art.get(scale).to()),
        art.get(offset).to(),
    )
}
#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    #[cfg(feature = "world_hold")]
    fn art_hold(art: Obj, which: GString, zee: bool) -> Transform3D {
        hold(&art, &which.to_string(), zee, true)
    }
    #[func]
    fn art_overrides(art: Obj, row: Variant) -> Option<Obj> {
        apply(&art, row)
    }
    #[func]
    fn kick_params(mut tunables: Obj, params: VarDictionary) {
        tune(&mut tunables, &params)
    }
}
