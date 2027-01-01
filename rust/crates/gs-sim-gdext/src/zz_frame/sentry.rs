//! Visual sentry placement, muzzle flashes and tracers.
use super::{GSSimZzFrame, Obj, floor};
use crate::stock::Stock;
use godot::{
    classes::{BoxMesh, MeshInstance3D, Node3D, OmniLight3D, PackedScene, StandardMaterial3D},
    prelude::*,
};

static VIEW: Stock = Stock::new(
    "zz_world_view_things.gd",
    &["add_turret", "fire_turret", "remove_turret", "_tracer"],
);

fn tracer(view: &mut Obj, from: Vector3, to: Vector3) {
    if VIEW.own(view) & 8 != 0 {
        view.call("_tracer", vslice![from, to]);
        return;
    }
    let Ok(mut parent) = view.clone().try_cast::<Node3D>() else {
        return;
    };
    let mut line = MeshInstance3D::new_alloc();
    let mut mesh = BoxMesh::new_gd();
    mesh.set_size(Vector3::new(0.025, 0.025, from.distance_to(to)));
    line.set_mesh(&mesh);
    let mut material = StandardMaterial3D::new_gd();
    material.set("shading_mode", &0i64.to_variant());
    material.set_albedo(Color::from_rgb(0.55, 0.95, 1.));
    line.set_material_override(&material);
    parent.add_child(&line);
    line.set_global_position((from + to) * 0.5);
    if from != to {
        line.look_at(to);
    }
    let mut tween = line.create_tween();
    let mut done = tween.tween_callback(&line.callable("queue_free"));
    done.set_delay(0.05);
}

#[godot_api(secondary)]
impl GSSimZzFrame {
    #[func]
    fn sentry_placed(id: i64, at: Vector3, yaw: f64, seconds: f64, mut view: Obj) {
        let _entered = crate::stock::entered(&view, "add_turret");
        if !VIEW.extends(&view) || VIEW.own(&view) & 1 != 0 {
            view.call("add_turret", vslice![id, at, yaw, seconds]);
            return;
        }
        let Some(mut scene) = floor::scene(&view) else {
            return;
        };
        let Ok(mut parent) = view.clone().try_cast::<Node3D>() else {
            return;
        };
        let model = view
            .get_script()
            .and_then(|script| {
                script
                    .get_path()
                    .to_string()
                    .rsplit_once("/game/")
                    .map(|(base, _)| format!("{base}/assets/turret/turret.glb"))
            })
            .and_then(|path| godot::tools::try_load::<PackedScene>(&path).ok())
            .and_then(|unit| unit.instantiate())
            .and_then(|node| node.try_cast::<Node3D>().ok());
        let mut node = model.unwrap_or_else(|| {
            floor::mesh(
                &mut view,
                Vector3::new(0.5, 1., 0.5),
                Color::from_rgb(0.3, 0.4, 0.45),
            )
        });
        node.set_name(&format!("Turret_{id}"));
        parent.add_child(&node);
        node.set_global_position(at);
        let child = |name: &str| {
            node.find_child_ex(name)
                .owned(false)
                .done()
                .and_then(|node| node.try_cast::<Node3D>().ok())
        };
        let mut head = child("Head");
        let gun = child("Gun");
        let mut muzzle = child("Muzzle");
        let mut flash = OmniLight3D::new_alloc();
        flash.set_color(Color::from_rgb(1., 0.8, 0.45));
        flash.set("omni_range", &5f64.to_variant());
        flash.set("light_energy", &0f64.to_variant());
        muzzle.as_mut().unwrap_or(&mut node).add_child(&flash);
        if let Some(head) = head.as_mut() {
            let mut rotation = head.get_rotation();
            rotation.y = yaw as f32;
            head.set_rotation(rotation);
        }
        scene
            .bind_mut()
            .add_turret(id, node, head, gun, muzzle, flash, yaw);
    }

    #[func]
    fn sentry_fired(id: i64, target: Vector3, mut view: Obj) {
        let _entered = crate::stock::entered(&view, "fire_turret");
        if VIEW.own(&view) & 2 != 0 {
            view.call("fire_turret", vslice![id, target]);
            return;
        }
        if let Some(mut scene) = floor::scene(&view)
            && let Ok(from) = scene.bind_mut().fire_turret(id, target).try_to::<Vector3>()
        {
            tracer(&mut view, from, target);
        }
    }

    #[func]
    fn sentry_ended(id: i64, mut view: Obj) {
        let _entered = crate::stock::entered(&view, "remove_turret");
        if VIEW.own(&view) & 4 != 0 {
            view.call("remove_turret", vslice![id]);
            return;
        }
        if let Some(mut scene) = floor::scene(&view) {
            scene.bind_mut().remove_turret(id);
        }
    }
}
