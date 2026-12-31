//! Native handoff from an arena weapon rig to the view and world models it drives.
use super::picture::GSSimRigPicture;
use crate::stock::Stock;
use godot::prelude::*;

type Obj = Gd<Object>;
pub(super) const SPENT: u32 = 1;
pub(super) const DEPLOY: u32 = 2;
pub(super) const RELOAD: u32 = 4;
pub(super) const CHARGE: u32 = 8;
const SPRINT: u32 = 16;
const DRIVE: u32 = 32;
pub(crate) const SWITCH: u32 = 2;
pub(crate) const WORLD_RELOAD: u32 = 4;
static VIEW: Stock = Stock::new(
    "aw_view_model.gd",
    &[
        "set_spent",
        "on_deploy",
        "on_reload",
        "on_charge",
        "set_sprinting",
        "drive",
    ],
);
static WORLD: Stock = Stock::new(
    "aw_world_model.gd",
    &[
        "set_spent",
        "on_switching",
        "on_reloading",
        "on_charge",
        "on_fitted",
        "on_aiming",
        "on_inspect",
        "_person_carry",
    ],
);
static RIG: Stock = Stock::new(
    "aw_weapon_rig.gd",
    &[
        "current_art",
        "drive_view",
        "_listen_at",
        "_weapon_shown",
        "_show_fitting",
        "_class_preset",
        "_stop_spin",
    ],
);
static ZEE_RIG: Stock = Stock::new("zee_weapon_rig.gd", &["drive_view", "view_punch"]);
static ZEE_VIEW: Stock = Stock::new("zee_view_model.gd", &["drive", "view_punch"]);
static PUNCH_RIG: Stock = Stock::new("aw_weapon_rig.gd", &["view_punch"]);
static PUNCH_VIEW: Stock = Stock::new("aw_view_model.gd", &["view_punch"]);
static ART: Stock = Stock::new(
    "aw_weapon_visual.gd",
    &["hip_muzzle", "view_transform", "orientation"],
);

pub(super) fn view_owns(view: &Obj, hook: u32) -> bool {
    if hook == DRIVE && ZEE_VIEW.extends(view) {
        return ZEE_VIEW.own(view) & 1 != 0;
    }
    !VIEW.extends(view) || VIEW.own(view) & hook != 0
}

pub(crate) fn world_owns(world: &Obj, hook: u32) -> bool {
    !WORLD.extends(world) || WORLD.own(world) & hook != 0
}

pub(crate) fn sprint(view: &mut Obj, on: &Variant) {
    if view_owns(view, SPRINT) {
        view.call("set_sprinting", &[on.clone()]);
    } else {
        view.set("_sprinting", on);
    }
}

pub(super) fn drive(
    view: &mut Obj,
    look: Vector2,
    speed: f64,
    floor: bool,
    crouch: bool,
    strafe: f64,
) {
    view.set("_strafe_given", &strafe.to_variant());
    view.set("_look", &look.to_variant());
    view.set("_speed", &speed.to_variant());
    view.set("_on_floor", &floor.to_variant());
    view.set("_crouched", &crouch.to_variant());
}

pub(crate) fn drive_rig(
    mut rig: Obj,
    look: Vector2,
    speed: f64,
    floor: bool,
    crouch: bool,
    strafe: f64,
) {
    let stock = RIG.extends(&rig) && RIG.own(&rig) & 2 == 0
        || ZEE_RIG.extends(&rig) && ZEE_RIG.own(&rig) & 1 == 0;
    if stock {
        GSSimRigPicture::drive_view(rig, look, speed, floor, crouch, strafe);
    } else {
        rig.call("drive_view", &vslice![look, speed, floor, crouch, strafe]);
    }
}

