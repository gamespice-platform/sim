//! The local and network projectile visuals share the same scene and clocks.
use super::{GSSimZzFrame, Obj, floor, obj};
use crate::{gs_fx, stock::Stock};
use godot::{
    classes::{
        Gradient, MeshInstance3D, Node3D, OmniLight3D, SphereMesh,
        cpu_particles_3d::{EmissionShape, Parameter},
    },
    prelude::*,
};

static VIEW: Stock = Stock::new("zz_world_view.gd", &["throw", "land", "bounce", "blast"]);

pub(super) fn sound(view: &Obj, id: &str, at: Vector3) {
    if let Some(mut audio) = obj(view, "audio") {
        crate::zz_client_fx::hands_watch::at(&mut audio, &StringName::from(id), at);
    }
}

fn beam(view: &Obj, from: Vector3, to: Vector3, zap: bool) {
    let Ok(mut parent) = view.clone().try_cast::<Node3D>() else {
        return;
    };
    let mut node = Node3D::new_alloc();
    node.set_as_top_level(true);
    parent.add_child(&node);
    let mut tube = godot::classes::ClassDb::singleton()
        .instantiate("GSSimFxBeam")
        .to::<Gd<gs_fx::beam::GSSimFxBeam>>();
    let colour = if zap {
        Color::from_rgb(0.5, 0.85, 1.)
    } else {
        Color::from_rgb(0.9, 0.5, 1.)
    };
    tube.set("colour", &colour.to_variant());
    tube.set("width", &(if zap { 0.3f64 } else { 0.2 }).to_variant());
    node.add_child(&tube);
    tube.bind_mut().set_ends(from, to);
    if let Some(mut audio) = obj(view, "audio") {
        crate::zz::views::cue(
            &mut audio,
            &StringName::from("mutant"),
            if zap { "zap" } else { "grab" },
            from,
        );
    }
}

fn thrown(kind: &str) -> (Color, f32) {
    let (r, g, b, size) = match kind {
        "rock" => (0.45, 0.42, 0.4, 0.9),
        "pipe" => (0.2, 0.2, 0.22, 0.18),
        "shell" => (0.15, 0.15, 0.15, 0.3),
        "molotov" => (0.9, 0.5, 0.1, 0.15),
        "grenade" => (0.22, 0.3, 0.16, 0.16),
        "rocket" => (0.75, 0.75, 0.7, 0.2),
        "bile" => (0.45, 0.65, 0.1, 0.16),
        "goo_spit" => (0.02, 0.02, 0.04, 0.45),
        _ => (0.5, 0.85, 0.15, 0.25),
    };
    (Color::from_rgb(r, g, b), size)
}

#[godot_api(secondary)]
impl GSSimZzFrame {
    #[func]
    fn hazard_throw(id: i64, kind: StringName, from: Vector3, velocity: Vector3, mut view: Obj) {
        let _entered = crate::stock::entered(&view, "throw");
        if !VIEW.extends(&view) || VIEW.own(&view) & 1 != 0 {
            view.call("throw", vslice![id, kind, from, velocity]);
            return;
        }
        if kind == "beam_zap" || kind == "beam_pull" {
            beam(&view, from, from + velocity, kind == "beam_zap");
            return;
        }
        let Some(mut scene) = floor::scene(&view) else {
            return;
        };
        let Ok(mut parent) = view.clone().try_cast::<Node3D>() else {
            return;
        };
        let mut node = MeshInstance3D::new_alloc();
        node.set_name(&format!("Thrown_{id}"));
        let (colour, size) = thrown(&kind.to_string());
        let mut mesh = SphereMesh::new_gd();
        mesh.set_radius(size * 0.5);
        mesh.set_height(size);
        node.set_mesh(&mesh);
        node.set_material_override(&floor::material(&view, colour));
        parent.add_child(&node);
        node.set_global_position(from);
        if kind != "shell" {
            sound(&view, "woosh", from);
        }
        scene.bind_mut().throw(id, node.upcast(), velocity, kind);
    }

    #[func]
    fn hazard_bounce(id: i64, at: Vector3, velocity: Vector3, mut view: Obj) {
        let _entered = crate::stock::entered(&view, "bounce");
        if VIEW.own(&view) & 4 != 0 {
            view.call("bounce", vslice![id, at, velocity]);
            return;
        }
        if let Some(mut scene) = floor::scene(&view) {
            scene.bind_mut().bounce(id, at, velocity);
        }
    }

    #[func]
    fn hazard_land(id: i64, kind: StringName, at: Vector3, mut view: Obj) {
        let _entered = crate::stock::entered(&view, "land");
        if VIEW.own(&view) & 2 != 0 {
            view.call("land", vslice![id, kind, at]);
            return;
        }
        if let Some(mut scene) = floor::scene(&view)
            && scene
                .bind_mut()
                .land(id, at, kind == "pipe" || kind == "grenade")
            && kind == "rock"
        {
            sound(&view, "rock", at);
        }
    }

    #[func]
    fn hazard_blast(at: Vector3, radius: f64, kind: StringName, mut view: Obj) {
        let _entered = crate::stock::entered(&view, "blast");
        if VIEW.own(&view) & 8 != 0 {
            view.call("blast", vslice![at, radius, kind]);
            return;
        }
        let Some(mut scene) = floor::scene(&view) else {
            return;
        };
        let Ok(mut parent) = view.clone().try_cast::<Node3D>() else {
            return;
        };
        let mut node = Node3D::new_alloc();
        node.set_name("Blast");
        parent.add_child(&node);
        node.set_global_position(at);
        let bile = kind == "bile";
        let colour = if bile {
            Color::from_rgb(0.55, 0.75, 0.1)
        } else if kind == "slam" {
            Color::from_rgb(0.6, 0.55, 0.5)
        } else {
            Color::from_rgb(1., 0.6, 0.2)
        };
        let mut puff = gs_fx::body::fire::bare_particles(60, 0.8, colour, kind != "slam", 0.5);
        puff.set_one_shot(true);
        puff.set_explosiveness_ratio(0.95);
        puff.set_emission_shape(EmissionShape::SPHERE);
        puff.set_emission_sphere_radius((radius * 0.3).max(0.2) as f32);
        puff.set_spread(80.);
        puff.set_gravity(Vector3::UP * 1.5);
        puff.set_param_min(Parameter::INITIAL_LINEAR_VELOCITY, (radius * 1.2) as f32);
        puff.set_param_max(Parameter::INITIAL_LINEAR_VELOCITY, (radius * 2.4) as f32);
        puff.set_param_min(Parameter::SCALE, 0.2);
        puff.set_param_max(Parameter::SCALE, 0.5);
        let mut gradient = Gradient::new_gd();
        gradient.set_color(0, colour);
        gradient.set_color(
            1,
            Color::from_rgba(colour.r * 0.5, colour.g * 0.3, colour.b * 0.2, 0.),
        );
        puff.set_color_ramp(&gradient);
        node.add_child(&puff);
        let mut light = OmniLight3D::new_alloc();
        light.set_color(colour);
        light.set("omni_range", &(radius * 3.).to_variant());
        light.set("light_energy", &(if bile { 0f64 } else { 6. }).to_variant());
        light.set_position(Vector3::UP);
        node.add_child(&light);
        scene
            .bind_mut()
            .blast(node, light, if bile { 0.9 } else { 1.2 });
        sound(&view, if bile { "splat" } else { "explosion" }, at);
    }
}
