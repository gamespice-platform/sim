//! `GSSimShotFrame`: one voice of a shot's sounds, and one spent case out of its port, each whole in one call.

use std::collections::HashMap;

use godot::classes::{
    AudioStream, AudioStreamPlayer3D, CharacterBody3D, Material, MeshInstance3D,
    PhysicsRayQueryParameters3D, Time,
};
use godot::global::randf_range;
use godot::prelude::*;

use crate::game_frame::{num, obj};
use crate::shot_frame::GSSimShotFrame;
mod pcm;
pub(crate) use pcm::threaded;

/// `AwShotFx.MAX_VOICES`, `CASING_GAP_MSEC` and `AwShotLayers.OWN_LIFT_DB`.
const MAX_VOICES: i64 = 6;
const CASING_GAP_MSEC: i64 = 90;
const OWN_LIFT_DB: f64 = 5.0;
/// Seconds from the port to the ground.
const CASING_FALL: f64 = 0.38;
/// `AwShotFx.FP_CASE_SCALE_MAX`, and what a hull takes of it: at the full cap one filled 9% of the screen.
const FP_CASE_SCALE_MAX: f64 = 0.6;
const FP_HULL: f64 = 0.75;
/// How often a recording's decoded copy is asked for before the recording itself is kept.
const ASKS: u32 = 64;

/// `FALLOFF`: unit size, reach and pitch spread of each kind of sound.
fn falloff_of(kind: &StringName) -> (f32, f32, f64) {
    match kind.to_string().as_str() {
        "impact" => (5.0, 120.0, 0.12),
        "handling" => (2.0, 40.0, 0.04),
        _ => (12.0, 260.0, 0.05),
    }
}

/// What gs-audio said once: how a stream starts here, and each recording's decoded copy.
#[derive(Default)]
pub(crate) struct Decoded {
    slow: Option<bool>,
    headroom_db: Option<f64>,
    copies: HashMap<InstanceId, (Option<InstanceId>, u32)>,
}

/// A voice of `owner` (its `_voices`): an idle one, a new one under `cap`, else the oldest, cut off.
pub(crate) fn voice_of(owner: &mut Gd<Node3D>, cap: usize) -> Option<Gd<AudioStreamPlayer3D>> {
    let mut voices: Array<Gd<AudioStreamPlayer3D>> = owner.get("_voices").try_to().ok()?;
    if let Some(idle) = voices
        .iter_shared()
        .find(|v| v.is_instance_valid() && !v.is_playing())
    {
        return Some(idle);
    }
    if voices.len() < cap {
        static MODEL: crate::stock::Stock =
            crate::stock::Stock::new("aw_shot_fx_audio.gd", &["_make_voice"]);
        if !MODEL.extends(owner) || MODEL.own(owner) != 0 {
            return owner.call("_make_voice", &[]).try_to().ok();
        }
        let mut voice = AudioStreamPlayer3D::new_alloc();
        voice.set_name(&format!("Voice{}", voices.len()));
        voice.set_as_top_level(true);
        voice.set_unit_size(12.0);
        voice.set_max_distance(260.0);
        voice.set("attenuation_model", &0i64.to_variant());
        owner.add_child(&voice);
        voices.push(&voice);
        return Some(voice);
    }
    let oldest = voices.pop_front().filter(Gd::is_instance_valid)?;
    voices.push(&oldest);
    Some(oldest)
}

/// Metres from the camera of `fx`'s viewport to `at`; none without a camera.
pub(crate) fn away(fx: &Gd<Node3D>, at: Vector3) -> Option<f64> {
    let camera = fx.get_viewport()?.get_camera_3d()?;
    Some(f64::from(camera.get_global_position().distance_to(at)))
}

/// `limit` of `rules`, a number (0 never limits).
pub(crate) fn rule(fx: &Gd<Object>, limit: &str) -> f64 {
    obj(fx, "rules").map_or(0.0, |rules| num(&rules, limit))
}

pub(crate) fn beyond(away: Option<f64>, limit: f64) -> bool {
    limit > 0.0 && away.is_some_and(|m| m > limit)
}

const PCM: &str = "res://addons/gs_audio/sink/gs_audio_pcm.gd";
pub(crate) fn pcm_copy(stream: &Gd<AudioStream>) -> Option<Gd<AudioStream>> {
    let path = stream.get_path();
    if path.is_empty() || stream.get("loop").booleanize() {
        return None;
    }
    let mut pcm = godot::tools::try_load::<godot::classes::Script>(PCM).ok()?;
    pcm::copy(&mut pcm, &path, stream, 4.0, 64 * 1024 * 1024)
}