pub(crate) fn punch(rig: &Obj) -> Vector2 {
    let zee = ZEE_RIG.extends(rig) && ZEE_RIG.own(rig) & 2 == 0;
    if !zee && (!PUNCH_RIG.extends(rig) || PUNCH_RIG.own(rig) != 0) {
        return rig
            .clone()
            .call("view_punch", &[])
            .try_to()
            .unwrap_or_default();
    }
    let Ok(mut view) = rig.get("_view").try_to::<Obj>() else {
        return Vector2::ZERO;
    };
    let stock = if zee {
        ZEE_VIEW.extends(&view) && ZEE_VIEW.own(&view) & 2 == 0
    } else {
        PUNCH_VIEW.extends(&view) && PUNCH_VIEW.own(&view) == 0
    };
    if !stock {
        return view.call("view_punch", &[]).try_to().unwrap_or_default();
    }
    let Ok(pose) = view.get("_pose").try_to::<Gd<RefCounted>>() else {
        return Vector2::ZERO;
    };
    if zee {
        #[cfg(feature = "world_hold")]
        if let Ok(motion) = pose
            .get("_motion")
            .try_to::<Gd<crate::zee_weapons::pose::GSSimZeePose>>()
        {
            return motion.bind().view_punch(pose);
        }
        return Vector2::ZERO;
    }
    let kick = pose.get("_kick_rotation").to::<Vector3>();
    let share = pose
        .get("tunables")
        .try_to::<Obj>()
        .map_or(0.0, |t| t.get("camera_share").to::<f64>());
    Vector2::new(kick.x, kick.y) * share as f32
}

fn finite(value: f64, otherwise: f64) -> f64 {
    if value.is_finite() { value } else { otherwise }
}

#[cfg(feature = "world_hold")]
pub(super) fn deploy(view: &mut Obj, fraction: f64, per_tick: f64) {
    let base = finite(fraction, 1.0);
    view.set("_deploy_base", &base.to_variant());
    view.set("_deploy_per_tick", &finite(per_tick, 0.0).to_variant());
    if let Ok(mut pose) = view.get("_pose").try_to::<Obj>() {
        crate::weapon_fx::reload_step::set_deploy(&mut pose, base);
    }
}

#[cfg(feature = "world_hold")]
pub(super) fn reload(view: &mut Obj, fraction: f64, per_tick: f64, rounds: i64) {
    use crate::weapon_fx::reload_step::GSSimViewReloadStep;
    let base = finite(fraction, 0.0).clamp(0.0, 1.0);
    if rounds >= 0 {
        view.set("_rounds_in", &rounds.to_variant());
    }
    view.set("_reload_base", &base.to_variant());
    view.set(
        "_reload_per_tick",
        &finite(per_tick, 0.0).max(0.0).to_variant(),
    );
    if let Ok(node) = view.clone().try_cast::<Node3D>() {
        GSSimViewReloadStep::step(node, base);
    }
}

#[cfg(all(feature = "world_hold", feature = "present"))]
pub(super) fn charge(view: &mut Obj, fraction: f64, strain: f64) {
    use crate::grenade_pin::GSSimGrenadePin;
    let Ok(mut pose) = view.get("_pose").try_to::<Obj>() else {
        return;
    };
    let thrown = view.get("_art").try_to::<Obj>().is_ok_and(|a| {
        a.get("pose")
            .try_to::<StringName>()
            .is_ok_and(|p| p == "thrown")
    });
    let strain = if thrown {
        0.0
    } else {
        finite(strain, 0.0).clamp(0.0, 1.0)
    };
    pose.set("_strain", &strain.to_variant());
    if thrown {
        let windup = if fraction.is_finite() && fraction > 0.0 {
            (fraction / 0.1).min(1.0)
        } else {
            -1.0
        };
        view.set("_cook_windup", &windup.to_variant());
        if windup > 0.0
            && let Ok(pin) = view.get("_pin").try_to::<Obj>()
            && let Ok(mut native) = pin.get("_native").try_to::<Gd<GSSimGrenadePin>>()
        {
            native.bind_mut().pull();
        }
        let shown = windup.max(view.get("_game_windup").to::<f64>());
        pose.set("_windup_target", &shown.to_variant());
        return;
    }
    if fraction.is_finite() {
        let target = fraction.clamp(0.0, 1.0);
        pose.set("_charge_target", &target.to_variant());
        let shown = target.max(pose.get("_charge").to::<f64>());
        pose.set("_charge", &shown.to_variant());
    }
    let mut fx = view.get("_charge_fx").try_to::<Gd<Node3D>>().ok();
    if fx.is_none()
        && fraction > 0.0
        && view.get("_built").booleanize()
        && let Ok(mut factory) = view.get("_charge_type").try_to::<Obj>()
        && let Ok(mut node) = factory
            .call(
                "new",
                &[
                    view.get("view_layer"),
                    view.callable("is_scoped").to_variant(),
                ],
            )
            .try_to::<Gd<Node3D>>()
    {
        node.set_name("ChargeFx");
        node.set("follow", &view.callable("muzzle_transform").to_variant());
        view.clone().cast::<Node>().add_child(&node);
        view.set("_charge_fx", &node.to_variant());
        fx = Some(node);
    }
    if let Some(fx) = fx {
        charge_fx(fx, fraction);
    }
}

