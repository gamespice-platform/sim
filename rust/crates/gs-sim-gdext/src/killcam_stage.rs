//! The part of gs-replay's killcam every game shares, one call a drawn frame each: `GSSimKillcamRing` holds the last
//! seconds of drawn frames and events (`GSKillcamBuffer`), `GSSimKillcamStage` records every body, blends and places
//! them all in a replay, finds the replay camera's view and places the camera behind the killer (`GSKillcamHost`,
//! `GSKillcamFraming`). What a body's row, pose or placing means is the game's: its hooks are called from here, and
//! only the ones it set.

use std::collections::VecDeque;

use godot::builtin::{AnyArray, EulerOrder};
use godot::classes::Node;
use godot::prelude::*;

use crate::names::{held, names, read, write};

/// Added to half the camera's diagonal field of view: a body moves between the frame posed and the one drawn.
const CULL_MARGIN_DEG: f64 = 25.0;
/// Bodies this near the camera are never culled, squared, and how high a body is looked for.
const CULL_NEAR2: f32 = 25.0;
const MIDDLE: f32 = 0.9;
/// A victim's chest over the feet.
const CHEST: f32 = 1.2;
/// The victim's height, which `victim_share` of the picture is filled with.
const VICTIM_TALL: f64 = 1.8;
/// Fields of a row before the game's own.
const ROW: usize = 5;

names! {
    Keys {
        // GSKillcamHost.
        player_for_fn, no_id, _nodes, place_body_fn, apply_pose_fn, event_fn, touched, always_posed, poses_culled,
        // GSKillcamFraming.
        probe, aim_distance, back, side, lift, victim_share, min_fov, resolve,
        // GSKillcamHost's recording.
        players_fn, rows_fn, rows_for, state_fn, id_of_fn, id_of_default = "_id_of_default", buffer, now_fn, rules,
        pose_hz, again = "_again", pose_fn, pose_unchanged_fn, poses_fn, poses_for, unchanged_for, poses, poses_kept,
        poses_read, posed_at = "_posed_at", last_poses = "_last_poses", ring = "_ring", window_seconds, push_frame,
    }
}

/// Timed frames and events of the last seconds, oldest first.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimKillcamRing {
    /// How far back frames and events are kept, seconds.
    #[var]
    #[init(val = 8.0)]
    window_seconds: f64,
    /// The most frames held.
    #[var]
    #[init(val = 1024)]
    max_frames: i64,
    /// The most events held.
    #[var]
    #[init(val = 64)]
    max_events: i64,
    /// Frames refused for not being after the last one.
    #[var]
    refused: i64,
    frames: VecDeque<(f64, VarDictionary)>,
    events: VecDeque<(f64, StringName, VarDictionary)>,
}

impl GSSimKillcamRing {
    /// One frame at or before the window's start is kept, so its first instant can still be sampled.
    fn evict(&mut self, now: f64) {
        let cut = now - self.window_seconds;
        while self.frames.get(1).is_some_and(|f| f.0 <= cut) {
            self.frames.pop_front();
        }
        while self.frames.len() as i64 > self.max_frames.max(0) {
            self.frames.pop_front();
        }
        while self.events.front().is_some_and(|e| e.0 < cut)
            || self.events.len() as i64 > self.max_events.max(0)
        {
            self.events.pop_front();
        }
    }

    fn event(e: &(f64, StringName, VarDictionary)) -> VarDictionary {
        let mut out = VarDictionary::new();
        out.set("time", e.0);
        out.set("kind", &e.1);
        out.set("data", &e.2);
        out
    }
}

#[godot_api]
impl GSSimKillcamRing {
    /// Adds what was drawn at [param time]; a time not after the last frame's is refused.
    #[func]
    pub(crate) fn push(&mut self, time: f64, frame: VarDictionary) -> bool {
        crate::calls::hit("GSSimKillcamRing.push");
        if self.frames.back().is_some_and(|f| time <= f.0) {
            self.refused += 1;
            return false;
        }
        self.frames.push_back((time, frame));
        self.evict(time);
        true
    }

