//! gs-audio's per-body probes, native: `GSSimSurfProbe` is `GSAudioSurfRules.is_surfing` (the ramp ray and
//! its per-physics-frame cache), `GSSimAudioSteps` runs `GSAudioFootsteps`' and `GSAudioSlide`'s tick over
//! the script's own body dictionary (see `gs-sim-audio` for the arithmetic, to the bit).
//!
//! The script keeps every body's state in its dictionary and plays every sound: a pass reads and writes the
//! same entries the script does and hands back what is left for the script (the steps to play, the slides
//! to advance), so a script `advance()` between passes and the script's own suites see one state.

use crate::ground_names::GroundNames;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{
    AudioStreamPlayer3D, CharacterBody3D, CollisionObject3D, Engine, Node3D,
    PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D,
};
use godot::obj::InstanceId;
use godot::prelude::*;
use gs_sim_audio::{self as audio, SeenCache, SlideCurve, SlideGate, StepState, StepTun, Vec3};

#[inline]
fn v3(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

#[inline]
fn gv(v: Vec3) -> Vector3 {
    Vector3::new(v.x, v.y, v.z)
}

/// One reusable ray down from a body, excluding the body itself, as the scripts cast it.
struct DownRay {
    ray: Gd<PhysicsRayQueryParameters3D>,
    mask: i64,
    /// The body whose RID is excluded now (the scripts exclude the caster when it is a collision object).
    excluded: Option<InstanceId>,
}

impl DownRay {
    fn new() -> Self {
        let mut ray = PhysicsRayQueryParameters3D::new_gd();
        ray.set_collide_with_areas(false);
        ray.set_collision_mask(u32::MAX);
        Self {
            ray,
            mask: u32::MAX as i64,
            excluded: None,
        }
    }

    /// The hit's dictionary under `body` (empty for a miss or a body with no world). `rid` is the body's own RID
    /// when it is a collision object, asked only when the excluded body changes.
    fn cast(
        &mut self,
        body: &Gd<Node3D>,
        rid: impl FnOnce() -> Option<Rid>,
        pos: Vec3,
        depth: f64,
        mask: i64,
    ) -> Option<VarDictionary> {
        let world = body.get_world_3d()?;
        let mut space: Gd<PhysicsDirectSpaceState3D> = world.get_direct_space_state()?;
        let (from, to) = audio::ray_down(pos, depth);
        self.ray.set_from(gv(from));
        self.ray.set_to(gv(to));
        if mask != self.mask {
            self.ray.set_collision_mask(mask as u32);
            self.mask = mask;
        }
        let id = body.instance_id();
        if self.excluded != Some(id) {
            self.excluded = Some(id);
            let mut ex: Array<Rid> = Array::new();
            if let Some(r) = rid() {
                ex.push(r);
            }
            self.ray.set_exclude(&ex);
        }
        Some(space.intersect_ray(&self.ray))
    }
}

/// A body's own RID when it is a collision object (the scripts exclude the caster then).
fn rid_of(body: &Gd<Node3D>) -> Option<Rid> {
    body.clone()
        .try_cast::<CollisionObject3D>()
        .ok()
        .map(|co| co.get_rid())
}

/// `GSAudioSurfRules.is_surfing`, native: a ray down `probe` metres, a ramp normal, one verdict per body per physics frame.
#[derive(GodotClass)]
#[class(base = RefCounted)]
pub struct GSSimSurfProbe {
    ray: DownRay,
    seen: SeenCache,
    normal: Variant,
}

#[godot_api]
impl IRefCounted for GSSimSurfProbe {
    fn init(_base: Base<RefCounted>) -> Self {
        Self {
            ray: DownRay::new(),
            seen: SeenCache::default(),
            normal: GString::from("normal").to_variant(),
        }
    }
}

impl GSSimSurfProbe {
    fn surfing(
        &mut self,
        body: &Gd<Node3D>,
        probe: f64,
        mask: i64,
        min_y: f64,
        max_y: f64,
    ) -> bool {
        let frame = Engine::singleton().get_physics_frames();
        let id = body.instance_id().to_i64();
        if let Some(yes) = self.seen.get(id, frame) {
            return yes;
        }
        let pos = v3(body.get_global_position());
        self.surfing_at(
            body,
            || rid_of(body),
            id,
            pos,
            frame,
            probe,
            mask,
            min_y,
            max_y,
        )
    }

    /// [`Self::surfing`] for a caller that already knows the body's id, position and the physics frame.
    #[allow(clippy::too_many_arguments)]
    fn surfing_at(
        &mut self,
        body: &Gd<Node3D>,
        rid: impl FnOnce() -> Option<Rid>,
        id: i64,
        pos: Vec3,
        frame: u64,
        probe: f64,
        mask: i64,
        min_y: f64,
        max_y: f64,
    ) -> bool {
        if let Some(yes) = self.seen.get(id, frame) {
            return yes;
        }
        let yes = match self.ray.cast(body, rid, pos, probe, mask) {
            Some(hit) if !hit.is_empty() => {
                let n = hit
                    .get(&self.normal)
                    .and_then(|v| v.try_to::<Vector3>().ok())
                    .unwrap_or(Vector3::UP);
                audio::is_ramp(n.y, min_y, max_y)
            }
            _ => false,
        };
        self.seen.put(id, frame, yes);
        yes
    }
}

#[godot_api]
impl GSSimSurfProbe {
    /// Whether `body` is on a surf ramp now: `GSAudioSurfRules.is_surfing` with the rules' probe, mask and normal bounds.
    #[func]
    fn is_surfing(
        &mut self,
        body: Gd<Node3D>,
        probe: f64,
        mask: i64,
        min_normal_y: f64,
        max_normal_y: f64,
    ) -> bool {
        crate::calls::hit("GSSimSurfProbe.is_surfing");
        self.surfing(&body, probe, mask, min_normal_y, max_normal_y)
    }

    /// The probe `rules` (a `GSAudioSurfRules`) shares with whoever asks it, made once; null when their class answers
    /// `is_surfing` itself.
    #[func]
    fn of_rules(mut rules: Gd<Object>) -> Option<Gd<GSSimSurfProbe>> {
        crate::audio_nodes::follow::rules_probe(&mut rules)
    }

    /// Whether `body` surfs by the numbers of `rules`: what their stock `is_surfing` says.
    #[func]
    fn surfs(mut rules: Gd<Object>, body: Gd<Node3D>) -> bool {
        crate::calls::hit("GSSimSurfProbe.surfs");
        // Kept on the rules even when their class answers itself and only adds to this.
        let probe = rules
            .get("_native")
            .try_to::<Gd<GSSimSurfProbe>>()
            .unwrap_or_else(|_| {
                let made = GSSimSurfProbe::new_gd();
                rules.set("_native", &made.to_variant());
                made
            });
        let num = |key: &str| crate::game_frame::num(&rules, key);
        probe.clone().bind_mut().surfing(
            &body,
            num("probe"),
            num("mask") as i64,
            num("min_normal_y"),
            num("max_normal_y"),
        )
    }

    /// (volume, pitch) of the glide of `rules` at `speed` m/s: what their stock `shape` says.
    #[func]
    fn glide(rules: Gd<Object>, speed: f64) -> Vector2 {
        let num = |key: &str| crate::game_frame::num(&rules, key);
        let curve = SlideCurve::from_slice(&[
            num("quiet_speed"),
            num("full_speed"),
            num("pitch_low"),
            num("pitch_high"),
            num("volume"),
            1.0,
        ]);
        let (level, pitch) = curve.map_or((0.0, 1.0), |c| c.at(speed));
        Vector2::new(level as f32, pitch as f32)
    }
}

/// `GSAudioFootsteps`' and `GSAudioSlide`'s tick: the bodies' state is held here, loaded from the scripts' dictionaries.
#[derive(GodotClass)]
#[class(base = RefCounted)]
pub struct GSSimAudioSteps {
    ray: DownRay,
    no_args: VarArray,
    /// The packed footstep pass's bodies, in the script's dictionary order (see `steps_load`).
    steps: Vec<StepBody>,
    /// The packed slide pass's bodies, in the script's dictionary order (see `slide_load`).
    pub(crate) slides: Vec<SlideBody>,
    /// How a ground hit is named (see `ground_names`).
    pub(crate) ground: GroundNames,
    /// `Some` once `slide_voices` was called: the surface of a script that never asks the ground (a surf loop), or empty.
    pub(crate) fixed: Option<StringName>,
    /// The audio manager the bound voices came from.
    manager: Option<Gd<Object>>,
    /// What the steps remember between ticks: footprints and each body's gear beat.
    memory: crate::audio_steps_play::StepMemory,
    /// What the whole ticks keep (see `audio_passes`).
    pub(crate) passes: crate::audio_passes::Passes,
}

/// A slide loop the script started, bound here: `slide_step` shapes and carries it while its surface holds.
struct SlideVoice {
    player: Gd<AudioStreamPlayer3D>,
    handle: i64,
    /// The sound's own gain in dB, its trim included, and its own pitch.
    gain_db: f64,
    trim_db: f64,
    pitch: f64,
    surface: StringName,
    /// The body's options, the script's own dictionary: `surface` and `loudness` are read every tick.
    opts: VarDictionary,
}

/// One body of the packed slide pass. `node` is None once the body is dropped (the script reloads then).
pub(crate) struct SlideBody {
    node: Option<Gd<Node3D>>,
    rid: Option<Rid>,
    last: Vec3,
    pub(crate) on: bool,
    sliding: Option<Callable>,
    state: Option<Gd<Object>>,
    /// Its `sliding` is the stock `GSAudioSurf._is_surfer`: asked of the surf probe here.
    surfer: bool,
    voice: Option<SlideVoice>,
    /// The voice the manager keeps for itself: the script shapes it, and it is not asked for again.
    refused: i64,
}

/// The values per answer of `slide_tick`: index, code, previous last x, y, z.
const SLIDE_STRIDE: usize = 5;
/// The values per answer of `slide_step`: index, code, speed, level, pitch, position x, y, z.
pub(crate) const SLIDE_ROW: usize = 8;

/// What a slide pass leaves for the script; the numbers are the codes the script reads.
#[derive(Clone, Copy, PartialEq)]
enum SlideCode {
    Dropped = 0,
    OutOfReach = 1,
    Unasked = 2,
    Slides = 3,
    Stops = 4,
}

/// One tick's settings of a slide pass, as `slide_tick` and `slide_step` take them.
struct SlideTick<'a> {
    delta: f64,
    reach_sq: f64,
    ear: Vec3,
    enabled: bool,
    quiet: f64,
    surf: Variant,
    surf_args: &'a [f64],
    surf_on: bool,
}

