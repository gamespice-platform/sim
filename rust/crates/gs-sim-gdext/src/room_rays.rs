//! `GSSimRoomRays`: the rays of one step of gs-audio's `GSAudioEnclosure` (the room around the listener), in one call.
//! `step` is the whole of it: rays, sweep, easing, class and the effect writes, on the enclosure's own properties, which
//! stay the only copy of the room. `cast` answers the distances alone, for a script older than `step`.

use crate::port_gs_audio::TAILS as CLASSES;
use godot::classes::{
    AudioEffectDelay, AudioEffectReverb, PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D,
};
use godot::prelude::*;
use gs_sim_audio::room::{Room, RoomTun};

/// `GSAudioEnclosure.feed`'s answer for a ray that reached nothing.
const MISS: f64 = -1.0;

#[derive(GodotClass)]
#[class(base = RefCounted)]
pub struct GSSimRoomRays {
    ray: Gd<PhysicsRayQueryParameters3D>,
    position: Variant,
}

fn fibonacci(n: i64) -> PackedVector3Array {
    let mut out = PackedVector3Array::new();
    let golden = std::f64::consts::PI * (3.0 - 5.0f64.sqrt());
    for i in 0..n {
        let y = 1.0 - 2.0 * (i as f64 + 0.5) / n as f64;
        let r = (1.0 - y * y).max(0.0).sqrt();
        let (z, x) = (golden * i as f64).sin_cos();
        out.push(Vector3::new((x * r) as f32, y as f32, (z * r) as f32));
    }
    out
}

/// The enclosure's property `name`, or `other` when it is missing or of another type.
fn read<T: FromGodot>(from: &Gd<Object>, name: &str, other: T) -> T {
    from.get(name).try_to_relaxed::<T>().unwrap_or(other)
}

/// The room as the enclosure's properties hold it. Its class stays the default when the script's is not one of ours.
fn room_of(owner: &Gd<Object>) -> Room {
    let d = Room::default();
    let class = owner.get("tail_class").stringify().to_string();
    let w = read(owner, "_written", Vector2::INF);
    let p = read(owner, "_written_params", Vector3::INF);
    Room {
        size: read(owner, "size", d.size),
        openness: read(owner, "openness", d.openness),
        target_size: read(owner, "_target_size", d.target_size),
        target_open: read(owner, "_target_open", d.target_open),
        sum: read(owner, "_sum", d.sum),
        hits: read(owner, "_hits", d.hits),
        misses: read(owner, "_misses", d.misses),
        cursor: read(owner, "_cursor", d.cursor),
        swept: read(owner, "_swept", d.swept),
        class: CLASSES
            .iter()
            .position(|c| *c == class)
            .map_or(d.class, |i| i as u8),
        written: [w.x, w.y],
        written_params: [p.x, p.y, p.z],
    }
}

/// Writes back what a step changed, the class apart.
#[allow(clippy::float_cmp)]
fn keep_room(owner: &mut Gd<Object>, was: &Room, now: &Room) {
    let floats = [
        ("size", was.size, now.size),
        ("openness", was.openness, now.openness),
        ("_target_size", was.target_size, now.target_size),
        ("_target_open", was.target_open, now.target_open),
        ("_sum", was.sum, now.sum),
    ];
    for (name, from, to) in floats {
        if from != to {
            owner.set(name, &to.to_variant());
        }
    }
    let counts = [
        ("_hits", was.hits, now.hits),
        ("_misses", was.misses, now.misses),
        ("_cursor", was.cursor, now.cursor),
    ];
    for (name, from, to) in counts {
        if from != to {
            owner.set(name, &to.to_variant());
        }
    }
    if was.swept != now.swept {
        owner.set("_swept", &now.swept.to_variant());
    }
}

fn tuning(owner: &Gd<Object>, rules: &Gd<Object>) -> RoomTun {
    RoomTun {
        max_range: read(owner, "max_range", 40.0),
        smoothing: read(owner, "smoothing", 2.5),
        reverb: read(rules, "reverb", 1.0),
        rays: read(rules, "rays", 24),
        enclosure: read(rules, "enclosure", true),
    }
}

