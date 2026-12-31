//! Returning a held weapon to rest and drawing its last round.
use super::{hand_model, rig_hooks::GSSimRigHooks};
use crate::{
    feed_cover::GSSimFeedCover, reload_seq, stock::Stock,
    weapon_fx::reload_step::GSSimViewReloadStep,
};
use godot::classes::{Script, VisualInstance3D};
use godot::prelude::*;
type Obj = Gd<Object>;
type Model = Gd<Node3D>;
static AW: Stock = Stock::new(
    "aw_view_model.gd",
    &[
        "_end_sequence",
        "_forget_last_shot",
        "_settle_last_shot",
        "_throw_magazine",
        "set_rounds_in",
        "_default_reload_keys",
        "_build_loaded_round",
        "_build_empty_bores",
    ],
);
static ZEE: Stock = Stock::new("zee_view_model.gd", &["_default_reload_keys"]);
static PROVIDER: Stock = Stock::new("zee_art_provider.gd", &["reload_keys"]);
const PARTS: &str = "res://addons/fc_weapons/view/aw_reload_parts.gd";

pub(super) fn keys(view: &mut Obj, zee: bool) -> Variant {
    let hooks = if zee { &ZEE } else { &AW };
    if hooks.own(view) & (if zee { 1 } else { 32 }) != 0 {
        return view.call("_default_reload_keys", &[]);
    }
    keys_stock(view, zee)
}
fn keys_stock(view: &mut Obj, zee: bool) -> Variant {
    let Ok(art) = view.get("_art").try_to::<Obj>() else {
        return VarArray::new().to_variant();
    };
    let keys = art.get("reload_keys");
    if !keys.call("is_empty", &[]).booleanize() {
        return keys;
    }
    let stance = art.get("pose").to::<StringName>();
    if zee
        && let Ok(mut provider) = view.get("art_provider").try_to::<Obj>()
        && (!PROVIDER.extends(&provider) || PROVIDER.own(&provider) != 0)
    {
        return provider.call("reload_keys", &vslice![stance]);
    }
    let name = match stance.to_string().as_str() {
        "pistol" => "RELOAD_KEYS_PISTOL",
        "heavy" => "RELOAD_KEYS_HEAVY",
        "melee" | "thrown" => return VarArray::new().to_variant(),
        _ => "RELOAD_KEYS_RIFLE",
    };
    hand_model::constant(
        if zee {
            hand_model::ZEE_POSE
        } else {
            hand_model::AW_POSE
        },
        name,
    )
}
fn bolt(view: &mut Model, back: f64) {
    #[cfg(feature = "net_history")]
    crate::view_frame::set_reload_bolt(view, back, -1.0);
    #[cfg(not(feature = "net_history"))]
    view.call("_set_bolt", &vslice![back]);
}
fn last(view: &Obj) -> Option<VarDictionary> {
    let row = crate::any_dict::element(&view.get("_art").try_to::<Obj>().ok()?.get("last_shot"));
    (!row.is_empty()).then_some(row)
}
fn throw(view: &mut Model, own: &mut Model, row: &VarDictionary) {
    if AW.own(view) & 8 != 0 {
        view.call("_throw_magazine", &vslice![own, row]);
        return;
    }
    let mut rounds = row
        .get("rounds")
        .and_then(|name| own.find_child_ex(&name.stringify()).owned(false).done())
        .and_then(|node| node.try_cast::<Node3D>().ok());
    if let Some(rounds) = rounds.as_mut() {
        rounds.set_visible(false);
    }
    let velocity = row
        .get("velocity")
        .unwrap_or_else(|| Vector3::new(0.6, 2.6, 0.5).to_variant());
    let spin = row
        .get("spin")
        .unwrap_or_else(|| Vector3::new(9., 2., 4.).to_variant());
    view.emit_signal("part_thrown", &[own.to_variant(), velocity, spin]);
    if let Some(rounds) = rounds.as_mut() {
        rounds.set_visible(true);
    }
}
fn settle(view: &mut Model, row: VarDictionary, live: bool) {
    if AW.own(view) & 4 != 0 {
        view.call("_settle_last_shot", &vslice![live]);
        return;
    }
    let empty = view.get("_shot_rounds").to::<i64>() == 0;
    view.set("_mag_gone", &false.to_variant());
    if row.get("eject").is_some_and(|v| v.booleanize())
        && let Some(mut own) = reload_seq::own_magazine(view)
    {
        if empty && live {
            throw(view, &mut own, &row);
        }
        own.set_visible(!empty);
        view.set("_mag_gone", &empty.to_variant());
    }
    let hold = if empty && row.get("hold_open").is_some_and(|v| v.booleanize()) {
        1.0f64
    } else {
        0.0
    };
    view.set("_bolt_hold", &hold.to_variant());
    bolt(view, hold);
    if empty
        && live
        && let Some(cue) = row.get("cue")
    {
        let db = row.get("cue_db").map_or(0.0f64, |db| db.to());
        view.emit_signal(
            "cycle_cue",
            &vslice![StringName::from(&cue.stringify()), db],
        );
    }
}
pub(super) fn rounds(view: &mut Obj, count: i64) {
    if !AW.extends(view) || AW.own(view) & 16 != 0 {
        view.call("set_rounds_in", &vslice![count]);
        return;
    }
    rounds_stock(view, count)
}
fn rounds_stock(view: &mut Obj, count: i64) {
    view.set("_rounds_in", &count.to_variant());
    let Ok(mut node) = view.clone().try_cast::<Node3D>() else {
        return;
    };
    GSSimViewReloadStep::rounds(node.clone());
    let was = view.get("_shot_rounds").to::<i64>();
    if was == count || count < 0 {
        return;
    }
    view.set("_shot_rounds", &count.to_variant());
    if view.get("_seq").is_nil()
        && let Some(row) = last(view)
    {
        settle(&mut node, row, was > 0 && count == 0);
    }
}
pub(crate) fn end(view: &mut Obj) {
    if !AW.extends(view) || AW.own(view) & 1 != 0 {
        view.call("_end_sequence", &[]);
        return;
    }
    end_stock(view)
}
fn end_stock(view: &mut Obj) {
    let Ok(mut node) = view.clone().try_cast::<Node3D>() else {
        return;
    };
    bolt(&mut node, 0.0);
    let weapon = view
        .get("_weapon")
        .try_to::<Model>()
        .ok()
        .filter(Gd::is_instance_valid);
    GSSimFeedCover::seat(weapon.clone());
    if let Ok(mut drum) = view.get("_drum").try_to::<Model>()
        && drum.is_instance_valid()
    {
        drum.set_transform(view.get("_drum_rest").to());
        view.set("_drum", &Variant::nil());
    }
    view.set("_seq", &Variant::nil());
    view.set("_cue_plan", &VarArray::new().to_variant());
    view.set("_cue_next", &0i64.to_variant());
    view.set("_seq_ran", &false.to_variant());
    let art = view.get("_art").try_to::<Obj>().ok();
    view.set(
        "_worked",
        &art.as_ref().map_or_else(
            || StringName::default().to_variant(),
            |art| art.get("cycle_node"),
        ),
    );
    if let Ok(mut props) = view.get("_props").try_to::<Gd<Node>>() {
        if let Ok(mut own) = props.get("_own").try_to::<Model>()
            && own.is_instance_valid()
        {
            own.set_transform(props.get("_own_local").to());
            own.set_visible(true);
        }
        props.queue_free();
        view.set("_props", &Variant::nil());
    }
    let Some(art) = art else { return };
    if let Ok(pose) = view.get("_pose").try_to::<Obj>()
        && let Ok(mut tunables) = pose.get("tunables").try_to::<Obj>()
    {
        tunables.set("reload_keys", &keys(view, false));
    }
    if let Ok(mut carved) = view.get("_carved").try_to::<Model>()
        && carved.is_instance_valid()
    {
        let hidden = crate::any_dict::element(&view.get("_dressed"))
            .get("hidden")
            .is_some_and(|v| v.call("has", &vslice![carved]).booleanize());
        carved.set_visible(!hidden);
    }
    if let Ok(mut mag) = view.get("_magazine").try_to::<Model>() {
        mag.set_visible(true);
        mag.set_transform(reload_seq::magazine_rest(&art));
    }
    if weapon.is_some()
        && view.get("_shot_rounds").to::<i64>() >= 0
        && let Some(row) = last(view)
    {
        settle(&mut node, row, false);
    }
}
pub(super) fn forget(view: &mut Obj) {
    if AW.own(view) & 2 != 0 {
        view.call("_forget_last_shot", &[]);
        return;
    }
    forget_stock(view)
}
fn forget_stock(view: &mut Obj) {
    view.set("rig_told", &false.to_variant());
    if view.get("_shot_rounds").to::<i64>() == 0
        && let Some(row) = last(view)
        && view
            .get("_weapon")
            .try_to::<Model>()
            .is_ok_and(|weapon| weapon.is_instance_valid())
        && let Ok(mut node) = view.clone().try_cast::<Node3D>()
    {
        end(view);
        view.set("_shot_rounds", &1i64.to_variant());
        settle(&mut node, row, false);
    }
    view.set("_shot_rounds", &(-1i64).to_variant());
    view.set("_mag_gone", &false.to_variant());
    view.set("_bolt_hold", &0.0f64.to_variant());
}
fn layer(view: &Obj, part: &Model) {
    let layer = view.get("view_layer").to::<i64>();
    if layer <= 0 {
        return;
    }
    for node in part
        .find_children_ex("*")
        .type_("VisualInstance3D")
        .owned(false)
        .done()
        .iter_shared()
    {
        if let Ok(mut visual) = node.try_cast::<VisualInstance3D>() {
            visual.set_layer_mask(1 << (layer - 1));
        }
    }
}
fn bores(view: &mut Obj, art: &Obj) {
    if AW.own(view) & 128 != 0 {
        view.call("_build_empty_bores", &vslice![art]);
        return;
    }
    bores_stock(view, art)
}
fn bores_stock(view: &mut Obj, art: &Obj) {
    let Ok(mut weapon) = view.get("_weapon").try_to::<Model>() else {
        return;
    };
    let Ok(mut parts) = godot::tools::try_load::<Script>(PARTS) else {
        return;
    };
    let mut root = Node3D::new_alloc();
    root.set_name("EmptyBores");
    let row = crate::any_dict::element(&art.get("reload"));
    if let Some(bores) = row.get("bores") {
        for at in crate::any_dict::array(bores.to()).iter_shared() {
            let point = crate::any_dict::array(at.to());
            if point.len() < 3 {
                continue;
            }
            let Some(mut bore) = parts
                .call("build", &vslice![StringName::from("open_bore")])
                .try_to::<Model>()
                .ok()
            else {
                continue;
            };
            let mouth = Vector3::new(
                point.at(0).to::<f64>() as f32,
                point.at(1).to::<f64>() as f32,
                point.at(2).to::<f64>() as f32 - 0.0015,
            );
            let basis = Basis::from_axis_angle(Vector3::RIGHT, -std::f32::consts::FRAC_PI_2)
                .scaled(Vector3::ONE * (0.0305 / 0.02));
            bore.set_transform(Transform3D::new(basis, mouth));
            root.add_child(&bore);
        }
    }
    weapon.add_child(&root);
    layer(view, &root);
    if let Ok(node) = view.clone().try_cast::<Node3D>() {
        GSSimViewReloadStep::rounds(node);
    }
}
pub(super) fn loaded(view: &mut Obj, art: &Obj) {
    if AW.own(view) & 64 != 0 {
        view.call("_build_loaded_round", &vslice![art]);
        return;
    }
    loaded_stock(view, art)
}
fn loaded_stock(view: &mut Obj, art: &Obj) {
    view.set("_loaded_round", &Variant::nil());
    let Ok(mut weapon) = view.get("_weapon").try_to::<Model>() else {
        return;
    };
    let row = crate::any_dict::element(&art.get("reload"));
    let Some(style) = row.get("style") else {
        return;
    };
    if style.stringify() == "rear_tube" {
        bores(view, art);
        return;
    }
    if style.stringify() != "rocket_muzzle" {
        return;
    }
    let Ok(mut parts) = godot::tools::try_load::<Script>(PARTS) else {
        return;
    };
    let name = row.get("round").map_or_else(
        || StringName::from("rocket"),
        |v| StringName::from(&v.stringify()),
    );
    let Ok(mut rocket) = parts.call("loaded_round", &vslice![name]).try_to::<Model>() else {
        return;
    };
    let muzzle = view.get("_muzzle").to::<Vector3>() + Vector3::new(0., 0., 0.22);
    rocket.set_transform(Transform3D::new(
        Basis::from_axis_angle(Vector3::RIGHT, -std::f32::consts::FRAC_PI_2),
        muzzle,
    ));
    weapon.add_child(&rocket);
    layer(view, &rocket);
    view.set("_loaded_round", &rocket.to_variant());
    if let Ok(node) = view.clone().try_cast::<Node3D>() {
        GSSimViewReloadStep::rounds(node);
    }
}
#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn aw_end_sequence(mut view: Obj) {
        end_stock(&mut view)
    }
    #[func]
    fn aw_forget_shot(mut view: Obj) {
        forget_stock(&mut view)
    }
    #[func]
    fn aw_set_rounds(mut view: Obj, count: i64) {
        rounds_stock(&mut view, count)
    }
    #[func]
    fn default_reload_keys(mut view: Obj, zee: bool) -> Variant {
        keys_stock(&mut view, zee)
    }
    #[func]
    fn aw_loaded_round(mut view: Obj, art: Option<Obj>) {
        if let Some(art) = art {
            loaded_stock(&mut view, &art)
        } else {
            view.set("_loaded_round", &Variant::nil());
        }
    }
    #[func]
    fn aw_empty_bores(mut view: Obj, art: Obj) {
        bores_stock(&mut view, &art)
    }
}
