//! The sound of a watched shooter's shot landing, for [`crate::shot_crowd`]: which recording the surface asks for, the
//! shooter's voice it takes, and its level. The script names a recording's files once and is not asked again.

use std::collections::HashMap;

use godot::classes::{AudioStream, AudioStreamPlayer3D, Time};
use godot::global::{randf_range, randi};
use godot::prelude::*;

use crate::ground_names::GroundNames;

/// Shortest gap between two world impacts of one shooter, ms: a shotgun's pellets land in one frame.
const GAP_MSEC: i64 = 30;
/// Where a voice start decodes on the game thread: metres, and the gap across every shooter in ms.
const SLOW_DISTANCE: f64 = 40.0;
const SLOW_GAP_MSEC: i64 = 100;
/// An impact's unit size, reach and pitch spread (`FALLOFF.impact` in the script).
const UNIT_SIZE: f32 = 5.0;
const REACH: f32 = 120.0;
const SPREAD: f64 = 0.12;
/// How often a recording's decoded copy is asked for before the recording itself is kept.
const ASKS: u32 = 64;

/// One recording, and its decoded copy once there is one.
struct Take {
    stream: Gd<AudioStream>,
    copy: Option<Gd<AudioStream>>,
    asked: u32,
}

/// What the script says of one shot's sound.
pub struct Heard {
    pub volume_db: f64,
    pub distance: f64,
    pub cap: usize,
    pub slow: bool,
}

pub struct Impacts {
    ground: GroundNames,
    variants: Callable,
    copy: Callable,
    headroom_db: f64,
    takes: HashMap<&'static str, Vec<Take>>,
    last: HashMap<i64, i64>,
    last_slow: i64,
}

impl Impacts {
    pub fn new(
        variants: Callable,
        lookup: Option<Callable>,
        copy: Callable,
        headroom_db: f64,
    ) -> Self {
        let mut ground = GroundNames::new();
        if let Some(lookup) = lookup {
            ground.set_lookup(lookup, vec!["surface".into(), "gs_fps_surface".into()]);
        }
        Self {
            ground,
            variants,
            copy,
            headroom_db,
            takes: HashMap::new(),
            last: HashMap::new(),
            last_slow: i64::MIN / 2,
        }
    }

    pub fn forget(&mut self, owner: i64) {
        self.last.remove(&owner);
    }

    /// Plays the impact at `at` on a voice of `owner` and returns the recording, or None where none is heard.
    pub fn play(
        &mut self,
        owner: &mut Gd<Node3D>,
        at: Vector3,
        body: bool,
        hit: (Option<Gd<Node>>, i64),
        eye: Option<Vector3>,
        heard: &Heard,
    ) -> Option<Gd<AudioStream>> {
        let away = eye.map_or(0.0, |e| f64::from(e.distance_to(at)));
        let now = Time::singleton().get_ticks_msec() as i64;
        if heard.slow {
            if away > SLOW_DISTANCE || now - self.last_slow < SLOW_GAP_MSEC {
                return None;
            }
            self.last_slow = now;
        }
        if !body {
            let last = self
                .last
                .entry(owner.instance_id().to_i64())
                .or_insert(i64::MIN / 2);
            if now - *last < GAP_MSEC {
                return None;
            }
            *last = now;
        }
        if heard.distance > 0.0 && away > heard.distance {
            return None;
        }
        let sound = if body {
            "impact_flesh"
        } else {
            let named = hit
                .0
                .and_then(|c| self.ground.of_collider(c.upcast(), hit.1))
                .unwrap_or_default();
            match named.to_string().as_str() {
                "metal" => "impact_metal",
                "wood" => "impact_wood",
                _ => "impact",
            }
        };
        let (stream, played) = self.pick(sound)?;
        let mut voice = voice_of(owner, heard.cap)?;
        let make_up = if played == stream {
            0.0
        } else {
            self.headroom_db
        };
        let level = heard.volume_db + if body { -10.0 } else { -8.0 } + make_up;
        voice.set_bus(&owner.get("bus").try_to::<StringName>().unwrap_or_default());
        voice.set_stream(&played);
        voice.set_volume_db(level as f32);
        voice.set_max_db((3.0 + make_up) as f32);
        voice.set_unit_size(UNIT_SIZE);
        voice.set_max_distance(REACH);
        voice.set_pitch_scale((1.0 + randf_range(-SPREAD, SPREAD)) as f32);
        voice.set_global_position(at);
        voice.play();
        Some(stream)
    }

    /// One recording of `sound` and what to play for it: its decoded copy once there is one.
    fn pick(&mut self, sound: &'static str) -> Option<(Gd<AudioStream>, Gd<AudioStream>)> {
        let variants = &self.variants;
        let takes = self.takes.entry(sound).or_insert_with(|| {
            let said = variants.callv(&varray![&StringName::from(sound).to_variant()]);
            said.try_to::<Array<Gd<AudioStream>>>()
                .map(|all| {
                    all.iter_shared()
                        .map(|stream| Take {
                            stream,
                            copy: None,
                            asked: 0,
                        })
                        .collect()
                })
                .unwrap_or_default()
        });
        if takes.is_empty() {
            return None;
        }
        let i = randi() as usize % takes.len();
        let take = &mut takes[i];
        if take.copy.is_none() && take.asked < ASKS && self.copy.is_valid() {
            take.asked += 1;
            take.copy = self
                .copy
                .callv(&varray![&take.stream.to_variant()])
                .try_to::<Gd<AudioStream>>()
                .ok()
                .filter(|c| *c != take.stream);
        }
        let played = take.copy.clone().unwrap_or_else(|| take.stream.clone());
        Some((take.stream.clone(), played))
    }
}

/// A voice of `owner` (its `_voices`): an idle one, a new one under `cap`, else the oldest, cut off.
fn voice_of(owner: &mut Gd<Node3D>, cap: usize) -> Option<Gd<AudioStreamPlayer3D>> {
    let mut voices: Array<Gd<AudioStreamPlayer3D>> = owner.get("_voices").try_to().ok()?;
    if let Some(idle) = voices
        .iter_shared()
        .find(|v| v.is_instance_valid() && !v.is_playing())
    {
        return Some(idle);
    }
    if voices.len() < cap {
        return owner.call("_make_voice", &[]).try_to().ok();
    }
    let oldest = voices.pop_front().filter(Gd::is_instance_valid)?;
    voices.push(&oldest);
    Some(oldest)
}
