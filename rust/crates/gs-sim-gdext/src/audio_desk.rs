//! `GSSimAudioDesk`: `GSAudioManager._start` and the Godot sink's start path in one call, so a sound played from Rust
//! never crosses to script and one played from script crosses once.
//!
//! The manager's and the sink's own dictionaries are shared by reference and written as the script writes them, so
//! stopping, shaping and reaping stay the script's. No borrow is held across a signal or a call: a `played` listener
//! may start another sound.

pub(crate) mod music;
pub(crate) mod pool;
use godot::classes::{
    AudioStream, AudioStreamPlayer, AudioStreamPlayer2D, AudioStreamPlayer3D, Engine, Time,
};
use godot::meta::AsArg;
use godot::prelude::*;
use gs_sim_audio::desk;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

/// `GSAudioDef.Kind`.
const FLAT: i64 = 0;
const FLAT_2D: i64 = 1;
/// `GSAudioSinkGodot.CEILING_DB`.
const CEILING_DB: f64 = 3.0;

/// One asked-for sound, as `GSAudioManager._start` takes it.
struct Ask {
    position: Vector3,
    positioned: bool,
    volume: f64,
    pitch: f64,
}

/// What a sound's start needs once its limits have passed.
struct Voice {
    path: GString,
    bus: StringName,
    volume_db: f64,
    pitch: f64,
    kind: i64,
    unit_size: f64,
    lift_db: f64,
    max_distance: f64,
    looping: bool,
    priority: i64,
}

/// The names and keys a start uses, made once: building each on every read cost more than the script's own start.
struct Names {
    listener_position: StringName,
    shed_far_per_frame: StringName,
    shed_near: StringName,
    far_shed: StringName,
    catalogue: StringName,
    by_id: StringName,
    defs: StringName,
    max_distance: StringName,
    cooldown_ms: StringName,
    max_concurrent: StringName,
    pitch_min: StringName,
    pitch_max: StringName,
    gain_db: StringName,
    loudness_trim_db: StringName,
    variants: StringName,
    path: StringName,
    bus: StringName,
    kind: StringName,
    unit_size: StringName,
    ceiling_lift_db: StringName,
    looping: StringName,
    priority: StringName,
    roll_source: StringName,
    roll_index: StringName,
    host: StringName,
    next: StringName,
    capacity: StringName,
    played: StringName,
    gs_audio_handle: StringName,
    load_native_stream: StringName,
    unit_at: StringName,
    sweep_at_ms: StringName,
    ended: StringName,
    key_player: Variant,
    key_priority: Variant,
    key_id: Variant,
    key_looping: Variant,
    key_trim_db: Variant,
    key_gain_db: Variant,
    key_pitch: Variant,
    whys: Vec<(&'static str, Variant)>,
}

impl Default for Names {
    fn default() -> Self {
        let key = |k: &str| GString::from(k).to_variant();
        Self {
            listener_position: "listener_position".into(),
            shed_far_per_frame: "shed_far_per_frame".into(),
            shed_near: "shed_near".into(),
            far_shed: "far_shed".into(),
            catalogue: "catalogue".into(),
            by_id: "_by_id".into(),
            defs: "defs".into(),
            max_distance: "max_distance".into(),
            cooldown_ms: "cooldown_ms".into(),
            max_concurrent: "max_concurrent".into(),
            pitch_min: "pitch_min".into(),
            pitch_max: "pitch_max".into(),
            gain_db: "gain_db".into(),
            loudness_trim_db: "loudness_trim_db".into(),
            variants: "variants".into(),
            path: "path".into(),
            bus: "bus".into(),
            kind: "kind".into(),
            unit_size: "unit_size".into(),
            ceiling_lift_db: "ceiling_lift_db".into(),
            looping: "looping".into(),
            priority: "priority".into(),
            roll_source: "roll_source".into(),
            roll_index: "_roll_index".into(),
            host: "host".into(),
            next: "_next".into(),
            capacity: "capacity".into(),
            played: "played".into(),
            gs_audio_handle: "gs_audio_handle".into(),
            load_native_stream: "load_native_stream".into(),
            unit_at: "unit_at".into(),
            sweep_at_ms: "_sweep_at_ms".into(),
            ended: "_ended".into(),
            key_player: key("player"),
            key_priority: key("priority"),
            key_id: key("id"),
            key_looping: key("looping"),
            key_trim_db: key("trim_db"),
            key_gain_db: key("gain_db"),
            key_pitch: key("pitch"),
            whys: [
                "ok",
                "shed",
                "unknown",
                "distance",
                "cooldown",
                "concurrent",
                "voices",
            ]
            .map(|w| (w, StringName::from(w).to_variant()))
            .to_vec(),
        }
    }
}

impl Names {
    fn why(&self, why: &str) -> Variant {
        let kept = self.whys.iter().find(|w| w.0 == why);
        kept.map_or_else(|| StringName::from(why).to_variant(), |w| w.1.clone())
    }
}

struct Bound {
    manager: Gd<Node>,
    sink: Gd<RefCounted>,
    /// The sink is the stock Godot one, so its pool is worked here; any other is handed the request.
    pool: bool,
    playing: VarDictionary,
    voice_base: VarDictionary,
    concurrent: VarDictionary,
    last_started: VarDictionary,
    busy: VarDictionary,
    free: Array<Gd<Node>>,
}

/// A pool player by its kind, so each is cast once per use.
enum Player {
    Flat(Gd<AudioStreamPlayer>),
    Two(Gd<AudioStreamPlayer2D>),
    Three(Gd<AudioStreamPlayer3D>),
}

impl Player {
    fn of(node: Gd<Node>, kind: i64) -> Option<Self> {
        match kind {
            FLAT => node.try_cast().ok().map(Self::Flat),
            FLAT_2D => node.try_cast().ok().map(Self::Two),
            _ => node.try_cast().ok().map(Self::Three),
        }
    }

