//! `GSSimFxBreak`: everything `GSFxBreak.burst` does. It picks the material's look, reuses or builds the burst root with
//! its splinters, dust and crack, ends it when its time is up and keeps the parked ones. The node keeps its config, its
//! settings hook and its public functions; the config is read when a burst is asked for, so a menu change applies at once.
// the derive writes `base: base` for a class whose only field is its base
#![allow(clippy::redundant_field_names)]

use std::collections::HashMap;

use godot::classes::{
    AudioStream, AudioStreamPlayer3D, BoxMesh, CpuParticles3D, DisplayServer, Gradient, Node,
    Node3D, Os, PrismMesh, QuadMesh, RandomNumberGenerator, ResourceLoader, Script,
    StandardMaterial3D,
    base_material_3d::{CullMode, Feature, ShadingMode, Transparency},
    cpu_particles_3d::{EmissionShape, Parameter},
    geometry_instance_3d::ShadowCastingSetting,
};
use godot::prelude::*;

const CHANNEL: &str = "fx.break";
const SOUND_VARIANTS: u32 = 3;
const LIFETIME: f64 = 1.3;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    Glass,
    Wood,
    Metal,
    Stone,
    Plastic,
}

impl Kind {
    /// The material a name draws as; glass for anything unknown.
    fn of(name: &str) -> Self {
        match name.to_lowercase().as_str() {
            "wood" | "plank" | "crate" | "cardboard" | "paper" => Self::Wood,
            "metal" | "tin" | "plate" | "computer" => Self::Metal,
            "stone" | "concrete" | "rock" | "tile" | "brick" | "ceramic" => Self::Stone,
            "plastic" | "flesh" | "web" | "rubber" => Self::Plastic,
            _ => Self::Glass,
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Glass => "glass",
            Self::Wood => "wood",
            Self::Metal => "metal",
            Self::Stone => "stone",
            Self::Plastic => "plastic",
        }
    }

    const fn count(self) -> f64 {
        match self {
            Self::Glass => 28.,
            Self::Wood => 22.,
            Self::Metal => 18.,
            Self::Stone => 16.,
            Self::Plastic => 14.,
        }
    }

    const fn dusty(self) -> bool {
        matches!(self, Self::Wood | Self::Stone)
    }

    fn mesh(self) -> Gd<godot::classes::Mesh> {
        let mut mat = StandardMaterial3D::new_gd();
        mat.set_cull_mode(CullMode::DISABLED);
        mat.set_albedo(match self {
            Self::Glass => Color::from_rgba(0.75, 0.92, 1., 0.55),
            Self::Wood => Color::from_rgb(0.62, 0.43, 0.24),
            Self::Metal => Color::from_rgb(1., 0.82, 0.4),
            Self::Stone => Color::from_rgb(0.5, 0.5, 0.48),
            Self::Plastic => Color::from_rgb(0.85, 0.25, 0.2),
        });
        let size = match self {
            Self::Glass => {
                mat.set_transparency(Transparency::ALPHA);
                mat.set_shading_mode(ShadingMode::UNSHADED);
                let mut shard = PrismMesh::new_gd();
                shard.set_size(Vector3::new(0.07, 0.11, 0.01));
                shard.set_material(&mat);
                return shard.upcast();
            }
            Self::Wood => Vector3::new(0.035, 0.035, 0.26),
            Self::Metal => {
                mat.set_shading_mode(ShadingMode::UNSHADED);
                mat.set_feature(Feature::EMISSION, true);
                mat.set_emission(Color::from_rgb(1., 0.6, 0.2));
                Vector3::new(0.015, 0.015, 0.07)
            }
            Self::Stone => Vector3::new(0.08, 0.06, 0.07),
            Self::Plastic => Vector3::new(0.07, 0.04, 0.06),
        };
        let mut piece = BoxMesh::new_gd();
        piece.set_size(size);
        piece.set_material(&mat);
        piece.upcast()
    }
}