/// One body of the packed footstep pass: its key in the script's dictionary, the node and what it is, its state.
struct StepBody {
    key: Variant,
    node: Option<Gd<Node3D>>,
    cb: Option<Gd<CharacterBody3D>>,
    rid: Option<Rid>,
    grounded: Option<Callable>,
    st: StepState,
    /// Whether it was in water at the last splash pass (None: not asked yet).
    wet: Option<bool>,
}

/// The values per body of `steps_load` and `steps_state`: last x, y, z, travelled, air, grounded (0 or 1).
const STEP_STRIDE: usize = 6;

#[godot_api]
impl IRefCounted for GSSimAudioSteps {
    fn init(_base: Base<RefCounted>) -> Self {
        Self {
            ray: DownRay::new(),
            no_args: VarArray::new(),
            steps: Vec::new(),
            slides: Vec::new(),
            ground: GroundNames::new(),
            fixed: None,
            manager: None,
            memory: Default::default(),
            passes: Default::default(),
        }
    }
}

impl GSSimAudioSteps {
    /// Whether `bodies` are exactly the keys of `followed`.
    pub(crate) fn follows(&self, bodies: &AnyArray, followed: &AnyDictionary) -> bool {
        bodies.len() == followed.len()
            && bodies
                .iter_shared()
                .all(|b| b.try_to::<Gd<Node3D>>().is_ok() && followed.contains_key(&b))
    }
}