    /// A pool player whose kind is not at hand.
    fn any(node: Gd<Node>) -> Option<Self> {
        node.try_cast()
            .map(Self::Flat)
            .or_else(|node| node.try_cast().map(Self::Three))
            .or_else(|node| node.try_cast().map(Self::Two))
            .ok()
    }

    fn is_playing(&self) -> bool {
        match self {
            Self::Flat(p) => p.is_playing(),
            Self::Two(p) => p.is_playing(),
            Self::Three(p) => p.is_playing(),
        }
    }

    fn shape(&mut self, volume_db: f32, pitch: f32) {
        match self {
            Self::Flat(p) => {
                p.set_volume_db(volume_db);
                p.set_pitch_scale(pitch);
            }
            Self::Two(p) => {
                p.set_volume_db(volume_db);
                p.set_pitch_scale(pitch);
            }
            Self::Three(p) => {
                p.set_volume_db(volume_db);
                p.set_pitch_scale(pitch);
            }
        }
    }

    fn node(&self) -> Gd<Node> {
        match self {
            Self::Flat(p) => p.clone().upcast(),
            Self::Two(p) => p.clone().upcast(),
            Self::Three(p) => p.clone().upcast(),
        }
    }

    /// `GSAudioSinkGodot._configure` and the start.
    fn start(
        &mut self,
        stream: &Gd<AudioStream>,
        v: &Voice,
        at: Vector3,
        trim_db: f64,
        handle: i64,
        meta: &StringName,
    ) {
        let volume = (v.volume_db + trim_db) as f32;
        let pitch = v.pitch as f32;
        let tag = handle.to_variant();
        match self {
            Self::Flat(p) => {
                p.set_stream(stream);
                p.set_bus(&v.bus);
                p.set_volume_db(volume);
                p.set_pitch_scale(pitch);
                p.set_meta(meta, &tag);
                p.play();
            }
            Self::Two(p) => {
                p.set_stream(stream);
                p.set_bus(&v.bus);
                p.set_volume_db(volume);
                p.set_pitch_scale(pitch);
                p.set_global_position(Vector2::new(at.x, at.z));
                p.set_max_distance(v.max_distance as f32);
                p.set_meta(meta, &tag);
                p.play();
            }
            Self::Three(p) => {
                p.set_stream(stream);
                p.set_bus(&v.bus);
                p.set_volume_db(volume);
                p.set_pitch_scale(pitch);
                p.set_global_position(at);
                p.set_unit_size(v.unit_size as f32);
                p.set_max_distance(v.max_distance as f32);
                p.set_max_db((CEILING_DB + v.lift_db + trim_db) as f32);
                p.set_meta(meta, &tag);
                p.play();
            }
        }
    }