#[cfg(feature = "world_hold")]
pub(super) fn charge_fx(mut fx: Gd<Node3D>, fraction: f64) {
    use crate::weapon_fx::charge::GSSimChargeFx;
    let Ok(mut ball) = fx.get("_drawn").try_to::<Gd<GSSimChargeFx>>() else {
        return;
    };
    if fraction > 0.0 {
        if fx.get("_ball").is_nil() {
            fx.call("_build", &[]);
        }
        fx.set_process(true);
    }
    if ball
        .bind_mut()
        .charge_to(fx.clone(), fraction, fx.get("follow").to())
    {
        fx.emit_signal("fizzled", &[]);
    }
}

pub(crate) fn world_aiming(world: &mut Obj, on: bool) {
    #[cfg(feature = "world_hold")]
    if !world_owns(world, 32 | 128)
        && let Ok(mut model) = world.clone().try_cast::<Node3D>()
    {
        if !world
            .get_script()
            .is_some_and(|s| s.get("person_carry").booleanize())
        {
            return;
        }
        let Some(person) = crate::aw_world_ticks::person(&mut model) else {
            return;
        };
        let Ok(mut carry) = person.get("carry").try_to::<Obj>() else {
            return;
        };
        if carry.has_method("fired") && carry.has_method("set_class") {
            carry.set("raised", &on.to_variant())
        }
        return;
    }
    world.call("on_aiming", &vslice![on]);
}

pub(crate) fn inspect(world: &mut Obj, fraction: f64) {
    #[cfg(feature = "world_hold")]
    if !world_owns(world, 64)
        && let Ok(mut model) = world.clone().try_cast::<Node3D>()
    {
        let f = finite(fraction, 1.0).clamp(0.0, 1.0);
        if f >= 1.0 {
            return;
        }
        world.set("_inspect", &f.to_variant());
        world.set("_inspect_shown", &1.0f64.to_variant());
        world.set("_inspect_told", &true.to_variant());
        if let Ok(ticks) = world.get("_awake_by").try_to::<Obj>()
            && let Ok(mut awake) = ticks
                .get("awake")
                .try_to::<Gd<crate::world_awake::GSSimWorldAwake>>()
        {
            awake.bind_mut().inspect(world.get("_awake_slot").to(), f);
        } else {
            crate::aw_world_ticks::lost(&mut model)
        }
        return;
    }
    world.call("on_inspect", &vslice![fraction]);
}

pub(crate) fn world_charge(world: &mut Obj, fraction: f64) {
    if super::zee::world(world, 8) {
        super::zee::charge(world, fraction, true);
        return;
    }
    #[cfg(feature = "world_hold")]
    if !world_owns(world, 8) {
        if let Ok(fx) = world.get("_charge_fx").try_to::<Gd<Node3D>>() {
            charge_fx(fx, fraction);
        } else if fraction > 0.0
            && world.get("effects").booleanize()
            && world
                .clone()
                .try_cast::<Node3D>()
                .is_ok_and(|node| node.is_inside_tree())
        {
            world.call("on_charge", &vslice![fraction]);
            return;
        }
        world.set("_last_charge", &fraction.to_variant());
        return;
    }
    world.call("on_charge", &vslice![fraction]);
}

pub(crate) fn art_table(rig: &Obj) -> Option<VarDictionary> {
    let mut table = rig.get("_art_table").try_to::<Obj>().ok()?;
    let mut rows = table.get("_table").to::<VarDictionary>();
    if rows.is_empty() || table.get("_built_pending").booleanize() {
        rows = table.call("table", &[]).to();
    }
    Some(rows)
}

pub(super) fn current_art(rig: &Obj, def: Option<&Obj>) -> Option<Obj> {
    if !RIG.extends(rig) || RIG.own(rig) & 1 != 0 {
        return rig.clone().call("current_art", &[]).try_to().ok();
    }
    art_table(rig)?.get(&def?.get("id"))?.try_to().ok()
}

pub(super) fn weapon_shown(rig: &mut Obj, id: StringName, def: Option<Obj>) {
    if !RIG.extends(rig) || RIG.own(rig) & 8 != 0 {
        rig.call("_weapon_shown", &vslice![id, def]);
        return;
    }
    if let Some(table) = art_table(rig) {
        super::rig_hooks::GSSimRigHooks::weapon_shown(rig.clone(), id, def, table);
    }
}

