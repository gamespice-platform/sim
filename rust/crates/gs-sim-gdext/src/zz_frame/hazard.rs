//! Hazard floor visuals, remote and local, including the lifetime of their lights and sounds.
use super::{GSSimZzFrame, Obj, flight, floor, obj};
use crate::any_dict::AnySet as _;
use crate::{
    gs_fx::{self, body, desk::GSSimFxDesk},
    stock::Stock,
    zz_asks::dict,
    zz_client_fx::worn::{GSSimZzWorn, loop_sound},
};
use godot::{
    classes::{
        AudioStreamOggVorbis, AudioStreamPlayer3D, CylinderMesh, MeshInstance3D, Node3D,
        OmniLight3D, ShaderMaterial, StandardMaterial3D, Timer,
    },
    prelude::*,
};

static VIEW: Stock = Stock::new(
    "zz_world_view.gd",
    &[
        "add_hazard",
        "remove_hazard",
        "_on_hazard_gone",
        "_attach_cloud",
    ],
);

fn pool(node: &mut Gd<Node3D>, colour: Color, radius: f64) {
    let mut shape = CylinderMesh::new_gd();
    shape.set_top_radius(1.);
    shape.set_bottom_radius(1.);
    shape.set_height(0.02);
    let mut material = StandardMaterial3D::new_gd();
    material.set_albedo(colour);
    material.set("transparency", &1i64.to_variant());
    material.set("emission_enabled", &true.to_variant());
    material.set(
        "emission",
        &(Color::from_rgb(colour.r, colour.g, colour.b) * 0.6).to_variant(),
    );
    let mut disc = MeshInstance3D::new_alloc();
    disc.set_name("Pool");
    disc.set_mesh(&shape);
    disc.set_material_override(&material);
    disc.set_scale(Vector3::new(0.2, 1., 0.2) * radius as f32);
    node.add_child(&disc);
}

fn surface(view: &Gd<Node3D>, node: &mut Gd<Node3D>, kind: &str, radius: f64, height: f64) {
    let (fx, sound, reach) = match kind {
        "box_fire" => (
            body::fire::area(radius, if height > 0. { height } else { 2.8 }),
            "fire_loop",
            50.,
        ),
        "box_electric" => (
            body::arcs::ball((radius * 0.25).clamp(0.8, 2.), 18),
            "electric_loop",
            50.,
        ),
        "box_lava" => (body::surface::surface(radius, true), "lava_loop", 40.),
        _ => (body::surface::surface(radius, false), "acid_loop", 40.),
    };
    let Some(mut fx) = fx else { return };
    if kind == "box_fire"
        && let Ok(mut mat) = fx.get("_material").try_to::<Gd<ShaderMaterial>>()
    {
        mat.set_shader_parameter("fade", &1f64.to_variant());
    }
    if kind == "box_electric" {
        fx.set_position(Vector3::UP * 1.5);
        let mut timer = Timer::new_alloc();
        timer.set_wait_time(0.25);
        timer.set_autostart(true);
        timer.connect("timeout", &GSSimZzFrame::strike_callable(node, &fx, radius));
        node.add_child(&timer);
    }
    node.add_child(&fx);
    loop_sound(view, node, sound, reach, 0.);
    node.set_meta("box_fx", &fx.to_variant());
}

fn retire(node: &mut Gd<Node3D>) {
    if !node.has_meta("box_fx") {
        node.queue_free();
        return;
    }
    for mut child in node.get_children().iter_shared() {
        if child.is_class("AudioStreamPlayer3D") || child.is_class("Timer") {
            child.queue_free();
        }
    }
    if let Ok(mut fx) = node.get_meta("box_fx").try_to::<Gd<Node3D>>()
        && fx.is_instance_valid()
    {
        let path = fx
            .get_script()
            .map(|s| s.get_path().to_string())
            .unwrap_or_default();
        if path.ends_with("/gs_fx_surface.gd") {
            body::surface::drain(&mut fx, 1.);
        } else if path.ends_with("/gs_fx_fire.gd") {
            body::put_out(&mut fx, 0.6);
        } else {
            fx.queue_free();
        }
    }
    let mut tween = node.create_tween();
    tween.tween_interval(3.);
    tween.tween_callback(&node.callable("queue_free"));
}

