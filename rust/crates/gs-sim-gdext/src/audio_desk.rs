//! `GSSimAudioDesk`: `GSAudioManager._start` and the Godot sink's start path in one call, so a sound played from Rust
//! never crosses to script and one played from script crosses once.
//!
//! The manager's and the sink's own dictionaries are shared by reference and written as the script writes them, so
//! stopping, shaping and reaping stay the script's. No borrow is held across a signal or a call: a `played` listener
//! may start another sound.

use godot::classes::{
    AudioStream, AudioStreamPlayer, AudioStreamPlayer2D, AudioStreamPlayer3D, Engine, Time,
};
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
                p.set_meta("gs_audio_handle", &tag);
                p.play();
            }
            Self::Two(p) => {
                p.set_stream(stream);
                p.set_bus(&v.bus);
                p.set_volume_db(volume);
                p.set_pitch_scale(pitch);
                p.set_global_position(Vector2::new(at.x, at.z));
                p.set_max_distance(v.max_distance as f32);
                p.set_meta("gs_audio_handle", &tag);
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
                p.set_meta("gs_audio_handle", &tag);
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

pub(crate) fn num(o: &Gd<Object>, name: &str) -> f64 {
    let v = o.get(name);
    v.try_to::<f64>()
        .or_else(|_| v.try_to::<i64>().map(|i| i as f64))
        .unwrap_or(0.0)
}

fn int(o: &Gd<Object>, name: &str) -> i64 {
    o.get(name).try_to().unwrap_or(0)
}

fn count(d: &VarDictionary, key: &Variant) -> i64 {
    d.get(key).and_then(|v| v.try_to().ok()).unwrap_or(0)
}

/// A settled stream and the level its copy is made up by.
type Settled = Option<(Gd<AudioStream>, f64)>;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimAudioDesk {
    bound: RefCell<Option<Rc<Bound>>>,
    /// Settled streams by path, `[one-shot, looping]`: the stream and the level its copy is made up by.
    streams: RefCell<HashMap<GString, [Settled; 2]>>,
    /// The frame the far sounds are counted in, and how many it has had.
    shed: Cell<(u64, i64)>,
    spent_usec: Cell<i64>,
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
    fn start(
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

    /// Microseconds spent starting sounds since the last call.
    #[func]
    fn take_spent_usec(&self) -> i64 {
        crate::calls::hit("GSSimAudioDesk.take_spent_usec");
        self.spent_usec.replace(0)
    }
}

impl GSSimAudioDesk {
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
            "played",
            &[
                id.to_variant(),
                handle.to_variant(),
                StringName::from(why).to_variant(),
            ],
        );
        handle
    }

    /// Whether this far sound goes: the manager's `shed_far_per_frame` (0 off) of them a frame are kept.
    fn sheds(&self, manager: &mut Gd<Node>, listener: Vector3, at: Vector3) -> bool {
        let keep: i64 = manager.get("shed_far_per_frame").try_to().unwrap_or(0);
        if keep <= 0 {
            return false;
        }
        let near: f64 = manager.get("shed_near").try_to().unwrap_or(0.0);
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
        let total: i64 = manager.get("far_shed").try_to().unwrap_or(0);
        manager.set("far_shed", &(total + 1).to_variant());
        true
    }

    fn run(&self, b: &Bound, id: &StringName, ask: &Ask) -> Result<i64, &'static str> {
        let mut manager = b.manager.clone();
        let listener: Vector3 = manager
            .get("listener_position")
            .try_to()
            .unwrap_or_default();
        if ask.positioned && self.sheds(&mut manager, listener, ask.position) {
            return Err("shed");
        }
        let key = id.to_variant();
        let def = find(&manager, &key).ok_or("unknown")?;
        let max_distance = num(&def, "max_distance");
        if ask.positioned
            && max_distance > 0.0
            && f64::from(listener.distance_to(ask.position)) > max_distance
        {
            return Err("distance");
        }
        let now = Time::singleton().get_ticks_msec() as i64;
        let cooldown = int(&def, "cooldown_ms");
        if cooldown > 0 {
            let last = b.last_started.get(&key).and_then(|v| v.try_to().ok());
            if now - last.unwrap_or(-1_000_000i64) < cooldown {
                return Err("cooldown");
            }
        }
        let cap = int(&def, "max_concurrent");
        if cap > 0 && count(&b.concurrent, &key) >= cap {
            // At its cap only: a paused tree reaps nothing in `_process`.
            manager.call("_reap", &[]);
            if count(&b.concurrent, &key) >= cap {
                return Err("concurrent");
            }
        }
        let (roll_a, roll_b) = rolls(&mut manager);
        let own_pitch = desk::pick_pitch(num(&def, "pitch_min"), num(&def, "pitch_max"), roll_b);
        let gain_db = num(&def, "gain_db") + num(&manager.clone().upcast(), "loudness_trim_db");
        let variants: Array<GString> = def.get("variants").try_to().unwrap_or_default();
        let path = match desk::pick_variant(variants.len(), roll_a) {
            Some(i) => variants.at(i),
            None => def.get("path").try_to().unwrap_or_default(),
        };
        let voice = Voice {
            path,
            bus: def.get("bus").try_to().unwrap_or_default(),
            volume_db: desk::start_gain_db(gain_db, ask.volume),
            pitch: desk::start_pitch(own_pitch, ask.pitch),
            kind: if ask.positioned {
                int(&def, "kind")
            } else {
                FLAT
            },
            unit_size: num(&def, "unit_size"),
            lift_db: num(&def, "ceiling_lift_db"),
            max_distance,
            looping: def.get("looping").try_to().unwrap_or(false),
            priority: int(&def, "priority"),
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
        base.set("gain_db", gain_db);
        base.set("pitch", own_pitch);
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
        let mut sink = b.sink.clone();
        match sink.get("host").try_to::<Gd<Node>>() {
            Ok(host) if host.is_instance_valid() => {}
            _ => return 0,
        }
        let Some((stream, trim_db)) = self.stream(&mut sink, id, v) else {
            return 0;
        };
        let Some(mut player) = take(b, &mut sink, v.kind, v.priority) else {
            return 0;
        };
        let handle: i64 = sink.get("_next").try_to().unwrap_or(1);
        sink.set("_next", &(handle + 1).to_variant());
        let mut entry = VarDictionary::new();
        entry.set("player", &player.node().to_variant());
        entry.set("priority", v.priority);
        entry.set("id", &GString::from(id).to_variant());
        entry.set("looping", v.looping);
        entry.set("trim_db", trim_db);
        b.busy.clone().set(handle, &entry.to_variant());
        player.start(&stream, v, at, trim_db, handle);
        handle
    }

    /// The stream to play and its make-up level: kept once the sink says it will not change, asked for until then.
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
        {
            return Some(kept);
        }
        let answer = sink.call(
            "load_native_stream",
            &[
                GString::from(id).to_variant(),
                v.path.to_variant(),
                v.looping.to_variant(),
            ],
        );
        let row: VarArray = answer.try_to().ok()?;
        let stream: Gd<AudioStream> = row.get(0)?.try_to().ok()?;
        let found = (stream, row.get(1)?.try_to().ok()?);
        if row.get(2)?.try_to().unwrap_or(false) {
            self.streams.borrow_mut().entry(v.path.clone()).or_default()[slot] =
                Some(found.clone());
        }
        Some(found)
    }
}

