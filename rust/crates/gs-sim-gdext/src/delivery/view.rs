//! `GSSimDeliveryView`: mg-dangerous-delivery's per-driver pass of a client frame: who is drawn, the driver at each
//! wheel, the people on foot, the other engines and footsteps in earshot, and everyone else's flashlight beam. The
//! script builds and dresses a figure when this asks for one, once per change.

use std::collections::HashMap;

use godot::builtin::AnyDictionary;
use godot::classes::{Node, Node3D};
use godot::prelude::*;

type Obj = Gd<Object>;

const SILENT_DB: f64 = -60.0;
const OTHER_DB: f64 = -5.0;
const TOP_SPEED: f64 = 22.0;
const EARSHOT: f32 = 60.0;
const FOOT_EYE: f32 = 1.62;
const CAB_UP: f32 = 2.6;
const CAB_AHEAD: f32 = 0.55;

fn read<T: FromGodot>(from: &Obj, name: &str) -> Option<T> {
    from.get(name).try_to::<T>().ok()
}

fn flag(from: &Obj, name: &str) -> bool {
    read(from, name).unwrap_or(false)
}

fn db_to_linear(db: f64) -> f64 {
    (db * 0.115_129_254_649_702_28).exp()
}

/// Who one driver sees: the game's own rule, or a developer's override of it when `scripted`.
struct Sight {
    game: Obj,
    me: Option<Obj>,
    scripted: bool,
    hide_solo: bool,
}

impl Sight {
    fn new(game: &Obj, me: &Option<Obj>, scripted: bool) -> Sight {
        let hide_solo = read::<Obj>(game, "config")
            .is_some_and(|config| flag(&config, "solo_hidden_from_others"));
        Sight {
            game: game.clone(),
            me: me.clone(),
            scripted,
            hide_solo,
        }
    }

    fn sees(&mut self, other: &Obj) -> bool {
        if self.scripted {
            let me = self
                .me
                .as_ref()
                .map_or(Variant::nil(), |me| me.to_variant());
            return self
                .game
                .call("sees", &[me, other.to_variant()])
                .try_to()
                .unwrap_or(false);
        }
        match &self.me {
            None => true,
            Some(me) if me.instance_id() == other.instance_id() => true,
            Some(me) => !flag(me, "solo") && !(flag(other, "solo") && self.hide_solo),
        }
    }

    fn mine(&self, other: &Obj) -> bool {
        self.me
            .as_ref()
            .is_some_and(|me| me.instance_id() == other.instance_id())
    }
}

fn drivers(game: &Obj) -> Vec<(Variant, Obj)> {
    let Some(all) = read::<AnyDictionary>(game, "drivers") else {
        return Vec::new();
    };
    all.iter_shared()
        .filter_map(|(key, driver)| Some((key, driver.try_to::<Obj>().ok()?)))
        .collect()
}

fn node3d(from: &Obj, name: &str) -> Option<Gd<Node3D>> {
    read::<Gd<Node3D>>(from, name).filter(|node| node.is_instance_valid())
}