#[godot_api]
impl GSSimAudioSteps {
    /// Whether `bodies` are exactly the keys of `followed` (a `keep()` call's usual frame), so the script has nobody to
    /// add or drop. Equal sizes and every body followed is the same set when no body repeats.
    #[func(rename = follows)]
    fn follows_script(&self, bodies: AnyArray, followed: AnyDictionary) -> bool {
        crate::calls::hit("GSSimAudioSteps.follows");
        self.follows(&bodies, &followed)
    }

    /// Loads the packed footstep pass: `keys` the script's body keys in order, `state` their states (`STEP_STRIDE`
    /// values each: last x, y, z, travelled, air, grounded) and `grounded` each body's `grounded` callable or null.
    /// The state is held here from now on; `steps_state` reads it back.
    #[func]
    pub(crate) fn steps_load(
        &mut self,
        keys: VarArray,
        state: PackedFloat64Array,
        grounded: VarArray,
    ) {
        crate::calls::hit("GSSimAudioSteps.steps_load");
        let st = state.as_slice();
        self.steps.clear();
        for (i, key) in keys.iter_shared().enumerate() {
            let node = key.try_to::<Gd<Node3D>>().ok();
            let cb = node
                .as_ref()
                .and_then(|n| n.clone().try_cast::<CharacterBody3D>().ok());
            let rid = node.as_ref().and_then(rid_of);
            let at = |k: usize| st.get(i * STEP_STRIDE + k).copied().unwrap_or(0.0);
            self.steps.push(StepBody {
                key,
                node,
                cb,
                rid,
                grounded: grounded.get(i).and_then(|v| v.try_to::<Callable>().ok()),
                st: StepState {
                    last: Vec3::new(at(0) as f32, at(1) as f32, at(2) as f32),
                    travelled: at(3),
                    air: at(4),
                    grounded: at(5) != 0.0,
                    phase: None,
                },
                wet: None,
            });
        }
    }

    /// Whether `steps_tick` marks landings (`tun[6]`); the script asks before it relies on it.
    #[func]
    fn steps_marks_landings(&self) -> bool {
        crate::calls::hit("GSSimAudioSteps.steps_marks_landings");
        true
    }

    /// The packed pass's states, `STEP_STRIDE` values per body in the loaded order (dropped bodies gone).
    #[func]
    pub(crate) fn steps_state(&self) -> PackedFloat64Array {
        crate::calls::hit("GSSimAudioSteps.steps_state");
        let mut out = Vec::with_capacity(self.steps.len() * STEP_STRIDE);
        for b in &self.steps {
            let s = &b.st;
            out.extend_from_slice(&[
                s.last.x as f64,
                s.last.y as f64,
                s.last.z as f64,
                s.travelled,
                s.air,
                if s.grounded { 1.0 } else { 0.0 },
            ]);
        }
        PackedFloat64Array::from(out.as_slice())
    }

    /// Hands the loaded bodies their water state, in the loaded order: 0 not asked yet, 1 dry, 2 in water.
    #[func]
    pub(crate) fn splash_load(&mut self, wet: PackedByteArray) {
        crate::calls::hit("GSSimAudioSteps.splash_load");
        for (b, w) in self.steps.iter_mut().zip(wet.as_slice()) {
            b.wet = match w {
                1 => Some(false),
                2 => Some(true),
                _ => None,
            };
        }
    }

