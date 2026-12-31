//! The Zee rig's own art, held fitting and shot presentation.
use super::{aw_view, inventory, rig_hooks::GSSimRigHooks};
use crate::stock::Stock;
use godot::classes::Script;
use godot::prelude::*;
type Obj = Gd<Object>;
pub(crate) mod aim;
#[cfg(feature = "world_hold")]
pub(super) mod dress;
#[cfg(feature = "world_hold")]
pub(super) use dress::set as set_fit;
#[cfg(feature = "world_hold")]
pub(crate) fn preview_fit(held: &mut Obj, fit: Obj) {
    dress::set(held, Some(fit), true);
}
pub(crate) mod audio;
pub(crate) mod fx;
#[cfg(feature = "world_hold")]
pub(crate) mod held;
pub(crate) mod shot;
#[cfg(feature = "world_hold")]
mod slot;

static RIG: Stock = Stock::new(
    "zee_weapon_rig.gd",
    &[
        "current_art",
        "_art_for",
        "_weapon_shown",
        "_show_fitting",
        "_listen_at",
        "_class_preset",
    ],
);
static VIEW: Stock = Stock::new(
    "zee_view_model.gd",
    &[
        "on_used",
        "on_deploy",
        "on_reload",
        "on_charge",
        "note_fired",
        "_animate_magazine",
        "_end_sequence",
        "_animate_sequence",
    ],
);
static WORLD: Stock = Stock::new(
    "zee_world_model.gd",
    &[
        "on_fired",
        "on_switching",
        "on_reloading",
        "on_charge",
        "on_held",
        "on_fitted",
        "_reset_slot",
        "_cycle_seconds",
        "_load_state",
        "on_awake_lost",
        "on_awake_shown",
        "_show_in_hand",
    ],
);
static ART: Stock = Stock::new(
    "zee_weapon_art.gd",
    &["hip_muzzle", "view_transform", "orientation", "_transform"],
);
const TABLE: &str = "res://addons/zee_weapons/art/zee_weapon_art_table.gd";

#[cfg(feature = "world_hold")]
pub(crate) fn top_for_warm(view: &mut Obj, root: Gd<Node>) {
    super::materials::on_top(view, root, true);
}

pub(crate) fn table() -> Option<VarDictionary> {
    let mut class = godot::tools::try_load::<Script>(TABLE).ok()?;
    let rows = class.get("_table").to::<VarDictionary>();
    if rows.is_empty() {
        class.call("table", &[]).try_to().ok()
    } else {
        Some(rows)
    }
}

#[cfg(feature = "world_hold")]
pub(crate) fn inventory_preview(id: &StringName, fit: Option<Obj>) -> Option<(Gd<Node3D>, Aabb)> {
    if id.is_empty() {
        return None;
    }
    let mut art = table()?.get(id)?.try_to::<Obj>().ok()?;
    let path = art.get("model_path");
    if path.stringify().is_empty() {
        return None;
    }
    let mut model = super::model_cache::instance(&path, true)?;
    let forward = art.get("model_forward").to::<Vector3>();
    let turn = if ART.own(&art) & 4 != 0 {
        art.call("orientation", &[]).to()
    } else {
        crate::weapon_fx::aim::orientation(forward)
    };
    let transform = Transform3D::new(turn, Vector3::ZERO);
    let bounds = transform * super::model_cache::bounds(&path, true);
    model.set_transform(Transform3D::new(turn, -bounds.center()));
    super::mount::sockets(&model, &art);
    dress::dress(Some(model.clone()), fit, forward, VarDictionary::new());
    Some((model, bounds))
}

pub(super) fn art(rig: &Obj, definition: Option<&Obj>) -> Option<Obj> {
    if !RIG.extends(rig) || RIG.own(rig) & 3 != 0 {
        return rig.clone().call("current_art", &[]).try_to().ok();
    }
    table()?.get(&definition?.get("id"))?.try_to().ok()
}

fn distance_for(art: &Obj) -> f64 {
    #[cfg(feature = "world_hold")]
    return super::model_cache::distance(
        &art.get("model_path"),
        art.get("model_forward").to(),
        true,
    );
    #[cfg(not(feature = "world_hold"))]
    {
        let _ = art;
        0.0
    }
}