    fn stop(&mut self) {
        match self {
            Self::Flat(p) => p.stop(),
            Self::Two(p) => p.stop(),
            Self::Three(p) => p.stop(),
        }
    }
}

pub(crate) fn num(o: &Gd<Object>, name: impl AsArg<StringName>) -> f64 {
    let v = o.get(name);
    v.try_to::<f64>()
        .or_else(|_| v.try_to::<i64>().map(|i| i as f64))
        .unwrap_or(0.0)
}

fn int(o: &Gd<Object>, name: impl AsArg<StringName>) -> i64 {
    o.get(name).try_to_relaxed().unwrap_or(0)
}

fn count(d: &VarDictionary, key: &Variant) -> i64 {
    d.get(key)
        .and_then(|v| v.try_to_relaxed().ok())
        .unwrap_or(0)
}

/// A settled stream and the level its copy is made up by.
type Settled = Option<Kept>;

/// `GSAudioManager.SWEEP_MS`: a voice whose player left the tree ends with no report.
const SWEEP_MS: i64 = 1000;

/// How long an answer the sink may still change is played before it is asked again.
const UNSETTLED_MS: u64 = 250;

#[derive(Clone)]
struct Kept {
    stream: Gd<AudioStream>,
    trim_db: f64,
    /// When to ask the sink again, or `u64::MAX`.
    until_ms: u64,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimAudioDesk {
    bound: RefCell<Option<Rc<Bound>>>,
    /// Settled streams by path, `[one-shot, looping]`: the stream and the level its copy is made up by.
    streams: RefCell<HashMap<GString, [Settled; 2]>>,
    /// The frame the far sounds are counted in, and how many it has had.
    shed: Cell<(u64, i64)>,
    spent_usec: Cell<i64>,
    names: Names,
}

#[godot_api]
impl GSSimAudioDesk {
    /// Works for `manager` (a `GSAudioManager`) through `sink`. `pool` when the sink is the stock
    /// `GSAudioSinkGodot` with its start path not overridden; any other sink gets `play(request)`.
    #[func]
    fn attach(&self, manager: Gd<Node>, sink: Gd<RefCounted>, pool: bool) {
        crate::calls::hit("GSSimAudioDesk.attach");
        let dict = |o: &Variant| o.try_to::<VarDictionary>().unwrap_or_default();
        let bound = Bound {
            playing: dict(&manager.get("_playing")),
            voice_base: dict(&manager.get("_voice_base")),
            concurrent: dict(&manager.get("_concurrent")),
            last_started: dict(&manager.get("_last_started_ms")),
            busy: if pool {
                dict(&sink.get("_busy"))
            } else {
                VarDictionary::new()
            },
            free: if pool {
                sink.get("_free").try_to().unwrap_or_default()
            } else {
                Array::new()
            },
            manager,
            sink,
            pool,
        };
        self.streams.borrow_mut().clear();
        *self.bound.borrow_mut() = Some(Rc::new(bound));
    }

