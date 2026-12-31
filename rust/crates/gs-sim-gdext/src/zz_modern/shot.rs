use super::{effects, pose, sound, view::GSSimModernView};
use crate::stock::Stock;
use godot::classes::{Node, Node3D, PhysicsRayQueryParameters3D};
use godot::prelude::*;

type View = Gd<Node3D>;
type Obj = Gd<Object>;
static LOCAL: Stock = Stock::new(
    "zz_view_model.gd",
    &["play_shot", "_on_used", "_on_reload_started", "_on_dry"],
);
static WORLD: Stock = Stock::new(
    "zz_world_model.gd",
    &["play_use", "_flash", "_shot_effects"],
);

fn hit(view: &View, from: Vector3, to: Vector3) -> Option<(Vector3, Vector3)> {
    let mut query = PhysicsRayQueryParameters3D::new_gd();
    query.set_from(from);
    query.set_to(to);
    let mut space = view.get_world_3d()?.get_direct_space_state()?;
    let hit = space.intersect_ray(&query);
    Some((
        hit.get("position")?.try_to().ok()?,
        hit.get("normal")?.try_to().ok()?,
    ))
}

fn eject(view: &View, holder: &View, id: &StringName, size: f64) {
    if let Some(point) = effects::eject(id) {
        effects::shell(
            view.clone().upcast(),
            holder.to_global(point),
            holder.get_global_basis().col_a(),
            size,
        );
    }
}

pub(super) fn local(mut view: View, strength: f64, yaw: f64) {
    if LOCAL.own(&view) & 1 != 0 {
        view.call("play_shot", &vslice![strength, yaw]);
        return;
    }
    let Ok(mut held) = view.get("pose").try_to::<pose::Pose>() else {
        return;
    };
    pose::fire(&mut held, strength, yaw);
    GSSimModernView::apply(view.clone());
    if held.get("motion").to::<StringName>() != StringName::from("gun") {
        return;
    }
    let id = view.get("weapon_id").to::<StringName>();
    let quiet = view.get("_quiet").booleanize();
    let suppressed = quiet
        || effects::row(&id)
            .get("suppressed")
            .is_some_and(|v| v.booleanize());
    let base = if suppressed { 0.35 } else { 1.0 };
    let size = base + 0.3 * (held.get("_kick_pitch").to::<f64>().abs() / 9.).min(1.);
    let Ok(muzzle) = view.get("_muzzle").try_to::<View>() else {
        return;
    };
    effects::flash(
        muzzle.clone(),
        size,
        id.clone(),
        true,
        quiet,
        pose::aimed(&held) >= 0.5,
    );
    if view.is_inside_tree()
        && let Ok(holder) = view.get("_holder").try_to::<View>()
    {
        eject(&view, &holder, &id, 0.7);
    }
    view.emit_signal("flashed", &vslice![id]);
    if !view.is_instance_valid() {
        return;
    }
    sound::play(&mut view, "fire".into());
    if !view.is_instance_valid() || !view.get("show_tracers").booleanize() || !view.is_inside_tree()
    {
        return;
    }
    let Some(camera) = view.get_viewport().and_then(|v| v.get_camera_3d()) else {
        return;
    };
    let origin = camera.get_global_position();
    let far = origin - camera.get_global_basis().col_c() * 80.;
    let hit = hit(&view, origin, far);
    effects::tracer(
        view.clone().upcast(),
        muzzle.get_global_position(),
        hit.map_or(far, |h| h.0),
    );
    if let Some((at, normal)) = hit
        && let Some(tree) = view.get_tree_or_null()
        && let Some(parent) = tree
            .get_current_scene()
            .or_else(|| crate::tree_root::of(&tree).map(|root| root.upcast::<Node>()))
    {
        effects::impact(parent, at, normal);
    }
}

pub(super) fn current(view: &View) -> Option<(Obj, Obj, Obj)> {
    let arsenal = view.get("arsenal").try_to::<Obj>().ok()?;
    let slot = arsenal
        .get("_slots")
        .to::<VarDictionary>()
        .get(&arsenal.get("_current"))?
        .try_to::<Obj>()
        .ok()?;
    let def = slot.get("def").try_to::<Obj>().ok()?;
    Some((arsenal, slot, def))
}

pub(super) fn seconds(arsenal: &Obj, def: &Obj, ticks: i64) -> f64 {
    #[cfg(feature = "weapon")]
    let ticks = crate::gs_weapon::carry::ticks_for(arsenal, def, ticks);
    #[cfg(not(feature = "weapon"))]
    let ticks = arsenal
        .clone()
        .call("ticks_for", &vslice![def, ticks])
        .to::<i64>();
    ticks as f64 / arsenal.get("tick_rate").to::<i64>().max(1) as f64
}

