//! `GSSimWitchScares`: mg-look-at-me's `LmScares.tick`, one frame of a client's scare director.
//!
//! The script object keeps the state (it reseeds itself on a new level, which is an event, and its
//! fields stay readable); this reads them, runs the frame and writes them back, drawing from the
//! director's own generator in the order the script did, so a seed still tells the same story.

use godot::builtin::AnyDictionary;
use godot::classes::{
    Node3D, PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D, RandomNumberGenerator,
};
use godot::prelude::*;

use crate::names::{held, names, read, write};

names!(Keys {
    config, rng, level, sighted, charge, need = "_need", since_event, until_demon = "_until_demon",
    until_behind = "_until_behind", until_clown = "_until_clown", next_id = "_next_id", clown, demons, behind, told,
    reseed, seed_value,
    scares_enabled, scare_cooldown, scare_seconds, scare_interval_max, scare_interval_min,
    demons_enabled, demon_sight_meter, demon_spawn_min, demon_spawn_max, demon_trigger_distance, demon_look_degrees,
    demon_look_seconds, demon_lifetime, demon_whisper_gap, demon_max, demon_corner_min, demon_corner_max,
    demon_distance_min, demon_distance_max, demon_spike_min, demon_spike_max, spike_curve,
    clown_enabled, clown_curve, clown_damage_min, clown_damage_max, clown_chance_min, clown_chance_max,
    clown_wait_min, clown_wait_max, clown_trigger_distance, clown_look_seconds, clown_lifetime, clown_lunge_seconds,
    look_behind_enabled, look_behind_min, look_behind_max, look_behind_degrees, look_behind_window,
    look_behind_spike_min, look_behind_spike_max,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

const STYLES: [&str; 3] = ["witch", "demon", "flash"];
/// How high above a demon's feet it whispers from.
const WHISPER_HEIGHT: Vector3 = Vector3::new(0.0, 1.4, 0.0);

/// A number out of a script value, whole or not; 0 for anything else.
fn float(v: &Variant) -> f64 {
    v.try_to_relaxed().unwrap_or(0.0)
}

/// `lerpf`.
pub(super) fn lerp(from: f64, to: f64, t: f64) -> f64 {
    from + (to - from) * t
}

/// `move_toward`.
pub(super) fn move_toward(from: f64, to: f64, step: f64) -> f64 {
    let d = to - from;
    if d.abs() <= step {
        to
    } else {
        from + d.signum() * step
    }
}

/// `Vector3 * float`.
#[allow(clippy::cast_possible_truncation)] // the engine's own vectors
fn scaled(v: Vector3, by: f64) -> Vector3 {
    v * by as f32
}

/// The way `v` points along the ground.
pub(super) fn flat(v: Vector3, least: f32) -> Vector3 {
    let along = Vector3::new(v.x, 0.0, v.z);
    if along.length_squared() > least {
        along.normalized()
    } else {
        Vector3::FORWARD
    }
}

pub(super) fn number(of: &VarDictionary, key: &str) -> f64 {
    of.get(key).map_or(0.0, |v| float(&v))
}

pub(super) fn place(of: &VarDictionary, key: &str) -> Option<Vector3> {
    of.get(key).and_then(|v| v.try_to().ok())
}

/// One frame of one director.
/// How a frame asks for room: not at all, of whoever handed the view in, or of the world's own walls.
pub(crate) enum Clear {
    Unknown,
    Asked(Callable),
    Space(Gd<PhysicsDirectSpaceState3D>),
}

/// What the director is told of a frame: the eye, the view, the meter, and who is looking.
pub(crate) struct View {
    pub(crate) level: Option<i64>,
    pub(crate) who: i64,
    pub(crate) meter: f64,
    pub(crate) eye: Vector3,
    pub(crate) feet: Vector3,
    pub(crate) forward: Vector3,
    pub(crate) caught: bool,
    pub(crate) clear: Clear,
}

/// `LmGame.LAYER_WORLD`.
const WORLD: u32 = 1;

/// How far from `from` along `way` is open, up to `reach`: a wall or a shut door ends it.
fn room(space: &mut Gd<PhysicsDirectSpaceState3D>, from: Vector3, way: Vector3, reach: f64) -> f64 {
    let Some(mut query) = PhysicsRayQueryParameters3D::create(from, from + scaled(way, reach))
    else {
        return reach;
    };
    query.set_collision_mask(WORLD);
    space
        .intersect_ray(&query)
        .get("position")
        .and_then(|at| at.try_to::<Vector3>().ok())
        .map_or(reach, |at| f64::from(from.distance_to(at)))
}

struct Night<'a> {
    k: &'a Keys,
    /// The script's `LmScares`.
    director: Gd<Object>,
    cfg: Gd<Object>,
    rng: Gd<RandomNumberGenerator>,
    delta: f64,
    meter: f64,
    eye: Vector3,
    feet: Vector3,
    forward: Vector3,
    clear: Clear,
    since_event: f64,
    charge: f64,
    events: Array<VarDictionary>,
}

impl Night<'_> {
    fn f(&self, name: &StringName) -> f64 {
        read(&self.cfg, name)
    }

    fn on(&self, name: &StringName) -> bool {
        read(&self.cfg, name)
    }

    #[allow(clippy::cast_possible_truncation)] // the generator takes the engine's floats
    fn range(&mut self, from: f64, to: f64) -> f64 {
        f64::from(self.rng.randf_range(from as f32, to as f32))
    }

    fn third(&mut self) -> i64 {
        i64::from(self.rng.randi()) % 3
    }

    fn side(&mut self) -> f64 {
        if self.rng.randf() < 0.5 { 1.0 } else { -1.0 }
    }

    fn unit(&self) -> f64 {
        self.meter.clamp(0.0, 1.0)
    }

    /// `LmScares.curve`.
    fn curve(&self) -> f64 {
        self.unit().powf(self.f(&self.k.clown_curve))
    }

    fn spike(&self, least: &StringName, most: &StringName) -> f64 {
        lerp(
            self.f(least),
            self.f(most),
            self.unit().powf(self.f(&self.k.spike_curve)),
        )
    }

    fn roll_clown(&mut self) -> f64 {
        let k = self.k;
        let wait = lerp(
            self.f(&k.clown_wait_max),
            self.f(&k.clown_wait_min),
            self.curve(),
        )
        .max(1.0);
        wait * self.range(0.7, 1.3)
    }

    fn roll_demon(&mut self) -> f64 {
        let (least, most) = (
            self.f(&self.k.demon_spawn_min),
            self.f(&self.k.demon_spawn_max),
        );
        self.range(least, most) * (1.0 - 0.5 * self.unit())
    }

    fn roll_behind(&mut self) -> f64 {
        let (least, most) = (
            self.f(&self.k.look_behind_min),
            self.f(&self.k.look_behind_max),
        );
        self.range(least, most)
    }

    /// Something happened: the next scare starts building from nothing.
    fn spent(&mut self) {
        self.since_event = 0.0;
        self.charge = 0.0;
    }

    /// How far it is open from the eye that way, when the view can say.
    fn open(&self, way: Vector3, reach: f64) -> Option<f64> {
        match &self.clear {
            Clear::Unknown => None,
            Clear::Asked(clear) => Some(float(&clear.call(&[
                self.eye.to_variant(),
                way.to_variant(),
                reach.to_variant(),
            ]))),
            Clear::Space(space) => Some(room(&mut space.clone(), self.eye, way, reach)),
        }
    }

    fn looking(&self, to: Vector3) -> bool {
        to.length() > 0.01
            && f64::from(self.forward.angle_to(to.normalized())).to_degrees()
                <= self.f(&self.k.demon_look_degrees)
    }

    /// Ages something standing about, and says how long it has been looked at and lived.
    fn watched(&self, what: &mut VarDictionary, to: Vector3) -> (f64, f64) {
        let looked = number(what, "looked");
        let looked = if self.looking(to) {
            looked + self.delta
        } else {
            (looked - self.delta).max(0.0)
        };
        what.set("looked", looked);
        (looked, number(what, "age"))
    }

    fn sanity(&mut self) {
        let k = self.k;
        if !self.on(&k.scares_enabled) {
            return;
        }
        let wait = lerp(
            self.f(&k.scare_interval_max),
            self.f(&k.scare_interval_min),
            self.unit(),
        )
        .max(0.5);
        self.charge += self.delta / wait;
        if self.charge < read::<f64>(&self.director, &k.need)
            || self.since_event < self.f(&k.scare_cooldown)
        {
            return;
        }
        let need = self.range(0.7, 1.3);
        write(&mut self.director, &k.need, need);
        self.spent();
        let style = STYLES[usize::try_from(self.third()).unwrap_or(0)];
        let side = self.side();
        let seconds = self.f(&k.scare_seconds);
        self.events.push(&vdict! {
            "kind" => &StringName::from("scare"), "style" => &StringName::from(style), "side" => side,
            "seconds" => seconds, "meter" => self.meter,
        });
    }

    fn whisper(&mut self, id: &Variant, at: Vector3) {
        let variant = self.third();
        self.events.push(&vdict! {
            "kind" => &StringName::from("whisper"), "id" => id, "at" => at + WHISPER_HEIGHT, "variant" => variant,
        });
    }

    fn demons(&mut self) {
        let k = self.k;
        let mut demons: Array<VarDictionary> = read(&self.director, &k.demons);
        if !self.on(&k.demons_enabled) {
            demons.clear();
            return;
        }
        let standing: Vec<VarDictionary> = demons.iter_shared().collect();
        demons.clear();
        for mut demon in standing {
            if self.demon(&mut demon) {
                demons.push(&demon);
            }
        }
        if !read::<bool>(&self.director, &k.sighted) {
            return;
        }
        let until = read::<f64>(&self.director, &k.until_demon) - self.delta;
        write(&mut self.director, &k.until_demon, until);
        let most: i64 = read(&self.cfg, &k.demon_max);
        if until > 0.0 || i64::try_from(demons.len()).is_ok_and(|n| n >= most) {
            return;
        }
        let Some(at) = self.corner() else {
            write(&mut self.director, &k.until_demon, 1.5);
            return;
        };
        let again = self.roll_demon();
        write(&mut self.director, &k.until_demon, again);
        let id: i64 = read(&self.director, &k.next_id);
        let whisper = self.f(&k.demon_whisper_gap) * self.range(0.6, 1.4);
        write(&mut self.director, &k.next_id, id + 1);
        demons.push(
            &vdict! { "id" => id, "at" => at, "age" => 0.0, "looked" => 0.0, "whisper" => whisper },
        );
        self.events
            .push(&vdict! { "kind" => &StringName::from("demon_shows"), "id" => id, "at" => at });
        self.whisper(&id.to_variant(), at);
    }

    /// One demon's frame; false when it is gone.
    fn demon(&mut self, demon: &mut VarDictionary) -> bool {
        let k = self.k;
        let at = place(demon, "at").unwrap_or_default();
        let id = demon.get("id").unwrap_or_default();
        demon.set("age", number(demon, "age") + self.delta);
        let to = Vector3::new(at.x - self.eye.x, 0.0, at.z - self.eye.z);
        if f64::from(to.length()) <= self.f(&k.demon_trigger_distance) {
            self.spent();
            let spike = self.spike(&k.demon_spike_min, &k.demon_spike_max);
            self.events.push(
                &vdict! { "kind" => &StringName::from("demon_jumps"), "id" => &id, "at" => at, "spike" => spike },
            );
            return false;
        }
        let (looked, age) = self.watched(demon, to);
        let why = if looked >= self.f(&k.demon_look_seconds) {
            "seen"
        } else if age >= self.f(&k.demon_lifetime) {
            "faded"
        } else {
            let mut left = number(demon, "whisper") - self.delta;
            if left <= 0.0 {
                left = self.f(&k.demon_whisper_gap) * self.range(0.6, 1.4);
                self.whisper(&id, at);
            }
            demon.set("whisper", left);
            return true;
        };
        self.events
            .push(&vdict! { "kind" => &StringName::from("demon_gone"), "id" => &id, "why" => why });
        false
    }

    /// A place at the edge of sight with room to stand in, or `None` when both sides are walls.
    #[allow(clippy::cast_possible_truncation)] // the engine's own vectors
    fn corner(&mut self) -> Option<Vector3> {
        let k = self.k;
        let mut side = self.side();
        let (least, most) = (self.f(&k.demon_corner_min), self.f(&k.demon_corner_max));
        let angle = self.range(least, most).to_radians();
        let (least, most) = (self.f(&k.demon_distance_min), self.f(&k.demon_distance_max));
        let distance = self.range(least, most);
        for _ in 0..2 {
            let way = self.forward.rotated(Vector3::UP, (side * angle) as f32);
            let room = self
                .open(way, distance + 0.5)
                .map_or(distance, |open| distance.min(open - 0.5));
            if room >= (self.f(&k.demon_trigger_distance) + 1.0).max(3.0) {
                return Some(self.ahead(way, room));
            }
            side = -side;
        }
        None
    }

    /// The floor `far` metres that way.
    #[allow(clippy::cast_possible_truncation)] // the engine's own vectors
    fn ahead(&self, way: Vector3, far: f64) -> Vector3 {
        Vector3::new(
            (f64::from(self.eye.x) + f64::from(way.x) * far) as f32,
            self.feet.y,
            (f64::from(self.eye.z) + f64::from(way.z) * far) as f32,
        )
    }

    fn clown(&mut self) {
        let k = self.k;
        let mut clown: VarDictionary = read(&self.director, &k.clown);
        if !self.on(&k.clown_enabled) {
            if !clown.is_empty() {
                write(&mut self.director, &k.clown, VarDictionary::new());
            }
            return;
        }
        if clown.is_empty() {
            self.next_clown();
            return;
        }
        let at = place(&clown, "at").unwrap_or_default();
        clown.set("age", number(&clown, "age") + self.delta);
        let to = Vector3::new(at.x - self.eye.x, 0.0, at.z - self.eye.z);
        if f64::from(to.length()) <= self.f(&k.clown_trigger_distance) {
            self.spent();
            let spike = lerp(
                self.f(&k.clown_damage_min),
                self.f(&k.clown_damage_max),
                self.curve(),
            );
            let seconds = self.f(&k.clown_lunge_seconds);
            self.events.push(&vdict! {
                "kind" => &StringName::from("clown_lunges"), "at" => at, "spike" => spike, "seconds" => seconds,
            });
        } else {
            let (looked, age) = self.watched(&mut clown, to);
            let seen = looked >= self.f(&k.clown_look_seconds);
            if !seen && age < self.f(&k.clown_lifetime) {
                return;
            }
            let why = if seen { "seen" } else { "faded" };
            self.events
                .push(&vdict! { "kind" => &StringName::from("clown_gone"), "why" => why });
        }
        write(&mut self.director, &k.clown, VarDictionary::new());
        let again = self.roll_clown();
        write(&mut self.director, &k.until_clown, again);
    }

    fn next_clown(&mut self) {
        let k = self.k;
        let until = read::<f64>(&self.director, &k.until_clown) - self.delta;
        write(&mut self.director, &k.until_clown, until);
        if until > 0.0 || self.since_event < self.f(&k.scare_cooldown) {
            return;
        }
        let again = self.roll_clown();
        write(&mut self.director, &k.until_clown, again);
        let chance = lerp(
            self.f(&k.clown_chance_min),
            self.f(&k.clown_chance_max),
            self.curve(),
        );
        if f64::from(self.rng.randf()) >= chance {
            return;
        }
        let Some(at) = self.corner() else {
            write(&mut self.director, &k.until_clown, 1.5);
            return;
        };
        write(
            &mut self.director,
            &k.clown,
            vdict! { "at" => at, "age" => 0.0, "looked" => 0.0 },
        );
        self.events
            .push(&vdict! { "kind" => &StringName::from("clown_shows"), "at" => at });
    }

    fn look_behind(&mut self) {
        let k = self.k;
        let mut behind: VarDictionary = read(&self.director, &k.behind);
        if !self.on(&k.look_behind_enabled) {
            if !behind.is_empty() {
                write(&mut self.director, &k.behind, VarDictionary::new());
            }
            return;
        }
        if behind.is_empty() {
            let until = read::<f64>(&self.director, &k.until_behind)
                - self.delta * (1.0 + 2.0 * self.unit());
            write(&mut self.director, &k.until_behind, until);
            if until > 0.0 || self.since_event < self.f(&k.scare_cooldown) {
                return;
            }
            let back = -self.forward;
            let window = self.f(&k.look_behind_window);
            write(
                &mut self.director,
                &k.behind,
                vdict! { "left" => window, "back" => back, "at" => self.eye + scaled(back, 2.0) },
            );
            self.events.push(&vdict! {
                "kind" => &StringName::from("behind_whisper"),
                "at" => self.eye + scaled(back, 1.6) + Vector3::new(0.0, 0.1, 0.0), "window" => window,
            });
            return;
        }
        let left = number(&behind, "left") - self.delta;
        behind.set("left", left);
        let back = place(&behind, "back").unwrap_or(Vector3::BACK);
        if f64::from(self.forward.angle_to(back)).to_degrees() <= self.f(&k.look_behind_degrees) {
            let far = self
                .open(back, 2.9)
                .map_or(2.4, |open| (open - 0.5).clamp(1.0, 2.4));
            let at = self.ahead(back, far);
            let spike = self.spike(&k.look_behind_spike_min, &k.look_behind_spike_max);
            let seconds = self.f(&k.scare_seconds);
            self.events.push(&vdict! {
                "kind" => &StringName::from("behind_scare"), "at" => at, "spike" => spike, "seconds" => seconds,
            });
            self.spent();
        } else if left > 0.0 {
            return;
        }
        write(&mut self.director, &k.behind, VarDictionary::new());
        let again = self.roll_behind();
        write(&mut self.director, &k.until_behind, again);
    }
}