pub(super) fn show_fitting(rig: &mut Obj, arsenal: &Obj) {
    if !RIG.extends(rig) || RIG.own(rig) & 16 != 0 {
        rig.call("_show_fitting", &[]);
        return;
    }
    stock_fitting(rig, arsenal);
}

pub(super) fn stock_fitting(rig: &mut Obj, arsenal: &Obj) {
    let mut world = rig.get("_world").try_to::<Obj>().ok();
    if let Some(model) = world.as_mut() {
        model.set("attachments", &arsenal.get("attachments"))
    }
    let slot = super::inventory::front(arsenal, arsenal.get("_current").to());
    let fit = slot
        .as_ref()
        .and_then(|s| s.get("fitting").try_to::<Obj>().ok());
    let key = fit.as_ref().map_or_else(GString::new, super::fitting::key);
    if rig.get("_shown_fit") == key.to_variant() {
        return;
    }
    rig.set("_shown_fit", &key.to_variant());
    let fit = fit.or_else(|| {
        let id = slot
            .as_ref()
            .map_or_else(StringName::default, super::inventory::slot_id);
        let mut class = arsenal.get("_fitting_type").to::<Obj>();
        Some(super::fitting::fitting(&mut class, &id.to_variant()))
    });
    if let Ok(mut view) = rig.get("_view").try_to::<Obj>() {
        #[cfg(feature = "world_hold")]
        if super::zee::view(&view, 0) {
            super::zee::set_fit(&mut view, fit.clone(), false)
        } else {
            view.call("set_fitting", &vslice![fit]);
        }
        #[cfg(not(feature = "world_hold"))]
        view.call("set_fitting", &vslice![fit]);
    }
    if let Some(mut model) = world {
        #[cfg(feature = "world_hold")]
        if super::zee::world(&model, 0) {
            super::zee::set_fit(&mut model, fit, true)
        } else {
            model.call("set_fitting", &vslice![fit]);
        }
        #[cfg(not(feature = "world_hold"))]
        model.call("set_fitting", &vslice![fit]);
    }
}

pub(super) fn stop_spin(rig: &mut Obj) {
    if RIG.extends(rig) && RIG.own(rig) & 64 == 0 {
        super::rig_hooks::GSSimRigHooks::stop_spin(rig.clone());
    } else {
        rig.call("_stop_spin", &[]);
    }
}

pub(super) fn listen(rig: &mut Obj) -> Variant {
    if !RIG.extends(rig) || RIG.own(rig) & 4 != 0 {
        return rig.call("_listen_at", &[]);
    }
    rig.get("_player")
        .try_to::<Gd<Node3D>>()
        .map_or(Vector3::ZERO, |player| player.get_global_position())
        .to_variant()
}

pub(super) fn class_preset(rig: &mut Obj, b: &Obj, def: &Obj) -> Vector3 {
    if !RIG.extends(rig) || RIG.own(rig) & 32 != 0 {
        return rig.call("_class_preset", &vslice![b, def]).to();
    }
    super::rig_hooks::GSSimRigHooks::class_preset(b.clone(), def.clone())
}

#[cfg(feature = "world_hold")]
pub(crate) fn hip(art: &Obj, fitting: Option<Obj>) -> Option<Vector3> {
    if !ART.extends(art) || ART.own(art) != 0 {
        return art
            .clone()
            .call("hip_muzzle", &[fitting.to_variant()])
            .try_to()
            .ok();
    }
    let forward = art.get("model_forward").to::<Vector3>();
    let mut local = art.get("muzzle_socket").to::<Vector3>();
    if !local.is_finite() {
        let mut distance = art.get("muzzle_distance").to::<f64>();
        if distance <= 0.0 {
            let mut models = godot::tools::try_load::<godot::classes::GDScript>(
                "res://addons/fc_weapons/art/aw_model_cache.gd",
            )
            .ok()?;
            distance = models
                .call(
                    "muzzle_distance",
                    &[art.get("model_path"), forward.to_variant()],
                )
                .to();
        }
        if let Some(fitting) = fitting {
            let mut dress = godot::tools::try_load::<godot::classes::GDScript>(
                "res://addons/fc_weapons/view/aw_attachment_dress.gd",
            )
            .ok()?;
            let reach = dress
                .call("muzzle_reach", &vslice![art, fitting])
                .to::<f64>();
            distance = distance.max(reach);
        }
        local = forward.normalized() * distance as f32 + art.get("muzzle_offset").to::<Vector3>();
    }
    let orientation = crate::weapon_fx::aim::orientation(forward);
    let rotation = crate::weapon_fx::aim::degrees(art.get("view_rotation").to());
    let scale = art.get("view_scale").to::<f64>();
    let basis = (orientation * rotation).scaled(Vector3::ONE * scale as f32);
    Some(basis * local + art.get("view_offset").to::<Vector3>())
}