/// Eases `room` on by `delta`, then writes what changed since `was`, the effects and the class back to `owner`.
fn settle(mut owner: Gd<Object>, was: &Room, mut room: Room, delta: f64, tun: &RoomTun) {
    let effects = room.advance(delta, tun);
    keep_room(&mut owner, was, &room);
    if let Some(fx) = effects {
        let [size, open] = room.written;
        let [room_size, damping, wet] = room.written_params;
        owner.set("_written", &Vector2::new(size, open).to_variant());
        owner.set(
            "_written_params",
            &Vector3::new(room_size, damping, wet).to_variant(),
        );
        if let Ok(mut comb) = owner.get("_comb").try_to::<Gd<AudioEffectDelay>>() {
            comb.set_tap1_delay_ms(fx.comb[0] as f32);
            comb.set_tap1_level_db(fx.comb[1] as f32);
            comb.set_feedback_delay_ms(fx.comb[2] as f32);
            comb.set_feedback_level_db(fx.comb[3] as f32);
        }
        if let Ok(mut reverb) = owner.get("_reverb").try_to::<Gd<AudioEffectReverb>>() {
            reverb.set_room_size(fx.reverb[0]);
            reverb.set_damping(fx.reverb[1]);
            reverb.set_wet(fx.reverb[2]);
        }
    }
    if room.class != was.class {
        let old = owner.get("tail_class");
        let next = StringName::from(CLASSES[room.class as usize]).to_variant();
        owner.set("tail_class", &next);
        owner.emit_signal("class_changed", &[old, next]);
    }
}

impl GSSimRoomRays {
    fn aim(&mut self, at: Vector3, mask: i64, exclude: &Array<Rid>) {
        self.ray.set_from(at);
        self.ray.set_collision_mask(mask as u32);
        self.ray.set_exclude(exclude);
    }

    /// `GSAudioEnclosure.step`: banks `delta` until `step_seconds` is due, then steps the room.
    pub(crate) fn probe_room(
        &mut self,
        mut owner: Gd<Object>,
        delta: f64,
        space: Option<Gd<PhysicsDirectSpaceState3D>>,
        at: Vector3,
    ) {
        let banked = read(&owner, "_banked", -1.0);
        if banked >= 0.0 && banked + delta < read(&owner, "step_seconds", 0.0) {
            owner.set("_banked", &(banked + delta).to_variant());
            return;
        }
        owner.set("_banked", &0.0_f64.to_variant());
        if space.is_some()
            && let Ok(rules) = owner.get("rules").try_to::<Gd<Object>>()
            && read(&rules, "enclosure", true)
        {
            let rays: i64 = read(&rules, "rays", 24);
            let dirs: PackedVector3Array = read(&owner, "_dirs", PackedVector3Array::new());
            if dirs.len() as i64 != rays {
                owner.set("_dirs", &fibonacci(rays).to_variant());
                owner.set("_cursor", &0_i64.to_variant());
            }
        }
        self.step(owner, delta + banked.max(0.0), space, at);
    }

    /// How far the ray `way` from `at` reached, or [`MISS`].
    fn reach(
        &mut self,
        space: &mut Gd<PhysicsDirectSpaceState3D>,
        at: Vector3,
        way: Vector3,
    ) -> f64 {
        self.ray.set_to(at + way);
        space
            .intersect_ray(&self.ray)
            .get(&self.position)
            .and_then(|p| p.try_to::<Vector3>().ok())
            .map_or(MISS, |p| f64::from(at.distance_to(p)))
    }
}

#[godot_api]
impl IRefCounted for GSSimRoomRays {
    fn init(_base: Base<RefCounted>) -> Self {
        Self {
            ray: PhysicsRayQueryParameters3D::new_gd(),
            position: "position".to_variant(),
        }
    }
}