fn child(of: &Gd<Node3D>, name: &str) -> Option<Gd<Node3D>> {
    of.clone()
        .upcast::<Node>()
        .get_node_or_null(name)?
        .try_cast::<Node3D>()
        .ok()
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimDeliveryView {
    /// The look each figure was last dressed for, by the figure.
    worn: HashMap<InstanceId, u32>,
    crowd: Option<InstanceId>,
    lit: HashMap<InstanceId, bool>,
    beams: Vec<InstanceId>,
    beam_ids: Variant,
}

impl GSSimDeliveryView {
    /// Whether `person` has not been dressed for what `driver` wears now; remembers that it has.
    fn changed(&mut self, person: &Gd<Node3D>, driver: Option<&Obj>) -> bool {
        let look = driver
            .and_then(|driver| read::<VarDictionary>(driver, "site_look"))
            .map_or(0, |look| look.hash_u32());
        if self.worn.len() > 512 {
            self.worn.clear();
        }
        self.worn.insert(person.instance_id(), look) != Some(look)
    }

    /// Eases one truck's engine loop in `audio._loops`, as `DdAudio._shape` does the client's own loops.
    #[allow(clippy::too_many_arguments)]
    fn feed(
        audio: &mut Obj,
        manager: &mut Obj,
        truck: &Gd<Node3D>,
        speed: f64,
        audible: bool,
        heard: i64,
        delta: f64,
    ) {
        let (Some(mut loops), Some(mut fed)) = (
            read::<VarDictionary>(audio, "_loops"),
            read::<VarDictionary>(audio, "_fed"),
        ) else {
            return;
        };
        let instance = truck.instance_id().to_i64();
        let key = StringName::from(format!("truck:{instance}").as_str());
        fed.set(&key.clone(), true);
        let pace = (speed.abs() / TOP_SPEED).clamp(0.0, 1.0);
        let detune = 1.0 + ((instance % 7) as f64 - 3.0) * 0.018;
        let crowd = 10.0 * (heard.max(1) as f64).log10();
        let target = if audible {
            OTHER_DB + 6.0 * pace - crowd
        } else {
            -80.0
        };
        let want_pitch = (0.55 + pace * 0.9) * detune;
        let k = 1.0 - (-delta * 8.0).exp();
        let mut state = loops
            .get(&key.clone())
            .and_then(|state| state.try_to::<VarDictionary>().ok())
            .unwrap_or_else(|| {
                let mut state = VarDictionary::new();
                state.set("id", &StringName::from("engine_other"));
                state.set("handle", 0);
                state.set("db", -80.0);
                state.set("pitch", want_pitch);
                loops.set(&key.clone(), &state.clone());
                state
            });
        let number = |state: &VarDictionary, name: &str, or: f64| {
            state
                .get(name)
                .and_then(|value| value.try_to::<f64>().ok())
                .unwrap_or(or)
        };
        let was_db = number(&state, "db", -80.0);
        let was_pitch = number(&state, "pitch", want_pitch);
        let db = was_db + (target - was_db) * k;
        let pitch = was_pitch + (want_pitch - was_pitch) * k;
        state.set("db", db);
        state.set("pitch", pitch);
        let mut handle = state
            .get("handle")
            .and_then(|value| value.try_to::<i64>().ok())
            .unwrap_or(0);
        if db < SILENT_DB {
            if handle != 0 {
                manager.call("stop", &[handle.to_variant()]);
                state.set("handle", 0);
            }
            return;
        }
        let at = truck.get_global_position();
        let volume = db_to_linear(db);
        let playing = handle != 0
            && manager
                .call("is_playing", &[handle.to_variant()])
                .try_to()
                .unwrap_or(false);
        if playing {
            manager.call("move", &[handle.to_variant(), at.to_variant()]);
        } else {
            let id = state.get("id").unwrap_or_default();
            handle = manager
                .call(
                    "play_at",
                    &[id, at.to_variant(), volume.to_variant(), pitch.to_variant()],
                )
                .try_to()
                .unwrap_or(0);
            state.set("handle", handle);
        }
        if handle != 0 {
            manager.call(
                "shape",
                &[handle.to_variant(), volume.to_variant(), pitch.to_variant()],
            );
        }
    }
}

#[godot_api]
impl GSSimDeliveryView {
    /// One client frame for every driver. `me` is this client's driver or null, `walker` its own walker or null,
    /// `cab` whether the camera sits in the cab, `sees_scripted` whether `sees` is overridden.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn frame(
        &mut self,
        mut client: Obj,
        me: Option<Obj>,
        walker: Option<Gd<Node3D>>,
        camera_at: Vector3,
        cab: bool,
        sees_scripted: bool,
        delta: f64,
    ) {
        crate::calls::hit("GSSimDeliveryView.frame");
        let Some(game) = read::<Obj>(&client, "game") else {
            return;
        };
        let mut sight = Sight::new(&game, &me, sees_scripted);
        let draws = flag(&game, "draws");
        let offline = flag(&client, "_offline");
        let local = client.get("local_key");
        let mut audio = read::<Obj>(&client, "audio");
        let rows: Vec<(Variant, Obj, bool)> = drivers(&game)
            .into_iter()
            .map(|(key, driver)| {
                let seen = sight.sees(&driver);
                (key, driver, seen)
            })
            .collect();

        // The engines in earshot first: they share one level.
        let mut heard = 0_i64;
        for (_, other, seen) in &rows {
            if *seen
                && !sight.mine(other)
                && read::<Obj>(other, "trip").is_some()
                && node3d(other, "truck")
                    .is_some_and(|t| t.get_global_position().distance_to(camera_at) < EARSHOT)
            {
                heard += 1;
            }
        }
        if let Some(audio) = audio.as_mut() {
            audio.set("others_heard", &heard.to_variant());
        }

        for (key, other, seen) in &rows {
            let Some(mut truck) = node3d(other, "truck") else {
                continue;
            };
            truck.set_visible(*seen);
            let mine = sight.mine(other);
            let person = child(&truck, "Driver");
            if draws && *seen && !flag(other, "on_foot") && !(mine && cab) {
                let dress = person.as_ref().is_none_or(|p| self.changed(p, Some(other)));
                if dress {
                    client.call("_seat_driver", &[key.clone(), truck.to_variant()]);
                    if person.is_none()
                        && let Some(made) = child(&truck, "Driver")
                    {
                        self.changed(&made, Some(other));
                    }
                } else if let Some(mut person) = person {
                    person.set_visible(true);
                }
            } else if let Some(mut person) = person
                && person.is_visible()
            {
                person.call("stop_action", &[]);
                person.set_visible(false);
            }
            if mine {
                continue;
            }
            let Some(audio) = audio.as_mut() else {
                continue;
            };
            let Some(mut manager) = read::<Obj>(audio, "manager") else {
                continue;
            };
            let speed = if offline {
                let velocity: Vector3 = truck
                    .get("linear_velocity")
                    .try_to()
                    .unwrap_or(Vector3::ZERO);
                -f64::from(truck.get_global_basis().col_c().dot(velocity))
            } else {
                child_speed(&truck)
            };
            let audible = *seen && read::<Obj>(other, "trip").is_some();
            Self::feed(audio, &mut manager, &truck, speed, audible, heard, delta);
        }

        let mut walking = VarArray::new();
        if draws {
            let own_figure = walker
                .as_ref()
                .and_then(|w| read::<Gd<Node3D>>(&w.clone().upcast(), "figure"));
            let own = rows.iter().find(|(key, ..)| *key == local);
            if let Some(figure) = own_figure
                && self.changed(&figure, own.map(|(_, driver, _)| driver))
            {
                client.call("_dress_foot", &[figure.to_variant(), local.clone()]);
            }
        }
        if let Some(walker) = walker.filter(|w| w.is_visible()) {
            walking.push(&walker.to_variant());
        }
        for (key, other, seen) in &rows {
            let Some(mut body) = node3d(other, "walker") else {
                continue;
            };
            if draws {
                if *key == local {
                    body.set_visible(false);
                    continue;
                }
                match child(&body, "Person") {
                    None => {
                        client.call("_make_walker", &[body.to_variant(), key.clone()]);
                        if let Some(made) = child(&body, "Person") {
                            self.changed(&made, Some(other));
                        }
                    }
                    Some(person) => {
                        if self.changed(&person, Some(other)) {
                            client.call("_dress_foot", &[person.to_variant(), key.clone()]);
                        }
                    }
                }
                if let Some(mut tag) = child(&body, "Name") {
                    let name = other.get("name");
                    if tag.get("text") != name {
                        tag.set("text", &name);
                    }
                }
                body.set_visible(flag(other, "on_foot") && *seen);
            }
            if *key != local && body.is_visible() {
                walking.push(&body.to_variant());
            }
        }
        if let Some(audio) = audio.as_mut() {
            audio.call("keep_walkers", &[walking.to_variant()]);
        }
    }

    /// Everyone's flashlight beam onto `crowd`: a walker's from their eyes, a driver's from the cab lamp. `own_eye` is
    /// whether the camera is this player's own eye, so their beam is the flashlight's and not the crowd's.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn lights(
        &mut self,
        game: Obj,
        me: Option<Obj>,
        walker: Option<Gd<Node3D>>,
        own_eye: bool,
        allowed: bool,
        sees_scripted: bool,
        mut crowd: Obj,
    ) {
        crate::calls::hit("GSSimDeliveryView.lights");
        if self.crowd != Some(crowd.instance_id()) {
            self.crowd = Some(crowd.instance_id());
            self.lit.clear();
            self.beams.clear();
        }
        let mut sight = Sight::new(&game, &me, sees_scripted);
        let mut keys = VarArray::new();
        let mut now = Vec::new();
        let (mut origins, mut directions) = (Vec::new(), Vec::new());
        let all = drivers(&game);
        for (key, other) in &all {
            let mine = sight.mine(other);
            let shown = allowed
                && flag(other, "flashlight")
                && (if mine { !own_eye } else { sight.sees(other) });
            let beam = if !shown {
                None
            } else if flag(other, "on_foot") {
                match walker.as_ref().filter(|_| mine) {
                    Some(own) => {
                        let mut own = own.clone();
                        let yaw: f64 = own.call("view_yaw", &[]).try_to().unwrap_or(0.0);
                        let pitch: f64 = own.call("view_pitch", &[]).try_to().unwrap_or(0.0);
                        Some(foot(own.get_global_position(), yaw as f32, pitch as f32))
                    }
                    None => node3d(other, "walker")
                        .map(|body| foot(body.get_global_position(), body.get_rotation().y, 0.0)),
                }
            } else {
                node3d(other, "truck").map(|truck| {
                    let basis = truck.get_global_basis();
                    let half: f64 = read(&truck.clone().upcast(), "half_length").unwrap_or(2.8);
                    let lamp = Vector3::new(0.0, CAB_UP, -(half as f32) * CAB_AHEAD);
                    (truck.get_global_position() + basis * lamp, -basis.col_c())
                })
            };
            let id = other.instance_id();
            if self.lit.insert(id, beam.is_some()).unwrap_or(false) != beam.is_some() {
                crowd.call("set_lit", &[key.clone(), beam.is_some().to_variant()]);
            }
            if let Some((origin, direction)) = beam {
                origins.push(origin);
                directions.push(direction);
                keys.push(key);
                now.push(id);
            }
        }
        if self.lit.len() > all.len() {
            let here: Vec<InstanceId> = all.iter().map(|(_, d)| d.instance_id()).collect();
            self.lit.retain(|id, _| here.contains(id));
        }
        if now != self.beams {
            self.beam_ids = crowd.call("beam_ids", &[keys.to_variant()]);
            self.beams = now;
        }
        if self.beams.is_empty() {
            return;
        }
        crowd.call(
            "place_beams",
            &[
                self.beam_ids.clone(),
                PackedVector3Array::from(origins).to_variant(),
                PackedVector3Array::from(directions).to_variant(),
            ],
        );
    }
}

/// A beam from a person's eyes: its origin and direction.
fn foot(feet: Vector3, yaw: f32, pitch: f32) -> (Vector3, Vector3) {
    let basis = Basis::from_euler(EulerOrder::YXZ, Vector3::new(pitch, yaw, 0.0));
    (feet + Vector3::new(0.0, FOOT_EYE, 0.0), -basis.col_c())
}

/// The replicated forward speed of a mirrored truck, in metres a second.
fn child_speed(truck: &Gd<Node3D>) -> f64 {
    truck
        .clone()
        .upcast::<Node>()
        .get_node_or_null("Net")
        .and_then(|net| net.get("net_speed").try_to::<f64>().ok())
        .map_or(0.0, |kmh| kmh / 3.6)
}
