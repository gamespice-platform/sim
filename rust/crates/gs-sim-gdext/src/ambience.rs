//! `GSSimAmbience`: a frame of the ambience layers (`GSAmbience`, `GSAudioAmbience`) in one call each. It reads and
//! writes the node's own members, so `describe`, the setters and the rare events (a mood or bed change, a one-shot that
//! is due) stay the script's, which is called for those alone.

use crate::audio_desk::{GSSimAudioDesk, num};
use godot::prelude::*;
use gs_sim_audio::ambience as rule;
use std::cell::RefCell;

/// What decides which mood plays; the script's `effective_mood` is asked again only when one of these changed.
#[derive(PartialEq)]
struct MoodKey {
    config: InstanceId,
    forced: GString,
    allowed: GString,
    follows: bool,
    indoors: bool,
    indoor: StringName,
    requested: StringName,
    default: StringName,
    moods: usize,
}

/// The names and keys a frame reads, made once.
struct Names {
    config: StringName,
    forced: StringName,
    allowed: StringName,
    follow_indoors: StringName,
    enabled: StringName,
    volume: StringName,
    crossfade_seconds: StringName,
    indoors: StringName,
    indoor_mood: StringName,
    requested: StringName,
    default_mood: StringName,
    moods: StringName,
    current: StringName,
    clock: StringName,
    level: StringName,
    holders: StringName,
    voices: StringName,
    timers: StringName,
    retry_at: StringName,
    beds: StringName,
    manager: StringName,
    shape_desk: StringName,
    listener: StringName,
    listener_position: StringName,
    since_check: StringName,
    check_seconds: StringName,
    fade_seconds: StringName,
    stopped: StringName,
    zones: StringName,
    map_bed: StringName,
    fallback_bed: StringName,
    birds: StringName,
    map_lively: StringName,
    profile_lively: StringName,
    bed_level: StringName,
    drive: StringName,
    map_level: StringName,
    profile_level: StringName,
    bird_bed: StringName,
    calm_bed: StringName,
    key_gain: Variant,
    key_target: Variant,
    key_volume: Variant,
    key_next: Variant,
    key_id: Variant,
    key_box: Variant,
    key_bed: Variant,
    key_priority: Variant,
    key_pause: Variant,
    key_duck: Variant,
    key_hush: Variant,
}

impl Default for Names {
    fn default() -> Self {
        let key = |k: &str| GString::from(k).to_variant();
        Self {
            config: "config".into(),
            forced: "mood".into(),
            allowed: "allowed_moods".into(),
            follow_indoors: "follow_indoors".into(),
            enabled: "enabled".into(),
            volume: "volume".into(),
            crossfade_seconds: "crossfade_seconds".into(),
            indoors: "_indoors".into(),
            indoor_mood: "indoor_mood".into(),
            requested: "_requested".into(),
            default_mood: "default_mood".into(),
            moods: "_moods".into(),
            current: "_current".into(),
            clock: "_clock".into(),
            level: "_level".into(),
            holders: "_holders".into(),
            voices: "_voices".into(),
            timers: "_timers".into(),
            retry_at: "_retry_at".into(),
            beds: "beds".into(),
            manager: "manager".into(),
            shape_desk: "shape_desk".into(),
            listener: "listener".into(),
            listener_position: "listener_position".into(),
            since_check: "_since_check".into(),
            check_seconds: "check_seconds".into(),
            fade_seconds: "fade_seconds".into(),
            stopped: "_stopped".into(),
            zones: "_zones".into(),
            map_bed: "_map_bed".into(),
            fallback_bed: "fallback_bed".into(),
            birds: "birds".into(),
            map_lively: "_map_lively".into(),
            profile_lively: "_profile_lively".into(),
            bed_level: "level".into(),
            drive: "drive".into(),
            map_level: "_map_level".into(),
            profile_level: "_profile_level".into(),
            bird_bed: "amb_outdoor".into(),
            calm_bed: "amb_wind".into(),
            key_gain: key("gain"),
            key_target: key("target"),
            key_volume: key("volume"),
            key_next: key("next"),
            key_id: key("id"),
            key_box: key("box"),
            key_bed: key("bed"),
            key_priority: key("priority"),
            key_pause: key("pause"),
            key_duck: key("duck"),
            key_hush: key("hush"),
        }
    }
}

fn real(d: &VarDictionary, key: &Variant) -> f64 {
    d.get(key).map_or(0.0, |v| {
        v.try_to::<f64>()
            .or_else(|_| v.try_to::<i64>().map(|i| i as f64))
            .unwrap_or(0.0)
    })
}

fn held(holders: &VarDictionary, key: &Variant) -> VarDictionary {
    holders
        .get(key)
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default()
}

fn read<T: FromGodot + Default>(o: &Gd<Object>, name: &StringName) -> T {
    o.get(name).try_to().unwrap_or_default()
}

/// The voices' player settings: through the desk when the manager and its sink are the stock ones, else the game's own
/// `shape`.
struct Voices {
    manager: Gd<Node>,
    desk: Option<Gd<GSSimAudioDesk>>,
}

