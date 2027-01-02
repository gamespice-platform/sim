//! `GSAudioSinkGodot`'s player pool and what `GSAudioManager` does to a voice that plays: one copy, for the desk's own
//! starts and stops and for a sink a script drives itself.

use super::{Bound, FLAT, FLAT_2D, GSSimAudioDesk, Names, Player, release, take};
use godot::classes::{AudioStreamPlayer, AudioStreamPlayer2D, AudioStreamPlayer3D};
use godot::prelude::*;
use gs_sim_audio::desk;

/// `GSAudioSinkGodot.ENDED_MAX`: past it the list starts over; the manager's slow sweep finds what it dropped.
const ENDED_MAX: usize = 256;

/// Notes that `handle` ended, for the desk's reap (or `take_ended`).
pub(super) fn note_ended(sink: &mut Gd<RefCounted>, handle: i64) {
    let mut ended: PackedInt64Array = sink.get("_ended").try_to().unwrap_or_default();
    if ended.len() >= ENDED_MAX {
        ended.clear();
    }
    ended.push(handle);
    sink.set("_ended", &ended.to_variant());
}

/// A new idle player of `kind` under the sink's host.
pub(super) fn make(sink: &Gd<RefCounted>, kind: i64) -> Option<Player> {
    let mut host = sink
        .get("host")
        .try_to::<Gd<Node>>()
        .ok()
        .filter(|host| host.is_instance_valid())?;
    let player = match kind {
        FLAT => Player::Flat(AudioStreamPlayer::new_alloc()),
        FLAT_2D => Player::Two(AudioStreamPlayer2D::new_alloc()),
        _ => {
            let mut p3 = AudioStreamPlayer3D::new_alloc();
            // No area lookup: the default mask asks the physics space which Area3D each voice is in on every physics
            // tick it plays, and nothing in the family routes audio by area.
            p3.set_area_mask(0);
            Player::Three(p3)
        }
    };
    let mut node = player.node();
    host.add_child(&node);
    let done = sink.callable("_on_finished").bind(&[node.to_variant()]);
    node.connect("finished", &done);
    Some(player)
}

fn busy_of(sink: &Gd<RefCounted>) -> VarDictionary {
    sink.get("_busy").try_to().unwrap_or_default()
}

fn free_of(sink: &Gd<RefCounted>) -> Array<Gd<Node>> {
    sink.get("_free").try_to().unwrap_or_default()
}

fn player_of(entry: &Variant) -> Option<Gd<Node>> {
    entry
        .try_to::<VarDictionary>()
        .ok()?
        .get("player")?
        .try_to()
        .ok()
}

fn put_back(free: &mut Array<Gd<Node>>, node: &Gd<Node>) {
    if !free.contains(node) {
        free.push(node);
    }
}

/// `GSAudioManager._prewarm_step`: a frame's slice of the players still to be made. Returns how many were.
pub(crate) fn prewarm_step(manager: &Gd<Node>) -> i64 {
    let per_frame: i64 = manager
        .get("_prewarm_per_frame")
        .try_to_relaxed()
        .unwrap_or(0);
    let Ok(mut sink) = manager.get("sink").try_to::<Gd<RefCounted>>() else {
        return 0;
    };
    let kinds = manager.get("_prewarm_kinds");
    let mut budget = per_frame;
    let keys: VarArray = kinds.call("keys", &[]).try_to().unwrap_or_default();
    for kind in keys.iter_shared() {
        let want = kinds.call("get", std::slice::from_ref(&kind));
        budget -= sink
            .call("prewarm_players", &[kind, want, budget.to_variant()])
            .try_to_relaxed::<i64>()
            .unwrap_or(0);
        if budget <= 0 {
            return per_frame;
        }
    }
    kinds.call("clear", &[]);
    per_frame - budget
}

#[godot_api(secondary)]
impl GSSimAudioDesk {
    /// `GSAudioSinkGodot._take`: see [`take`].
    #[func]
    fn pool_take(sink: Gd<RefCounted>, kind: i64, priority: i64) -> Option<Gd<Node>> {
        crate::calls::hit("GSSimAudioDesk.pool_take");
        let (free, busy) = (free_of(&sink), busy_of(&sink));
        let mut sink = sink;
        take(&Names::default(), &free, &busy, &mut sink, kind, priority).map(|p| p.node())
    }

    /// `GSAudioSinkGodot.prewarm_players`: up to `limit` idle players of `kind` toward `want`, within the capacity.
    #[func]
    fn pool_prewarm(sink: Gd<RefCounted>, kind: i64, want: i64, limit: i64) -> i64 {
        crate::calls::hit("GSSimAudioDesk.pool_prewarm");
        let (mut free, busy) = (free_of(&sink), busy_of(&sink));
        let of_kind = |node: Gd<Node>| i64::from(Player::of(node, kind).is_some());
        let mut have: i64 = free.iter_shared().map(of_kind).sum();
        have += busy
            .values_array()
            .iter_shared()
            .filter_map(|entry| player_of(&entry))
            .map(of_kind)
            .sum::<i64>();
        let capacity: i64 = sink.get("capacity").try_to_relaxed().unwrap_or(0);
        let mut made = 0;
        while made < limit && have + made < want && ((free.len() + busy.len()) as i64) < capacity {
            let Some(player) = make(&sink, kind) else {
                break;
            };
            free.push(&player.node());
            made += 1;
        }
        made
    }