    /// Remembers an event.
    #[func]
    pub(crate) fn note(&mut self, time: f64, kind: StringName, data: VarDictionary) {
        crate::calls::hit("GSSimKillcamRing.note");
        self.events.push_back((time, kind, data));
        let newest = self.newest();
        self.evict(time.max(newest));
    }

    /// The newest event of [param kind] as {time, kind, data}, or {}; with a [param field], only one whose data holds
    /// [param value] there.
    #[func]
    pub(crate) fn last_event(
        &self,
        kind: StringName,
        field: GString,
        value: Variant,
    ) -> VarDictionary {
        crate::calls::hit("GSSimKillcamRing.last_event");
        let named = field.to_variant();
        self.events
            .iter()
            .rev()
            .find(|e| {
                e.1 == kind && (field.is_empty() || e.2.get(&named).unwrap_or_default() == value)
            })
            .map(Self::event)
            .unwrap_or_default()
    }

    /// Events of a time span, oldest first; an empty [param kind] is every kind.
    #[func]
    pub(crate) fn events_between(
        &self,
        from: f64,
        to: f64,
        kind: StringName,
    ) -> Array<VarDictionary> {
        crate::calls::hit("GSSimKillcamRing.events_between");
        self.events
            .iter()
            .filter(|e| e.0 >= from && e.0 <= to && (kind.is_empty() || e.1 == kind))
            .map(Self::event)
            .collect()
    }

    /// Frames of a time span as {time, frame}, oldest first.
    #[func]
    fn frames_between(&self, from: f64, to: f64) -> Array<VarDictionary> {
        crate::calls::hit("GSSimKillcamRing.frames_between");
        let first = self.frames.partition_point(|f| f.0 < from);
        self.frames
            .iter()
            .skip(first)
            .take_while(|f| f.0 <= to)
            .map(|f| {
                let mut one = VarDictionary::new();
                one.set("time", f.0);
                one.set("frame", &f.1);
                one
            })
            .collect()
    }

    /// The two frames around [param time] and the way between them, {time, a, b, alpha}; {} when empty.
    #[func]
    pub(crate) fn sample(&self, time: f64) -> VarDictionary {
        crate::calls::hit("GSSimKillcamRing.sample");
        let mut out = VarDictionary::new();
        let (Some(first), Some(last)) = (self.frames.front(), self.frames.back()) else {
            return out;
        };
        let after = self.frames.partition_point(|f| f.0 <= time);
        let (a, b, alpha) = if after == 0 {
            (first, first, 0.0)
        } else if after >= self.frames.len() {
            (last, last, 1.0)
        } else {
            let (a, b) = (&self.frames[after - 1], &self.frames[after]);
            let way = (time - a.0) / (b.0 - a.0).max(0.000_001);
            (a, b, way.clamp(0.0, 1.0))
        };
        out.set("time", time);
        out.set("a", &a.1);
        out.set("b", &b.1);
        out.set("alpha", alpha);
        out
    }

    #[func]
    pub(crate) fn oldest(&self) -> f64 {
        crate::calls::hit("GSSimKillcamRing.oldest");
        self.frames.front().map_or(0.0, |f| f.0)
    }

    #[func]
    pub(crate) fn newest(&self) -> f64 {
        crate::calls::hit("GSSimKillcamRing.newest");
        self.frames.back().map_or(0.0, |f| f.0)
    }

    #[func]
    pub(crate) fn frame_count(&self) -> i64 {
        crate::calls::hit("GSSimKillcamRing.frame_count");
        self.frames.len() as i64
    }

    #[func]
    fn event_count(&self) -> i64 {
        crate::calls::hit("GSSimKillcamRing.event_count");
        self.events.len() as i64
    }

    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimKillcamRing.clear");
        self.frames.clear();
        self.events.clear();
    }
}

