//! Bad weather, time of day and level brightness on what a level already draws: its sun and fill lights, its
//! environment and sky, and the baked light of the surface shaders that declare `gs_sky_flat`, `gs_sky_mul` and
//! `gs_sky_lamps`. Everything written is restored exactly when the weather clears and the time and level are the map's.

use godot::classes::{
    DirectionalLight3D, Engine, GeometryInstance3D, INode, Material, Mesh, MeshInstance3D,
    MultiMeshInstance3D, Node, ShaderMaterial, Sky, SubViewport, Viewport, WorldEnvironment,
    sky::ProcessMode,
};
use godot::prelude::*;
use std::collections::{HashMap, HashSet};
use std::f64::consts::PI;

/// How fast weather and brightness ease toward their target, in full ranges a second.
const EASE: f64 = 0.35;
/// The mood sky replaces the map's own from this much cloud.
const SKY_FROM: f64 = 0.04;
/// Steps of cloud, storm and brightness the sky is redrawn in: each one rebuilds its radiance map.
const SKY_STEPS: f64 = 40.0;
/// Seconds between two looks at whether the level was replaced.
const LEVEL_CHECK_SEC: f64 = 0.5;

/// What the level is under, before it is turned into numbers.
#[derive(Clone, Copy, PartialEq)]
struct Mood {
    overcast: f64,
    storm: f64,
    level: f64,
}

const CLEAR: Mood = Mood {
    overcast: 0.0,
    storm: 0.0,
    level: 1.0,
};

/// The factors everything is drawn with.
#[derive(Clone, Copy)]
struct Look {
    overcast: f64,
    storm: f64,
    /// 1 in day, 0 at night.
    day: f64,
    /// 1 with the sun on the horizon.
    warm: f64,
    level: f64,
    tint: Color,
    bright: f64,
    sun_dir: Option<Vector3>,
}