/// A scare director's frame.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimWitchScares {
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimWitchScares {
    /// `LmScares.tick`: this frame's events, which are also appended to the director's `told`.
    #[func]
    pub(crate) fn tick(&self, director: Gd<Object>, delta: f64, view: AnyDictionary) -> VarArray {
        crate::calls::hit("GSSimWitchScares.tick");
        let view = crate::any_dict::read(view);
        let eye = place(&view, "eye").unwrap_or_default();
        let int = |key: &str| view.get(key).and_then(|v| v.try_to::<i64>().ok());
        self.run(
            director,
            delta,
            View {
                level: int("level"),
                who: int("who").unwrap_or(0),
                meter: number(&view, "meter"),
                eye,
                feet: place(&view, "feet").unwrap_or(eye),
                forward: place(&view, "forward").unwrap_or(Vector3::FORWARD),
                caught: view.get("caught").is_some_and(|v| v.booleanize()),
                clear: view
                    .get("clear")
                    .and_then(|v| v.try_to::<Callable>().ok())
                    .filter(Callable::is_valid)
                    .map_or(Clear::Unknown, Clear::Asked),
            },
        )
    }

    /// How far it is open from `from` along `way`, for a director or a view that a script overrides.
    #[func]
    fn open_ahead(&self, from: Vector3, way: Vector3, reach: f64, camera: Gd<Node3D>) -> f64 {
        camera
            .get_world_3d()
            .and_then(|world| world.get_direct_space_state())
            .map_or(reach, |mut space| room(&mut space, from, way, reach))
    }
}