    /// `GSAudioManager._start`: the handle, or 0 with the reason on `played`.
    #[func]
    pub(crate) fn start(
        &self,
        id: StringName,
        position: Vector3,
        positioned: bool,
        volume: f64,
        pitch: f64,
    ) -> i64 {
        crate::calls::hit("GSSimAudioDesk.start");
        self.begin(
            &id,
            &Ask {
                position,
                positioned,
                volume,
                pitch,
            },
        )
    }

    /// Forgets the kept streams (the sink closed).
    #[func]
    fn drop_streams(&self) {
        crate::calls::hit("GSSimAudioDesk.drop_streams");
        self.streams.borrow_mut().clear();
    }

    /// Drops the book-keeping of the sounds that ended: what the sink reports, and every voice asked once a second.
    #[func]
    pub(crate) fn reap(&self) {
        crate::calls::hit("GSSimAudioDesk.reap");
        let Some(b) = self.bound.borrow().clone() else {
            return;
        };
        if b.playing.is_empty() || !b.manager.is_instance_valid() {
            return;
        }
        let (mut manager, mut sink) = (b.manager.clone(), b.sink.clone());
        let now = Time::singleton().get_ticks_msec() as i64;
        let due: i64 = manager
            .get(&self.names.sweep_at_ms)
            .try_to()
            .unwrap_or_default();
        if now >= due || !(b.pool || sink.call("reports_ended", &[]).booleanize()) {
            manager.set(
                &self.names.sweep_at_ms,
                &now.saturating_add(SWEEP_MS).to_variant(),
            );
            self.sweep(&b);
            return;
        }
        let ended: PackedInt64Array = if b.pool {
            let ended: PackedInt64Array = sink.get(&self.names.ended).try_to().unwrap_or_default();
            if !ended.is_empty() {
                sink.set(&self.names.ended, &PackedInt64Array::new().to_variant());
            }
            ended
        } else {
            sink.call("take_ended", &[]).try_to().unwrap_or_default()
        };
        for handle in ended.as_slice() {
            release(&b, &handle.to_variant());
        }
    }

    /// Microseconds spent starting sounds since the last call.
    #[func]
    pub(crate) fn take_spent_usec(&self) -> i64 {
        crate::calls::hit("GSSimAudioDesk.take_spent_usec");
        self.spent_usec.replace(0)
    }
}

/// `GSAudioManager._release`, for a handle it still counts.
fn release(b: &Bound, handle: &Variant) {
    let mut playing = b.playing.clone();
    let Some(id) = playing.remove(handle) else {
        return;
    };
    b.voice_base.clone().remove(handle);
    if id
        .try_to_relaxed::<StringName>()
        .is_ok_and(|id| !id.is_empty())
    {
        let left = (count(&b.concurrent, &id) - 1).max(0);
        b.concurrent.clone().set(&id, left);
    }
}

impl GSSimAudioDesk {
    /// Releases every voice the sink no longer plays.
    fn sweep(&self, b: &Bound) {
        for handle in b.playing.keys_array().iter_shared() {
            let sounding = if b.pool {
                b.busy
                    .get(&handle)
                    .and_then(|v| v.try_to::<VarDictionary>().ok())
                    .and_then(|entry| entry.get(&self.names.key_player))
                    .and_then(|v| v.try_to::<Gd<Node>>().ok())
                    .and_then(Player::any)
                    .is_some_and(|player| player.is_playing())
            } else {
                b.sink
                    .clone()
                    .call("is_playing", std::slice::from_ref(&handle))
                    .booleanize()
            };
            if !sounding {
                release(b, &handle);
            }
        }
    }