fn number(of: &VarDictionary, key: &str) -> Option<f64> {
    of.get(key).map(|v| crate::game_frame::float(&v))
}

impl GSSimShotFrame {
    fn starts_slow(this: &mut Gd<Self>, fx: &mut Gd<Node3D>) -> bool {
        let known = this.bind().decoded.slow;
        known.unwrap_or_else(|| {
            static HOOK: crate::stock::Stock =
                crate::stock::Stock::new("aw_shot_fx_audio.gd", &["ogg_starts_slow"]);
            let slow = if !HOOK.extends(fx) || HOOK.own(fx) != 0 {
                fx.call("ogg_starts_slow", &[]).booleanize()
            } else {
                godot::tools::try_load::<godot::classes::Script>(PCM).is_err() || !pcm::threaded()
            };
            this.bind_mut().decoded.slow = Some(slow);
            slow
        })
    }

    /// What is played for `stream`, and the decibels its decoded copy lacks.
    fn played(
        this: &mut Gd<Self>,
        fx: &mut Gd<Node3D>,
        stream: &Gd<AudioStream>,
    ) -> (Gd<AudioStream>, f64) {
        let id = stream.instance_id();
        let (copy, asked) = this
            .bind()
            .decoded
            .copies
            .get(&id)
            .copied()
            .unwrap_or_default();
        let mut found = copy.and_then(|c| Gd::<AudioStream>::try_from_instance_id(c).ok());
        if found.is_none() && asked < ASKS {
            static HOOK: crate::stock::Stock =
                crate::stock::Stock::new("aw_shot_fx_audio.gd", &["_pcm_of"]);
            let copy = if HOOK.extends(fx) && HOOK.own(fx) == 0 {
                pcm_copy(stream)
            } else {
                fx.call("_pcm_of", &[stream.to_variant()]).try_to().ok()
            };
            found = copy.filter(|copy| copy != stream);
            let row = (found.as_ref().map(Gd::instance_id), asked + 1);
            this.bind_mut().decoded.copies.insert(id, row);
        }
        let Some(found) = found else {
            return (stream.clone(), 0.0);
        };
        let known = this.bind().decoded.headroom_db;
        let make_up = known.unwrap_or_else(|| {
            let said = godot::tools::try_load::<godot::classes::Script>(PCM)
                .ok()
                .and_then(|class| class.get_script_constant_map().get("HEADROOM_DB"))
                .map_or(0.0, |v| v.to::<f64>());
            this.bind_mut().decoded.headroom_db = Some(said);
            said
        });
        (found, make_up)
    }

    /// The case landing, a little after it left the port.
    fn schedule_casing(fx: &mut Gd<Node3D>, at: Vector3, delay: f64) {
        let now = Time::singleton().get_ticks_msec() as i64;
        let last = fx
            .get("_last_casing_msec")
            .try_to_relaxed::<i64>()
            .unwrap_or_default();
        if !fx.get("sounds").booleanize() || now - last < CASING_GAP_MSEC {
            return;
        }
        fx.set("_last_casing_msec", &now.to_variant());
        crate::gs_weapon::cases::schedule(fx, CASING_FALL + delay, at);
    }

    /// A node for the next case: a pooled one, a new one under the cap, else the oldest in the air.
    fn case_node(fx: &mut Gd<Node3D>, most: i64) -> Option<Gd<MeshInstance3D>> {
        let mut pool: Array<Gd<MeshInstance3D>> = fx.get("_shell_pool").try_to().ok()?;
        if !pool.is_empty() {
            return pool.pop().filter(Gd::is_instance_valid);
        }
        let mut shells: Array<VarDictionary> = fx.get("_shells").try_to().ok()?;
        let waiting: Array<VarDictionary> = fx.get("_waiting").try_to().ok()?;
        if ((shells.len() + waiting.len()) as i64) >= most {
            let oldest = shells.pop_front()?;
            if let Some(mut native) = obj(&fx.clone().upcast(), "_native_shells") {
                #[cfg(feature = "present")]
                if let Ok(mut cases) = native.clone().try_cast::<crate::shells::GSSimShells>() {
                    cases.bind_mut().pop_front();
                } else {
                    native.call("pop_front", &[]);
                }
                #[cfg(not(feature = "present"))]
                native.call("pop_front", &[]);
            }
            let mut node = oldest
                .get("node")
                .and_then(|v| v.try_to::<Gd<MeshInstance3D>>().ok())
                .filter(Gd::is_instance_valid)?;
            if !node.has_meta("aw_thrown_part") {
                return Some(node);
            }
            node.queue_free();
        }
        crate::gs_weapon::cases::build(fx)
    }