impl GSSimWitchScares {
    /// One frame of the director, told by `view`.
    pub(crate) fn run(&self, mut director: Gd<Object>, delta: f64, view: View) -> VarArray {
        KEYS.with(|k| {
            let Some(cfg) = held::<Object>(&director, &k.config) else {
                return varray![];
            };
            let level: i64 = read(&director, &k.level);
            let asked = view.level.unwrap_or(level);
            if asked != level {
                director.call(
                    &k.reseed,
                    &[
                        cfg.get(&k.seed_value),
                        asked.to_variant(),
                        view.who.to_variant(),
                    ],
                );
            }
            if view.caught {
                read::<Array<VarDictionary>>(&director, &k.demons).clear();
                write(&mut director, &k.behind, VarDictionary::new());
                write(&mut director, &k.clown, VarDictionary::new());
                write(&mut director, &k.charge, 0.0);
                return varray![];
            }
            let Some(rng) = held::<RandomNumberGenerator>(&director, &k.rng) else {
                return varray![];
            };
            let mut night = Night {
                k,
                cfg,
                rng,
                delta,
                meter: view.meter,
                eye: view.eye,
                feet: view.feet,
                forward: flat(view.forward, 0.0001),
                clear: view.clear,
                since_event: read::<f64>(&director, &k.since_event) + delta,
                charge: read(&director, &k.charge),
                events: Array::new(),
                director,
            };
            if !read::<bool>(&night.director, &k.sighted)
                && night.meter >= night.f(&k.demon_sight_meter)
                && night.meter > 0.0
            {
                write(&mut night.director, &k.sighted, true);
                let until = night.roll_demon();
                write(&mut night.director, &k.until_demon, until);
            }
            night.sanity();
            night.demons();
            night.clown();
            night.look_behind();
            let (since, charge) = (night.since_event, night.charge);
            write(&mut night.director, &k.since_event, since);
            write(&mut night.director, &k.charge, charge);
            let events: VarArray = night.events.iter_shared().map(|e| e.to_variant()).collect();
            if !events.is_empty() {
                read::<Array<VarDictionary>>(&night.director, &k.told).extend_array(&night.events);
            }
            events
        })
    }
}