pub(super) fn sprint(pose: &str) -> (Vector3, Vector3) {
    if pose == "melee" {
        (
            Vector3::new(0.0, -0.17, 0.03),
            Vector3::new(-18.0, 0.0, 20.0),
        )
    } else {
        super::rig_hooks::sprint_carry(pose)
    }
}

#[cfg(feature = "world_hold")]
pub(super) fn hip(art: &Obj, fitted: Option<Obj>) -> Option<Vector3> {
    if !ART.extends(art) || ART.own(art) != 0 {
        return art
            .clone()
            .call("hip_muzzle", &vslice![fitted])
            .try_to()
            .ok();
    }
    let forward = art.get("model_forward").to::<Vector3>();
    let mut muzzle = art.get("muzzle_socket").to::<Vector3>();
    if !muzzle.is_finite() {
        let mut distance = art.get("muzzle_distance").to::<f64>();
        if distance <= 0.0 {
            distance = distance_for(art);
        }
        if let Some(fit) = fitted
            && fit
                .get("_fitted")
                .to::<VarDictionary>()
                .contains_key("muzzle")
        {
            let reach = dress::reach(art, &fit);
            distance = distance.max(reach);
        }
        muzzle = forward.normalized() * distance as f32 + art.get("muzzle_offset").to::<Vector3>();
    }
    Some(super::appearance::transform(art, "view", true) * muzzle)
}

pub(super) fn rig(rig: &Obj) -> bool {
    RIG.extends(rig)
}
pub(super) fn world(world: &Obj, mask: u32) -> bool {
    WORLD.extends(world) && WORLD.own(world) & mask == 0
}
pub(crate) fn view(view: &Obj, mask: u32) -> bool {
    VIEW.extends(view) && VIEW.own(view) & mask == 0
}

pub(super) fn class_preset(rig: &mut Obj, b: &Obj, def: &Obj) -> Vector3 {
    if !RIG.extends(rig) || RIG.own(rig) & 32 != 0 {
        return rig.call("_class_preset", &vslice![b, def]).to();
    }
    GSSimRigHooks::class_preset(b.clone(), def.clone())
}

pub(super) fn listen(rig: &mut Obj) -> Variant {
    if !RIG.extends(rig) || RIG.own(rig) & 16 != 0 {
        return rig.call("_listen_at", &[]);
    }
    rig.get("_player")
        .try_to::<Gd<Node3D>>()
        .map_or(Vector3::ZERO, |player| player.get_global_position())
        .to_variant()
}

pub(super) fn shown(rig: &mut Obj, id: StringName, def: Option<Obj>) {
    if !RIG.extends(rig) || RIG.own(rig) & 4 != 0 {
        rig.call("_weapon_shown", &vslice![id, def]);
        return;
    }
    stock_shown(rig, id, def)
}

fn stock_shown(rig: &mut Obj, id: StringName, def: Option<Obj>) {
    rig.set("_shown", &id.to_variant());
    let mut art = table()
        .and_then(|rows| rows.get(&id))
        .and_then(|v| v.try_to::<Obj>().ok());
    let params = def
        .as_ref()
        .map_or_else(VarDictionary::new, |d| d.get("params").to());
    if let Some(found) = art.as_mut()
        && let Some(extra) = params
            .get("art")
            .filter(|v| v.get_type() == VariantType::DICTIONARY)
    {
        art = super::appearance::overrides(found, extra)
    }
    if let Some(def) = def.as_ref()
        && let Ok(rules) = rig.get("ads_rules").try_to::<Obj>()
    {
        super::ads::set_row(
            &rules,
            &def.get("id").to(),
            &params.get("ads").unwrap_or_default(),
        );
    }
    if let Ok(mut view) = rig.get("_view").try_to::<Obj>() {
        #[cfg(feature = "world_hold")]
        super::hand_model::equip(&mut view, art.clone(), true);
        #[cfg(not(feature = "world_hold"))]
        view.call("equip", &vslice![art]);
        super::appearance::kick(&mut view, &params);
    }
    if let Ok(mut model) = rig.get("_world").try_to::<Obj>() {
        #[cfg(feature = "world_hold")]
        super::hand_model::zee_world(&mut model, art);
        #[cfg(not(feature = "world_hold"))]
        model.call("equip", &vslice![art]);
    }
    rig.set("_shown_fit", &GString::new().to_variant());
    rig.set("_shown_fit_known", &false.to_variant());
    rig.emit_signal("equipped", &vslice![id]);
    if rig.get("_fx_origin_known").booleanize()
        && !id.is_empty()
        && let Ok(mut fx) = rig.get("_fx").try_to::<Obj>()
    {
        let thrown = def.is_some_and(|def| {
            def.get("tags")
                .to::<Array<StringName>>()
                .contains(&StringName::from("thrown"))
        });
        let at = listen(rig);
        if let Ok(mut node) = fx.clone().try_cast::<Node3D>() {
            super::sounds::play(
                &mut node,
                &id,
                at.to(),
                super::sounds::Handling::Equip(thrown),
            );
        } else {
            fx.call("play_equip", &vslice![at, thrown, id]);
        }
    }
}

