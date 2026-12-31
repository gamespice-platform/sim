//! Limb presentation on a stock zombie. A late join receives only the stump.
use super::GSSimZombieView;
use crate::stock::Stock;
use godot::classes::{Node, Node3D, Skeleton3D};
use godot::prelude::*;

static VIEW: Stock = Stock::new("zz_zombie_view.gd", &["stump_limb", "sever_limb"]);
static BLOOD: Stock = Stock::new("gs_fx_blood.gd", &["splat_burst", "splat_below"]);

fn spray(view: &Gd<Node3D>, point: Vector3, impulse: Vector3) {
    let Ok(mut blood) = view.get("blood").try_to::<Gd<Object>>() else {
        return;
    };
    let level = crate::npc_limbs::gore().map_or(0, |g| g.get("level").to::<i64>());
    if level < 2 || !point.is_finite() {
        return;
    }
    let along = impulse + Vector3::UP * (impulse.length() * 0.25).max(0.5);
    let count = if level < 3 { 3 } else { 6 };
    if !BLOOD.extends(&blood) || BLOOD.own(&blood) != 0 {
        blood.call("splat_burst", vslice![point, along, count, 0.7, 3.5]);
        blood.call("splat_below", vslice![point, 2.5]);
        return;
    }
    let Some(world) = blood
        .clone()
        .try_cast::<Node>()
        .ok()
        .and_then(|n| n.get_viewport())
        .and_then(|v| v.find_world_3d())
    else {
        return;
    };
    let mask = blood.get("mask").to::<i64>() as u32;
    let Ok(decals) = blood.get("decals").try_to::<Gd<Object>>() else {
        return;
    };
    let Ok(mut pool) = decals
        .get("_pool")
        .try_to::<Gd<crate::gs_fx::blood::GSSimFxBloodPool>>()
    else {
        return;
    };
    let mut pool = pool.bind_mut();
    pool.splat_burst(world.clone(), point, along, count, 0.7, 3.5, mask, 1.);
    pool.splat_ray(
        world,
        point + Vector3::UP * 0.5,
        Vector3::DOWN,
        2.5,
        mask,
        1.,
    );
}

pub(crate) fn draw(
    view: &mut Gd<Node3D>,
    limb: &StringName,
    def: &VarDictionary,
    impulse: Vector3,
    silent: bool,
) -> Option<Vector3> {
    let bit = if silent { 1 } else { 2 };
    if !VIEW.extends(view) || VIEW.own(view) & bit != 0 {
        return None;
    }
    Some(cut(view, limb, def, impulse, silent))
}

fn cut(
    view: &mut Gd<Node3D>,
    limb: &StringName,
    def: &VarDictionary,
    impulse: Vector3,
    silent: bool,
) -> Vector3 {
    let (Ok(sk), Ok(model)) = (
        view.get("_skeleton").try_to::<Gd<Skeleton3D>>(),
        view.get("_model").try_to::<Gd<Node>>(),
    ) else {
        return Vector3::INF;
    };
    if let Ok(mut core) = view.get("_core").try_to::<Gd<GSSimZombieView>>() {
        core.bind_mut().limb_gone(limb.clone());
    }
    let key = GString::from(&format!("{}/{}", view.get("body_id").stringify(), limb));
    let joint = crate::npc_limbs::gibs::cut(sk, &model, &key, limb, def, impulse, silent);
    super::super::world_view::fade_parts(view, limb, joint);
    if !silent {
        spray(view, joint, impulse);
    }
    joint
}

#[godot_api(secondary)]
impl GSSimZombieView {
    #[func]
    fn cut_limb(
        mut view: Gd<Node3D>,
        limb: StringName,
        def: VarDictionary,
        impulse: Vector3,
        silent: bool,
    ) -> Vector3 {
        cut(&mut view, &limb, &def, impulse, silent)
    }
}
