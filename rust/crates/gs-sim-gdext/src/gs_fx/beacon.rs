//! `GSFxBeacon.advance`.

use godot::classes::{
    AudioStreamPlayer3D, AudioStreamWav, BaseMaterial3D, CylinderMesh, MeshInstance3D, Node3D,
    StandardMaterial3D, TorusMesh, audio_stream_wav::Format,
};
use godot::prelude::*;

use crate::names::{held, names, read, write};
use crate::stock::Stock;

names!(Keys {
    advance,
    build,
    built = "_built",
    period,
    phase = "_phase",
    pings,
    ring_material = "_ring_material",
    ripple = "_ripple",
    ripple_material = "_ripple_material",
    ripple_scale,
    voice = "_voice",
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

static BEACONS: Stock = Stock::new("gs_fx_beacon.gd", &["advance", "build"]);

fn fade(material: Option<Gd<BaseMaterial3D>>, alpha: f64) {
    if let Some(mut m) = material {
        let mut colour = m.get_albedo();
        #[allow(clippy::cast_possible_truncation)] // a colour
        {
            colour.a = alpha as f32;
        }
        m.set_albedo(colour);
    }
}

/// Moves `marker` on by `delta`. Whether it pinged.
pub(crate) fn advance(marker: &mut Gd<Node3D>, delta: f64) -> bool {
    KEYS.with(|k| {
        if BEACONS.own(marker) & 1 != 0 {
            return marker.call(&k.advance, &[delta.to_variant()]).booleanize();
        }
        step(k, marker, delta)
    })
}

/// [`advance`] without asking for an override: what the script's own `advance` runs.
pub(crate) fn pulse(marker: &mut Gd<Node3D>, delta: f64) -> bool {
    KEYS.with(|k| step(k, marker, delta))
}

fn step(k: &Keys, marker: &mut Gd<Node3D>, delta: f64) -> bool {
    if !read::<bool>(marker, &k.built) {
        if BEACONS.own(marker) & 2 != 0 {
            marker.call(&k.build, &[]);
        } else {
            build(marker);
        }
    }
    let period: f64 = read(marker, &k.period);
    let mut phase = read::<f64>(marker, &k.phase) + delta.max(0.0);
    let pinged = phase >= period;
    if pinged {
        phase %= period;
        let pings: i64 = read(marker, &k.pings);
        write(marker, &k.pings, pings + 1);
        if let Some(mut voice) = held::<AudioStreamPlayer3D>(marker, &k.voice)
            && voice.is_inside_tree()
        {
            voice.play();
        }
    }
    write(marker, &k.phase, phase);
    let t = phase / period;
    if let Some(mut ripple) = held::<Node3D>(marker, &k.ripple) {
        let spread = 1.0 + (read::<f64>(marker, &k.ripple_scale) - 1.0) * t;
        #[allow(clippy::cast_possible_truncation)] // the engine's own vectors
        ripple.set_scale(Vector3::new(spread as f32, 0.25, spread as f32));
    }
    fade(
        held(marker, &k.ripple_material),
        0.8 * (1.0 - t) * (1.0 - t),
    );
    fade(held(marker, &k.ring_material), 0.95 + (0.55 - 0.95) * t);
    pinged
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFxBeacon {}

#[godot_api]
impl GSSimFxBeacon {
    /// Moves `marker` on by `delta`; whether it pinged. An override of `advance` is not asked: it may be the caller.
    #[func]
    fn advance(&self, mut marker: Gd<Node3D>, delta: f64) -> bool {
        crate::calls::hit("GSSimFxBeacon.advance");
        pulse(&mut marker, delta)
    }
}

fn ping() -> Gd<AudioStreamWav> {
    let rate = 22050;
    let frames = 2646;
    let mut data = Vec::with_capacity(frames * 2);
    let mut angle = 0.0;
    for i in 0..frames {
        let t = i as f64 / frames as f64;
        angle += std::f64::consts::TAU * 880.0 * (1.0 - 0.3 * t) / f64::from(rate);
        let envelope = (t * 30.0).min(1.0) * (1.0 - t) * (1.0 - t);
        let sample = (angle.sin() * envelope * 0.6 * 32767.0) as i16;
        data.extend_from_slice(&sample.to_le_bytes());
    }
    let mut wav = AudioStreamWav::new_gd();
    wav.set_format(Format::FORMAT_16_BITS);
    wav.set_mix_rate(rate);
    wav.set_data(&PackedByteArray::from(data));
    wav
}

fn material(mut colour: Color, alpha: f32, through: bool) -> Gd<StandardMaterial3D> {
    let mut mat = StandardMaterial3D::new_gd();
    colour.a = alpha;
    mat.set_albedo(colour);
    mat.set("shading_mode", &0i64.to_variant());
    mat.set("transparency", &1i64.to_variant());
    mat.set("cull_mode", &2i64.to_variant());
    mat.set("no_depth_test", &through.to_variant());
    mat
}

fn ring(marker: &mut Gd<Node3D>, colour: Color, name: &str, inner: f32, outer: f32, alpha: f32) {
    let mut torus = TorusMesh::new_gd();
    torus.set_inner_radius(inner);
    torus.set_outer_radius(outer);
    torus.set("rings", &48i64.to_variant());
    torus.set("ring_segments", &8i64.to_variant());
    let mut mesh = MeshInstance3D::new_alloc();
    mesh.set_name(name);
    let mat = material(colour, alpha, false);
    mesh.set_mesh(&torus);
    mesh.set_material_override(&mat);
    mesh.set("cast_shadow", &0i64.to_variant());
    mesh.set_scale(Vector3::new(1.0, 0.25, 1.0));
    mesh.set_position(Vector3::new(0., 0.06, 0.));
    marker.add_child(&mesh);
    let key = format!("_{}", name.to_lowercase());
    marker.set(key.as_str(), &mesh.to_variant());
    marker.set(format!("{key}_material").as_str(), &mat.to_variant());
}

fn build(marker: &mut Gd<Node3D>) {
    for key in ["_ring", "_ripple", "_column", "_voice"] {
        if let Ok(mut old) = marker.get(key).try_to::<Gd<godot::classes::Node>>() {
            old.queue_free();
        }
    }
    let colour = marker.get("colour").to::<Color>();
    let radius = marker.get("ring_radius").to::<f32>();
    ring(marker, colour, "Ring", radius * 0.775, radius, 0.95);
    ring(marker, colour, "Ripple", radius * 0.825, radius * 0.95, 0.8);
    let mut column = MeshInstance3D::new_alloc();
    column.set_name("Column");
    let mut cylinder = CylinderMesh::new_gd();
    cylinder.set_top_radius(0.09);
    cylinder.set_bottom_radius(0.09);
    let height = marker.get("column_height").to::<f32>();
    cylinder.set_height(height.max(0.01));
    cylinder.set_radial_segments(8);
    cylinder.set_rings(1);
    let mat = material(colour, 0.5, true);
    column.set_mesh(&cylinder);
    column.set_material_override(&mat);
    column.set_position(Vector3::new(
        0.,
        height * 0.5 + marker.get("column_base").to::<f32>(),
        0.,
    ));
    column.set("cast_shadow", &0i64.to_variant());
    column.set_visible(!marker.get("local_view").booleanize() && height > 0.0);
    marker.add_child(&column);
    marker.set("_column", &column.to_variant());
    marker.set("_column_material", &mat.to_variant());
    marker.set("_voice", &Variant::nil());
    if marker.get("ping_enabled").booleanize() {
        let mut voice = AudioStreamPlayer3D::new_alloc();
        voice.set_name("Ping");
        let stream = marker.get("ping_stream");
        voice.set(
            "stream",
            &if stream.is_nil() {
                ping().to_variant()
            } else {
                stream
            },
        );
        voice.set("unit_size", &20.0.to_variant());
        voice.set("max_distance", &marker.get("ping_range"));
        voice.set("volume_db", &marker.get("ping_volume_db"));
        voice.set("bus", &marker.get("ping_bus"));
        voice.set_position(Vector3::UP);
        marker.add_child(&voice);
        marker.set("_voice", &voice.to_variant());
    }
    if marker.get("_phase").to::<f64>() < 0.0 {
        let phase_now = marker.get("period");
        marker.set("_phase", &phase_now);
    }
    marker.set("_built", &true.to_variant());
}

#[godot_api(secondary)]
impl GSSimFxBeacon {
    #[func]
    fn build_marker(mut marker: Gd<Node3D>) {
        build(&mut marker);
    }
    #[func]
    fn synth_ping() -> Gd<AudioStreamWav> {
        ping()
    }
}
