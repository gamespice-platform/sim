//! The living, the fallen and the things that fly all use the same camera for one frame.
use super::{scene::GSSimZombieScene, views::GSSimZombieViews};
use crate::game_frame::{num, obj};
use crate::stock::Stock;
use godot::classes::{Camera3D, Node3D};
use godot::prelude::*;

type Obj = Gd<Object>;
static WORLD: Stock = Stock::new(
    "zz_world_view.gd",
    &["present", "_refresh_fade", "_alpha_of"],
);
static VIEW: Stock = Stock::new("zz_zombie_view_fade.gd", &["set_fade"]);

fn fade(world: &mut Obj) {
    let own = WORLD.own(world);
    if own & 2 != 0 {
        world.call("_refresh_fade", &[]);
        return;
    }
    let Some(config) = obj(world, "fade_config") else {
        return;
    };
    let stacks = world.get("hard_stacks").to::<i64>();
    let enabled = config.get("mutant_fade");
    let floor = config.get("mutant_min_alpha");
    let per = config.get("mutant_fade_per_stack");
    let common = config.get("common_fade");
    let now = varray![stacks, enabled, floor, per, common];
    if now == world.get("_fade_seen").to::<VarArray>() {
        return;
    }
    world.set("_fade_seen", &now.to_variant());
    let minimum = num(&config, "mutant_min_alpha").clamp(0.05, 1.);
    let step = num(&config, "mutant_fade_per_stack").max(0.);
    let alpha = (1. - stacks.max(0) as f64 * step).clamp(minimum, 1.);
    let enabled = num(&config, "mutant_fade") as i64 == 1;
    let common = num(&config, "common_fade") as i64 == 1;
    for (_, value) in world.get("_zombies").to::<VarDictionary>().iter_shared() {
        let Ok(entry) = value.try_to::<VarDictionary>() else {
            continue;
        };
        let Some(mut view) = entry.get("view").and_then(|v| v.try_to::<Obj>().ok()) else {
            continue;
        };
        let kind = entry.get("kind").unwrap_or_default();
        let amount = if own & 4 != 0 {
            world.call("_alpha_of", &[kind]).to::<f64>()
        } else if enabled && (common || kind.to_string() != "common") {
            alpha
        } else {
            1.
        };
        if VIEW.own(&view) != 0 || (num(&view, "_fade") - amount).abs() >= 1e-5 {
            view.call("set_fade", vslice![amount]);
        }
    }
}

pub(crate) fn present(world: &mut Obj, delta: f64, listener: Vector3) {
    if !WORLD.extends(world) || WORLD.own(world) & 1 != 0 {
        world.call("present", vslice![delta, listener]);
        return;
    }
    draw(world, delta, listener);
}

fn draw(world: &mut Obj, delta: f64, listener: Vector3) {
    fade(world);
    let Ok(node) = world.clone().try_cast::<Node3D>() else {
        return;
    };
    let camera: Option<Gd<Camera3D>> = if node.is_inside_tree() {
        node.get_viewport()
            .and_then(|viewport| viewport.get_camera_3d())
    } else {
        None
    };
    if let Ok(views) = world.get("_views").try_to::<Gd<GSSimZombieViews>>()
        && let Some(lod) = obj(world, "lod")
    {
        let gone = GSSimZombieViews::present(
            views.clone(),
            delta,
            listener,
            camera.clone(),
            lod,
            obj(world, "audio"),
        );
        if !gone.is_empty() {
            let mut zombies = world.get("_zombies").to::<VarDictionary>();
            for &key in gone.as_slice() {
                zombies.remove(key);
            }
        }
        GSSimZombieViews::present_corpses(views, delta);
    }
    if let Ok(scene) = world.get("_scene").try_to::<Gd<GSSimZombieScene>>() {
        GSSimZombieScene::present(scene, delta, camera, node, 18.);
    }
}

#[godot_api(secondary)]
impl GSSimZombieViews {
    #[func]
    fn present_world(mut world: Obj, delta: f64, listener: Vector3) {
        draw(&mut world, delta, listener);
    }
}