    /// The loaded bodies' water states, coded as `splash_load` takes them.
    #[func]
    pub(crate) fn splash_state(&self) -> PackedByteArray {
        crate::calls::hit("GSSimAudioSteps.splash_state");
        let out: Vec<u8> = self
            .steps
            .iter()
            .map(|b| b.wet.map_or(0, |w| 1 + u8::from(w)))
            .collect();
        PackedByteArray::from(out.as_slice())
    }

    /// `GSAudioFootsteps.splash_pass` over the loaded bodies, before the tick's steps: returns
    /// `[key, position, ...]` for each body that went into one of the `water` boxes. A freed body or one out
    /// of the tree is skipped (`steps_tick` drops it).
    #[func]
    pub(crate) fn splash_tick(&mut self, water: Array<Aabb>, reach: f64) -> VarArray {
        crate::calls::hit("GSSimAudioSteps.splash_tick");
        let boxes: Vec<(Vec3, Vec3)> = water
            .iter_shared()
            .map(|b| (v3(b.position), v3(b.position + b.size)))
            .collect();
        let mut out = VarArray::new();
        for b in &mut self.steps {
            let Some(node) = b
                .node
                .as_ref()
                .filter(|n| n.is_instance_valid() && n.is_inside_tree())
            else {
                continue;
            };
            let pos = node.get_global_position();
            let now = audio::in_water(v3(pos), &boxes, reach);
            if audio::splashes(&mut b.wet, now) {
                out.push(&b.key);
                out.push(&pos.to_variant());
            }
        }
        out
    }

    /// `splash_tick` and `steps_tick` with every sound they are due played through `desk`, and `stepped` emitted on
    /// `owner` (a `GSAudioFootsteps`). With no `desk` the owner's manager is asked by `play_at` (it overrides it), and
    /// with no manager nothing plays. A dropped body leaves the owner's tables here. Nothing here is borrowed while a sound or a signal runs.
    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn steps_run(
        mut this: Gd<Self>,
        owner: Gd<Node>,
        desk: Option<Gd<crate::audio_desk::GSSimAudioDesk>>,
        delta: f64,
        tun: PackedFloat64Array,
        hear_distance: f64,
        surf: Variant,
        surf_args: PackedFloat64Array,
    ) {
        crate::calls::hit("GSSimAudioSteps.steps_run");
        let mut play = crate::audio_steps_play::StepPlay::new(owner, desk);
        let (water, reach) = play.water();
        if !water.is_empty() {
            let splashed = this.bind_mut().splash_tick(water, reach);
            play.splashes(&splashed);
        }
        let (listener, probe, mask) = play.ear_and_ground();
        let rows = this.bind_mut().steps_tick(
            delta,
            tun.clone(),
            listener,
            hear_distance,
            surf,
            surf_args,
            probe,
            mask,
        );
        this.bind().publish_feet(play.local(), tun.as_slice());
        let named = this.bind().ground.ready();
        // Taken out while the sounds and the `stepped` signal run.
        play.memory = std::mem::take(&mut this.bind_mut().memory);
        play.steps(&rows, named, tun.as_slice().get(4).copied().unwrap_or(1.0));
        this.bind_mut().memory = std::mem::take(&mut play.memory);
    }

    /// Hands the view pose where the local body's stride is, when it is walking on the ground.
    fn publish_feet(&self, local: Option<InstanceId>, tun: &[f64]) {
        let Some(body) = self
            .steps
            .iter()
            .find(|b| local.is_some() && b.node.as_ref().map(|n| n.instance_id()) == local)
        else {
            return;
        };
        if let Some(fraction) = body.st.phase {
            crate::gait::publish(gs_sim_hold::weapon_pose::Feet {
                fraction,
                tun: StepTun::from_slice(tun),
            });
        }
    }