    fn launch(fx: &mut Gd<Node3D>, throw: &Throw, follow: &Callable) {
        let shell = vdict! {
            "node" => &throw.node.to_variant(),
            "pos" => throw.pos,
            "gravity" => throw.gravity,
            "vel" => throw.vel,
            "spin" => throw.spin,
            "age" => 0.0,
            "delay" => throw.delay,
            "basis" => throw.basis,
            "drawn" => throw.drawn,
            "life_size" => throw.life_size,
        };
        Self::let_fly(fx, &shell, throw, follow);
    }

    pub(crate) fn magazine(
        fx: &mut Gd<Node3D>,
        node: Gd<MeshInstance3D>,
        at: Transform3D,
        port: Transform3D,
        velocity: Vector3,
        spin: Vector3,
        size_scale: f64,
    ) {
        let drawn = size_scale.clamp(0.25, 2.0);
        let throw = Throw {
            node,
            pos: at.origin,
            vel: port.basis.orthonormalized() * velocity * drawn as f32,
            gravity: 9.8 * drawn,
            spin,
            basis: at.basis.orthonormalized(),
            delay: 0.0,
            drawn,
            life_size: at.basis.get_scale() / drawn as f32,
        };
        Self::launch(fx, &throw, &Callable::invalid());
    }

    /// Holds a case thrown from a moving port until its delay is up; otherwise lets it fly now.
    fn let_fly(fx: &mut Gd<Node3D>, shell: &VarDictionary, throw: &Throw, follow: &Callable) {
        let script = fx.clone().upcast::<Object>();
        if follow.is_valid() {
            let Ok(mut waiting) = fx.get("_waiting").try_to::<Array<VarDictionary>>() else {
                return;
            };
            let first = waiting.is_empty();
            let (waited, next) = if first {
                (0.0, f64::INFINITY)
            } else {
                (num(&script, "_waited"), num(&script, "_next_due"))
            };
            let due = waited + throw.delay;
            fx.set("_waited", &waited.to_variant());
            fx.set("_next_due", &next.min(due).to_variant());
            waiting.push(&vdict! {
                "shell" => &shell.to_variant(),
                "follow" => &follow.to_variant(),
                "vel" => throw.basis.transposed() * throw.vel,
                "due" => due,
            });
            return;
        }
        let Some(mut native) = obj(&script, "_native_shells") else {
            crate::shell_flight::retire(&script, throw.node.clone().upcast());
            return;
        };
        if let Ok(mut shells) = fx.get("_shells").try_to::<Array<VarDictionary>>() {
            shells.push(shell);
        }
        #[cfg(feature = "present")]
        if let Ok(mut cases) = native.clone().try_cast::<crate::shells::GSSimShells>() {
            cases.bind_mut().push(
                throw.node.clone().upcast(),
                throw.pos,
                throw.vel,
                throw.gravity,
                throw.spin,
                throw.basis,
                throw.delay,
                throw.drawn,
                throw.life_size,
            );
            return;
        }
        native.call(
            "push",
            &[
                throw.node.to_variant(),
                throw.pos.to_variant(),
                throw.vel.to_variant(),
                throw.gravity.to_variant(),
                throw.spin.to_variant(),
                throw.basis.to_variant(),
                throw.delay.to_variant(),
                throw.drawn.to_variant(),
                throw.life_size.to_variant(),
            ],
        );
    }
}

/// One case as it leaves the port.
struct Throw {
    node: Gd<MeshInstance3D>,
    pos: Vector3,
    vel: Vector3,
    gravity: f64,
    spin: Vector3,
    basis: Basis,
    delay: f64,
    drawn: f64,
    life_size: Vector3,
}

/// `AwShotTrace.PASSES`: characters one ray passes at most.
const PASSES: usize = 8;