pub(super) fn used(outcome: Option<Obj>, mut view: View) {
    if LOCAL.own(&view) & 2 != 0 {
        view.call("_on_used", &vslice![outcome]);
        return;
    }
    let Some(outcome) = outcome.filter(|o| o.get("used").booleanize()) else {
        return;
    };
    let recoil = outcome.get("recoil").to::<Vector2>();
    let mut strength = if recoil == Vector2::ZERO {
        1.
    } else {
        f64::from(recoil.length())
    };
    let mut yaw = f64::NAN;
    if outcome.get("recoil_signed").booleanize()
        && let Some((arsenal, _, def)) = current(&view)
        && let Ok(ballistics) = def.get("tuning").try_to::<Obj>()
        && let Ok(mut held) = view.get("pose").try_to::<pose::Pose>()
    {
        let interval = seconds(&arsenal, &def, def.get("use_interval_ticks").to());
        let recovery = outcome.get("recoil_recovery").to::<f64>();
        let settle = (0.14 / interval.max(0.02)).clamp(0.8, 1.8) * (recovery / 6.).clamp(0.7, 1.4);
        held.set("settle", &settle.to_variant());
        strength = f64::from(recoil.x) / ballistics.get("recoil_pitch").to::<f64>().max(0.01);
        yaw = f64::from(recoil.y) / ballistics.get("recoil_yaw").to::<f64>().max(0.01);
    }
    local(view.clone(), strength, yaw);
    if view.is_instance_valid()
        && let Ok(mut held) = view.get("pose").try_to::<pose::Pose>()
    {
        let empty =
            current(&view).is_some_and(|(_, slot, _)| slot.get("magazine").to::<i64>() <= 0);
        let locked = empty && !view.get("_parts").to::<VarDictionary>().is_empty();
        held.set("slide_locked", &locked.to_variant());
    }
}

pub(super) fn dry(slot: i64, mut view: View) {
    if LOCAL.own(&view) & 8 != 0 {
        view.call("_on_dry", &vslice![slot]);
    } else {
        sound::play(&mut view, "dry".into());
    }
}

pub(super) fn reload(number: i64, mut view: View) {
    if LOCAL.own(&view) & 4 != 0 {
        view.call("_on_reload_started", &vslice![number]);
        return;
    }
    let Ok(mut held) = view.get("pose").try_to::<pose::Pose>() else {
        return;
    };
    let mut duration = 1.6;
    let mut empty = false;
    let mut per_round = false;
    if let Some((arsenal, slot, def)) = current(&view) {
        let loaded = slot.get("magazine").to::<i64>();
        empty = loaded <= 0;
        per_round = def.get("reload_per_round").booleanize();
        let mut ticks = def.get("reload_ticks").to::<i64>();
        if per_round {
            let space = def.get("magazine").to::<i64>() - loaded;
            ticks = def.get("reload_start_ticks").to::<i64>() + ticks * space.max(1);
        }
        duration = seconds(&arsenal, &def, ticks);
    }
    pose::start_reload(&mut held, duration, empty);
    let mut cues = view.get("_cues").to::<VarArray>();
    cues.clear();
    if per_round {
        sound::play(&mut view, "reload".into());
        return;
    }
    for (at, name) in [(0.28, "reload"), (0.68, "reload_in")] {
        cues.push(&varray![duration * at, &StringName::from(name)].to_variant());
    }
}

fn fired(world: &View) {
    let Ok(mut carry) = world.get("carry").try_to::<Obj>() else {
        return;
    };
    #[cfg(feature = "figure")]
    if let Ok(mut native) = carry
        .clone()
        .try_cast::<crate::carry_state::pose::GSSimCarryPose>()
    {
        native.bind_mut().fired();
        return;
    }
    carry.call("fired", &[]);
}

fn flash(world: &mut View, muzzle: View, id: StringName) {
    if WORLD.own(world) & 2 != 0 {
        world.call("_flash", &[]);
        return;
    }
    let quiet = world.get("_quiet").booleanize();
    let suppressed = quiet
        || effects::row(&id)
            .get("suppressed")
            .is_some_and(|v| v.booleanize());
    effects::flash(
        muzzle,
        if suppressed { 0.15 } else { 0.35 },
        id,
        false,
        quiet,
        false,
    );
}

pub(super) fn remote(mut world: View) {
    if WORLD.own(&world) & 1 != 0 {
        world.call("play_use", &[]);
        return;
    }
    fired(&world);
    let Ok(mut held) = world.get("pose").try_to::<pose::Pose>() else {
        return;
    };
    if held.get("motion").to::<StringName>() != StringName::from("gun") || !world.is_inside_tree() {
        pose::fire(&mut held, 1., f64::NAN);
        return;
    }
    let Ok(muzzle) = world.get("_muzzle").try_to::<View>() else {
        return;
    };
    let id = world.get("weapon_id").to::<StringName>();
    world.emit_signal(
        "sound_requested",
        &vslice![StringName::from("fire"), id, muzzle.get_global_position()],
    );
    if !world.is_instance_valid() {
        return;
    }
    if world
        .get("carry")
        .try_to::<Obj>()
        .ok()
        .is_some_and(|c| c.get("aim").to::<f64>() < 0.85)
    {
        if world.get("_shot_wait").to::<f64>() < 0. {
            world.set("_shot_wait", &0.25.to_variant());
            flash(&mut world, muzzle, id);
        }
        return;
    }
    flash(&mut world, muzzle, id);
    remote_effects(&mut world);
}

pub(super) fn remote_effects(world: &mut View) {
    if WORLD.own(world) & 4 != 0 {
        world.call("_shot_effects", &[]);
        return;
    }
    world.set("_shot_wait", &(-1.0).to_variant());
    if let Ok(mut held) = world.get("pose").try_to::<pose::Pose>() {
        pose::fire(&mut held, 1., f64::NAN);
    }
    fired(world);
    if !world.is_inside_tree() {
        return;
    }
    let Ok(muzzle) = world.get("_muzzle").try_to::<View>() else {
        return;
    };
    let from = muzzle.get_global_position();
    let far = from - muzzle.get_global_basis().col_c() * 60.;
    let end = hit(world, from, far).map_or(far, |h| h.0);
    effects::tracer(world.clone().upcast(), from, end);
    eject(world, world, &world.get("weapon_id").to(), 1.);
}