fn ticking(view: &mut Gd<Node3D>, node: &mut Gd<Node3D>, radius: f64, life: f64) {
    if let Some(mut tick) = loop_sound(view, node, "bomb_ticking", 40., 0.) {
        tick.play_ex()
            .from_position((-life).rem_euclid(3.) as f32)
            .done();
    }
    let mut sparks = gs_fx::sparks::emitter(16, Color::from_rgb(1., 0.72, 0.28));
    sparks.set_position(Vector3::UP * 0.4);
    sparks.set_emitting(true);
    node.add_child(&sparks);
    if radius < 0.45 {
        if let Some(layer) = view.get_node_or_null("BoxBodies")
            && let Ok(mut worn) = layer.get("_worn").try_to::<Gd<GSSimZzWorn>>()
            && let Ok(game) = layer.get("_game").try_to::<Obj>()
        {
            worn.bind_mut().ride(node.clone(), game, 1);
        }
        return;
    }
    let Some(path) = view.get_script().map(|s| s.get_path().to_string()) else {
        return;
    };
    let Some((root, _)) = path.rsplit_once("game/") else {
        return;
    };
    let Ok(stream) = godot::tools::try_load::<AudioStreamOggVorbis>(&format!(
        "{root}sounds/box/tick_tock_boom.ogg"
    )) else {
        return;
    };
    let mut player = AudioStreamPlayer3D::new_alloc();
    player.set_stream(&stream);
    player.set_bus("SFX");
    player.set_max_distance(80.);
    player.set_unit_size(12.);
    let finished = player.callable("queue_free");
    player.connect("finished", &finished);
    view.add_child(&player);
    player.set_global_position(node.get_global_position());
    if life <= 0.7 {
        player.play_ex().from_position((0.7 - life) as f32).done();
    } else {
        let mut tween = player.create_tween();
        tween.tween_interval(life - 0.7);
        tween.tween_callback(&player.callable("play"));
    }
}

fn cloud(
    view: &mut Obj,
    node: &mut Gd<Node3D>,
    fire: bool,
    at: Vector3,
    radius: f64,
    seconds: f64,
) {
    if VIEW.own(view) & 8 != 0 {
        view.call(
            "_attach_cloud",
            vslice![*node, i64::from(fire), at, radius, seconds],
        );
        return;
    }
    let Some(mut effects) = obj(view, "effects") else {
        return;
    };
    if fire {
        if !effects
            .clone()
            .try_cast::<godot::classes::Node>()
            .is_ok_and(|n| n.is_inside_tree())
        {
            return;
        }
        let Some(mut cloud) = body::fire::area(radius, 2.1) else {
            return;
        };
        if let Ok(mut mat) = cloud.get("_material").try_to::<Gd<ShaderMaterial>>() {
            mat.set_shader_parameter("fade", &1f64.to_variant());
        }
        node.add_child(&cloud);
        cloud.set_global_position(at);
        if let Ok(parent) = view.clone().try_cast::<Node3D>() {
            loop_sound(&parent, &mut cloud, "fire_loop", 40., 0.);
        }
        let mut timer = Timer::new_alloc();
        timer.set_wait_time(seconds.max(0.001));
        timer.set_one_shot(true);
        timer.set_autostart(true);
        timer.connect("timeout", &GSSimZzFrame::fire_callable(&cloud));
        cloud.add_child(&timer);
    } else {
        let xf = Transform3D::new(
            Basis::IDENTITY.scaled(Vector3::ONE * radius as f32 * 0.5),
            at,
        );
        let cloud = if let Ok(desk) = effects.get("_desk").try_to::<Gd<GSSimFxDesk>>() {
            GSSimFxDesk::spawn(desk, StringName::from("smoke_cloud"), xf, 1.)
        } else {
            effects
                .call("spawn", vslice![StringName::from("smoke_cloud"), xf])
                .try_to()
                .ok()
        };
        if let Some(mut cloud) = cloud {
            cloud.reparent(&*node);
            let mut tween = cloud.create_tween();
            tween.tween_interval(seconds);
            tween.tween_callback(&cloud.callable("queue_free"));
        }
    }
}