#[godot_api(secondary)]
impl GSSimShotFrame {
    /// `AwShotFx._play`: plays [param stream] at [param at] on one of [param fx]'s voices, [param extra_db] over its own
    /// level, with the reach and pitch spread of [param falloff]. A sound nobody near can hear takes no voice.
    #[func(gd_self)]
    pub(crate) fn voice(
        mut this: Gd<Self>,
        mut fx: Gd<Node3D>,
        stream: Option<Gd<AudioStream>>,
        at: Vector3,
        extra_db: f64,
        falloff: StringName,
    ) {
        crate::calls::hit("GSSimShotFrame.voice");
        let Some(stream) = stream else { return };
        if !fx.get("sounds").booleanize() {
            return;
        }
        let script = fx.clone().upcast::<Object>();
        let own = fx.get("first_person").booleanize();
        let metres = if own || !fx.is_inside_tree() {
            None
        } else {
            away(&fx, at)
        };
        if beyond(metres, rule(&script, "voice_distance")) {
            return;
        }
        let (unit_size, reach, spread) = falloff_of(&falloff);
        // Past its reach the voice is silent anyway; only worth the check where a start costs.
        if beyond(metres, f64::from(reach)) && Self::starts_slow(&mut this, &mut fx) {
            return;
        }
        let cap = if own {
            MAX_VOICES
        } else {
            MAX_VOICES.min(rule(&script, "remote_voices") as i64)
        };
        let Some(mut voice) = voice_of(&mut fx, cap.max(0) as usize) else {
            return;
        };
        fx.emit_signal("heard", &[stream.to_variant()]);
        let (played, make_up) = Self::played(&mut this, &mut fx, &stream);
        // The single-sound report of your own gun stands over the others too; voices are reused, so set both ways.
        let own_db = if own && falloff == StringName::from("report") {
            OWN_LIFT_DB
        } else {
            0.0
        };
        let level = num(&script, "volume_db") + extra_db + make_up + own_db;
        voice.set_bus(
            &fx.get("bus")
                .try_to_relaxed::<StringName>()
                .unwrap_or_default(),
        );
        voice.set_stream(&played);
        voice.set_volume_db(level as f32);
        // The ceiling clamps after volume_db.
        voice.set_max_db((3.0 + own_db + make_up + extra_db.max(0.0)) as f32);
        voice.set_unit_size(unit_size);
        voice.set_max_distance(reach);
        // A rifle that sounds identical every shot is a metronome.
        voice.set_pitch_scale((1.0 + randf_range(-spread, spread)) as f32);
        voice.set_global_position(at);
        voice.play();
    }

    /// `AwShotFx.play_eject`: a spent case of a gun whose flash row is [param profile] leaves [param port], drawn at
    /// [param size_scale] and thrown at [param speed_scale]. With a valid [param follow] it leaves the port as that says
    /// it is once its delay is up.
    #[func(gd_self)]
    pub(crate) fn eject(
        _this: Gd<Self>,
        mut fx: Gd<Node3D>,
        port: Transform3D,
        profile: VarDictionary,
        speed_scale: f64,
        size_scale: f64,
        follow: Callable,
    ) {
        crate::calls::hit("GSSimShotFrame.eject");
        let script = fx.clone().upcast::<Object>();
        let most = fx
            .get("max_shells")
            .try_to_relaxed::<i64>()
            .unwrap_or_default();
        let shown = fx.get("visuals").booleanize() && fx.get("eject_shells").booleanize();
        if !shown || most <= 0 || !fx.is_inside_tree() || !port.origin.is_finite() {
            return;
        }
        let Some(case) = number(&profile, "case") else {
            return;
        };
        let own = fx.get("first_person").booleanize();
        // Somebody else's case is a few centimetres of brass: past the flash light's reach nobody sees it.
        if !own && beyond(away(&fx, port.origin), rule(&script, "light_distance")) {
            return;
        }
        let delay = number(&profile, "delay").unwrap_or(0.0);
        Self::schedule_casing(&mut fx, port.origin, delay);

        let hull = profile.get("hull").is_some_and(|v| v.booleanize());
        let cap = match (own, hull) {
            (false, _) => 2.0,
            (true, false) => FP_CASE_SCALE_MAX,
            (true, true) => FP_CASE_SCALE_MAX * FP_HULL,
        };
        let drawn = size_scale.clamp(0.25, 2.0).min(cap);
        let scale = num(&script, "shell_scale") * drawn;
        let length = case * scale;
        let width = number(&profile, "dia")
            .map_or(length * if hull { 0.42 } else { 0.3 }, |dia| dia * scale);
        let Some(mut node) = Self::case_node(&mut fx, most) else {
            return;
        };
        let look = crate::gs_weapon::cases::look(&mut fx, hull, own);
        node.set_material_override(look.as_ref());
        // A first-person case is drawn with the view model: the world camera's wider lens puts it beside the muzzle.
        let layer = num(&script, "first_person_layer") as i64;
        if own && layer > 0 {
            node.set_layer_mask(1 << (layer - 1));
        }
        node.set_visible(false);
        let size = Vector3::new(width as f32, length as f32, width as f32);
        node.set_scale(size);
        let axis = |v: Vector3| v.try_normalized().unwrap_or_default();
        let (out, up, back) = (
            axis(port.basis.col_a()),
            axis(port.basis.col_b()),
            axis(port.basis.col_c()),
        );
        let speed = randf_range(1.0, 1.5) * speed_scale * drawn;
        fx.set_process(true);
        // `_case_throw`: a first-person case barely comes back toward the eye, and a belt-fed gun's falls (`fp_up`).
        let lift = profile
            .get("fp_up")
            .filter(|_| own)
            .and_then(|v| v.try_to::<Vector2>().ok())
            .unwrap_or(Vector2::new(0.5, 0.9));
        let rise = randf_range(f64::from(lift.x), f64::from(lift.y)) as f32;
        let drift = randf_range(0.0, if own { 0.08 } else { 0.35 }) as f32;
        let turn = || randf_range(-18.0, 18.0) as f32;
        let flat = port.basis.determinant().abs() < 1e-12;
        let throw = Throw {
            node,
            pos: port.origin,
            vel: (out + up * rise + back * drift) * speed as f32,
            gravity: 9.8 * drawn,
            spin: Vector3::new(turn(), turn(), turn()),
            basis: if flat {
                Basis::IDENTITY
            } else {
                port.basis.orthonormalized()
            },
            delay,
            drawn,
            life_size: size / drawn as f32,
        };
        Self::launch(&mut fx, &throw, &follow);
    }