pub(super) fn show_fit(rig: &mut Obj, arsenal: &Obj) {
    if !RIG.extends(rig) || RIG.own(rig) & 8 != 0 {
        rig.call("_show_fitting", &[]);
        return;
    }
    stock_fit(rig, arsenal)
}

fn stock_fit(rig: &mut Obj, arsenal: &Obj) {
    let current = arsenal.get("_current").to::<i64>();
    let slot = inventory::front(arsenal, current);
    let fit = slot.map_or_else(Variant::nil, |slot| slot.get("fitting"));
    if rig.get("_shown_fit_known").booleanize()
        && rig.get("_shown_fit_slot").to::<i64>() == current
        && rig.get("_shown_fit_ref") == fit
    {
        if let Ok(mut model) = rig.get("_world").try_to::<Obj>() {
            model.set("attachments", &arsenal.get("attachments"))
        }
        return;
    }
    rig.set("_shown_fit_known", &true.to_variant());
    rig.set("_shown_fit_slot", &current.to_variant());
    rig.set("_shown_fit_ref", &fit);
    aw_view::stock_fitting(rig, arsenal)
}

pub(super) fn deploy(view: &mut Obj, fraction: f64) {
    let Ok(mut pose) = view.get("_pose").try_to::<Obj>() else {
        return;
    };
    if fraction.is_finite() {
        pose.set("_deploy", &fraction.clamp(0.0, 1.0).to_variant())
    }
    if pose.get("_deploy").to::<f64>() < 1.0 {
        #[cfg(feature = "world_hold")]
        if let Ok(mut motion) = pose
            .get("_motion")
            .try_to::<Gd<crate::zee_weapons::pose::GSSimZeePose>>()
        {
            motion.bind_mut().cancel_inspect();
        }
    }
}

pub(crate) fn release(pose: &mut Obj, at: f64, weight: f64) {
    pose.set("_release_at", &at.clamp(0.0, 1.0).to_variant());
    pose.set("_release", &weight.clamp(0.0, 1.0).to_variant());
}

pub(super) fn reload(model: &mut Obj, fraction: f64) {
    let was = model.get("_reload_fraction").to::<f64>();
    let now = if fraction.is_finite() {
        fraction.clamp(0.0, 1.0)
    } else {
        0.0
    };
    model.set("_reload_fraction", &now.to_variant());
    let sequence = !model.get("_seq").is_nil();
    if now > 0.0 {
        model.set("_release", &0.0f64.to_variant());
        if sequence {
            model.set("_seq_ran", &true.to_variant())
        }
    } else if was > 0.0 && was < 1.0 && model.get("reload_release_seconds").to::<f64>() > 0.0 {
        model.set("_release_at", &was.to_variant());
        model.set("_release", &1.0f64.to_variant());
    } else if model.get("_release").to::<f64>() <= 0.0
        && sequence
        && model.get("_seq_ran").booleanize()
    {
        end_sequence(model);
    }
    if let Ok(mut pose) = model.get("_pose").try_to::<Obj>() {
        pose.set("_reload", &now.to_variant());
        let left = model.get("_release").to::<f64>();
        release(
            &mut pose,
            model.get("_release_at").to(),
            left * left * (3.0 - 2.0 * left),
        );
    }
    if !view(model, 32) {
        model.call("_animate_magazine", &vslice![now]);
        return;
    }
    #[cfg(feature = "world_hold")]
    magazine(model, now)
}