    /// The manager's stock stop path. A custom sink still owns its own pool.
    pub(crate) fn stop_voice(&self, handle: i64) {
        let Some(b) = self.bound.borrow().clone() else {
            return;
        };
        let key = handle.to_variant();
        if !b.playing.contains_key(&key) {
            return;
        }
        if b.pool {
            if let Some(entry) = b
                .busy
                .clone()
                .remove(&key)
                .and_then(|v| v.try_to::<VarDictionary>().ok())
                && let Some(mut player) = entry
                    .get(&self.names.key_player)
                    .and_then(|v| v.try_to::<Gd<Node>>().ok())
                    .and_then(Player::any)
            {
                pool::note_ended(&mut b.sink.clone(), handle);
                player.stop();
                let node = player.node();
                if !b.free.contains(&node) {
                    b.free.clone().push(&node);
                }
            }
        } else {
            b.sink.clone().call("stop", vslice![handle]);
        }
        release(&b, &key);
    }

    pub(crate) fn move_voice(&self, handle: i64, at: Vector3) {
        let Some(b) = self.bound.borrow().clone() else {
            return;
        };
        let key = handle.to_variant();
        if !b.playing.contains_key(&key) {
            return;
        }
        if !b.pool {
            b.sink.clone().call("move", vslice![handle, at]);
            return;
        }
        let Some(player) = b
            .busy
            .get(&key)
            .and_then(|v| v.try_to::<VarDictionary>().ok())
            .and_then(|row| row.get(&self.names.key_player))
            .and_then(|v| v.try_to::<Gd<Node>>().ok())
            .and_then(Player::any)
        else {
            return;
        };
        match player {
            Player::Three(mut node) => node.set_global_position(at),
            Player::Two(mut node) => node.set_global_position(Vector2::new(at.x, at.z)),
            Player::Flat(_) => {}
        }
    }

    /// `play_at` for the other natives.
    pub(crate) fn play_at(
        &self,
        id: &StringName,
        position: Vector3,
        volume: f64,
        pitch: f64,
    ) -> i64 {
        self.begin(
            id,
            &Ask {
                position,
                positioned: true,
                volume,
                pitch,
            },
        )
    }

    /// `GSAudioManager.shape`: whether there was a voice to shape.
    pub(crate) fn shape(&self, handle: i64, scale: f64, pitch: f64) -> bool {
        let n = &self.names;
        let Some(b) = self.bound.borrow().clone() else {
            return false;
        };
        let key = handle.to_variant();
        if !b.manager.is_instance_valid() || !b.playing.contains_key(&key) {
            return false;
        }
        if !b.pool {
            return self.shape_other(&b, handle, scale, pitch);
        }
        let entry: Option<VarDictionary> = b.busy.get(&key).and_then(|v| v.try_to().ok());
        let player = entry
            .as_ref()
            .and_then(|e| e.get(&n.key_player))
            .and_then(|p| p.try_to::<Gd<Node>>().ok())
            .and_then(Player::any);
        let (Some(entry), Some(mut player)) = (entry, player.filter(Player::is_playing)) else {
            // Ended since the last reap, which does not run while the tree is paused.
            release(&b, &key);
            return false;
        };
        let base: VarDictionary = b
            .voice_base
            .get(&key)
            .and_then(|v| v.try_to().ok())
            .unwrap_or_default();
        let real = |d: &VarDictionary, key: &Variant, or: f64| {
            d.get(key).and_then(|v| v.try_to().ok()).unwrap_or(or)
        };
        let volume_db = desk::start_gain_db(real(&base, &n.key_gain_db, 0.0), scale)
            + real(&entry, &n.key_trim_db, 0.0);
        let pitch = desk::start_pitch(real(&base, &n.key_pitch, 1.0), pitch);
        player.shape(volume_db as f32, pitch as f32);
        true
    }