    /// `AwShotFx.trace_ray`: where the ray from [param eye] along [param dir] lands within [param reach] (position,
    /// normal, collider, shape; empty for a miss). With a `body_trace` the world ray passes every character's capsule
    /// and that callable answers for the bodies.
    #[func(gd_self)]
    fn trace_ray(
        _this: Gd<Self>,
        fx: Gd<Node3D>,
        eye: Vector3,
        dir: Vector3,
        reach: f64,
    ) -> VarDictionary {
        crate::calls::hit("GSSimShotFrame.trace_ray");
        let bodies: Option<Callable> = fx
            .get("body_trace")
            .try_to::<Callable>()
            .ok()
            .filter(Callable::is_valid);
        let mask = fx
            .get("collision_mask")
            .try_to_relaxed::<i64>()
            .unwrap_or_default();
        let mut skip: Array<Rid> = fx.get("exclude").try_to().unwrap_or_default();
        let space = fx.get_world_3d().and_then(|w| w.get_direct_space_state());
        let mut found = VarDictionary::new();
        if let Some(mut space) = space
            && let Some(mut query) =
                PhysicsRayQueryParameters3D::create(eye, eye + dir * reach as f32)
        {
            query.set_collision_mask(mask as u32);
            query.set_collide_with_areas(false);
            for pass in 0..PASSES {
                query.set_exclude(&skip);
                found = space.intersect_ray(&query);
                let body = found
                    .get("collider")
                    .and_then(|c| c.try_to::<Gd<CharacterBody3D>>().ok());
                let (Some(body), true) = (body, bodies.is_some()) else {
                    break;
                };
                if pass == 0 {
                    skip = skip.duplicate_shallow();
                }
                skip.push(body.get_rid());
                found = VarDictionary::new();
            }
        }
        let Some(bodies) = bodies else {
            return found;
        };
        let world_reach = found
            .get("position")
            .and_then(|p| p.try_to::<Vector3>().ok())
            .map_or(reach, |p| f64::from(eye.distance_to(p)));
        let on_body: VarDictionary = bodies
            .call(&[eye.to_variant(), dir.to_variant(), world_reach.to_variant()])
            .try_to()
            .unwrap_or_default();
        let Some(position) = on_body.get("position") else {
            return found;
        };
        vdict! {
            "position" => &position,
            "normal" => &on_body.get("normal").unwrap_or_else(|| (-dir).to_variant()),
            "collider" => &on_body.get("collider").unwrap_or_default(),
            "shape" => -1,
        }
    }
}