#[cfg(feature = "world_hold")]
fn carry(world: &mut Obj) {
    let current = world.get("_carry");
    let script = world.get_script();
    let enabled = script
        .as_ref()
        .is_some_and(|s| s.get("person_carry").booleanize());
    let cached = script
        .as_ref()
        .is_some_and(|s| s.get("person_cache").booleanize());
    let owner = world.get("_owner_cache").try_to::<Obj>().ok();
    let known = owner
        .as_ref()
        .is_some_and(|person| person.get("carry") == current);
    if !enabled
        && current.is_nil()
        && world
            .get("_carry_for")
            .try_to::<StringName>()
            .is_ok_and(|name| name == "off")
    {
        return;
    }
    if !enabled || !cached || !known || world.get("_carry_for") != world.get("_id") {
        // New carrier or weapon: bind its class and kick, then the pose flags.
        #[cfg(feature = "world_hold")]
        if let Ok(mut model) = world.clone().try_cast::<Node3D>() {
            super::aw_hold::tell(&mut model, None);
            return;
        }
        world.call("_tell_carry", &[]);
        return;
    }
    let Ok(mut carry) = current.try_to::<Obj>() else {
        return;
    };
    for (name, flag, prior) in [
        ("switching", "_switching", "_told_switching"),
        ("reloading", "_reloading", "_told_reloading"),
    ] {
        let value = world.get(flag).booleanize();
        let state = i64::from(value);
        if world.get(prior).to::<i64>() != state {
            world.set(prior, &state.to_variant());
            carry.set(name, &value.to_variant());
        }
    }
}

#[cfg(feature = "world_hold")]
pub(crate) fn switching(world: &mut Obj, on: bool) {
    if super::zee::world(world, 2) {
        super::zee::switching(world, on);
        return;
    }
    world.set("_switching", &on.to_variant());
    carry(world);
    if world.get("hide_while_switching").booleanize() {
        world.set("visible", &(!on).to_variant());
    }
}

#[cfg(feature = "world_hold")]
fn cycle_seconds(world: &mut Obj) -> f64 {
    static CYCLE: Stock = Stock::new("aw_world_model.gd", &["_cycle_seconds"]);
    if CYCLE.own(world) != 0 {
        return world.call("_cycle_seconds", &[]).to();
    }
    let Some(def) = model_definition(world) else {
        return 1.5;
    };
    let ticks = def.get("reload_ticks").to::<i64>();
    if ticks <= 0 {
        return 1.5;
    }
    let rate = def.get("authored_tick_rate").to::<i64>();
    (ticks as f64 / if rate > 0 { rate as f64 } else { 64.0 }).clamp(0.4, 6.0)
}

pub(crate) fn model_definition(world: &Obj) -> Option<Obj> {
    let id = world.get("_id").to::<StringName>();
    if id.is_empty() {
        return None;
    }
    let mut class = godot::tools::try_load::<godot::classes::GDScript>(
        "res://addons/fc_weapons/content/aw_weapon_catalogue.gd",
    )
    .ok()?;
    let mut cat = if class.get("def_cache").booleanize() {
        class.get("_shared").try_to::<Obj>().ok()
    } else {
        None
    }
    .or_else(|| class.call("shared", &[]).try_to().ok())?;
    super::inventory::catalogue_def(&mut cat, &id)
}

pub(crate) fn model_fitting(world: &mut Obj, code: i64) {
    if super::zee::world(world, 32) {
        super::zee::fitted(world, code);
        return;
    }
    if world_owns(world, 16) {
        world.call("on_fitted", &vslice![code]);
        return;
    }
    stock_model_fitting(world, code);
}

pub(super) fn stock_model_fitting(world: &mut Obj, code: i64) {
    if world.get("_fit_code").to::<i64>() == code || world.get("_id").to::<StringName>().is_empty()
    {
        return;
    }
    let Ok(mut attachments) = world.get("attachments").try_to::<Obj>() else {
        return;
    };
    world.set("_fit_code", &code.to_variant());
    if let Some(def) = model_definition(world)
        && super::fitting::bits(&mut attachments, &def) <= 32
        && let Some(fit) = super::fitting::decode(&mut attachments, &def, code)
    {
        world.call("set_fitting", &vslice![fit]);
    }
}