    /// One `GSAudioFootsteps._physics_process` over the loaded bodies: returns `[key, loudness, ...]` in order, -1 for a body
    /// dropped (freed or out of the tree) that the script erases.
    /// `tun` is `[quiet_speed, run_speed, stride_walk, stride_run, walk_loudness, landing_air_time, mark_landings]`;
    /// with `mark_landings` above 0 a landing's loudness is -2 (the script plays it at 1), else 1. After `ground_names` it
    /// answers `[key, loudness, surface, ...]` instead: what the ground under the step is made of.
    /// `hear_distance` 0 when there is no manager. `surf` is null (no surf muting), a `GSSimSurfProbe` asked with
    /// `surf_args` `[probe, mask, min_normal_y, max_normal_y]`, or a `Callable(body) -> bool`.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn steps_tick(
        &mut self,
        delta: f64,
        tun: PackedFloat64Array,
        listener: Vector3,
        hear_distance: f64,
        surf: Variant,
        surf_args: PackedFloat64Array,
        ground_probe: f64,
        ground_mask: i64,
    ) -> VarArray {
        crate::calls::hit("GSSimAudioSteps.steps_tick");
        let mut out = VarArray::new();
        let landing = if tun.as_slice().get(6).is_some_and(|&m| m > 0.0) {
            -2.0f64
        } else {
            1.0
        };
        self.ground.begin();
        let named = self.ground.ready();
        let tun = StepTun::from_slice(tun.as_slice());
        let mut probe = surf.try_to::<Gd<GSSimSurfProbe>>().ok();
        let callable = if probe.is_none() {
            surf.try_to::<Callable>().ok()
        } else {
            None
        };
        let mut probe = probe.as_mut().map(|p| p.bind_mut());
        let sa = surf_args.as_slice();
        let sa = |i: usize| sa.get(i).copied().unwrap_or(0.0);
        let (s_probe, s_mask, s_min, s_max) = (sa(0), sa(1) as i64, sa(2), sa(3));
        let ear = v3(listener);
        let hear_sq = hear_distance * hear_distance;
        let mut frame: Option<u64> = None;
        let ray = &mut self.ray;
        let no_args = &self.no_args;
        let ground = &mut self.ground;
        let mut i = 0;
        while i < self.steps.len() {
            let b = &mut self.steps[i];
            let live = b
                .node
                .as_ref()
                .is_some_and(|n| n.is_instance_valid() && n.is_inside_tree());
            if !live {
                out.push(&b.key);
                out.push(&(-1.0f64).to_variant());
                if named {
                    out.push(&StringName::default().to_variant());
                }
                self.steps.remove(i);
                continue;
            }
            i += 1;
            let Some(node) = b.node.as_ref() else {
                continue;
            };
            let pos = v3(node.get_global_position());
            let rid = b.rid;
            let mut under: Option<VarDictionary> = None;
            let steps = audio::step_advance(
                &mut b.st,
                &tun,
                pos,
                delta,
                || hear_distance > 0.0 && (audio::distance_squared(ear, pos) as f64) > hear_sq,
                || match (&mut probe, &callable) {
                    (Some(p), _) => {
                        let f =
                            *frame.get_or_insert_with(|| Engine::singleton().get_physics_frames());
                        p.surfing_at(
                            node,
                            || rid,
                            node.instance_id().to_i64(),
                            pos,
                            f,
                            s_probe,
                            s_mask,
                            s_min,
                            s_max,
                        )
                    }
                    (None, Some(c)) => c.callv(&varray![&node.to_variant()]).booleanize(),
                    _ => false,
                },
                || {
                    if let Some(g) = &b.grounded {
                        return g.callv(no_args).booleanize();
                    }
                    if b.cb.as_ref().is_some_and(|cb| cb.is_on_floor()) {
                        return true;
                    }
                    under = ray.cast(node, || rid, pos, ground_probe, ground_mask);
                    under.as_ref().is_some_and(|hit| !hit.is_empty())
                },
            );
            if !steps.landing && steps.stride.is_none() {
                continue;
            }
            let surface = named.then(|| {
                if under.is_none() {
                    under = ray.cast(node, || rid, pos, ground_probe, ground_mask);
                }
                ground.of_hit(under.as_ref()).to_variant()
            });
            let landed = steps.landing.then_some(landing);
            for loudness in landed.into_iter().chain(steps.stride) {
                out.push(&b.key);
                out.push(&loudness.to_variant());
                if let Some(s) = &surface {
                    out.push(s);
                }
            }
        }
        out
    }

    /// Loads the packed slide pass: `bodies` in the script's order, their `last` positions and `on` flags, their
    /// `sliding` callables and whether each is the stock surfer question (`surfer`, 0 or 1).
    #[func]
    pub(crate) fn slide_load(
        &mut self,
        bodies: VarArray,
        last: PackedVector3Array,
        on: PackedByteArray,
        sliding: VarArray,
        surfer: PackedByteArray,
    ) {
        crate::calls::hit("GSSimAudioSteps.slide_load");
        let (last, on, surfer) = (last.as_slice(), on.as_slice(), surfer.as_slice());
        self.slides.clear();
        for (i, key) in bodies.iter_shared().enumerate() {
            let node = key.try_to::<Gd<Node3D>>().ok();
            let rid = node.as_ref().and_then(rid_of);
            let ask = sliding.get(i).and_then(|v| v.try_to::<Callable>().ok());
            static STATE: crate::stock::Stock =
                crate::stock::Stock::new("gs_fps_state.gd", &["is_sliding"]);
            let state = ask
                .as_ref()
                .filter(|c| c.method_name().is_some_and(|name| name == "is_sliding"))
                .and_then(Callable::object)
                .filter(|state| STATE.extends(state) && STATE.own(state) == 0);
            self.slides.push(SlideBody {
                node,
                rid,
                last: last
                    .get(i)
                    .copied()
                    .map(v3)
                    .unwrap_or(Vec3::new(0.0, 0.0, 0.0)),
                on: on.get(i).is_some_and(|&b| b != 0),
                sliding: ask,
                state,
                surfer: surfer.get(i).is_some_and(|&b| b != 0),
                voice: None,
                refused: 0,
            });
        }
    }

    /// Names the ground here from now on, once per `GSAudioFootsteps`: `lookup` is `GSAudioStock.surface_of`, and `owner`'s
    /// `surface_metas`, `default_surface`, `ground_probe` and `ground_mask` are read as they stand.
    #[func]
    fn ground_names(&mut self, owner: Gd<Object>, lookup: Callable) {
        crate::calls::hit("GSSimAudioSteps.ground_names");
        self.ground.set(owner, lookup);
    }

    /// Shapes and carries `owner`'s (a `GSAudioSlide`) running loops here from now on: `slide_step` binds each through the
    /// manager's `bind_native_voice` and answers its body only when it stops, its surface changes or the loop ended.
    /// `lookup` as in `ground_names`; `fixed` is a surface that is never asked of the ground (empty: it is).
    #[func]
    fn slide_voices(&mut self, owner: Gd<Object>, lookup: Callable, fixed: StringName) {
        crate::calls::hit("GSSimAudioSteps.slide_voices");
        self.ground.set(owner, lookup);
        self.fixed = Some(fixed);
    }

    /// The `on` flags after the script handled `slide_tick`'s answers: each value `index * 2 + on`.
    #[func]
    fn slide_on(&mut self, on: PackedInt32Array) {
        crate::calls::hit("GSSimAudioSteps.slide_on");
        for &v in on.as_slice() {
            if let Some(b) = self.slides.get_mut((v / 2) as usize) {
                b.on = v % 2 == 1;
            }
        }
    }

    /// Every loaded body's `last` position, in the loaded order.
    #[func]
    pub(crate) fn slide_last(&self) -> PackedVector3Array {
        crate::calls::hit("GSSimAudioSteps.slide_last");
        let v: Vec<Vector3> = self.slides.iter().map(|b| gv(b.last)).collect();
        PackedVector3Array::from(v.as_slice())
    }

    /// One `GSAudioSlide._physics_process` gate over the loaded bodies (`reach_sq` the tick's `reach_squared()`,
    /// `quiet` the speed a body not yet playing must reach to be asked, negative: every body is asked). Every body's `last` becomes its position (as every script path does).
    /// Returns `SLIDE_STRIDE` values per body the script must handle: index, code, the `last` before this tick.
    /// Codes: 0 freed or out of the tree (dropped here), 1 `out_of_reach`, 2 `_advance` (not asked), 3 `_advance`
    /// asked and sliding, 4 `_stop` (playing, asked or switched off, and not sliding). `surf` is the surf probe for
    /// the stock surfer bodies (null: their callables are asked), `surf_args` its arguments, `surf_on` the rules'
    /// `enabled`.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn slide_tick(
        &mut self,
        delta: f64,
        reach_sq: f64,
        ear: Vector3,
        enabled: bool,
        quiet: f64,
        surf: Variant,
        surf_args: PackedFloat64Array,
        surf_on: bool,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimAudioSteps.slide_tick");
        let mut out: Vec<f64> = Vec::with_capacity(self.slides.len() * SLIDE_STRIDE);
        let tick = SlideTick {
            delta,
            reach_sq,
            ear: v3(ear),
            enabled,
            quiet,
            surf,
            surf_args: surf_args.as_slice(),
            surf_on,
        };
        self.gate_slides(&tick, |i, code, last, _pos, _on| {
            out.extend_from_slice(&[
                i as f64,
                code as u8 as f64,
                last.x as f64,
                last.y as f64,
                last.z as f64,
            ]);
        });
        PackedFloat64Array::from(out.as_slice())
    }

    /// `slide_tick` with the rest of the row kept here: `on` follows each answer (`slide_on` only corrects a script that
    /// decided otherwise) and a sliding body comes with its speed and, with a `curve` (`SlideCurve::from_slice`), its
    /// level before `loudness` and its pitch. Returns `SLIDE_ROW` values per body to handle; codes 0, 1, 3 and 4.
    #[func]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn slide_step(
        &mut self,
        delta: f64,
        reach_sq: f64,
        ear: Vector3,
        enabled: bool,
        quiet: f64,
        surf: Variant,
        surf_args: PackedFloat64Array,
        surf_on: bool,
        curve: PackedFloat64Array,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimAudioSteps.slide_step");
        let curve = SlideCurve::from_slice(curve.as_slice());
        let mut out: Vec<f64> = Vec::new();
        let tick = SlideTick {
            delta,
            reach_sq,
            ear: v3(ear),
            enabled,
            quiet,
            surf,
            surf_args: surf_args.as_slice(),
            surf_on,
        };
        self.gate_slides(&tick, |i, code, last, pos, on| {
            // No callable to ask reads as not sliding, as calling an empty one does.
            let code = match code {
                SlideCode::Unasked if !*on => return,
                SlideCode::Unasked => SlideCode::Stops,
                c => c,
            };
            *on = code == SlideCode::Slides;
            let (speed, (level, pitch)) = if *on {
                let speed = audio::slide_speed(last, pos, delta);
                (speed, curve.map_or((0.0, 0.0), |c| c.at(speed)))
            } else {
                (0.0, (0.0, 0.0))
            };
            out.reserve(SLIDE_ROW);
            out.extend_from_slice(&[
                i as f64,
                code as u8 as f64,
                speed,
                level,
                pitch,
                pos.x as f64,
                pos.y as f64,
                pos.z as f64,
            ]);
        });
        if curve.is_some() {
            self.carry_voices(&mut out);
        }
        PackedFloat64Array::from(out.as_slice())
    }
}