    fn begin(&self, id: &StringName, ask: &Ask) -> i64 {
        let Some(bound) = self.bound.borrow().clone() else {
            return 0;
        };
        if !bound.manager.is_instance_valid() {
            return 0;
        }
        let since = Time::singleton().get_ticks_usec();
        let (handle, why) = match self.run(&bound, id, ask) {
            Ok(handle) => (handle, "ok"),
            Err(why) => (0, why),
        };
        let spent = Time::singleton().get_ticks_usec().saturating_sub(since);
        self.spent_usec.set(self.spent_usec.get() + spent as i64);
        let mut manager = bound.manager.clone();
        manager.emit_signal(
            &self.names.played,
            &[id.to_variant(), handle.to_variant(), self.names.why(why)],
        );
        handle
    }

    /// Whether this far sound goes: the manager's `shed_far_per_frame` (0 off) of them a frame are kept.
    fn sheds(&self, manager: &mut Gd<Node>, listener: Vector3, at: Vector3) -> bool {
        let n = &self.names;
        let keep: i64 = manager
            .get(&n.shed_far_per_frame)
            .try_to_relaxed()
            .unwrap_or(0);
        if keep <= 0 {
            return false;
        }
        let near: f64 = manager.get(&n.shed_near).try_to_relaxed().unwrap_or(0.0);
        if f64::from(listener.distance_squared_to(at)) <= near * near {
            return false;
        }
        let frame = Engine::singleton().get_process_frames();
        let (last, seen) = self.shed.get();
        let seen = if last == frame { seen + 1 } else { 1 };
        self.shed.set((frame, seen));
        if seen <= keep {
            return false;
        }
        let total: i64 = manager.get(&n.far_shed).try_to_relaxed().unwrap_or(0);
        manager.set(&n.far_shed, &(total + 1).to_variant());
        true
    }

    fn run(&self, b: &Bound, id: &StringName, ask: &Ask) -> Result<i64, &'static str> {
        let n = &self.names;
        let mut manager = b.manager.clone();
        let listener: Vector3 = manager
            .get(&n.listener_position)
            .try_to()
            .unwrap_or_default();
        if ask.positioned && self.sheds(&mut manager, listener, ask.position) {
            return Err("shed");
        }
        let key = id.to_variant();
        let def = find(n, &manager, &key).ok_or("unknown")?;
        let max_distance = num(&def, &n.max_distance);
        if ask.positioned
            && max_distance > 0.0
            && f64::from(listener.distance_to(ask.position)) > max_distance
        {
            return Err("distance");
        }
        let now = Time::singleton().get_ticks_msec() as i64;
        let cooldown = int(&def, &n.cooldown_ms);
        if cooldown > 0 {
            let last = b.last_started.get(&key).and_then(|v| v.try_to().ok());
            if now - last.unwrap_or(-1_000_000i64) < cooldown {
                return Err("cooldown");
            }
        }
        let cap = int(&def, &n.max_concurrent);
        if cap > 0 && count(&b.concurrent, &key) >= cap {
            // At its cap only: a paused tree reaps nothing in `_process`.
            self.sweep(b);
            if count(&b.concurrent, &key) >= cap {
                return Err("concurrent");
            }
        }
        let (roll_a, roll_b) = rolls(n, &mut manager);
        let own_pitch = desk::pick_pitch(num(&def, &n.pitch_min), num(&def, &n.pitch_max), roll_b);
        let gain_db = num(&def, &n.gain_db) + num(&manager.clone().upcast(), &n.loudness_trim_db);
        let variants: PackedStringArray = def.get(&n.variants).try_to().unwrap_or_default();
        let path = match desk::pick_variant(variants.len(), roll_a) {
            Some(i) => variants.get(i).unwrap_or_default(),
            None => def.get(&n.path).try_to_relaxed().unwrap_or_default(),
        };
        let voice = Voice {
            path,
            bus: def.get(&n.bus).try_to_relaxed().unwrap_or_default(),
            volume_db: desk::start_gain_db(gain_db, ask.volume),
            pitch: desk::start_pitch(own_pitch, ask.pitch),
            kind: if ask.positioned {
                int(&def, &n.kind)
            } else {
                FLAT
            },
            unit_size: num(&def, &n.unit_size),
            lift_db: num(&def, &n.ceiling_lift_db),
            max_distance,
            looping: def.get(&n.looping).try_to_relaxed().unwrap_or(false),
            priority: int(&def, &n.priority),
        };
        let handle = if b.pool {
            self.pooled(b, id, &voice, ask.position)
        } else {
            handed(b, id, &voice, ask.position)
        };
        if handle == 0 {
            return Err("voices");
        }
        let hv = handle.to_variant();
        let mut base = VarDictionary::new();
        base.set(&n.key_gain_db, gain_db);
        base.set(&n.key_pitch, own_pitch);
        b.playing.clone().set(&hv, &key);
        b.voice_base.clone().set(&hv, &base.to_variant());
        b.concurrent
            .clone()
            .set(&key, count(&b.concurrent, &key) + 1);
        b.last_started.clone().set(&key, now);
        Ok(handle)
    }