fn smooth(a: f64, b: f64, x: f64) -> f64 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn mix(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

fn blend(a: Color, b: Color, t: f64) -> Color {
    let t = t as f32;
    Color::from_rgba(
        a.r + (b.r - a.r) * t,
        a.g + (b.g - a.g) * t,
        a.b + (b.b - a.b) * t,
        a.a,
    )
}

fn times(a: Color, b: Color, k: f64) -> Color {
    let k = k as f32;
    Color::from_rgba(a.r * b.r * k, a.g * b.g * k, a.b * b.b * k, a.a)
}

fn grey(c: Color) -> Color {
    let y = c.r * 0.299 + c.g * 0.587 + c.b * 0.114;
    Color::from_rgba(y, y, y * 1.04, c.a)
}

/// `hour` below zero is the map's own light.
fn look(mood: Mood, hour: f64) -> Look {
    let (mut day, mut warm, mut sun_dir) = (1.0, 0.0, None);
    if hour >= 0.0 {
        let turn = (hour - 6.0) / 12.0 * PI;
        let height = turn.sin();
        day = smooth(-0.12, 0.3, height);
        warm = (1.0 - smooth(0.05, 0.55, height.abs())) * (1.0 - mood.overcast);
        // By night the same light is the moon, on the other side of the sky.
        let up = (height.abs() * 1.0).max(0.12);
        let east = turn.cos() * if height < 0.0 { -1.0 } else { 1.0 };
        sun_dir = Some(Vector3::new(east as f32, up as f32, 0.35).normalized());
    }
    let white = Color::from_rgb(1.0, 1.0, 1.0);
    let night = Color::from_rgb(0.85, 0.93, 1.1);
    let mut tint = blend(night, white, day);
    tint = blend(tint, Color::from_rgb(1.2, 0.82, 0.6), warm);
    let bright = mix(0.3, 1.0, day) * mood.level * (1.0 - 0.18 * mood.overcast - 0.25 * mood.storm);
    Look {
        overcast: mood.overcast,
        storm: mood.storm,
        day,
        warm,
        level: mood.level,
        tint,
        bright,
        sun_dir,
    }
}

#[derive(Clone, Copy)]
enum What {
    SunEnergy,
    SunColour,
    SunShadow,
    SunTurn,
    FillEnergy,
    FillColour,
    Ambient,
    AmbientColour,
    Background,
    BackgroundColour,
    FogColour,
}

/// One property this has a say in: the value it found, and the value it left.
struct Prop {
    on: Gd<Object>,
    name: StringName,
    what: What,
    base: Variant,
    wrote: Option<Variant>,
}

impl Prop {
    fn new(on: Gd<Object>, name: &str, what: What) -> Self {
        let name = StringName::from(name);
        let base = on.get(&name);
        Self {
            on,
            name,
            what,
            base,
            wrote: None,
        }
    }

    fn value(&self, l: &Look) -> Variant {
        let float = || self.base.try_to_relaxed::<f64>().unwrap_or(1.0);
        let colour = || {
            self.base
                .try_to::<Color>()
                .unwrap_or(Color::from_rgb(1.0, 1.0, 1.0))
        };
        match self.what {
            What::SunEnergy => {
                (float() * (1.0 - 0.9 * l.overcast) * mix(0.2, 1.0, l.day) * l.level).to_variant()
            }
            What::SunShadow => (float() * (1.0 - l.overcast)).to_variant(),
            What::SunColour => {
                times(blend(colour(), grey(colour()), l.overcast), l.tint, 1.0).to_variant()
            }
            What::SunTurn => match l.sun_dir {
                // A light shines along its -Z.
                Some(d) => Vector3::new(-d.y.asin(), d.x.atan2(d.z), 0.0).to_variant(),
                None => self.base.clone(),
            },
            What::FillEnergy => {
                (float() * (1.0 - 0.45 * l.overcast) * mix(0.25, 1.0, l.day) * l.level).to_variant()
            }
            What::FillColour => {
                times(blend(colour(), grey(colour()), l.overcast), l.tint, 1.0).to_variant()
            }
            What::Ambient => (float()
                * mix(0.4, 1.0, l.day)
                * l.level
                * (1.0 + 0.25 * l.overcast - 0.3 * l.storm))
                .to_variant(),
            What::AmbientColour => times(
                blend(colour(), grey(colour()), 0.8 * l.overcast),
                l.tint,
                1.0,
            )
            .to_variant(),
            What::Background => (float() * l.level).to_variant(),
            What::BackgroundColour => times(
                blend(colour(), grey(colour()), l.overcast),
                l.tint,
                l.bright,
            )
            .to_variant(),
            What::FogColour => times(colour(), l.tint, l.bright.min(1.2)).to_variant(),
        }
    }

    /// `adopt`: what another writer left is the new value to scale.
    fn apply(&mut self, l: &Look) {
        if !self.on.is_instance_valid() {
            return;
        }
        let adopt = matches!(
            self.what,
            What::Ambient | What::AmbientColour | What::Background | What::FogColour
        );
        if adopt {
            let now = self.on.get(&self.name);
            if self.wrote.as_ref() != Some(&now) {
                self.base = now;
            }
        }
        let next = self.value(l);
        self.on.set(&self.name, &next);
        // Read back: the engine stores f32.
        self.wrote = Some(self.on.get(&self.name));
    }

    fn drifted(&self) -> bool {
        self.on.is_instance_valid()
            && self
                .wrote
                .as_ref()
                .is_some_and(|w| *w != self.on.get(&self.name))
    }

    fn restore(&mut self) {
        if let Some(wrote) = self.wrote.take()
            && self.on.is_instance_valid()
            && (!self.writes_adopted() || self.on.get(&self.name) == wrote)
        {
            self.on.set(&self.name, &self.base);
        }
    }

    fn writes_adopted(&self) -> bool {
        matches!(
            self.what,
            What::Ambient | What::AmbientColour | What::Background | What::FogColour
        )
    }
}

struct SkySwap {
    sky: Gd<Sky>,
    own: Option<Gd<Material>>,
    own_mode: ProcessMode,
    swapped: bool,
}

/// The sky, sun and baked light of one level under weather, time of day and brightness.
#[derive(GodotClass)]
#[class(base = Node)]
pub struct GSSimSkyLight {
    props: Vec<Prop>,
    skies: Vec<SkySwap>,
    surfaces: Vec<Gd<ShaderMaterial>>,
    mood_sky: Option<Gd<ShaderMaterial>>,
    weather: Option<Gd<Object>>,
    now: Mood,
    goal: Mood,
    hour: f64,
    cycle_sec: f64,
    drawn: Option<[i64; 4]>,
    /// What the sky was last drawn for, in coarser steps.
    sky_drawn: Option<[i64; 3]>,
    root: Option<Gd<Node>>,
    /// The environment and sky of the bound level, to notice new ones.
    environment: [Option<InstanceId>; 2],
    until_check: f64,
    base: Base<Node>,
}

#[godot_api]
impl INode for GSSimSkyLight {
    fn init(base: Base<Node>) -> Self {
        Self {
            props: Vec::new(),
            skies: Vec::new(),
            surfaces: Vec::new(),
            mood_sky: None,
            weather: None,
            now: CLEAR,
            goal: CLEAR,
            hour: -1.0,
            cycle_sec: 0.0,
            drawn: None,
            sky_drawn: None,
            root: None,
            environment: [None; 2],
            until_check: 0.0,
            base,
        }
    }

    fn process(&mut self, delta: f64) {
        self.step(delta);
    }

    fn exit_tree(&mut self) {
        self.restore();
    }
}

#[godot_api]
impl GSSimSkyLight {
    #[constant]
    const API: i64 = 1;

    /// Finds the lights, environment, sky and baked surfaces under `root`. `mood_sky` draws the sky while it is
    /// cloudy or the time is not the map's; `weather` is skipped over while its `_flashing` is true.
    #[func]
    fn bind_level(
        &mut self,
        root: Option<Gd<Node>>,
        mood_sky: Option<Gd<ShaderMaterial>>,
        weather: Option<Gd<Object>>,
    ) {
        crate::calls::hit("GSSimSkyLight.bind_level");
        self.restore();
        self.mood_sky = mood_sky;
        self.weather = weather;
        self.root = root;
        self.rescan();
        self.step(0.0);
    }

    /// `overcast` and `storm` 0 to 1, `level` the brightness of the whole level (1 the map's own).
    #[func]
    fn set_weather(&mut self, overcast: f64, storm: f64, at_once: bool) {
        crate::calls::hit("GSSimSkyLight.set_weather");
        self.goal.overcast = overcast.clamp(0.0, 1.0);
        self.goal.storm = storm.clamp(0.0, 1.0);
        if at_once {
            self.now = self.goal;
        }
    }

    /// `hour` 0 to 24, or below zero for the map's own light; `cycle_sec` real seconds for 24 hours, 0 stands still.
    #[func]
    fn set_time(&mut self, hour: f64, cycle_sec: f64, level: f64) {
        crate::calls::hit("GSSimSkyLight.set_time");
        self.hour = if hour < 0.0 {
            -1.0
        } else {
            hour.rem_euclid(24.0)
        };
        self.cycle_sec = cycle_sec.max(0.0);
        self.goal.level = if level > 0.0 {
            level.clamp(0.05, 4.0)
        } else {
            1.0
        };
    }

    /// Draws the light as it now is, without waiting for the next frame.
    #[func]
    fn refresh(&mut self) {
        crate::calls::hit("GSSimSkyLight.refresh");
        self.step(0.0);
    }

    #[func]
    fn hour(&self) -> f64 {
        crate::calls::hit("GSSimSkyLight.hour");
        self.hour
    }

    /// Puts back everything as it was found.
    #[func]
    fn restore(&mut self) {
        crate::calls::hit("GSSimSkyLight.restore");
        for prop in &mut self.props {
            prop.restore();
        }
        self.swap_sky(false);
        for material in &mut self.surfaces {
            material.set_shader_parameter("gs_sky_flat", &0.0_f64.to_variant());
            material.set_shader_parameter("gs_sky_mul", &Vector3::ONE.to_variant());
            material.set_shader_parameter("gs_sky_lamps", &0.0_f64.to_variant());
        }
        self.drawn = None;
        self.sky_drawn = None;
    }
}

impl GSSimSkyLight {
    /// Reads the level again; what was changed must have been restored first.
    fn rescan(&mut self) {
        self.props.clear();
        self.skies.clear();
        self.surfaces.clear();
        self.environment = self.world_environment();
        self.until_check = LEVEL_CHECK_SEC;
        if let Some(root) = self.root.clone().filter(Gd::is_instance_valid) {
            self.scan(root);
        }
    }

    fn world_environment(&self) -> [Option<InstanceId>; 2] {
        let environment = self
            .root
            .clone()
            .filter(Gd::is_instance_valid)
            .and_then(|root| match root.try_cast::<Viewport>() {
                Ok(view) => Some(view),
                Err(root) => root.get_viewport(),
            })
            .and_then(|view| view.find_world_3d())
            .and_then(|world| world.get_environment());
        let sky = environment.as_ref().and_then(|e| e.get_sky());
        [
            environment.map(|e| e.instance_id()),
            sky.map(|s| s.instance_id()),
        ]
    }

    /// Whether the level this was bound to is gone or another took its place.
    fn level_replaced(&self) -> bool {
        self.props.iter().any(|p| !p.on.is_instance_valid())
            || self.world_environment() != self.environment
    }

    fn scan(&mut self, root: Gd<Node>) {
        let mut shaders: HashMap<InstanceId, bool> = HashMap::new();
        let mut seen: HashSet<InstanceId> = HashSet::new();
        let mut suns: Vec<Gd<DirectionalLight3D>> = Vec::new();
        let mut todo = vec![root];
        while let Some(node) = todo.pop() {
            // A weapon or portrait preview has its own world.
            if Some(&node) != self.root.as_ref()
                && node
                    .clone()
                    .try_cast::<SubViewport>()
                    .is_ok_and(|v| v.is_using_own_world_3d() || v.get_world_3d().is_some())
            {
                continue;
            }
            todo.extend(node.get_children().iter_shared());
            if let Ok(light) = node.clone().try_cast::<DirectionalLight3D>() {
                suns.push(light);
            } else if let Ok(world) = node.clone().try_cast::<WorldEnvironment>() {
                self.world(&world);
            } else if let Ok(mesh) = node.clone().try_cast::<MeshInstance3D>() {
                let mut found: Vec<Option<Gd<Material>>> = Vec::new();
                let resource = mesh.get_mesh();
                for surface in 0..resource.as_ref().map_or(0, |m| m.get_surface_count()) {
                    found.push(mesh.get_surface_override_material(surface));
                }
                self.materials(mesh.upcast(), resource, found, &mut shaders, &mut seen);
            } else if let Ok(many) = node.try_cast::<MultiMeshInstance3D>() {
                let resource = many.get_multimesh().and_then(|m| m.get_mesh());
                self.materials(many.upcast(), resource, vec![], &mut shaders, &mut seen);
            }
        }
        // The sun is the light that casts the shadows, or the brightest where none does.
        let strength = |l: &Gd<DirectionalLight3D>| {
            let e = f64::from(l.get_param(godot::classes::light_3d::Param::ENERGY));
            if l.has_shadow() { e + 1000.0 } else { e }
        };
        suns.sort_by(|a, b| strength(b).total_cmp(&strength(a)));
        for (i, light) in suns.into_iter().enumerate() {
            let on = light.upcast::<Object>();
            if i == 0 {
                for (name, what) in [
                    ("light_energy", What::SunEnergy),
                    ("light_color", What::SunColour),
                    ("shadow_opacity", What::SunShadow),
                    ("rotation", What::SunTurn),
                ] {
                    self.props.push(Prop::new(on.clone(), name, what));
                }
            } else {
                self.props
                    .push(Prop::new(on.clone(), "light_energy", What::FillEnergy));
                self.props
                    .push(Prop::new(on, "light_color", What::FillColour));
            }
        }
    }

    fn world(&mut self, world: &Gd<WorldEnvironment>) {
        let Some(env) = world.get_environment() else {
            return;
        };
        let sky = env.get_sky();
        let on = env.upcast::<Object>();
        for (name, what) in [
            ("ambient_light_energy", What::Ambient),
            ("ambient_light_color", What::AmbientColour),
            ("background_energy_multiplier", What::Background),
            ("background_color", What::BackgroundColour),
            ("fog_light_color", What::FogColour),
        ] {
            self.props.push(Prop::new(on.clone(), name, what));
        }
        if let Some(sky) = sky {
            self.skies.push(SkySwap {
                own: sky.get_material(),
                own_mode: sky.get_process_mode(),
                sky,
                swapped: false,
            });
        }
    }

    /// Keeps the materials of `geometry` whose shader takes the sky's light; `found` are its own overrides.
    fn materials(
        &mut self,
        geometry: Gd<GeometryInstance3D>,
        resource: Option<Gd<Mesh>>,
        mut found: Vec<Option<Gd<Material>>>,
        shaders: &mut HashMap<InstanceId, bool>,
        seen: &mut HashSet<InstanceId>,
    ) {
        found.push(geometry.get_material_override());
        if let Some(resource) = resource {
            for surface in 0..resource.get_surface_count() {
                found.push(resource.surface_get_material(surface));
            }
        }
        for material in found.into_iter().flatten() {
            let Ok(material) = material.try_cast::<ShaderMaterial>() else {
                continue;
            };
            if !seen.insert(material.instance_id()) {
                continue;
            }
            let Some(shader) = material.get_shader() else {
                continue;
            };
            let takes = *shaders
                .entry(shader.instance_id())
                .or_insert_with(|| shader.get_code().to_string().contains("gs_sky_flat"));
            if takes {
                self.surfaces.push(material);
            }
        }
    }

    fn swap_sky(&mut self, on: bool) {
        let Some(mood) = self.mood_sky.clone() else {
            return;
        };
        for swap in &mut self.skies {
            if swap.swapped == on {
                continue;
            }
            swap.swapped = on;
            if on {
                swap.own = swap.sky.get_material();
                swap.own_mode = swap.sky.get_process_mode();
                // Its radiance is worked out over several frames: a full one at every step of a change stutters.
                swap.sky.set_process_mode(ProcessMode::INCREMENTAL);
                swap.sky.set_material(&mood);
            } else {
                swap.sky.set_process_mode(swap.own_mode);
                match &swap.own {
                    Some(own) => swap.sky.set_material(own),
                    None => swap.sky.set_material(Gd::null_arg()),
                }
            }
        }
    }

    fn step(&mut self, delta: f64) {
        if Engine::singleton().is_editor_hint() {
            return;
        }
        let step = EASE * delta;
        let toward = |from: f64, to: f64| from + (to - from).clamp(-step, step);
        self.now.overcast = toward(self.now.overcast, self.goal.overcast);
        self.now.storm = toward(self.now.storm, self.goal.storm);
        self.now.level = toward(self.now.level, self.goal.level);
        if self.hour >= 0.0 && self.cycle_sec > 0.0 {
            self.hour = (self.hour + delta * 24.0 / self.cycle_sec).rem_euclid(24.0);
        }
        if self.now == CLEAR && self.hour < 0.0 {
            if self.drawn.is_some() {
                self.restore();
            }
            return;
        }
        self.until_check -= delta;
        if self.until_check <= 0.0 {
            self.until_check = LEVEL_CHECK_SEC;
            if self.level_replaced() {
                self.restore();
                self.rescan();
            }
        }
        // The lightning flash owns the environment's energies while it lasts.
        let flashing = self.weather.as_ref().is_some_and(|w| {
            w.is_instance_valid() && w.get("_flashing").try_to_relaxed::<bool>().unwrap_or(false)
        });
        if flashing {
            return;
        }
        // In steps, so a day cycle does not rebuild the sky's radiance every frame.
        let key = [
            (self.now.overcast * 200.0).round() as i64,
            (self.now.storm * 200.0).round() as i64,
            (self.now.level * 200.0).round() as i64,
            if self.hour < 0.0 {
                -1
            } else {
                (self.hour * 60.0) as i64
            },
        ];
        if self.drawn == Some(key) && !self.props.iter().any(Prop::drifted) {
            return;
        }
        self.drawn = Some(key);
        let l = look(self.now, self.hour);
        for prop in &mut self.props {
            prop.apply(&l);
        }
        self.surfaces_look(&l);
        self.sky_look(&l);
    }

    fn surfaces_look(&mut self, l: &Look) {
        let flat = (0.8 * l.overcast)
            .max(0.45 * (1.0 - l.day))
            .max(0.5 * l.warm);
        let mul = Vector3::new(l.tint.r, l.tint.g, l.tint.b) * l.bright as f32;
        let lamps = (1.0 - l.bright).clamp(0.0, 1.0);
        for material in &mut self.surfaces {
            material.set_shader_parameter("gs_sky_flat", &flat.to_variant());
            material.set_shader_parameter("gs_sky_mul", &mul.to_variant());
            material.set_shader_parameter("gs_sky_lamps", &lamps.to_variant());
        }
    }

    fn sky_look(&mut self, l: &Look) {
        let cloudy = l.overcast >= SKY_FROM || self.hour >= 0.0;
        if let Some(mut mood) = self.mood_sky.clone().filter(|_| cloudy) {
            let dir = l
                .sun_dir
                .unwrap_or_else(|| Vector3::new(0.4, 0.7, 0.3).normalized());
            let coarse = |v: f64| (v * SKY_STEPS).round();
            let key = [
                coarse(l.overcast) as i64,
                coarse(l.storm) as i64,
                if self.hour < 0.0 {
                    -1
                } else {
                    (self.hour * 60.0) as i64
                },
            ];
            if self.sky_drawn == Some(key) {
                return self.swap_sky(cloudy);
            }
            self.sky_drawn = Some(key);
            for (name, value) in [
                ("overcast", (coarse(l.overcast) / SKY_STEPS).to_variant()),
                ("storm", (coarse(l.storm) / SKY_STEPS).to_variant()),
                ("day", l.day.to_variant()),
                ("warm", l.warm.to_variant()),
                ("sun_dir", dir.to_variant()),
            ] {
                mood.set_shader_parameter(name, &value);
            }
        }
        self.swap_sky(cloudy);
    }
}