#[cfg(feature = "world_hold")]
fn magazine(model: &mut Obj, now: f64) {
    let Ok(node) = model.clone().try_cast::<Node3D>() else {
        return;
    };
    if let Ok(seq) = model.get("_seq").try_to::<Obj>() {
        if !view(model, 128) {
            model.call("_animate_sequence", &vslice![now]);
        } else if let Ok(native) = seq
            .get("_native")
            .try_to::<Gd<crate::reload_seq::GSSimReloadSequence>>()
        {
            native.bind().show_plain(node, now);
        }
        return;
    }
    if model.get("_magazine").is_nil() || model.get("_magazines").is_nil() {
        return;
    }
    let Ok(mut art) = model.get("_art").try_to::<Obj>() else {
        return;
    };
    let rest = magazine_transform(&mut art);
    let own = own_magazine(model, &art);
    crate::zee_weapons::magazine::GSSimZeeMagazine::place(node, now, rest, own)
}

#[cfg(feature = "world_hold")]
pub(crate) fn magazine_transform(art: &mut Obj) -> Transform3D {
    if ART.extends(&art) && ART.own(&art) == 0 {
        use crate::weapon_fx::aim::{degrees, orientation, scaled};
        let basis =
            orientation(art.get("model_forward").to()) * degrees(art.get("magazine_rotation").to());
        Transform3D::new(
            scaled(basis, art.get("magazine_scale").to()),
            art.get("magazine_offset").to(),
        )
    } else {
        art.call("magazine_transform", &[]).to()
    }
}

#[cfg(feature = "world_hold")]
pub(crate) fn own_magazine(model: &Obj, art: &Obj) -> Option<Gd<Node3D>> {
    let own = art.get("hide_during_reload").to::<StringName>();
    if own.is_empty() {
        None
    } else {
        model
            .get("_weapon")
            .try_to::<Gd<Node3D>>()
            .ok()
            .and_then(|weapon| {
                weapon
                    .find_child_ex(&GString::from(&own))
                    .owned(false)
                    .done()
            })
            .and_then(|child| child.try_cast::<Node3D>().ok())
    }
}

pub(crate) fn end_sequence(model: &mut Obj) {
    if !view(model, 64) {
        model.call("_end_sequence", &[]);
        return;
    }
    stock_end(model)
}

fn stock_end(model: &mut Obj) {
    model.set("_seq", &Variant::nil());
    model.set("_seq_ran", &false.to_variant());
    model.set("_release", &0.0f64.to_variant());
    let mut pose = model.get("_pose").try_to::<Obj>().ok();
    if let Some(pose) = pose.as_mut() {
        release(pose, 0.0, 0.0)
    }
    if let Ok(mut props) = model.get("_props").try_to::<Gd<Node>>() {
        props.queue_free();
        model.set("_props", &Variant::nil());
    }
    #[cfg(feature = "world_hold")]
    if let Ok(mut art) = model.get("_art").try_to::<Obj>() {
        if let Some(pose) = pose
            && let Ok(mut tunables) = pose.get("tunables").try_to::<Obj>()
        {
            let keys = art.get("reload_keys");
            let keys = if keys.to::<VarArray>().is_empty() {
                super::reload::keys(model, true)
            } else {
                keys
            };
            tunables.set("reload_keys", &keys);
        }
        let own = own_magazine(model, &art);
        if let Ok(mut magazine) = model.get("_magazine").try_to::<Gd<Node3D>>() {
            magazine.set_visible(own.is_none() && !art.get("magazine_loose").booleanize());
            magazine.set_transform(magazine_transform(&mut art));
        }
        if let Some(mut own) = own {
            own.set_visible(true)
        }
    }
}

pub(super) fn charge(model: &mut Obj, fraction: f64, world: bool) {
    if world {
        model.set("_last_charge", &fraction.to_variant())
    } else if let Ok(mut pose) = model.get("_pose").try_to::<Obj>()
        && fraction.is_finite()
    {
        pose.set("_charge", &fraction.clamp(0.0, 1.0).to_variant());
    }
    #[cfg(feature = "world_hold")]
    {
        let mut fx = model.get("_charge_fx").try_to::<Gd<Node3D>>().ok();
        if fraction > 0.0
            && fx.is_none()
            && let Ok(mut node) = model.clone().try_cast::<Node3D>()
            && (if world {
                node.is_inside_tree() && model.get("effects").booleanize()
            } else {
                model.get("_built").booleanize()
            })
            && let Ok(mut script) =
                godot::tools::try_load::<Script>("res://addons/zee_weapons/view/zee_charge_fx.gd")
            && let Ok(mut ball) = script.call("new", &[]).try_to::<Gd<Node3D>>()
        {
            ball.set_name("ChargeFx");
            ball.set("follow", &model.callable("muzzle_transform").to_variant());
            if world {
                ball.set("with_light", &false.to_variant())
            }
            node.add_child(&ball);
            model.set("_charge_fx", &ball.to_variant());
            fx = Some(ball);
        }
        if let Some(fx) = fx {
            aw_view::charge_fx(fx, fraction)
        }
    }
}