/// `GSAudioCatalogue.find`, by its index when that is current.
fn find(manager: &Gd<Node>, key: &Variant) -> Option<Gd<Object>> {
    let mut catalogue: Gd<Object> = manager.get("catalogue").try_to().ok()?;
    let index = catalogue.get("_by_id").try_to::<AnyDictionary>().ok();
    let defs = catalogue.get("defs").try_to::<AnyArray>().ok();
    if let (Some(index), Some(defs)) = (index, defs)
        && index.len() == defs.len()
    {
        return index.get(key)?.try_to().ok();
    }
    catalogue
        .call("find", std::slice::from_ref(key))
        .try_to()
        .ok()
}

/// `GSAudioManager._roll` twice: the game's stream when it set one, else the engine's.
fn rolls(manager: &mut Gd<Node>) -> (f64, f64) {
    let source = manager.get("roll_source").try_to::<Gd<Object>>().ok();
    let Some(mut source) = source.filter(|s| s.is_instance_valid() && s.has_method("unit_at"))
    else {
        return (godot::global::randf(), godot::global::randf());
    };
    let at: i64 = manager.get("_roll_index").try_to().unwrap_or(0);
    manager.set("_roll_index", &(at + 2).to_variant());
    let mut roll = |i: i64| -> f64 {
        source
            .call("unit_at", &[i.to_variant()])
            .try_to()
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
        .try_to()
        .unwrap_or(0)
}

/// `GSAudioSinkGodot._take`: a free player of the kind, a new one under the capacity, else the least important voice of
/// the kind below `priority`.
fn take(b: &Bound, sink: &mut Gd<RefCounted>, kind: i64, priority: i64) -> Option<Player> {
    let mut free = b.free.clone();
    for i in 0..free.len() {
        if let Some(player) = Player::of(free.at(i), kind) {
            free.remove(i);
            return Some(player);
        }
    }
    let capacity: i64 = sink.get("capacity").try_to().unwrap_or(0);
    if (free.len() + b.busy.len()) as i64 >= capacity
        && let Some(mut other) = free.pop()
    {
        other.queue_free();
    }
    if ((free.len() + b.busy.len()) as i64) < capacity {
        let made: Gd<Node> = sink.call("_make", &[kind.to_variant()]).try_to().ok()?;
        return Player::of(made, kind);
    }
    let mut worst: Option<(Variant, i64, Player)> = None;
    for (handle, entry) in b.busy.iter_shared() {
        let Ok(entry) = entry.try_to::<VarDictionary>() else {
            continue;
        };
        let p = count(&entry, &"priority".to_variant());
        if p >= worst.as_ref().map_or(priority, |w| w.1) {
            continue;
        }
        let node = entry
            .get("player")
            .and_then(|v| v.try_to::<Gd<Node>>().ok());
        if let Some(player) = node.and_then(|n| Player::of(n, kind)) {
            worst = Some((handle, p, player));
        }
    }
    let (handle, _, mut player) = worst?;
    b.busy.clone().remove(&handle);
    sink.call("_note_ended", &[handle]);
    player.stop();
    Some(player)
}