impl GSSimAudioSteps {
    pub(crate) fn slide_surface(&mut self, body: &Gd<Node3D>, at: Vector3) -> StringName {
        self.ground.refresh();
        let hit = self.ray.cast(
            body,
            || rid_of(body),
            v3(at),
            self.ground.probe,
            self.ground.mask,
        );
        self.ground.of_hit(hit.as_ref())
    }
    /// Shapes and carries the loop of every body that still slides on the same surface and takes its row out; a row on
    /// which the script would do nothing (no loop yet and no level to start one) goes too; any other row leaves its
    /// loop to the script.
    fn carry_voices(&mut self, rows: &mut Vec<f64>) {
        let (Some(fixed), Some(owner)) = (self.fixed.clone(), self.ground.owner()) else {
            return;
        };
        self.ground.begin();
        let manager = owner
            .get("manager")
            .try_to::<Gd<Object>>()
            .ok()
            .filter(Gd::is_instance_valid);
        if manager != self.manager {
            for b in &mut self.slides {
                b.voice = None;
                b.refused = 0;
            }
            self.manager = manager;
        }
        let Some(manager) = &mut self.manager else {
            return;
        };
        let mut bodies: Option<Variant> = None;
        let mut kept = 0;
        for at in (0..rows.len()).step_by(SLIDE_ROW) {
            let mut row = [0.0; SLIDE_ROW];
            row.copy_from_slice(&rows[at..at + SLIDE_ROW]);
            let b = &mut self.slides[row[0] as usize];
            let mut carried = false;
            if let (true, Some(node)) = (row[1] == SlideCode::Slides as u8 as f64, &b.node) {
                if b.voice.is_none() {
                    let bodies = bodies.get_or_insert_with(|| owner.get("_bodies"));
                    b.voice = SlideVoice::bind(manager, bodies, &node.to_variant(), &mut b.refused);
                }
                let rid = b.rid;
                carried = b.voice.as_mut().is_some_and(|v| {
                    v.carry(node, rid, &row, &fixed, &mut self.ray, &mut self.ground)
                });
                if !carried && b.voice.is_none() {
                    let bodies = bodies.get_or_insert_with(|| owner.get("_bodies"));
                    carried = still_silent(
                        bodies,
                        &node.to_variant(),
                        node,
                        rid,
                        &row,
                        &fixed,
                        &mut self.ray,
                        &mut self.ground,
                    );
                }
            }
            if carried {
                continue;
            }
            b.voice = None;
            rows.copy_within(at..at + SLIDE_ROW, kept);
            kept += SLIDE_ROW;
        }
        rows.truncate(kept);
    }