    /// `GSAudioSinkGodot._on_finished`: the player goes back to the pool, or round again when its stream could not be
    /// told to loop. It then keeps its handle, so the manager's count and the caller's handle stay right.
    #[func]
    fn pool_finished(sink: Gd<RefCounted>, player: Gd<Node>) {
        crate::calls::hit("GSSimAudioDesk.pool_finished");
        let mut sink = sink;
        let handle: i64 = player
            .get_meta_ex("gs_audio_handle")
            .default(&0i64.to_variant())
            .done()
            .try_to_relaxed()
            .unwrap_or(0);
        let mut busy = busy_of(&sink);
        if let Some(entry) = busy.get(handle)
            && player_of(&entry).is_some_and(|p| p == player)
            && entry
                .to::<VarDictionary>()
                .get("looping")
                .is_some_and(|v| v.booleanize())
        {
            player.clone().call("play", &[]);
            return;
        }
        busy.remove(handle);
        note_ended(&mut sink, handle);
        put_back(&mut free_of(&sink), &player);
    }

    /// `GSAudioSinkGodot.stop`: ends the voice and returns its player to the pool.
    #[func]
    fn pool_stop(sink: Gd<RefCounted>, handle: i64) {
        crate::calls::hit("GSSimAudioDesk.pool_stop");
        let mut sink = sink;
        let Some(entry) = busy_of(&sink).remove(handle) else {
            return;
        };
        note_ended(&mut sink, handle);
        if let Some(node) = player_of(&entry).filter(|node| node.is_instance_valid()) {
            if let Some(mut player) = Player::any(node.clone()) {
                player.stop();
            }
            put_back(&mut free_of(&sink), &node);
        }
    }

    /// The first slice of `GSAudioManager.prewarm_pool`; the frame node makes the rest.
    #[func]
    fn prewarm_now(manager: Gd<Node>) -> i64 {
        crate::calls::hit("GSSimAudioDesk.prewarm_now");
        prewarm_step(&manager)
    }

    /// `GSAudioManager.stop`.
    #[func]
    fn end_voice(&self, handle: i64) {
        crate::calls::hit("GSSimAudioDesk.end_voice");
        self.stop_voice(handle);
    }

    /// `GSAudioManager.stop_id`: every copy of `id`, through the manager's own `stop` when a game has one.
    #[func]
    fn end_id(&self, id: StringName) {
        crate::calls::hit("GSSimAudioDesk.end_id");
        let Some(b) = self.bound() else {
            return;
        };
        let mut manager = b.manager.clone().upcast::<Object>();
        for handle in b.playing.keys_array().iter_shared() {
            let same = b
                .playing
                .get(&handle)
                .is_some_and(|v| v.try_to_relaxed::<StringName>().is_ok_and(|v| v == id));
            if same && let Ok(handle) = handle.try_to::<i64>() {
                crate::audio_nodes::stop(&mut manager, handle);
            }
        }
    }

    /// `GSAudioManager.move`.
    #[func]
    fn move_to(&self, handle: i64, at: Vector3) {
        crate::calls::hit("GSSimAudioDesk.move_to");
        self.move_voice(handle, at);
    }

    /// `GSAudioManager.shape`: whether there was a voice to shape.
    #[func]
    fn shape_voice(&self, handle: i64, volume: f64, pitch: f64) -> bool {
        crate::calls::hit("GSSimAudioDesk.shape_voice");
        self.shape(handle, volume, pitch)
    }
}

/// A voice another native writes itself: its player, the sink's trim and its own gain in dB, and the pitch it rolled.
pub(crate) struct Voiced {
    pub(crate) player: Gd<AudioStreamPlayer3D>,
    pub(crate) trim_db: f64,
    pub(crate) gain_db: f64,
    pub(crate) pitch: f64,
}

impl GSSimAudioDesk {
    fn bound(&self) -> Option<std::rc::Rc<Bound>> {
        self.bound.borrow().clone()
    }

    /// None when the voice is not a stock pool's 3D player.
    pub(crate) fn voiced(&self, handle: i64) -> Option<Voiced> {
        let b = self.bound().filter(|b| b.pool)?;
        let key = handle.to_variant();
        if !b.playing.contains_key(&key) {
            return None;
        }
        let entry: VarDictionary = b.busy.get(&key)?.try_to().ok()?;
        let base: VarDictionary = b
            .voice_base
            .get(&key)
            .and_then(|v| v.try_to().ok())
            .unwrap_or_default();
        let real = |d: &VarDictionary, key: &Variant, or: f64| {
            d.get(key).and_then(|v| v.try_to().ok()).unwrap_or(or)
        };
        let n = &self.names;
        Some(Voiced {
            player: entry.get(&n.key_player)?.try_to().ok()?,
            trim_db: real(&entry, &n.key_trim_db, 0.0),
            gain_db: real(&base, &n.key_gain_db, 0.0),
            pitch: real(&base, &n.key_pitch, 1.0),
        })
    }

    /// `GSAudioManager.shape` for a sink that works its own voices.
    pub(super) fn shape_other(&self, b: &Bound, handle: i64, scale: f64, pitch: f64) -> bool {
        let mut sink = b.sink.clone();
        let key = handle.to_variant();
        if !sink
            .call("is_playing", std::slice::from_ref(&key))
            .booleanize()
        {
            // Ended since the last reap, which does not run while the tree is paused.
            release(b, &key);
            return false;
        }
        let base: VarDictionary = b
            .voice_base
            .get(&key)
            .and_then(|v| v.try_to().ok())
            .unwrap_or_default();
        let real =
            |key: &Variant, or: f64| base.get(key).and_then(|v| v.try_to().ok()).unwrap_or(or);
        let volume_db = desk::start_gain_db(real(&self.names.key_gain_db, 0.0), scale);
        let pitch = desk::start_pitch(real(&self.names.key_pitch, 1.0), pitch);
        sink.call("shape", &[key, volume_db.to_variant(), pitch.to_variant()]);
        true
    }
}