/// A burst root and its emitters. Children it does not need this time are out of the tree and freed with it.
struct Burst {
    root: Gd<Node3D>,
    serial: i64,
    pieces: Option<Gd<CpuParticles3D>>,
    dust: Option<Gd<CpuParticles3D>>,
    crack: Option<Gd<AudioStreamPlayer3D>>,
}

impl Burst {
    fn free_loose(&mut self) {
        free_loose(self.pieces.take());
        free_loose(self.dust.take());
        free_loose(self.crack.take());
    }

    fn free(mut self) {
        self.free_loose();
        if self.root.is_instance_valid() {
            self.root.queue_free();
        }
    }

    fn quiet(&mut self) {
        for emitter in [&mut self.pieces, &mut self.dust].into_iter().flatten() {
            emitter.set_emitting(false);
        }
        if let Some(crack) = &mut self.crack {
            crack.stop();
        }
        self.root.set_visible(false);
    }

    /// The splinters and, for a dusty material, the haze.
    fn throw(&mut self, kind: Kind, count: i32, up: Vector3, width: f64, looks: &mut Looks) {
        let mut p = self.pieces.get_or_insert_with(new_pieces).clone();
        set_amount(&mut p, count.max(1));
        p.set_direction(up);
        p.set_emission_sphere_radius((0.15 * width) as f32);
        p.set_mesh(&looks.mesh(kind));
        p.set_param_max(
            Parameter::INITIAL_LINEAR_VELOCITY,
            if kind == Kind::Metal { 5. } else { 3.5 },
        );
        attach(&mut self.root, Some(&p), true);
        p.restart();
        p.set_emitting(true);
        if !kind.dusty() {
            attach(&mut self.root, self.dust.as_ref(), false);
            return;
        }
        let quad = looks.dust_quad();
        let mut dust = self.dust.get_or_insert_with(|| new_dust(&quad)).clone();
        set_amount(&mut dust, (count / 3).max(2));
        dust.set_direction(up);
        dust.set_param_min(Parameter::SCALE, (0.45 * width) as f32);
        dust.set_param_max(Parameter::SCALE, (0.8 * width) as f32);
        dust.set_color_ramp(&looks.ramp(kind));
        attach(&mut self.root, Some(&dust), true);
        dust.restart();
        dust.set_emitting(true);
    }

    fn sound(&mut self, stream: Option<Gd<AudioStream>>, volume_db: f64, pitch: f64) -> f64 {
        let Some(stream) = stream else {
            attach(&mut self.root, self.crack.as_ref(), false);
            return 0.;
        };
        let mut crack = self
            .crack
            .get_or_insert_with(|| {
                let mut player = AudioStreamPlayer3D::new_alloc();
                player.set_name("Crack");
                player.set_unit_size(8.);
                player.set_max_distance(60.);
                player
            })
            .clone();
        crack.set_stream(&stream);
        crack.set_volume_db(volume_db as f32);
        crack.set_pitch_scale(pitch as f32);
        attach(&mut self.root, Some(&crack), true);
        crack.play();
        stream.get_length()
    }
}

fn free_loose<T: Inherits<Node>>(node: Option<Gd<T>>) {
    if let Some(node) = node
        && node.is_instance_valid()
    {
        let node: Gd<Node> = node.upcast();
        if node.get_parent().is_none() {
            node.free();
        }
    }
}

/// Puts `node` under `root` or takes it out, so a reused burst has exactly the children a fresh one would.
fn attach<T: Inherits<Node>>(root: &mut Gd<Node3D>, node: Option<&Gd<T>>, want: bool) {
    let Some(node) = node else {
        return;
    };
    let node: Gd<Node> = node.clone().upcast();
    let inside = node
        .get_parent()
        .is_some_and(|parent| parent.instance_id() == root.instance_id());
    if want && !inside {
        root.add_child(&node);
    } else if !want && inside {
        root.remove_child(&node);
    }
}

/// Setting an amount restarts the emitter's buffers, so only a changed one is set.
fn set_amount(p: &mut Gd<CpuParticles3D>, amount: i32) {
    if p.get_amount() != amount {
        p.set_amount(amount);
    }
}