#[cfg(feature = "world_hold")]
pub(crate) fn reloading(world: &mut Obj, on: bool) {
    if super::zee::world(world, 4) {
        super::zee::reloading(world, on);
        return;
    }
    use crate::world_awake::GSSimWorldAwake;
    let Ok(mut model) = world.clone().try_cast::<Node3D>() else {
        return;
    };
    let was = world.get("_reloading").booleanize();
    let owner = world.get("_awake_by").try_to::<Obj>().ok();
    if was && !on && owner.is_some() {
        crate::aw_world_ticks::pull_awake(&mut model);
    }
    if was != on {
        let elapsed = world.get("_reload_time").to::<f64>();
        let period = world.get("_reload_period").to::<f64>();
        if on || elapsed >= 0.7 * period {
            world.set("_seated_in", &(!on).to_variant());
            if let Ok(mut seated) = world.get("_seated").try_to::<Gd<Node3D>>() {
                seated.set_visible(!on);
            }
        }
        if on {
            world.set("_reload_time", &0.0f64.to_variant());
            let period = cycle_seconds(world).to_variant();
            world.set("_reload_period", &period);
            super::watched::detach(&mut model);
            super::watched::open(&mut model);
            if world.get("reload_heard").booleanize() {
                super::watched::hear(&mut model);
            }
        } else if world.get("_seq_slot").to::<i64>() >= 0 {
            super::watched::close(&mut model);
            super::aw_hold::rest(&mut model);
        }
        if let Some(owner) = owner.as_ref()
            && let Ok(mut awake) = owner.get("awake").try_to::<Gd<GSSimWorldAwake>>()
        {
            awake.bind_mut().set_reloading(
                world.get("_awake_slot").to(),
                on,
                world.get("_reload_period").to(),
            );
        } else {
            crate::aw_world_ticks::lost(&mut model);
        }
    }
    world.set("_reloading", &on.to_variant());
    if !world.get("_tick_wanted").booleanize() {
        crate::aw_world_ticks::run_stopped(&mut model);
    }
    if !world.get("_awake_by").is_nil() {
        crate::aw_world_ticks::tell_parts(&mut model);
    }
    carry(world);
}

#[godot_api(secondary)]
impl GSSimRigPicture {
    #[cfg(feature = "world_hold")]
    #[func]
    fn world_switching(mut world: Obj, on: bool) {
        switching(&mut world, on);
    }

    #[cfg(feature = "world_hold")]
    #[func]
    fn world_reloading(mut world: Obj, on: bool) {
        reloading(&mut world, on);
    }

    #[func]
    pub(crate) fn drive_view(
        mut rig: Obj,
        look: Vector2,
        speed: f64,
        floor: bool,
        crouch: bool,
        strafe: f64,
    ) {
        if !strafe.is_nan() {
            rig.set("_drive_strafe", &strafe.to_variant());
        }
        let Ok(mut view) = rig.get("_view").try_to::<Obj>() else {
            return;
        };
        if view_owns(&view, DRIVE) {
            view.call("drive", &vslice![look, speed, floor, crouch, strafe]);
        } else {
            drive(&mut view, look, speed, floor, crouch, strafe);
        }
    }

    #[func]
    fn drive_model(
        mut view: Obj,
        look: Vector2,
        speed: f64,
        floor: bool,
        crouch: bool,
        strafe: f64,
    ) {
        drive(&mut view, look, speed, floor, crouch, strafe);
    }

    #[cfg(feature = "world_hold")]
    #[func]
    fn deploy_view(mut view: Obj, fraction: f64, per_tick: f64) {
        deploy(&mut view, fraction, per_tick);
    }

    #[cfg(feature = "world_hold")]
    #[func]
    fn reload_view(mut view: Obj, fraction: f64, per_tick: f64, rounds: i64) {
        reload(&mut view, fraction, per_tick, rounds);
    }

    #[cfg(all(feature = "world_hold", feature = "present"))]
    #[func]
    fn charge_view(mut view: Obj, fraction: f64, strain: f64) {
        charge(&mut view, fraction, strain);
    }

    #[cfg(feature = "world_hold")]
    #[func]
    fn set_charge(fx: Gd<Node3D>, fraction: f64) {
        charge_fx(fx, fraction);
    }
}
