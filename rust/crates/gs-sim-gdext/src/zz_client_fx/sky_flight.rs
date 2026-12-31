//! `ZzSkyView._process`: every plane, missile, bomb and meteor along its path. The script builds each and makes the
//! sounds and sparks of an arrival.

use godot::classes::{AudioStreamPlayer3D, Node3D};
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

    /// One frame. Calls `_meteor_roar(to, size, skip)` and `_arrived(kind, to, size)` on `view` as they come due.
    #[func]
    pub(super) fn advance(&mut self, mut view: Gd<Node3D>, delta: f64) {
        crate::calls::hit("GSSimZzSkyFlight.advance");
        for i in (0..self.live.len()).rev() {
            let it = &mut self.live[i];
            if !it.node.is_instance_valid() {
                self.live.remove(i);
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
                view.call(
                    "_meteor_roar",
                    &[it.to.to_variant(), it.size.to_variant(), skip.to_variant()],
                );
            }

            let t = it.age / it.seconds;
            if t >= 1.0 {
                if it.kind != PLANE {
                    view.call(
                        "_arrived",
                        &[
                            it.kind.to_variant(),
                            it.to.to_variant(),
                            it.size.to_variant(),
                        ],
                    );
                }
                free(&mut it.node);
                self.live.remove(i);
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
