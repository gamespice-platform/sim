//! `ZzSkyView._process`: every plane, missile, bomb and meteor along its path. The script builds each and makes the
//! sounds and sparks of an arrival.

use godot::classes::{AudioStream, AudioStreamPlayer3D, Node3D};
use godot::global::linear_to_db;
use godot::prelude::*;

/// `ZzSkyField`'s kinds.
const PLANE: i64 = 0;
const BOMB: i64 = 2;
const METEOR: i64 = 3;
/// Drawn at once, oldest dropped first.
const MAX_LIVE: usize = 160;
/// Where the thud is in meteor.ogg: it starts this long before the rock lands.
const METEOR_LEAD: f64 = 1.65;
/// A plane's engine fades over the end of its run rather than stopping dead.
const FADE_SEC: f64 = 1.2;

static SKY: crate::stock::Stock = crate::stock::Stock::new(
    "zz_sky_view.gd",
    &["_meteor_roar", "_arrived", "_land", "_once", "_sound"],
);

fn sound(
    view: &mut Gd<Node3D>,
    at: Vector3,
    stream: &str,
    reach: f32,
    unit: f32,
) -> Gd<AudioStreamPlayer3D> {
    let mut player = AudioStreamPlayer3D::new_alloc();
    if let Ok(stream) = view.get(stream).try_to::<Gd<AudioStream>>() {
        player.set_stream(&stream);
    }
    player.set_bus("SFX");
    player.set_max_distance(reach);
    player.set_unit_size(unit);
    player.set_autoplay(true);
    view.add_child(&player);
    player.set_position(view.to_local(at));
    let free = player.callable("queue_free");
    player.connect("finished", &free);
    player
}

fn roar(view: &mut Gd<Node3D>, at: Vector3, size: f64, skip: f64) {
    let size = size as f32;
    let mut player = sound(view, at, "_meteor_sound", 60. + size * 40., 6. + size * 8.);
    player.set_pitch_scale((1.4 - size * 0.4).clamp(0.6, 1.3));
    player.play_ex().from_position(skip.max(0.) as f32).done();
}

fn arrived(view: &mut Gd<Node3D>, kind: i64, at: Vector3, size: f64) {
    match kind {
        METEOR => {
            let local = view.to_local(at) + Vector3::UP * 0.2;
            let amount = (size * 30.).round().clamp(8., 60.) as i64;
            crate::gs_fx::sparks::burst(
                &mut view.clone().upcast(),
                local,
                Color::from_rgb(1., 0.55, 0.15),
                amount,
            );
        }
        1 => {
            sound(view, at, "_missile_impact", 380., 30.);
        }
        _ => {
            sound(view, at, "_bomb_impact", 450., 40.);
        }
    }
}

struct Flight {
    node: Gd<Node3D>,
    kind: i64,
    from: Vector3,
    to: Vector3,
    age: f64,
    seconds: f64,
    size: f64,
    engine: Option<Gd<AudioStreamPlayer3D>>,
    spin: Vector3,
    heard: bool,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzSkyFlight {
    live: Vec<Flight>,
}

fn free(node: &mut Gd<Node3D>) {
    if node.is_instance_valid() {
        node.queue_free();
    }
}

#[godot_api]
impl GSSimZzSkyFlight {
    /// Takes over a node the script has built; `spin` is a meteor's, `engine` a plane's.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn add(
        &mut self,
        node: Gd<Node3D>,
        kind: i64,
        from: Vector3,
        to: Vector3,
        seconds: f64,
        size: f64,
        engine: Option<Gd<AudioStreamPlayer3D>>,
        spin: Vector3,
    ) {
        crate::calls::hit("GSSimZzSkyFlight.add");
        if self.live.len() >= MAX_LIVE {
            free(&mut self.live.remove(0).node);
        }
        let seconds = seconds.max(0.01);
        self.live.push(Flight {
            node,
            kind,
            from,
            to,
            age: 0.0,
            seconds,
            size,
            engine,
            spin,
            heard: false,
        });
    }

    /// One frame, including the sound and particles of each arrival.
    #[func(gd_self)]
    pub(super) fn advance(mut this: Gd<Self>, mut view: Gd<Node3D>, delta: f64) {
        crate::calls::hit("GSSimZzSkyFlight.advance");
        // Out of this object while the view's own hooks run: one may launch the next flight.
        let mut live = std::mem::take(&mut this.bind_mut().live);
        for i in (0..live.len()).rev() {
            let it = &mut live[i];
            if !it.node.is_instance_valid() {
                live.remove(i);
                continue;
            }
            it.age += delta;
            let left = it.seconds - it.age;
            if it.kind == PLANE {
                if let Some(engine) = it.engine.as_mut().filter(|e| e.is_instance_valid()) {
                    engine.set_volume_db(linear_to_db((left / FADE_SEC).clamp(0.01, 1.0)) as f32);
                }
            } else if it.kind == METEOR && !it.heard && left <= METEOR_LEAD {
                it.heard = true;
                let skip = METEOR_LEAD - left;
                if !SKY.extends(&view) || SKY.own(&view) & 25 != 0 {
                    view.call("_meteor_roar", vslice![it.to, it.size, skip]);
                } else {
                    roar(&mut view, it.to, it.size, skip);
                }
            }

            let t = it.age / it.seconds;
            if t >= 1.0 {
                if it.kind != PLANE {
                    if !SKY.extends(&view) || SKY.own(&view) & 30 != 0 {
                        view.call("_arrived", vslice![it.kind, it.to, it.size]);
                    } else {
                        arrived(&mut view, it.kind, it.to, it.size);
                    }
                }
                free(&mut it.node);
                live.remove(i);
                continue;
            }

            let mut at = it.from.lerp(it.to, t as f32);
            // A bomb leaves level with its plane and falls away.
            if it.kind == BOMB {
                let (high, low) = (f64::from(it.from.y), f64::from(it.to.y));
                at.y = (high + (low - high) * (t * t)) as f32;
            }
            let ahead = at - it.node.get_position();
            it.node.set_position(at);
            if it.kind == METEOR {
                let turned = it.node.get_rotation() + it.spin * delta as f32;
                it.node.set_rotation(turned);
            } else if ahead.length_squared() > 0.0001 && ahead.normalized().y.abs() < 0.99 {
                let target = it.node.get_global_position() + ahead;
                it.node.look_at(target);
            }
        }
        let mut this = this.bind_mut();
        live.append(&mut this.live);
        while live.len() > MAX_LIVE {
            free(&mut live.remove(0).node);
        }
        this.live = live;
    }

    #[func]
    fn meteor_roar(mut view: Gd<Node3D>, at: Vector3, size: f64, skip: f64) {
        roar(&mut view, at, size, skip);
    }

    #[func]
    fn arrive(mut view: Gd<Node3D>, kind: i64, at: Vector3, size: f64) {
        arrived(&mut view, kind, at, size);
    }

    /// What is in the air, for a tool that photographs it.
    #[func]
    fn live(&self) -> Array<VarDictionary> {
        crate::calls::hit("GSSimZzSkyFlight.live");
        self.live
            .iter()
            .filter(|it| it.node.is_instance_valid())
            .map(|it| {
                vdict! {
                    "node" => &it.node.clone(),
                    "kind" => it.kind,
                    "from" => it.from,
                    "to" => it.to,
                    "age" => it.age,
                    "seconds" => it.seconds,
                    "size" => it.size,
                }
            })
            .collect()
    }
}