pub(super) fn held(model: &mut Obj, guard: bool, draw: f64, swing: i64) {
    model.set("held_guard", &guard.to_variant());
    model.set("held_draw", &draw.to_variant());
    model.set("held_swing_style", &swing.to_variant());
}

pub(crate) fn switching(model: &mut Obj, on: bool) {
    if model.get("hide_while_switching").booleanize() {
        model.set("visible", &(!on).to_variant())
    }
}

static PROVIDER: Stock = Stock::new("zee_art_provider.gd", &["def_of", "tick_rate"]);
fn definition_of(id: &StringName) -> Option<Obj> {
    let mut pack =
        godot::tools::try_load::<Script>("res://addons/zee_weapons/content/zee_weapon_pack.gd")
            .ok()?;
    let mut catalogue = if let Ok(held) = pack.get("_view_catalogue").try_to::<Obj>() {
        held
    } else {
        let made = pack.call("catalogue", &[]).try_to::<Obj>().ok()?;
        pack.set("_view_catalogue", &made.to_variant());
        made
    };
    inventory::catalogue_def(&mut catalogue, id)
}
fn definition(model: &Obj) -> Option<Obj> {
    let id = model.get("_id").to::<StringName>();
    if id.is_empty() {
        return None;
    }
    let mut provider = model.get("art_provider").try_to::<Obj>().ok()?;
    if !PROVIDER.extends(&provider) || PROVIDER.own(&provider) & 1 != 0 {
        return provider.call("def_of", &vslice![id]).try_to().ok();
    }
    definition_of(&id)
}
pub(super) fn fitted(model: &mut Obj, code: i64) {
    if model.get("_fit_code").to::<i64>() == code || model.get("_id").to::<StringName>().is_empty()
    {
        return;
    }
    let Ok(mut catalogue) = model.get("attachments").try_to::<Obj>() else {
        return;
    };
    model.set("_fit_code", &code.to_variant());
    if let Some(base) = definition(model)
        && super::fitting::bits(&mut catalogue, &base) <= 32
    {
        let fit = super::fitting::decode(&mut catalogue, &base, code);
        #[cfg(feature = "world_hold")]
        dress::set(model, fit, true);
        #[cfg(not(feature = "world_hold"))]
        model.call("set_fitting", &vslice![fit]);
    }
}

fn cycle(model: &mut Obj) -> f64 {
    if !world(model, 128) {
        return model.call("_cycle_seconds", &[]).to();
    }
    let Some(def) = definition(model) else {
        return 1.5;
    };
    let ticks = def.get("reload_ticks").to::<i64>();
    if ticks <= 0 {
        return 1.5;
    }
    let mut rate = def.get("authored_tick_rate").to::<i64>();
    if rate <= 0 {
        rate = model
            .get("art_provider")
            .try_to::<Obj>()
            .map_or(64, |mut provider| {
                if !PROVIDER.extends(&provider) || PROVIDER.own(&provider) & 2 != 0 {
                    provider.call("tick_rate", &[]).to()
                } else {
                    64
                }
            })
    }
    (ticks as f64 / rate as f64).clamp(0.4, 6.0)
}

pub(crate) fn reloading(model: &mut Obj, on: bool) {
    let was = model.get("_reloading").booleanize();
    if was != on {
        if world(model, 64) {
            reset(model, true)
        } else {
            model.call("_reset_slot", &[]);
        }
        if on {
            model.set("_reload_time", &0.0f64.to_variant());
            let seconds = cycle(model);
            model.set("_reload_period", &seconds.to_variant());
        }
    }
    model.set("_reloading", &on.to_variant());
}