impl GSSimZzFrame {
    fn strike_callable(node: &Gd<Node3D>, fx: &Gd<Node3D>, radius: f64) -> Callable {
        let node = node.clone();
        let fx = fx.clone();
        Callable::from_fn("area_strike", move |_| {
            if node.is_instance_valid() && fx.is_instance_valid() {
                let angle = godot::global::randf() * std::f64::consts::TAU;
                let out = Vector3::new(angle.cos() as f32, 0., angle.sin() as f32)
                    * (radius * godot::global::randf().sqrt()) as f32;
                let target = node.get_global_position() + out;
                body::arcs::strike(
                    node.clone().upcast(),
                    fx.get_global_position(),
                    target,
                    0.18,
                );
            }
        })
    }
    fn fire_callable(node: &Gd<Node3D>) -> Callable {
        let node = node.clone();
        Callable::from_fn("area_burned", move |_| {
            if node.is_instance_valid() {
                body::put_out(&mut node.clone(), 0.6);
            }
        })
    }
}

/// Takes hazard `id` off the map: a view's own `remove_hazard` is asked first.
fn removed(id: i64, mut view: Obj) {
    if VIEW.own(&view) & 2 != 0 {
        view.call("remove_hazard", vslice![id]);
        return;
    }
    let node = dict(&view, "_hazards")
        .remove(id)
        .and_then(|v| v.try_to::<Gd<Node3D>>().ok());
    if let Some(mut scene) = floor::scene(&view) {
        scene.bind_mut().settle(id);
    }
    if let Some(mut node) = node
        && node.is_instance_valid()
    {
        if VIEW.own(&view) & 4 != 0 {
            view.call("_on_hazard_gone", vslice![node]);
        } else {
            retire(&mut node);
        }
    }
}

#[godot_api(secondary)]
impl GSSimZzFrame {
    #[func]
    fn area_added(
        id: i64,
        kind: StringName,
        at: Vector3,
        radius: f64,
        seconds: f64,
        height: f64,
        mut view: Obj,
    ) {
        let _entered = crate::stock::entered(&view, "add_hazard");
        if !VIEW.extends(&view) || VIEW.own(&view) & 1 != 0 {
            view.call("add_hazard", vslice![id, kind, at, radius, seconds, height]);
            return;
        }
        removed(id, view.clone());
        let Some(mut scene) = floor::scene(&view) else {
            return;
        };
        let Ok(mut parent) = view.clone().try_cast::<Node3D>() else {
            return;
        };
        let mut node = Node3D::new_alloc();
        node.set_name(&format!("Hazard_{id}"));
        parent.add_child(&node);
        node.set_global_position(at + Vector3::UP * 0.03);
        node.set_meta("life", &seconds.to_variant());
        dict(&view, "_hazards").set(id, &node);
        let name = kind.to_string();
        match name.as_str() {
            "box_acid" | "box_lava" | "box_fire" | "box_electric" | "acid" => {
                if name == "acid" {
                    flight::sound(&view, "splat", at);
                }
                surface(&parent, &mut node, &name, radius, height);
            }
            "fire" => {
                cloud(&mut view, &mut node, true, at, radius, seconds);
                pool(&mut node, Color::from_rgba(1., 0.45, 0.08, 0.35), radius);
            }
            "smoke" => {
                cloud(&mut view, &mut node, false, at, radius, seconds);
                return;
            }
            "heal" => pool(&mut node, Color::from_rgba(0.3, 1., 0.45, 0.3), radius),
            "ticking" => ticking(&mut parent, &mut node, radius, seconds),
            "flash" => {
                let mut burst = OmniLight3D::new_alloc();
                burst.set_color(Color::from_rgb(1., 1., 0.95));
                burst.set("omni_range", &radius.to_variant());
                burst.set("light_energy", &16f64.to_variant());
                burst.set_position(Vector3::UP * 1.2);
                node.add_child(&burst);
                return;
            }
            "goo" | "goo_trail" => {
                if name == "goo" {
                    flight::sound(&view, "splat", at);
                }
                pool(&mut node, Color::from_rgba(0.02, 0.02, 0.04, 0.85), radius);
            }
            _ => pool(&mut node, Color::from_rgba(0.45, 0.85, 0.12, 0.55), radius),
        }
        scene.bind_mut().grow(id, node, radius);
    }

    #[func]
    fn area_removed(id: i64, view: Obj) {
        let _entered = crate::stock::entered(&view, "remove_hazard");
        removed(id, view);
    }
}
