//! The empty magazine takes the same flight path and lifetime as a case.
use super::{rig_hooks::GSSimRigHooks, view_shot};
use crate::game_frame::obj;
use crate::shot_frame::GSSimShotFrame;
use crate::shot_play::{away, beyond, rule};
use crate::stock::Stock;
use godot::classes::node::DuplicateFlags;
use godot::classes::{MeshInstance3D, VisualInstance3D};
use godot::obj::EngineBitfield as _;
use godot::prelude::*;

type Obj = Gd<Object>;
type Model = Gd<Node3D>;

static RIG: Stock = Stock::new("aw_weapon_rig.gd", &["draws_shots"]);
static FX: Stock = Stock::new(
    "aw_shot_fx.gd",
    &["play_part", "_throw_part", "_too_far", "_on_view_layer"],
);

#[godot_api(secondary)]
impl GSSimRigHooks {
    #[func]
    fn part_thrown(&self, part: Model, velocity: Vector3, spin: Vector3, rig: Obj) {
        Self::part_stock(rig, part, velocity, spin);
    }

    #[func]
    fn draws_shots(rig: Obj) -> bool {
        obj(&rig, "_fx").is_some()
            && rig
                .get("_view")
                .try_to::<Model>()
                .is_ok_and(|view| view_shot::draws(&view))
    }

    #[func]
    fn part_stock(mut rig: Obj, part: Model, velocity: Vector3, spin: Vector3) {
        if rig.get("_replaying").booleanize() {
            return;
        }
        let Ok(mut fx) = rig.get("_fx").try_to::<Model>() else {
            return;
        };
        let draws = if RIG.own(&rig) != 0 {
            rig.call("draws_shots", &[]).booleanize()
        } else {
            Self::draws_shots(rig.clone())
        };
        if !draws {
            return;
        }
        let Ok(view) = rig.get("_view").try_to::<Model>() else {
            return;
        };
        fx.set("first_person_layer", &view.get("view_layer"));
        let (port, scale) = view_shot::magazine_port(&view);
        if !FX.extends(&fx) || FX.own(&fx) & 1 != 0 {
            fx.call("play_part", vslice![part, port, velocity, spin, scale]);
        } else {
            Self::play_part(fx, part, port, velocity, spin, scale);
        }
    }

    #[func]
    fn play_part(
        mut fx: Model,
        part: Model,
        port: Transform3D,
        velocity: Vector3,
        spin: Vector3,
        scale: f64,
    ) {
        if !fx.get("visuals").booleanize()
            || !fx.get("eject_shells").booleanize()
            || fx.get("max_shells").to::<i64>() <= 0
        {
            return;
        }
        if FX.own(&fx) & 2 != 0 {
            fx.call("_throw_part", vslice![part, port, velocity, spin, scale]);
        } else {
            Self::throw_part(fx, part, port, velocity, spin, scale);
        }
    }

    #[func]
    fn throw_part(
        mut fx: Model,
        part: Model,
        port: Transform3D,
        velocity: Vector3,
        spin: Vector3,
        scale: f64,
    ) {
        if !fx.is_inside_tree() || !part.is_instance_valid() || !part.is_inside_tree() {
            return;
        }
        let at = part.get_global_transform();
        let limit = rule(&fx.clone().upcast(), "light_distance");
        let hooks = FX.own(&fx);
        let far = if hooks & 4 != 0 {
            fx.call("_too_far", vslice![at.origin, limit]).booleanize()
        } else {
            !fx.get("first_person").booleanize() && beyond(away(&fx, at.origin), limit)
        };
        if far {
            return;
        }

        let Some(mut copy) = part
            .duplicate_node_ex()
            .flags(DuplicateFlags::from_ord(0))
            .done_or_null()
            .and_then(|node| node.try_cast::<Node3D>().ok())
        else {
            return;
        };
        let middle = centre(&part);
        let mut holder = MeshInstance3D::new_alloc();
        holder.set_meta("aw_thrown_part", &true.to_variant());
        holder.set_as_top_level(true);
        copy.set_transform(Transform3D::new(Basis::IDENTITY, -middle));
        copy.set_visible(true);
        holder.add_child(&copy);
        holder.set_visible(false);
        fx.add_child(&holder);
        if fx.get("first_person").booleanize() {
            if hooks & 8 != 0 {
                fx.call("_on_view_layer", vslice![holder]);
            } else {
                let layer = fx.get("first_person_layer").to::<i64>();
                if layer > 0 {
                    view_layer(holder.clone().upcast(), 1 << (layer - 1));
                }
            }
        }
        fx.set_process(true);
        let frame = Transform3D::new(at.basis, at * middle);
        GSSimShotFrame::magazine(&mut fx, holder, frame, port, velocity, spin, scale);
    }
}

fn view_layer(node: Gd<Node>, mask: u32) {
    if !node.is_class("Light3D")
        && let Ok(mut visual) = node.clone().try_cast::<VisualInstance3D>()
    {
        visual.set_layer_mask(mask);
    }
    for child in node.get_children().iter_shared() {
        view_layer(child, mask);
    }
}

#[cfg(feature = "world_hold")]
fn centre(part: &Model) -> Vector3 {
    super::zee::dress::bounds(part, part).center()
}

#[cfg(not(feature = "world_hold"))]
fn centre(part: &Model) -> Vector3 {
    let mut all = None;
    let inverse = part.get_global_transform().affine_inverse();
    let mut nodes = vec![part.clone().upcast::<Node>()];
    while let Some(node) = nodes.pop() {
        if let Ok(mesh) = node.clone().try_cast::<MeshInstance3D>() {
            let bounds = inverse * mesh.get_global_transform() * mesh.get_aabb();
            all = Some(all.map_or(bounds, |previous: Aabb| previous.merge(bounds)));
        }
        nodes.extend(node.get_children().iter_shared());
    }
    all.unwrap_or_default().center()
}