#[cfg(feature = "world_hold")]
fn load_state(model: &mut Obj, awake: &crate::world_awake::GSSimWorldAwake, slot: i64) {
    if !world(model, 256) {
        model.call("_load_state", &[]);
        return;
    }
    let row = awake.state(slot);
    if row.len() < 22 {
        return;
    }
    for (key, index) in [
        ("_action", 0),
        ("_kick", 3),
        ("_reload_blend", 5),
        ("_reload_time", 6),
        ("_sprint", 12),
        ("_wall_clock", 16),
        ("_wall_target", 17),
        ("_wall_amount", 18),
    ] {
        model.set(key, &row[index].to_variant());
    }
    model.set("_sprint_was_on", &(row[13] > 0.0).to_variant());
    model.set("_wall_was", &(row[18] > 0.0).to_variant());
    model.set("_support_sent", &awake.support_sent(slot).to_variant());
}

pub(crate) fn awake_lost(model: &mut Obj) -> bool {
    if !world(model, 512 | 64) {
        return false;
    }
    reset(model, true);
    true
}

pub(crate) fn awake_shown(model: &mut Obj, shown: bool) -> bool {
    if !world(model, 1024 | 2048) {
        return false;
    }
    show_in_hand(model, shown);
    true
}

fn show_in_hand(model: &mut Obj, shown: bool) {
    if let Ok(mut gun) = model.get("_weapon").try_to::<Gd<Node3D>>()
        && gun.is_visible() != shown
    {
        gun.set_visible(shown)
    }
    for mut part in model
        .get("_attachments")
        .to::<Array<Gd<Node3D>>>()
        .iter_shared()
    {
        if part.is_visible() != shown {
            part.set_visible(shown)
        }
    }
}

pub(super) fn reset(model: &mut Obj, again: bool) {
    #[cfg(feature = "world_hold")]
    let slot = model.get("_slot").to::<i64>();
    #[cfg(feature = "world_hold")]
    if slot >= 0
        && let Ok(mut awake) = model
            .get("_awake_by")
            .try_to::<Gd<crate::world_awake::GSSimWorldAwake>>()
    {
        load_state(model, &awake.bind(), slot);
        awake.bind_mut().close(slot);
    }
    model.set("_slot", &(-1i64).to_variant());
    if again
        && model.get("ticking").booleanize()
        && !model.get("_open_asked").booleanize()
        && model
            .clone()
            .try_cast::<Node3D>()
            .is_ok_and(|node| node.is_inside_tree())
        && !godot::classes::Engine::singleton().is_editor_hint()
    {
        model.set("_open_asked", &true.to_variant());
        model.call_deferred("_load_slot", &[]);
    }
}

#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn zee_end_sequence(mut model: Obj) {
        stock_end(&mut model)
    }
    #[func]
    fn zee_deploy(mut model: Obj, fraction: f64) {
        deploy(&mut model, fraction)
    }
    #[func]
    fn zee_reload(mut model: Obj, fraction: f64) {
        reload(&mut model, fraction)
    }
    #[func]
    fn zee_charge(mut model: Obj, fraction: f64, world: bool) {
        charge(&mut model, fraction, world)
    }
    #[func]
    fn zee_held(mut model: Obj, guard: bool, draw: f64, swing: i64) {
        held(&mut model, guard, draw, swing)
    }
    #[func]
    fn zee_switching(mut model: Obj, on: bool) {
        switching(&mut model, on)
    }
    #[func]
    fn zee_reloading(mut model: Obj, on: bool) {
        reloading(&mut model, on)
    }
    #[func]
    fn zee_definition(id: StringName) -> Option<Obj> {
        definition_of(&id)
    }
    #[func]
    fn zee_fitted(mut model: Obj, code: i64) {
        fitted(&mut model, code)
    }
    #[func]
    fn zee_reset(mut model: Obj, again: bool) {
        reset(&mut model, again)
    }
    #[func]
    fn zee_shown(mut rig: Obj, id: StringName, def: Option<Obj>) {
        stock_shown(&mut rig, id, def)
    }
    #[func]
    fn zee_fitting(mut rig: Obj, arsenal: Obj) {
        stock_fit(&mut rig, &arsenal)
    }
    #[func]
    fn zee_sprint(pose: StringName) -> VarArray {
        let (offset, turn) = sprint(&pose.to_string());
        varray![offset, turn]
    }
}