    /// `GSAudioSinkGodot.play` over its own pool.
    fn pooled(&self, b: &Bound, id: &StringName, v: &Voice, at: Vector3) -> i64 {
        let n = &self.names;
        let mut sink = b.sink.clone();
        match sink.get(&n.host).try_to::<Gd<Node>>() {
            Ok(host) if host.is_instance_valid() => {}
            _ => return 0,
        }
        let Some((stream, trim_db)) = self.stream(&mut sink, id, v) else {
            return 0;
        };
        let Some(mut player) = take(n, &b.free, &b.busy, &mut sink, v.kind, v.priority) else {
            return 0;
        };
        let handle: i64 = sink.get(&n.next).try_to_relaxed().unwrap_or(1);
        sink.set(&n.next, &(handle + 1).to_variant());
        let mut entry = VarDictionary::new();
        entry.set(&n.key_player, &player.node().to_variant());
        entry.set(&n.priority, v.priority);
        entry.set(&n.key_id, &GString::from(id).to_variant());
        entry.set(&n.key_looping, v.looping);
        entry.set(&n.key_trim_db, trim_db);
        b.busy.clone().set(handle, &entry.to_variant());
        player.start(&stream, v, at, trim_db, handle, &n.gs_audio_handle);
        handle
    }

    /// The stream to play and its make-up level: kept once the sink says it will not change, else for [`UNSETTLED_MS`],
    /// so a banked sound does not call script on every play.
    fn stream(
        &self,
        sink: &mut Gd<RefCounted>,
        id: &StringName,
        v: &Voice,
    ) -> Option<(Gd<AudioStream>, f64)> {
        let slot = usize::from(v.looping);
        if let Some(kept) = self
            .streams
            .borrow()
            .get(&v.path)
            .and_then(|s| s[slot].clone())
            && Time::singleton().get_ticks_msec() < kept.until_ms
        {
            return Some((kept.stream, kept.trim_db));
        }
        let answer = sink.call(
            &self.names.load_native_stream,
            &[
                GString::from(id).to_variant(),
                v.path.to_variant(),
                v.looping.to_variant(),
            ],
        );
        let row: VarArray = answer.try_to().ok()?;
        let stream: Gd<AudioStream> = row.get(0)?.try_to().ok()?;
        let found = (stream, row.get(1)?.try_to().ok()?);
        let until_ms = if row.get(2)?.try_to_relaxed().unwrap_or(false) {
            u64::MAX
        } else {
            Time::singleton().get_ticks_msec() + UNSETTLED_MS
        };
        self.streams.borrow_mut().entry(v.path.clone()).or_default()[slot] = Some(Kept {
            stream: found.0.clone(),
            trim_db: found.1,
            until_ms,
        });
        Some(found)
    }
}

/// `GSAudioCatalogue.find`, by its index when that is current.
fn find(n: &Names, manager: &Gd<Node>, key: &Variant) -> Option<Gd<Object>> {
    let catalogue: Gd<Object> = manager.get(&n.catalogue).try_to().ok()?;
    let index = catalogue.get(&n.by_id).try_to::<AnyDictionary>().ok();
    let defs = catalogue.get(&n.defs).try_to::<AnyArray>().ok();
    if let (Some(index), Some(defs)) = (index, defs)
        && index.len() == defs.len()
    {
        return index.get(key)?.try_to().ok();
    }
    crate::audio_passes::stock::lookup(&catalogue, key)
}

/// `GSAudioManager._roll` twice: the game's stream when it set one, else the engine's.
fn rolls(n: &Names, manager: &mut Gd<Node>) -> (f64, f64) {
    let source = manager.get(&n.roll_source).try_to::<Gd<Object>>().ok();
    let Some(mut source) = source.filter(|s| s.is_instance_valid() && s.has_method(&n.unit_at))
    else {
        return (godot::global::randf(), godot::global::randf());
    };
    let at: i64 = manager.get(&n.roll_index).try_to_relaxed().unwrap_or(0);
    manager.set(&n.roll_index, &(at + 2).to_variant());
    let mut roll = |i: i64| -> f64 {
        source
            .call(&n.unit_at, &[i.to_variant()])
            .try_to_relaxed()
            .unwrap_or(0.0)
    };
    (roll(at + 1), roll(at + 2))
}

/// Any other sink: the request it has always been given.
fn handed(b: &Bound, id: &StringName, v: &Voice, at: Vector3) -> i64 {
    let mut r = VarDictionary::new();
    r.set("id", &GString::from(id).to_variant());
    r.set("path", &v.path.to_variant());
    r.set("bus", &GString::from(&v.bus).to_variant());
    r.set("volume_db", v.volume_db);
    r.set("pitch", v.pitch);
    r.set("kind", v.kind);
    r.set("position", at);
    r.set("unit_size", v.unit_size);
    r.set("ceiling_lift_db", v.lift_db);
    r.set("max_distance", v.max_distance);
    r.set("looping", v.looping);
    r.set("priority", v.priority);
    b.sink
        .clone()
        .call("play", &[r.to_variant()])
        .try_to_relaxed()
        .unwrap_or(0)
}

/// `GSAudioSinkGodot._take`: a free player of the kind, a new one under the capacity, else the least important voice of
/// the kind below `priority`.
fn take(
    n: &Names,
    free: &Array<Gd<Node>>,
    busy: &VarDictionary,
    sink: &mut Gd<RefCounted>,
    kind: i64,
    priority: i64,
) -> Option<Player> {
    let mut free = free.clone();
    for i in 0..free.len() {
        if let Some(player) = Player::of(free.at(i), kind) {
            free.remove(i);
            return Some(player);
        }
    }
    let capacity: i64 = sink.get(&n.capacity).try_to_relaxed().unwrap_or(0);
    if (free.len() + busy.len()) as i64 >= capacity
        && let Some(mut other) = free.pop()
    {
        other.queue_free();
    }
    if ((free.len() + busy.len()) as i64) < capacity {
        return pool::make(sink, kind);
    }
    let mut worst: Option<(Variant, i64, Player)> = None;
    for (handle, entry) in busy.iter_shared() {
        let Ok(entry) = entry.try_to::<VarDictionary>() else {
            continue;
        };
        let p = count(&entry, &n.key_priority);
        if p >= worst.as_ref().map_or(priority, |w| w.1) {
            continue;
        }
        let node = entry
            .get(&n.key_player)
            .and_then(|v| v.try_to::<Gd<Node>>().ok());
        if let Some(player) = node.and_then(|n| Player::of(n, kind)) {
            worst = Some((handle, p, player));
        }
    }
    let (handle, _, mut player) = worst?;
    busy.clone().remove(&handle);
    if let Ok(handle) = handle.try_to() {
        pool::note_ended(sink, handle);
    }
    player.stop();
    Some(player)
}