#[godot_api]
impl GSSimRoomRays {
    /// `count` rays from `at` along `dirs` from `cursor` on (wrapping), `far` metres long: each one's hit distance, or -1.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn cast(
        &mut self,
        space: Option<Gd<PhysicsDirectSpaceState3D>>,
        at: Vector3,
        dirs: PackedVector3Array,
        cursor: i64,
        count: i64,
        far: f64,
        mask: i64,
        exclude: Array<Rid>,
    ) -> PackedFloat64Array {
        crate::calls::hit("GSSimRoomRays.cast");
        let mut out = PackedFloat64Array::new();
        let dirs = dirs.as_slice();
        let Some(mut space) = space.filter(|_| !dirs.is_empty()) else {
            return out;
        };
        self.aim(at, mask, &exclude);
        let mut i = cursor.max(0) as usize % dirs.len();
        for _ in 0..count {
            out.push(self.reach(&mut space, at, dirs[i] * far as f32));
            i = (i + 1) % dirs.len();
        }
        out
    }

    /// `GSAudioEnclosure.step` whole, called every frame.
    #[func]
    fn probe(
        &mut self,
        owner: Gd<Object>,
        delta: f64,
        space: Option<Gd<PhysicsDirectSpaceState3D>>,
        at: Vector3,
    ) {
        crate::calls::hit("GSSimRoomRays.probe");
        self.probe_room(owner, delta, space, at);
    }

    /// `GSAudioEnclosure.step` of `owner` once its time is due: `rays_per_step` rays from `at`, the sweep, the easing, the
    /// tail class and the effects, all on `owner`'s own properties. A new class is signalled as `class_changed`.
    #[func]
    fn step(
        &mut self,
        mut owner: Gd<Object>,
        delta: f64,
        space: Option<Gd<PhysicsDirectSpaceState3D>>,
        at: Vector3,
    ) {
        crate::calls::hit("GSSimRoomRays.step");
        let Ok(rules) = owner.get("rules").try_to::<Gd<Object>>() else {
            return;
        };
        let tun = tuning(&owner, &rules);
        let was = room_of(&owner);
        let mut room = was;
        match space.filter(|_| tun.enclosure) {
            None => room.to_outdoor(&tun),
            Some(mut space) => {
                let dirs: PackedVector3Array = read(&owner, "_dirs", PackedVector3Array::new());
                let dirs = dirs.as_slice();
                let exclude: Array<Rid> = read(&owner, "exclude", Array::new());
                self.aim(at, read(&owner, "mask", 1), &exclude);
                let count = if dirs.is_empty() {
                    0
                } else {
                    read(&owner, "rays_per_step", 4)
                };
                for _ in 0..count {
                    let way = dirs[room.cursor.max(0) as usize % dirs.len()];
                    let far = self.reach(&mut space, at, way * tun.max_range as f32);
                    room.feed(far, &tun);
                }
            }
        }
        settle(owner, &was, room, delta, &tun);
    }

    /// The unit directions of an `n`-point fibonacci sphere.
    #[func]
    fn sphere(n: i64) -> PackedVector3Array {
        crate::calls::hit("GSSimRoomRays.sphere");
        fibonacci(n)
    }

    /// `GSAudioEnclosure.feed`: one ray's answer from a game that casts its own.
    #[func]
    fn feed(mut owner: Gd<Object>, distance: f64) {
        crate::calls::hit("GSSimRoomRays.feed");
        let Ok(rules) = owner.get("rules").try_to::<Gd<Object>>() else {
            return;
        };
        let was = room_of(&owner);
        let mut room = was;
        room.feed(distance, &tuning(&owner, &rules));
        keep_room(&mut owner, &was, &room);
    }

    /// `GSAudioEnclosure.advance`: the easing, the class and the effects without a ray.
    #[func]
    fn ease(owner: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimRoomRays.ease");
        let Ok(rules) = owner.get("rules").try_to::<Gd<Object>>() else {
            return;
        };
        let was = room_of(&owner);
        let tun = tuning(&owner, &rules);
        settle(owner, &was, was, delta, &tun);
    }
}