/// `lerp_angle`.
pub(crate) fn lerp_angle(from: f64, to: f64, way: f64) -> f64 {
    use std::f64::consts::TAU;
    let far = (to - from) % TAU;
    from + ((2.0 * far) % TAU - far) * way
}

fn smoothstep(from: f64, to: f64, x: f64) -> f64 {
    let s = ((x - from) / (to - from)).clamp(0.0, 1.0);
    s * s * (3.0 - 2.0 * s)
}

fn number(v: &Variant) -> f64 {
    v.try_to::<f64>()
        .or_else(|_| v.try_to::<i64>().map(|i| i as f64))
        .unwrap_or(0.0)
}

fn dict(of: &VarDictionary, key: &str) -> VarDictionary {
    of.get(key)
        .and_then(|v| v.try_to().ok())
        .unwrap_or_default()
}

/// What [method GSSimKillcamStage.view] found: the camera's origin, its forward, the cosine of its half angle.
struct View {
    from: Vector3,
    forward: Vector3,
    cos: f64,
}

impl View {
    fn read(of: &VarArray) -> Option<View> {
        Some(View {
            from: of.get(0)?.try_to().ok()?,
            forward: of.get(1)?.try_to().ok()?,
            cos: number(&of.get(2)?),
        })
    }

    /// Whether a body standing at `feet` is outside the replay camera's view.
    fn misses(&self, feet: Vector3) -> bool {
        let d = feet + Vector3::new(0.0, MIDDLE, 0.0) - self.from;
        let far2 = d.length_squared();
        far2 >= CULL_NEAR2 && f64::from(self.forward.dot(d)) < self.cos * f64::from(far2).sqrt()
    }
}

/// One body between its two rows.
struct Drawn {
    feet: Vector3,
    yaw: f64,
    pitch: f64,
    alive: bool,
    speed: f64,
}

impl Drawn {
    fn between(a: &VarArray, b: &VarArray, way: f64) -> Option<Drawn> {
        let feet = |row: &VarArray| row.get(0).and_then(|v| v.try_to::<Vector3>().ok());
        let at = |row: &VarArray, i: usize| row.get(i).map_or(0.0, |v| number(&v));
        let (from, to) = (feet(a)?, feet(b)?);
        let (ya, yb) = (at(a, 1).to_radians(), at(b, 1).to_radians());
        let (pa, pb) = (at(a, 2), at(b, 2));
        Some(Drawn {
            feet: from.lerp(to, way as f32),
            yaw: lerp_angle(ya, yb, way).to_degrees(),
            pitch: pa + (pb - pa) * way,
            alive: (if way >= 0.5 { b } else { a })
                .get(3)
                .is_some_and(|v| v.booleanize()),
            speed: f64::from(from.distance_to(to)) * 60.0,
        })
    }
}

/// The game's hooks for a body, each `None` when it set none.
struct Hooks {
    place: Option<Callable>,
    pose: Option<Callable>,
    event: Option<Callable>,
    touched: Variant,
}

/// Every body of a killcam, recorded and replayed.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimKillcamStage {
    k: Keys,
}

impl GSSimKillcamStage {
    fn hook(of: &Gd<Object>, name: &StringName) -> Option<Callable> {
        of.get(name)
            .try_to::<Callable>()
            .ok()
            .filter(Callable::is_valid)
    }

    /// The body of `id`, kept in `nodes` once found; a freed one is looked up again.
    fn body(
        &self,
        id: &Variant,
        nodes: &mut VarDictionary,
        find: Option<&Callable>,
        no_id: &Variant,
    ) -> Option<Gd<Node>> {
        let node = |v: Variant| {
            v.try_to::<Option<Gd<Node>>>()
                .ok()
                .flatten()
                .filter(Gd::is_instance_valid)
        };
        if let Some(known) = nodes.get(id).and_then(node) {
            return Some(known);
        }
        if id == no_id {
            return None;
        }
        let found = node(find?.call(std::slice::from_ref(id)))?;
        nodes.set(id, &found);
        Some(found)
    }