fn new_pieces() -> Gd<CpuParticles3D> {
    let mut p = CpuParticles3D::new_alloc();
    p.set_name("Pieces");
    p.set_one_shot(true);
    p.set_explosiveness_ratio(0.95);
    p.set_use_local_coordinates(false);
    p.set_spread(70.);
    p.set_cast_shadows_setting(ShadowCastingSetting::OFF);
    p.set_gravity(Vector3::DOWN * 9.8);
    p.set_param_min(Parameter::ANGULAR_VELOCITY, -540.);
    p.set_param_max(Parameter::ANGULAR_VELOCITY, 540.);
    p.set_param_min(Parameter::INITIAL_LINEAR_VELOCITY, 1.);
    p.set_emission_shape(EmissionShape::SPHERE);
    p.set_lifetime(LIFETIME);
    p.set_param_min(Parameter::SCALE, 0.7);
    p.set_param_max(Parameter::SCALE, 1.5);
    p
}

fn new_dust(quad: &Gd<QuadMesh>) -> Gd<CpuParticles3D> {
    let mut dust = CpuParticles3D::new_alloc();
    dust.set_name("Dust");
    dust.set_one_shot(true);
    dust.set_explosiveness_ratio(1.);
    dust.set_use_local_coordinates(false);
    dust.set_spread(90.);
    dust.set_param_min(Parameter::INITIAL_LINEAR_VELOCITY, 0.3);
    dust.set_param_max(Parameter::INITIAL_LINEAR_VELOCITY, 1.2);
    dust.set_gravity(Vector3::UP * 0.2);
    dust.set_lifetime(0.9);
    dust.set_cast_shadows_setting(ShadowCastingSetting::OFF);
    dust.set_mesh(quad);
    dust
}

/// What bursts share: one mesh per material, the dust quad and its ramps, the crack recordings.
#[derive(Default)]
struct Looks {
    meshes: HashMap<Kind, Gd<godot::classes::Mesh>>,
    ramps: HashMap<Kind, Gd<Gradient>>,
    quad: Option<Gd<QuadMesh>>,
    streams: HashMap<(Kind, u32), Option<Gd<AudioStream>>>,
}

impl Looks {
    fn mesh(&mut self, kind: Kind) -> Gd<godot::classes::Mesh> {
        self.meshes
            .entry(kind)
            .or_insert_with(|| kind.mesh())
            .clone()
    }

    // A mid-tone, low-alpha haze: bright sprites stack to white, too dim and it vanishes.
    fn ramp(&mut self, kind: Kind) -> Gd<Gradient> {
        self.ramps
            .entry(kind)
            .or_insert_with(|| {
                let mut ramp = Gradient::new_gd();
                ramp.set_color(
                    0,
                    if kind == Kind::Wood {
                        Color::from_rgba(0.5, 0.44, 0.36, 0.35)
                    } else {
                        Color::from_rgba(0.5, 0.5, 0.48, 0.35)
                    },
                );
                ramp.set_color(1, Color::from_rgba(0.4, 0.36, 0.3, 0.));
                ramp
            })
            .clone()
    }

    fn dust_quad(&mut self) -> Gd<QuadMesh> {
        self.quad
            .get_or_insert_with(|| {
                let mut quad = QuadMesh::new_gd();
                quad.set_size(Vector2::ONE);
                quad.set_material(&super::body::fire::soft_material(Color::WHITE, false));
                quad
            })
            .clone()
    }

    fn stream(&mut self, kind: Kind, variant: u32) -> Option<Gd<AudioStream>> {
        self.streams
            .entry((kind, variant))
            .or_insert_with(|| {
                let path = format!(
                    "res://addons/gs_fx/art/break_sounds/{}_{variant}.ogg",
                    kind.name()
                );
                let stream = ResourceLoader::singleton()
                    .exists(&path)
                    .then(|| godot::tools::try_load::<AudioStream>(&path).ok())
                    .flatten();
                if stream.is_none() {
                    log("warn", "break sound missing", &vdict! { "path" => path });
                }
                stream
            })
            .clone()
    }
}