    /// The gate both slide passes share. `answer` gets each body left for the script: index, code, the `last` before
    /// this tick, its position (its `last` when dropped) and its `on` flag.
    fn gate_slides(
        &mut self,
        t: &SlideTick,
        mut answer: impl FnMut(usize, SlideCode, Vec3, Vec3, &mut bool),
    ) {
        let quiet = (t.quiet >= 0.0).then_some(t.quiet);
        let mut probe = t.surf.try_to::<Gd<GSSimSurfProbe>>().ok();
        let mut probe = probe.as_mut().map(|p| p.bind_mut());
        let sa = |i: usize| t.surf_args.get(i).copied().unwrap_or(0.0);
        let (s_probe, s_mask, s_min, s_max) = (sa(0), sa(1) as i64, sa(2), sa(3));
        let mut frame: Option<u64> = None;
        let no_args = &self.no_args;
        for (i, b) in self.slides.iter_mut().enumerate() {
            let Some(node) = b.node.as_ref() else {
                continue;
            };
            let last = b.last;
            if !(node.is_instance_valid() && node.is_inside_tree()) {
                b.node = None;
                answer(i, SlideCode::Dropped, last, last, &mut b.on);
                continue;
            }
            let pos = v3(node.get_global_position());
            b.last = pos;
            let gate = audio::slide_gate(
                audio::distance_squared(pos, t.ear),
                t.reach_sq,
                b.on,
                t.enabled,
                || audio::slide_speed(last, pos, t.delta),
                quiet,
            );
            let code = match gate {
                SlideGate::KeepFar | SlideGate::KeepQuiet => continue,
                SlideGate::StopFar => SlideCode::OutOfReach,
                SlideGate::Advance if b.on && !t.enabled => SlideCode::Stops,
                SlideGate::Advance => {
                    let asked = match (&mut probe, b.surfer) {
                        (Some(p), true) => Some(
                            t.surf_on && {
                                let f = *frame.get_or_insert_with(|| {
                                    Engine::singleton().get_physics_frames()
                                });
                                let rid = b.rid;
                                p.surfing_at(
                                    node,
                                    || rid,
                                    node.instance_id().to_i64(),
                                    pos,
                                    f,
                                    s_probe,
                                    s_mask,
                                    s_min,
                                    s_max,
                                )
                            },
                        ),
                        _ if b.state.is_some() => b.state.as_ref().map(|state| {
                            state
                                .get("_f")
                                .to::<PackedFloat64Array>()
                                .get(17)
                                .is_some_and(|v| v >= 0.)
                        }),
                        _ => b.sliding.as_ref().map(|c| c.callv(no_args).booleanize()),
                    };
                    match asked {
                        Some(true) => SlideCode::Slides,
                        Some(false) if b.on => SlideCode::Stops,
                        Some(false) => continue,
                        None => SlideCode::Unasked,
                    }
                }
            };
            answer(i, code, last, pos, &mut b.on);
        }
    }
}