    /// Calls the pose hook with the poses held before and after; one missing is the other.
    fn apply(
        hook: Option<&Callable>,
        body: &Gd<Node>,
        id: &Variant,
        drawn: &(VarDictionary, VarDictionary, f64),
    ) {
        let Some(hook) = hook else {
            return;
        };
        let of = |d: &VarDictionary| d.get(id).filter(|v| !v.is_nil());
        let (a, b) = match (of(&drawn.0), of(&drawn.1)) {
            (None, None) => return,
            (Some(a), None) => (a.clone(), a),
            (None, Some(b)) => (b.clone(), b),
            (Some(a), Some(b)) => (a, b),
        };
        hook.call(&[body.to_variant(), a, b, drawn.2.to_variant()]);
    }

    fn eye(d: &Drawn, tall: f64) -> Transform3D {
        let turn = Vector3::new(d.pitch.to_radians() as f32, d.yaw.to_radians() as f32, 0.0);
        Transform3D::new(
            Basis::from_euler(EulerOrder::YXZ, turn),
            d.feet + Vector3::new(0.0, tall as f32, 0.0),
        )
    }
}

#[godot_api]
impl GSSimKillcamStage {
    /// One drawn frame of [param host] (a `GSKillcamHost`): every body's row into its `buffer`, and at the pose rate
    /// every body's pose into its `poses`. The host's hooks are called from here.
    #[func]
    pub(crate) fn record_frame(&self, mut host: Gd<Object>) {
        crate::calls::hit("GSSimKillcamStage.record_frame");
        let k = &self.k;
        let callable = |name: &StringName| {
            host.get(name)
                .try_to::<Callable>()
                .unwrap_or_else(|_| Callable::invalid())
        };
        let players_fn = callable(&k.players_fn);
        if !players_fn.is_valid() {
            return;
        }
        let rows_fn = callable(&k.rows_fn);
        let state_fn = callable(&k.state_fn);
        let id_of_fn = callable(&k.id_of_fn);
        let rows_stand_in = rows_fn.is_valid()
            && state_fn == callable(&k.rows_for)
            && id_of_fn == callable(&k.id_of_default);
        let pose_fn = callable(&k.pose_fn);
        let unchanged_fn = callable(&k.pose_unchanged_fn);
        let poses_fn = callable(&k.poses_fn);
        let poses_stand_in = poses_fn.is_valid()
            && pose_fn == callable(&k.poses_for)
            && unchanged_fn == callable(&k.unchanged_for);
        let now: f64 = callable(&k.now_fn).call(&[]).try_to().unwrap_or_default();
        let shot = VarDictionary::new();
        let players = players_fn.call(&[]);
        let Ok(list) = players.try_to::<AnyArray>() else {
            return;
        };
        let count = list.len();
        let mut ids = VarArray::new();
        ids.resize(count, &Variant::nil());
        let mut hooks = VarArray::new();
        hooks.push(&id_of_fn.to_variant());
        hooks.push(&state_fn.to_variant());
        let places = if rows_stand_in {
            #[cfg(all(feature = "remote_render", feature = "world_hold", feature = "pose"))]
            let native = crate::fc_server::killcam_log::capture::native(&rows_fn, "capture_rows");
            #[cfg(not(all(feature = "remote_render", feature = "world_hold", feature = "pose")))]
            let native: Option<()> = None;
            if native.is_some() {
                #[cfg(all(feature = "remote_render", feature = "world_hold", feature = "pose"))]
                {
                    crate::fc_server::killcam_log::capture::rows(
                        list.clone(),
                        ids.clone(),
                        shot.clone(),
                    )
                }
                #[cfg(not(all(
                    feature = "remote_render",
                    feature = "world_hold",
                    feature = "pose"
                )))]
                {
                    PackedInt32Array::new()
                }
            } else {
                rows_fn
                    .call(&[players.clone(), ids.to_variant(), shot.to_variant()])
                    .try_to::<PackedInt32Array>()
                    .unwrap_or_default()
            }
        } else {
            PackedInt32Array::new()
        };
        if !rows_stand_in || !places.is_empty() {
            self.record(
                list,
                hooks,
                ids.clone(),
                shot.clone(),
                rows_stand_in,
                places,
            );
        }
        let Some(buffer) = held::<Object>(&host, &k.buffer) else {
            return;
        };
        if let Some(mut ring) = held::<GSSimKillcamRing>(&buffer, &k.ring) {
            ring.bind_mut().push(now, shot);
        }
        let hz: f64 = match held::<Object>(&host, &k.rules) {
            Some(rules) => read(&rules, &k.pose_hz),
            None => read(&host, &k.pose_hz),
        };
        let again: VarArray = read(&host, &k.again);
        let posed_at: f64 = read(&host, &k.posed_at);
        if !again.is_empty()
            || !pose_fn.is_valid()
            || hz <= 0.0
            || now - posed_at < 1.0 / hz - 0.001
        {
            return;
        }
        let last: VarDictionary = read(&host, &k.last_poses);
        let held_poses = VarDictionary::new();
        let mut hooks = VarArray::new();
        hooks.push(&pose_fn.to_variant());
        hooks.push(&unchanged_fn.to_variant());
        let mut maps = VarArray::new();
        maps.push(&last.to_variant());
        maps.push(&held_poses.to_variant());
        let mut kept: i64 = read(&host, &k.poses_kept);
        let mut fresh: i64 = read(&host, &k.poses_read);
        let mut some = false;
        let mut places = PackedInt32Array::new();
        let mut all_done = false;
        if poses_stand_in {
            #[cfg(all(feature = "remote_render", feature = "world_hold", feature = "pose"))]
            let native = crate::fc_server::killcam_log::capture::native(&poses_fn, "capture_poses");
            #[cfg(not(all(feature = "remote_render", feature = "world_hold", feature = "pose")))]
            let native: Option<()> = None;
            let left = if native.is_some() {
                #[cfg(all(feature = "remote_render", feature = "world_hold", feature = "pose"))]
                {
                    crate::fc_server::killcam_log::capture::poses(
                        players.to(),
                        ids.clone(),
                        last.clone(),
                        held_poses.clone(),
                    )
                }
                #[cfg(not(all(
                    feature = "remote_render",
                    feature = "world_hold",
                    feature = "pose"
                )))]
                {
                    PackedInt32Array::new()
                }
            } else {
                poses_fn
                    .call(&[
                        players.clone(),
                        ids.to_variant(),
                        last.to_variant(),
                        held_poses.to_variant(),
                    ])
                    .try_to::<PackedInt32Array>()
                    .unwrap_or_default()
            };
            if let Some((&stayed, rest)) = left.as_slice().split_first() {
                kept += i64::from(stayed);
                fresh += count as i64 - i64::from(stayed) - rest.len() as i64;
                some = true;
                places = PackedInt32Array::from(rest);
                all_done = places.is_empty();
            }
        }
        if !all_done && let Ok(list) = players.try_to::<AnyArray>() {
            let done = self.record_poses(list, ids, hooks, maps, some, places);
            kept += i64::from(done.x);
            fresh += i64::from(done.y);
        }
        write(&mut host, &k.poses_kept, kept);
        write(&mut host, &k.poses_read, fresh);
        if unchanged_fn.is_valid() {
            write(&mut host, &k.last_poses, held_poses.clone());
        }
        let Some(mut poses) = held::<Object>(&host, &k.poses) else {
            return;
        };
        write(
            &mut poses,
            &k.window_seconds,
            read::<f64>(&buffer, &k.window_seconds),
        );
        if let Some(mut ring) = held::<GSSimKillcamRing>(&poses, &k.ring)
            && ring.bind_mut().push(now, held_poses)
        {
            write(&mut host, &k.posed_at, now);
        }
    }

    /// Writes the id of every player into [param ids] and his row, if he has one, into [param shot]. With [param some],
    /// only the players at [param places] (a game's own native recorder did the others).
    #[func]
    fn record(
        &self,
        players: AnyArray,
        hooks: VarArray,
        mut ids: VarArray,
        mut shot: VarDictionary,
        some: bool,
        places: PackedInt32Array,
    ) {
        crate::calls::hit("GSSimKillcamStage.record");
        let hook = |i: usize| hooks.get(i).and_then(|v| v.try_to::<Callable>().ok());
        let (Some(id_of), Some(state)) = (hook(0), hook(1)) else {
            return;
        };
        let players = crate::any_dict::array(players);
        let mut one = |at: usize| {
            let Some(player) = players.get(at) else {
                return;
            };
            let player = [player];
            let id = id_of.call(&player);
            ids.set(at, &id);
            let row = state.call(&player);
            if row.try_to::<VarArray>().is_ok_and(|r| !r.is_empty()) {
                shot.set(&id, &row);
            }
        };
        if some {
            places.as_slice().iter().for_each(|&at| one(at as usize));
        } else {
            (0..players.len()).for_each(&mut one);
        }
    }

    /// The pose of every player into [param held], read by the hook [pose, unchanged]; one whose body has not changed
    /// keeps the pose in [param last]. [param some] and [param places] as in [method record]. Returns (kept, read).
    #[func]
    fn record_poses(
        &self,
        players: AnyArray,
        ids: VarArray,
        hooks: VarArray,
        maps: VarArray,
        some: bool,
        places: PackedInt32Array,
    ) -> Vector2i {
        crate::calls::hit("GSSimKillcamStage.record_poses");
        let hook = |i: usize| {
            hooks
                .get(i)
                .and_then(|v| v.try_to::<Callable>().ok())
                .filter(Callable::is_valid)
        };
        let map = |i: usize| maps.get(i).and_then(|v| v.try_to::<VarDictionary>().ok());
        let (Some(pose), Some(last), Some(mut held)) = (hook(0), map(0), map(1)) else {
            return Vector2i::ZERO;
        };
        let same = hook(1);
        let players = crate::any_dict::array(players);
        let mut done = Vector2i::ZERO;
        let mut one = |at: usize| {
            let (Some(player), Some(id)) = (players.get(at), ids.get(at)) else {
                return;
            };
            let player = [player];
            if let Some(same) = &same
                && let Some(kept) = last.get(&id)
                && same.call(&player).booleanize()
            {
                held.set(&id, &kept);
                done.x += 1;
                return;
            }
            let read = pose.call(&player);
            done.y += 1;
            if read
                .try_to::<PackedFloat32Array>()
                .is_ok_and(|p| !p.is_empty())
            {
                held.set(&id, &read);
            }
        };
        if some {
            places.as_slice().iter().for_each(|&at| one(at as usize));
        } else {
            (0..players.len()).for_each(&mut one);
        }
        done
    }

    /// The view [param host] draws in, as [origin, forward, cosine of the half angle with its margin]; empty when it
    /// has no camera or sees half the world.
    #[func]
    pub(crate) fn view(&self, host: Gd<Node>) -> VarArray {
        crate::calls::hit("GSSimKillcamStage.view");
        let mut out = VarArray::new();
        if !host.is_inside_tree() {
            return out;
        }
        let Some(port) = host.get_viewport() else {
            return out;
        };
        let Some(camera) = port.get_camera_3d() else {
            return out;
        };
        let size = port.get_visible_rect().size;
        let tall = (f64::from(camera.get_fov()).to_radians() * 0.5).tan();
        let wide = f64::from(size.x) / f64::from(size.y).max(1.0);
        let half = (tall * (1.0 + wide * wide).sqrt()).atan() + CULL_MARGIN_DEG.to_radians();
        if half >= std::f64::consts::FRAC_PI_2 {
            return out;
        }
        let at = camera.get_global_transform();
        out.push(&at.origin.to_variant());
        out.push(&(-at.basis.col_c()).normalized().to_variant());
        out.push(&half.cos().to_variant());
        out
    }

    /// Places and poses every body of [param s] through [param host]'s hooks, and answers {eye, aux, target} of the
    /// killer and the victim. [param who] is [killer, victim, behind the killer, left, left holds the bodies to do]:
    /// with the last, only the bodies in left, and those marked false there get their event alone.
    #[func]
    pub(crate) fn pose(
        &self,
        mut host: Gd<Object>,
        s: VarDictionary,
        drawn: VarDictionary,
        cull: VarArray,
        who: VarArray,
    ) -> VarDictionary {
        crate::calls::hit("GSSimKillcamStage.pose");
        let k = &self.k;
        let mut out = VarDictionary::new();
        let (a, b) = (dict(&s, "a"), dict(&s, "b"));
        let way = s.get("alpha").map_or(0.0, |v| number(&v));
        let (killer, victim) = (
            who.get(0).unwrap_or_default(),
            who.get(1).unwrap_or_default(),
        );
        let flag = |i: usize| who.get(i).is_some_and(|v| v.booleanize());
        let behind = flag(2);
        let left = flag(4)
            .then(|| who.get(3).and_then(|v| v.try_to::<VarDictionary>().ok()))
            .flatten();
        let poses = (
            dict(&drawn, "a"),
            dict(&drawn, "b"),
            drawn.get("alpha").map_or(0.0, |v| number(&v)),
        );
        let hooks = Hooks {
            place: Self::hook(&host, &k.place_body_fn),
            pose: Self::hook(&host, &k.apply_pose_fn),
            event: Self::hook(&host, &k.event_fn),
            touched: host.get(&k.touched),
        };
        let find = Self::hook(&host, &k.player_for_fn);
        let no_id = host.get(&k.no_id);
        let mut nodes: VarDictionary = read(&host, &k._nodes);
        let always: VarDictionary = read(&host, &k.always_posed);
        let view = View::read(&cull);
        let mut culled = 0;
        let ids = left
            .as_ref()
            .map_or_else(|| b.keys_array(), VarDictionary::keys_array);
        for id in ids.iter_shared() {
            let Some(body) = self.body(&id, &mut nodes, find.as_ref(), &no_id) else {
                continue;
            };
            let Some(after) = b.get(&id).and_then(|v| v.try_to::<VarArray>().ok()) else {
                continue;
            };
            let before = a
                .get(&id)
                .and_then(|v| v.try_to::<VarArray>().ok())
                .unwrap_or_else(|| after.clone());
            let event = |is_victim: bool| {
                if let Some(event) = &hooks.event {
                    event.call(&[
                        body.to_variant(),
                        before.to_variant(),
                        after.to_variant(),
                        way.to_variant(),
                        is_victim.to_variant(),
                    ]);
                }
            };
            if let Some(left) = &left
                && !left.get(&id).is_some_and(|v| v.booleanize())
            {
                event(false);
                continue;
            }
            let Some(d) = Drawn::between(&before, &after, way) else {
                continue;
            };
            let is_killer = id == killer;
            let is_victim = !is_killer && id == victim;
            if is_killer {
                let aux: PackedFloat32Array = (ROW..after.len())
                    .map(|i| after.get(i).map_or(0.0, |v| number(&v)) as f32)
                    .collect();
                out.set("aux", &aux);
                out.set(
                    "eye",
                    Self::eye(&d, after.get(4).map_or(0.0, |v| number(&v))),
                );
            } else if is_victim {
                out.set("target", d.feet + Vector3::new(0.0, CHEST, 0.0));
            }
            let shown = if is_killer { behind } else { d.alive };
            if let Some(place) = &hooks.place {
                place.call(&[
                    body.to_variant(),
                    d.feet.to_variant(),
                    d.yaw.to_variant(),
                    shown.to_variant(),
                    d.pitch.to_variant(),
                    d.speed.to_variant(),
                    hooks.touched.clone(),
                ]);
            }
            if shown {
                let unseen = !is_killer
                    && !always.contains_key(&id)
                    && view.as_ref().is_some_and(|v| v.misses(d.feet));
                if unseen {
                    culled += 1;
                } else {
                    Self::apply(hooks.pose.as_ref(), &body, &id, &poses);
                }
            }
            event(is_victim);
        }
        if culled > 0 {
            let so_far: i64 = read(&host, &k.poses_culled);
            write(&mut host, &k.poses_culled, so_far + culled);
        }
        out
    }

    /// The camera behind the killer's [param eye], as {transform, fov}: [param framing] is the `GSKillcamFraming`
    /// whose knobs and probe place it, [param target] the victim's chest or null.
    #[func]
    pub(crate) fn behind(
        &self,
        framing: Gd<Object>,
        eye: Transform3D,
        base_fov: f64,
        target: Variant,
        delta: f64,
    ) -> VarDictionary {
        crate::calls::hit("GSSimKillcamStage.behind");
        let k = &self.k;
        let knob = |name: &StringName| number(&framing.get(name));
        let target = target.try_to::<Vector3>().ok();
        let forward = (-eye.basis.col_c()).normalized();
        let mut reach = knob(&k.aim_distance);
        let mut toward = 0.0;
        if let Some(chest) = target {
            reach = f64::from(eye.origin.distance_to(chest)).max(1.0);
            // A victim off the aim (behind the killer) would turn the camera round onto the killer's face.
            let to = (chest - eye.origin)
                .try_normalized()
                .unwrap_or(Vector3::ZERO);
            toward = smoothstep(0.3, 0.8, f64::from(forward.dot(to)));
        }
        let back = knob(&k.back);
        let share = knob(&k.victim_share);
        let mut fov = base_fov;
        if share > 0.0 && toward > 0.0 {
            // The victim's height at victim_share of the picture's, seen from behind the killer.
            let narrow = (2.0 * (VICTIM_TALL / share * 0.5 / (reach + back)).atan()).to_degrees();
            let least = knob(&k.min_fov).min(base_fov);
            fov = base_fov + (narrow.max(least).min(base_fov) - base_fov) * toward;
        }
        // Dolly out as the lens narrows, so the killer stays the same size on screen.
        let half = |deg: f64| (deg.to_radians() * 0.5).tan();
        let dolly = half(base_fov) / half(fov).max(0.01);
        let flat = Vector3::new(-forward.z, 0.0, forward.x);
        let right = if flat.length() > 0.001 {
            flat.normalized()
        } else {
            eye.basis.col_a()
        };
        let boom = -forward * back as f32
            + right * knob(&k.side) as f32
            + Vector3::UP * knob(&k.lift) as f32;
        let wanted = eye.origin + boom * dolly as f32;
        let at = held::<Object>(&framing, &k.probe)
            .and_then(|mut probe| {
                probe
                    .call(
                        &k.resolve,
                        &[
                            eye.origin.to_variant(),
                            wanted.to_variant(),
                            delta.to_variant(),
                        ],
                    )
                    .try_to::<Vector3>()
                    .ok()
            })
            .unwrap_or(wanted);
        let mut look = eye.origin + forward * reach as f32;
        if let Some(chest) = target {
            look = look.lerp(chest, toward as f32);
        }
        let dir = look - at;
        let basis = if dir.length() > 0.01 && dir.normalized().dot(Vector3::UP).abs() < 0.995 {
            Basis::looking_at_ex(dir).done()
        } else {
            eye.basis
        };
        let mut out = VarDictionary::new();
        out.set("transform", Transform3D::new(basis, at));
        out.set("fov", fov);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::{lerp_angle, smoothstep};

    #[test]
    fn turns_the_short_way() {
        let (a, b) = (170f64.to_radians(), (-170f64).to_radians());
        assert!((lerp_angle(a, b, 0.5).to_degrees() - 180.0).abs() < 1e-9);
    }

    #[test]
    fn smoothstep_holds_its_ends() {
        assert_eq!(smoothstep(0.3, 0.8, 0.0), 0.0);
        assert_eq!(smoothstep(0.3, 0.8, 1.0), 1.0);
    }
}