impl Voices {
    fn of(manager: Gd<Node>, n: &Names) -> Self {
        let desk = manager.get(&n.shape_desk).try_to().ok();
        Self { manager, desk }
    }

    fn shape(&mut self, handle: i64, scale: f64) -> bool {
        if let Some(desk) = &self.desk {
            return desk.bind().shape(handle, scale, 1.0);
        }
        let args = [handle.to_variant(), scale.to_variant()];
        self.manager.call("shape", &args).try_to().unwrap_or(false)
    }

    fn playing(&mut self, handle: i64) -> bool {
        let answer = self.manager.call("is_playing", &[handle.to_variant()]);
        answer.try_to().unwrap_or(false)
    }

    /// Moves every voice `step` nearer its target, stops the ones faded out and drops the ones that ended.
    fn ease(
        &mut self,
        n: &Names,
        voices: &mut VarDictionary,
        step: f64,
        scale: impl Fn(f64, &VarDictionary) -> f64,
    ) {
        let mut gone = Vec::new();
        for (key, value) in voices.iter_shared() {
            let (Ok(handle), Ok(mut voice)) =
                (key.try_to::<i64>(), value.try_to::<VarDictionary>())
            else {
                continue;
            };
            let target = real(&voice, &n.key_target);
            let gain = rule::move_toward(real(&voice, &n.key_gain), target, step);
            voice.set(&n.key_gain, gain);
            if gain <= 0.0 && target <= 0.0 {
                self.manager.call("stop", std::slice::from_ref(&key));
                gone.push(key);
            } else if !self.shape(handle, scale(gain, &voice)) {
                gone.push(key);
            }
        }
        for key in gone {
            voices.remove(&key);
        }
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimAmbience {
    mood: RefCell<Option<MoodKey>>,
    names: Names,
}

#[godot_api]
impl GSSimAmbience {
    /// `GSAmbience.advance` once it has its manager. Calls `_apply_mood` and `_tick_oneshots` when there is something
    /// for them to do.
    #[func]
    fn mood_step(&self, layer: Gd<Node>, delta: f64) {
        crate::calls::hit("GSSimAmbience.mood_step");
        let n = &self.names;
        let mut node = layer;
        let layer: Gd<Object> = node.clone().upcast();
        let Ok(manager) = layer.get(&n.manager).try_to::<Gd<Node>>() else {
            return;
        };
        let Ok(config) = layer.get(&n.config).try_to::<Gd<Object>>() else {
            return;
        };
        let clock = num(&layer, &n.clock) + delta;
        node.set(&n.clock, &clock.to_variant());
        let mut voices: VarDictionary = read(&layer, &n.voices);
        if self.mood_changed(&layer, &config) || self.retry_due(&layer, &voices, clock) {
            node.call("_apply_mood", &[]);
        }
        let holders: VarDictionary = read(&layer, &n.holders);
        let mut duck = 1.0_f64;
        for scale in held(&holders, &n.key_duck).values_array().iter_shared() {
            duck = duck.min(scale.try_to().unwrap_or(1.0));
        }
        let off = !read::<bool>(&config, &n.enabled) || !held(&holders, &n.key_pause).is_empty();
        let want = if off {
            0.0
        } else {
            num(&config, &n.volume) * duck
        };
        let level = rule::layer_level(num(&layer, &n.level), want, delta);
        node.set(&n.level, &level.to_variant());
        if !voices.is_empty() {
            let step = delta / num(&config, &n.crossfade_seconds).max(0.05);
            Voices::of(manager, n).ease(n, &mut voices, step, |gain, voice| {
                rule::mood_scale(gain, real(voice, &n.key_volume), level)
            });
        }
        if want > 0.0
            && duck >= 0.35
            && held(&holders, &n.key_hush).is_empty()
            && self.shot_due(&layer, clock)
        {
            node.call("_tick_oneshots", &[]);
        }
    }

    /// `GSAudioAmbience._process` once it has its manager. Calls `_choose` when the timed check finds another bed, or
    /// this one silent.
    #[func]
    fn bed_step(&self, layer: Gd<Node>, delta: f64) {
        crate::calls::hit("GSSimAmbience.bed_step");
        let n = &self.names;
        let mut node = layer;
        let layer: Gd<Object> = node.clone().upcast();
        let Ok(manager) = layer.get(&n.manager).try_to::<Gd<Node>>() else {
            return;
        };
        let mut sound = Voices::of(manager, n);
        let mut voices: VarDictionary = read(&layer, &n.voices);
        let mut since = num(&layer, &n.since_check) + delta;
        let check = since >= num(&layer, &n.check_seconds);
        if check {
            since = 0.0;
        }
        node.set(&n.since_check, &since.to_variant());
        if check && !read::<bool>(&layer, &n.stopped) {
            let current: StringName = read(&layer, &n.current);
            if self.bed_at(&layer, &sound.manager) != current
                || (!current.is_empty() && !self.sounding(&mut sound, &voices, &current))
            {
                node.call("_choose", &[]);
            }
        }
        if voices.is_empty() {
            return;
        }
        let own = num(&layer, &n.map_level);
        let map = if own >= 0.0 {
            own
        } else {
            num(&layer, &n.profile_level)
        };
        let level = num(&layer, &n.bed_level) * num(&layer, &n.drive) * map;
        let step = delta / num(&layer, &n.fade_seconds).max(0.01);
        sound.ease(n, &mut voices, step, |gain, _| rule::bed_scale(gain, level));
    }
}

impl GSSimAmbience {
    fn mood_changed(&self, layer: &Gd<Object>, config: &Gd<Object>) -> bool {
        let n = &self.names;
        let now = Some(MoodKey {
            config: config.instance_id(),
            forced: read(config, &n.forced),
            allowed: read(config, &n.allowed),
            follows: read(config, &n.follow_indoors),
            indoors: read(layer, &n.indoors),
            indoor: read(layer, &n.indoor_mood),
            requested: read(layer, &n.requested),
            default: read(layer, &n.default_mood),
            moods: read::<VarDictionary>(layer, &n.moods).len(),
        });
        let mut last = self.mood.borrow_mut();
        let changed = *last != now;
        if changed {
            *last = now;
        }
        changed
    }

    /// A mood with beds and no voice left, once its wait is over.
    fn retry_due(&self, layer: &Gd<Object>, voices: &VarDictionary, clock: f64) -> bool {
        let n = &self.names;
        if !voices.is_empty() || clock < num(layer, &n.retry_at) {
            return false;
        }
        let current: StringName = read(layer, &n.current);
        let moods: VarDictionary = read(layer, &n.moods);
        let mood = moods
            .get(&current)
            .and_then(|m| m.try_to::<Gd<Object>>().ok());
        mood.is_some_and(|m| m.get(&n.beds).call("size", &[]).try_to().unwrap_or(0) > 0)
    }

    fn shot_due(&self, layer: &Gd<Object>, clock: f64) -> bool {
        let n = &self.names;
        if read::<StringName>(layer, &n.current).is_empty() {
            return false;
        }
        let timers: Array<VarDictionary> = read(layer, &n.timers);
        timers.iter_shared().any(|t| clock >= real(&t, &n.key_next))
    }

    /// `GSAudioAmbience.bed_at` where the listener is.
    fn bed_at(&self, layer: &Gd<Object>, manager: &Gd<Node>) -> StringName {
        let n = &self.names;
        let zones: Array<VarDictionary> = read(layer, &n.zones);
        if !zones.is_empty() {
            let at = match layer.get(&n.listener).try_to::<Gd<Node3D>>() {
                Ok(node) if node.is_inside_tree() => node.get_global_position(),
                _ => manager
                    .get(&n.listener_position)
                    .try_to()
                    .unwrap_or_default(),
            };
            let mut best: Option<(i64, VarDictionary)> = None;
            for zone in zones.iter_shared() {
                let area: Aabb = zone
                    .get(&n.key_box)
                    .and_then(|v| v.try_to().ok())
                    .unwrap_or_default();
                if !holds(area, at) {
                    continue;
                }
                let priority = zone
                    .get(&n.key_priority)
                    .and_then(|v| v.try_to().ok())
                    .unwrap_or(0);
                if best.as_ref().is_none_or(|b| priority > b.0) {
                    best = Some((priority, zone));
                }
            }
            if let Some((_, zone)) = best {
                let bed = zone.get(&n.key_bed);
                return bed.and_then(|v| v.try_to().ok()).unwrap_or_default();
            }
        }
        let mut bed: StringName = read(layer, &n.map_bed);
        if bed.is_empty() {
            bed = read(layer, &n.fallback_bed);
        }
        let lively = [&n.birds, &n.map_lively, &n.profile_lively];
        if bed == n.bird_bed && !lively.iter().any(|on| read::<bool>(layer, on)) {
            return n.calm_bed.clone();
        }
        bed
    }

    /// Whether a voice of `bed` that is not fading out still plays.
    fn sounding(&self, sound: &mut Voices, voices: &VarDictionary, bed: &StringName) -> bool {
        let n = &self.names;
        voices.iter_shared().any(|(key, value)| {
            let voice: VarDictionary = value.try_to().unwrap_or_default();
            let id: Option<StringName> = voice.get(&n.key_id).and_then(|v| v.try_to().ok());
            id.as_ref() == Some(bed)
                && real(&voice, &n.key_target) > 0.0
                && key.try_to::<i64>().is_ok_and(|h| sound.playing(h))
        })
    }
}

/// The engine's `AABB.has_point`: the faces count.
fn holds(area: Aabb, at: Vector3) -> bool {
    let end = area.position + area.size;
    let on = |p: f32, from: f32, to: f32| p >= from && p <= to;
    on(at.x, area.position.x, end.x)
        && on(at.y, area.position.y, end.y)
        && on(at.z, area.position.z, end.z)
}
