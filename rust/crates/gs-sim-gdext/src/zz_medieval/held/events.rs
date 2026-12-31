use godot::classes::{
    AudioStream, AudioStreamPlayer3D, BoxMesh, CpuParticles3D, Node, Node3D, Script,
    StandardMaterial3D, base_material_3d::ShadingMode, cpu_particles_3d::Parameter,
};
use godot::prelude::*;
use godot::tools::try_load;

const VIEW: &str = "res://addons/zz_medieval_weapons/view/";
thread_local! {
    static CUES: VarDictionary = constants("zz_medieval_sound.gd","CUES");
    static COLORS: VarDictionary = constants("zz_medieval_impacts.gd","COLOURS");
}

fn constants(file: &str, key: &str) -> VarDictionary {
    try_load::<Script>(&format!("{VIEW}{file}"))
        .ok()
        .and_then(|s| s.get_script_constant_map().get(key))
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default()
}

pub(super) fn stream(cue: &StringName, id: &StringName) -> Option<Gd<AudioStream>> {
    let mut name = CUES
        .with(|c| c.get(cue))
        .and_then(|v| v.try_to::<StringName>().ok())
        .unwrap_or_default();
    if name.is_empty() && cue.to_string().starts_with("hit_") {
        name = "impact".into();
    }
    if cue == &StringName::from("draw") {
        match id.to_string().as_str() {
            "bow" => name = "bow_draw".into(),
            "crossbow" => name = "crossbow_load".into(),
            _ => {}
        }
    }
    if name.is_empty() {
        return None;
    }
    #[cfg(feature = "weapon")]
    return crate::gs_weapon::sounds::stock(&name, godot::global::randi() as i64);
    #[cfg(not(feature = "weapon"))]
    try_load::<Script>("res://addons/gs_weapon/core/gs_weapon_sound.gd")
        .ok()?
        .call("pick", &vslice![name, godot::global::randi() as i64])
        .try_to()
        .ok()
}

pub(super) fn cue(mut view: Gd<Node3D>, cue: StringName) {
    if !view.get("play_builtin_sounds").booleanize() || !view.is_inside_tree() {
        return;
    }
    let Some(sound) = stream(&cue, &view.get("weapon_id").to()) else {
        return;
    };
    let mut voice = view
        .get("_voice")
        .try_to::<Gd<AudioStreamPlayer3D>>()
        .unwrap_or_else(|_| {
            let mut voice = AudioStreamPlayer3D::new_alloc();
            voice.set_unit_size(6.);
            voice.set_max_distance(60.);
            view.add_child(&voice);
            view.set("_voice", &voice.to_variant());
            voice
        });
    voice.set_stream(&sound);
    voice.set_pitch_scale(godot::global::randf_range(0.95, 1.05) as f32);
    voice.play();
}

pub(super) fn loosed(mut view: Gd<Node3D>, charge: f64) {
    let mut xf = view.get_global_transform();
    let missile = view.get("_missile").try_to::<Gd<Node3D>>().ok();
    if let Some(missile) = &missile
        && view.is_inside_tree()
    {
        xf.origin = missile.get_global_position();
    }
    view.emit_signal("projectile_loosed", &vslice![xf, charge]);
    if !view.get("spawn_flight").booleanize()
        || !view.is_inside_tree()
        || !view
            .get("_row")
            .to::<VarDictionary>()
            .contains_key("projectile")
    {
        return;
    }
    let Some(mut parent) = view
        .get("flight_parent")
        .try_to::<Gd<Node>>()
        .ok()
        .or_else(|| view.get_tree()?.get_current_scene())
    else {
        return;
    };
    let cfg = view.get("_cfg").to::<VarDictionary>();
    let speed = super::number(&cfg, "speed", 60.);
    let low = super::number(&cfg, "min_speed", 20.);
    let gravity = super::number(&cfg, "gravity_scale", 1.);
    let Some(mut flight) = try_load::<Script>(&format!("{VIEW}zz_projectile_flight.gd"))
        .ok()
        .and_then(|mut s| s.call("new", &[]).try_to::<Gd<Node3D>>().ok())
    else {
        return;
    };
    flight.set_name("Flight");
    if let Some(art) = missile
        .and_then(|m| m.duplicate())
        .and_then(|node| node.try_cast::<Node3D>().ok())
    {
        let mut art = art;
        art.set_transform(Transform3D::IDENTITY);
        art.set_visible(true);
        flight.add_child(&art);
    }
    parent.add_child(&flight);
    flight.set_global_transform(xf);
    flight.set(
        "velocity",
        &(-xf.basis.col_c().normalized() * (low + (speed - low) * charge) as f32).to_variant(),
    );
    flight.set("gravity_scale", &gravity.to_variant());
    flight.set("mask", &view.get("flight_mask"));
}

pub(in crate::zz_medieval) fn burst(
    mut parent: Gd<Node>,
    point: Vector3,
    normal: Vector3,
    surface: StringName,
) -> Gd<CpuParticles3D> {
    let hard = matches!(surface.to_string().as_str(), "stone" | "steel" | "iron");
    let color = COLORS
        .with(|c| c.get(&surface).or_else(|| c.get(StringName::from("dirt"))))
        .and_then(|v| v.try_to().ok())
        .unwrap_or(Color::from_rgb(0.4, 0.3, 0.2));
    let mut chips = CpuParticles3D::new_alloc();
    chips.set_one_shot(true);
    chips.set_explosiveness_ratio(1.);
    chips.set_amount(if hard { 14 } else { 10 });
    chips.set_lifetime(0.35);
    chips.set_direction(if normal.length() > 0.01 {
        normal
    } else {
        Vector3::UP
    });
    chips.set_spread(55.);
    chips.set_param_min(Parameter::INITIAL_LINEAR_VELOCITY, 1.5);
    chips.set_param_max(
        Parameter::INITIAL_LINEAR_VELOCITY,
        if hard { 4. } else { 3. },
    );
    chips.set_gravity(Vector3::new(0., -9., 0.));
    chips.set_param_min(Parameter::SCALE, 0.5);
    chips.set_param_max(Parameter::SCALE, 1.);
    let mut mesh = BoxMesh::new_gd();
    mesh.set_size(Vector3::ONE * if hard { 0.02 } else { 0.035 });
    let mut material = StandardMaterial3D::new_gd();
    material.set_albedo(color);
    material.set_shading_mode(ShadingMode::UNSHADED);
    mesh.set_material(&material);
    chips.set_mesh(&mesh);
    parent.add_child(&chips);
    chips.set_global_position(point);
    let free = chips.callable("queue_free");
    chips.connect("finished", &free);
    chips.set_emitting(true);
    chips
}