fn log(level: &str, message: &str, fields: &VarDictionary) {
    if let Ok(mut script) = godot::tools::try_load::<Script>("res://addons/gs_core/core/gs_log.gd")
    {
        script.call(level, vslice![CHANNEL, message, *fields]);
    }
}

fn flag(config: &Gd<Resource>, name: &str) -> bool {
    config.get(name).booleanize()
}

fn int(config: &Gd<Resource>, name: &str) -> i64 {
    config.get(name).try_to().unwrap_or_default()
}

fn num(config: &Gd<Resource>, name: &str) -> f64 {
    config.get(name).try_to().unwrap_or_default()
}

/// The particle multiplier after the platform: mobile and web take `light_scale`.
fn effective_scale(config: &Gd<Resource>) -> f64 {
    if !flag(config, "enabled") {
        return 0.;
    }
    let os = Os::singleton();
    let light = ["web", "android", "ios"]
        .iter()
        .any(|&feature| os.has_feature(feature));
    num(config, "scale")
        * if light {
            num(config, "light_scale")
        } else {
            1.
        }
}

#[derive(GodotClass)]
#[class(base=RefCounted, init)]
pub struct GSSimFxBreak {
    live: Vec<Burst>,
    idle: Vec<Burst>,
    looks: Looks,
    #[init(val = RandomNumberGenerator::new_gd())]
    rng: Gd<RandomNumberGenerator>,
    serial: i64,
    /// Why the last burst returned null, empty after one that spawned.
    #[var(no_set)]
    last_refusal: GString,
    #[var(no_set)]
    spawned: i64,
    #[var(no_set)]
    built: i64,
    base: Base<RefCounted>,
}

impl Drop for GSSimFxBreak {
    fn drop(&mut self) {
        for burst in self.live.iter_mut().chain(&mut self.idle) {
            burst.free_loose();
        }
    }
}

#[godot_api]
impl GSSimFxBreak {
    /// Zero seeds from the clock.
    #[func]
    fn seed(&mut self, value: i64) {
        if value == 0 {
            self.rng.randomize();
        } else {
            self.rng.set_seed(value as u64);
        }
    }

    #[func]
    fn canonical(name: GString) -> StringName {
        StringName::from(Kind::of(&name.to_string()).name())
    }

    #[func]
    fn effective_scale(config: Gd<Resource>) -> f64 {
        effective_scale(&config)
    }

    /// `GSFxBreak.burst` for its node `host`.
    #[func]
    fn burst(
        &mut self,
        mut host: Gd<Node>,
        config: Gd<Resource>,
        material: GString,
        at: Vector3,
        normal: Vector3,
        size: f64,
    ) -> Option<Gd<Node3D>> {
        crate::calls::hit("GSSimFxBreak.burst");
        self.last_refusal = GString::from(self.refusal(&host, &config));
        if !self.last_refusal.is_empty() {
            return None;
        }
        let kind = Kind::of(&material.to_string());
        let mut burst = self.take(&mut host, &config, kind);
        burst
            .root
            .set_global_transform(Transform3D::new(Basis::IDENTITY, at));
        burst.root.set_visible(true);
        self.serial += 1;
        burst.serial = self.serial;
        let up = if normal.length() > 0.001 {
            normal.normalized()
        } else {
            Vector3::UP
        };
        let width = size.clamp(0.1, 6.);
        let count = ((kind.count() * (0.5 + width * 0.5) * effective_scale(&config)).round() as i64)
            .min(int(&config, "max_particles")) as i32;
        let mut lifetime = 0.;
        if count > 0 {
            burst.throw(kind, count, up, width, &mut self.looks);
            lifetime = LIFETIME;
        } else {
            attach(&mut burst.root, burst.pieces.as_ref(), false);
            attach(&mut burst.root, burst.dust.as_ref(), false);
        }
        if flag(&config, "sounds") {
            let stream = self.looks.stream(kind, self.rng.randi() % SOUND_VARIANTS);
            let pitch = if stream.is_some() {
                f64::from(self.rng.randf_range(0.9, 1.1))
            } else {
                1.
            };
            lifetime = burst
                .sound(stream, num(&config, "volume_db"), pitch)
                .max(lifetime);
        } else {
            attach(&mut burst.root, burst.crack.as_ref(), false);
        }
        let root = burst.root.clone();
        self.live.push(burst);
        self.spawned += 1;
        let done = Callable::from_object_method(&self.to_gd(), "finish")
            .bind(&[self.serial.to_variant(), config.to_variant()]);
        host.get_tree()
            .create_timer(lifetime.max(0.1) + 0.3)
            .connect("timeout", &done);
        log(
            "trace",
            "break",
            &vdict! { "material" => kind.name(), "particles" => count },
        );
        Some(root)
    }