impl SlideVoice {
    /// The loop the script plays for body `key`, from its state in `bodies` (`GSAudioSlide._bodies`: `handle`, `surface`,
    /// `opts`). None when nothing plays or the manager keeps the voice, which `refused` then remembers.
    fn bind(
        manager: &mut Gd<Object>,
        bodies: &Variant,
        key: &Variant,
        refused: &mut i64,
    ) -> Option<Self> {
        // The state is a typed dictionary, which does not convert: its own `get` is called.
        let of = |from: &Variant, key: &Variant| from.call("get", std::slice::from_ref(key));
        let word = |name: &str| GString::from(name).to_variant();
        let state = of(bodies, key);
        if state.get_type() != VariantType::DICTIONARY {
            return None;
        }
        let handle = of(&state, &word("handle")).try_to::<i64>().ok()?;
        if handle == 0 || handle == *refused {
            return None;
        }
        let levels: Array<f64> = Array::new();
        let player = manager.call(
            "bind_native_voice",
            &[handle.to_variant(), levels.to_variant()],
        );
        let bound = player.try_to().ok().and_then(|player| {
            Some(Self {
                player,
                handle,
                trim_db: levels.get(0)?,
                gain_db: levels.get(1)?,
                pitch: levels.get(2)?,
                surface: of(&state, &word("surface")).try_to().ok()?,
                opts: of(&state, &word("opts")).try_to().ok()?,
            })
        });
        if bound.is_none() {
            *refused = handle;
        }
        bound
    }

    /// One tick of the loop, as `GSAudioManager.shape` and `move` write it; false when the script must decide.
    fn carry(
        &mut self,
        node: &Gd<Node3D>,
        rid: Option<Rid>,
        row: &[f64; SLIDE_ROW],
        fixed: &StringName,
        ray: &mut DownRay,
        ground: &mut GroundNames,
    ) -> bool {
        if !(self.player.is_instance_valid()
            && self.player.is_inside_tree()
            && self.player.is_playing()
            && self
                .player
                .get_meta_ex("gs_audio_handle")
                .default(&Variant::from(0i64))
                .done()
                .try_to::<i64>()
                .is_ok_and(|h| h == self.handle))
        {
            return false;
        }
        let pos = Vec3::new(row[5] as f32, row[6] as f32, row[7] as f32);
        if !same_surface(
            &self.surface,
            &self.opts,
            node,
            rid,
            pos,
            fixed,
            ray,
            ground,
        ) {
            return false;
        }
        let loudness = loudness_of(&self.opts);
        let (db, pitch) = audio::voice_shape(
            self.gain_db,
            self.trim_db,
            self.pitch,
            row[3] * loudness,
            row[4],
        );
        self.player.set_volume_db(db);
        self.player.set_pitch_scale(pitch);
        self.player.set_global_position(gv(pos));
        true
    }
}

/// Whether the loop of a body at `pos` still belongs to `surface`: what its `opts` name, else `fixed`, else the ground.
/// False too when the ground cannot be named here yet.
#[allow(clippy::too_many_arguments)]
fn same_surface(
    surface: &StringName,
    opts: &VarDictionary,
    node: &Gd<Node3D>,
    rid: Option<Rid>,
    pos: Vec3,
    fixed: &StringName,
    ray: &mut DownRay,
    ground: &mut GroundNames,
) -> bool {
    match opts.get("surface").map(|v| v.stringify()) {
        Some(s) if !s.is_empty() => s == GString::from(surface),
        _ if !fixed.is_empty() => fixed == surface,
        _ if !ground.ready() => false,
        _ => {
            ground.refresh();
            let hit = ray.cast(node, || rid, pos, ground.probe, ground.mask);
            ground.of_hit(hit.as_ref()) == *surface
        }
    }
}

fn loudness_of(opts: &VarDictionary) -> f64 {
    opts.get("loudness").map_or(1.0, |v| {
        v.try_to::<f64>()
            .or_else(|_| v.try_to::<i64>().map(|i| i as f64))
            .unwrap_or(1.0)
    })
}

/// A sliding body with no loop, already `on` on the same surface and too quiet to start one: `GSAudioSlide._ride`
/// would return without doing anything.
#[allow(clippy::too_many_arguments)]
fn still_silent(
    bodies: &Variant,
    key: &Variant,
    node: &Gd<Node3D>,
    rid: Option<Rid>,
    row: &[f64; SLIDE_ROW],
    fixed: &StringName,
    ray: &mut DownRay,
    ground: &mut GroundNames,
) -> bool {
    let of = |from: &Variant, key: &str| from.call("get", &[GString::from(key).to_variant()]);
    let state = bodies.call("get", std::slice::from_ref(key));
    if state.get_type() != VariantType::DICTIONARY
        || !of(&state, "on").booleanize()
        || of(&state, "handle").try_to::<i64>().ok() != Some(0)
    {
        return false;
    }
    let (Ok(surface), Ok(opts)) = (
        of(&state, "surface").try_to::<StringName>(),
        of(&state, "opts").try_to::<VarDictionary>(),
    ) else {
        return false;
    };
    let pos = Vec3::new(row[5] as f32, row[6] as f32, row[7] as f32);
    row[3] * loudness_of(&opts) <= 0.0
        && same_surface(&surface, &opts, node, rid, pos, fixed, ray, ground)
}