    /// Retires the burst `serial` if it is still live: one parked early and reused has a newer serial.
    #[func]
    fn finish(&mut self, serial: i64, config: Gd<Resource>) {
        if let Some(i) = self.live.iter().position(|b| b.serial == serial) {
            let burst = self.live.remove(i);
            self.retire(burst, &config);
        }
    }

    #[func]
    fn park_all(&mut self, config: Gd<Resource>) {
        while let Some(burst) = self.live.pop() {
            self.retire(burst, &config);
        }
    }

    #[func]
    fn clear_pool(&mut self) {
        for burst in self.idle.drain(..) {
            burst.free();
        }
    }

    #[func]
    fn live_count(&mut self) -> i64 {
        self.prune();
        self.live.len() as i64
    }

    #[func]
    fn idle_count(&self) -> i64 {
        self.idle.len() as i64
    }

    /// The meshes a first burst of each of `kinds` draws, and the dust quad; the cracks are loaded and kept.
    #[func]
    fn warm_items(&mut self, kinds: PackedStringArray, sounds: bool) -> Array<Gd<Resource>> {
        let mut out: Array<Gd<Resource>> = Array::new();
        let mut done: Vec<Kind> = Vec::new();
        for name in kinds.as_slice() {
            let kind = Kind::of(&name.to_string());
            if done.contains(&kind) {
                continue;
            }
            done.push(kind);
            out.push(&self.looks.mesh(kind).upcast::<Resource>());
            if sounds {
                for variant in 0..SOUND_VARIANTS {
                    self.looks.stream(kind, variant);
                }
            }
        }
        out.push(&self.looks.dust_quad().upcast::<Resource>());
        out
    }
}

impl GSSimFxBreak {
    fn refusal(&mut self, host: &Gd<Node>, config: &Gd<Resource>) -> &'static str {
        if !host.is_inside_tree() {
            return "not in the tree";
        }
        if !flag(config, "enabled") {
            return "disabled";
        }
        if DisplayServer::singleton().get_name() == "headless" && !flag(config, "headless") {
            return "headless";
        }
        self.prune();
        let most = int(config, "max_live");
        if most > 0 && self.live.len() as i64 >= most {
            return "too many live";
        }
        ""
    }

    /// Forgets the bursts somebody else freed.
    fn prune(&mut self) {
        self.live.retain_mut(|burst| {
            let kept = burst.root.is_instance_valid();
            if !kept {
                burst.free_loose();
            }
            kept
        });
    }

    /// A parked burst when pooling is on and one is idle, else a new one.
    fn take(&mut self, host: &mut Gd<Node>, config: &Gd<Resource>, kind: Kind) -> Burst {
        if flag(config, "pool") {
            while let Some(mut burst) = self.idle.pop() {
                if burst.root.is_instance_valid() {
                    return burst;
                }
                burst.free_loose();
            }
        }
        let mut root = Node3D::new_alloc();
        root.set_name(&format!("Break_{}", kind.name()));
        host.add_child(&root);
        self.built += 1;
        Burst {
            root,
            serial: 0,
            pieces: None,
            dust: None,
            crack: None,
        }
    }

    fn retire(&mut self, mut burst: Burst, config: &Gd<Resource>) {
        if !burst.root.is_instance_valid() {
            burst.free_loose();
            return;
        }
        let most = int(config, "pool_max_idle");
        if !flag(config, "pool") || (most > 0 && self.idle.len() as i64 >= most) {
            burst.free();
            return;
        }
        burst.quiet();
        self.idle.push(burst);
    }
}
