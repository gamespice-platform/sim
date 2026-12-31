//! `HungryFall`, a frame of every eaten monster going down: the pieces' motion, the rider it drags and the picture.

use crate::hunger::read;
use godot::classes::{CanvasItem, Node2D};
use godot::prelude::*;
use std::f32::consts::{PI, TAU};

type Obj = Gd<Object>;

const MOTION_SEC: f64 = 1.1;
// `GSPlayerRagdollRules.Style`.
const STIFF: i64 = 1;
const TOPPLE: i64 = 2;
const RAGDOLL: i64 = 0;
// `GSPlayerDeathReaction.Pose`.
const LIMP: i64 = 0;
const FACE_PLANT: i64 = 1;
const CRUMPLE: i64 = 2;
const LAUNCH: i64 = 3;

fn num(o: &Obj, name: &str) -> f64 {
    let v = o.get(name);
    v.try_to::<f64>()
        .ok()
        .or_else(|| v.try_to::<i64>().ok().map(|n| n as f64))
        .unwrap_or_default()
}

struct Reaction {
    pose: i64,
    push: f32,
    hit_push: f32,
    launch_along: f32,
    launch_up: f32,
    land_sound: StringName,
}

/// One fall's numbers as read from its node, at the age it has now.
struct Fall {
    age: f64,
    style: i64,
    reaction: Option<Reaction>,
    damage: f32,
    at: Vector2,
    dir: Vector2,
    radius: f32,
    force: f32,
    expiring: bool,
    fade_from: f64,
    fade_sec: f64,
    spin: f32,
}

impl Fall {
    fn of(o: &Obj) -> Self {
        let reaction = read::<Obj>(o, &"reaction".into()).map(|r| Reaction {
            pose: num(&r, "pose") as i64,
            push: num(&r, "push") as f32,
            hit_push: num(&r, "hit_push") as f32,
            launch_along: num(&r, "launch_along") as f32,
            launch_up: num(&r, "launch_up") as f32,
            land_sound: read::<StringName>(&r, &"land_sound".into()).unwrap_or_default(),
        });
        let death = read::<Obj>(o, &"death".into());
        Fall {
            age: num(o, "age"),
            style: num(o, "style") as i64,
            reaction,
            damage: death.map_or(0.0, |d| num(&d, "damage") as f32),
            at: read(o, &"at".into()).unwrap_or_default(),
            dir: read(o, &"_dir".into()).unwrap_or(Vector2::RIGHT),
            radius: num(o, "radius") as f32,
            force: num(o, "force") as f32,
            expiring: read(o, &"expiring".into()).unwrap_or(false),
            fade_from: num(o, "_fade_from"),
            fade_sec: num(o, "_fade_sec"),
            spin: num(o, "_rider_spin") as f32,
        }
    }

    fn pose(&self) -> Option<i64> {
        self.reaction.as_ref().map(|r| r.pose)
    }

    fn air_time(&self) -> f64 {
        0.35 + self.reaction.as_ref().map_or(0.0, |r| r.launch_up as f64) * 0.08
    }

    fn land_time(&self) -> f64 {
        if self.style == TOPPLE {
            return 0.3;
        }
        if self.style == STIFF {
            return 0.4;
        }
        match self.pose() {
            Some(FACE_PLANT) => 0.22,
            Some(CRUMPLE) => 0.55,
            Some(LAUNCH) => self.air_time(),
            Some(_) => 0.42,
            None => 0.4,
        }
    }

    /// 0 to 1 over `seconds` from the death, eased out.
    fn ease(&self, seconds: f64) -> f32 {
        let t = (self.age / seconds.max(0.001)).clamp(0.0, 1.0) as f32;
        1.0 - (1.0 - t).powf(2.4)
    }

    fn alpha(&self) -> f32 {
        if !self.expiring {
            return 1.0;
        }
        (1.0 - (self.age - self.fade_from) / self.fade_sec).clamp(0.0, 1.0) as f32
    }

    fn slide(&self) -> f32 {
        let push = self.reaction.as_ref().map_or(1.0, |r| r.push);
        let hard = (self.damage / 120.0).clamp(0.3, 1.2);
        self.radius * 0.45 * self.force * (0.6 + push * 0.4) * hard
    }

    fn rider_point(&self) -> Vector2 {
        let (at, dir) = (self.at, self.dir);
        if self.style == TOPPLE {
            return at;
        }
        let still = at + dir * self.slide() * self.ease(0.5);
        let Some(r) = self.reaction.as_ref().filter(|_| self.style != STIFF) else {
            return still;
        };
        match r.pose {
            LIMP => at + dir * (self.slide() + self.radius * 0.55) * self.ease(0.5),
            CRUMPLE => at + dir * self.radius * 0.1 * self.ease(0.6),
            FACE_PLANT => at + dir * self.radius * 0.35 * self.ease(0.22),
            LAUNCH => {
                let air = self.air_time();
                let u = (self.age / air).clamp(0.0, 1.0) as f32;
                let distance =
                    self.radius * self.force * (r.launch_along * 0.32 + r.hit_push * 0.08 + 0.4);
                let after = if self.age > air {
                    self.slide() * 0.4 * self.ease(air + 0.4)
                } else {
                    0.0
                };
                at + dir * (distance * u + after)
            }
            _ => at,
        }
    }

    /// How high a launched rider is, 0 to 1.
    fn height(&self) -> f32 {
        match self.reaction.as_ref() {
            Some(r) if self.style == RAGDOLL && r.pose == LAUNCH => {
                let u = (self.age / self.air_time()).clamp(0.0, 1.0) as f32;
                (u * PI).sin() * (r.launch_up / 6.5).clamp(0.3, 1.2)
            }
            _ => 0.0,
        }
    }

    fn rider_pose(&self) -> (f32, Vector2) {
        let lie = self.spin * PI * 0.5;
        let one = Vector2::ONE;
        if self.style == TOPPLE {
            return (0.0, one * lerp(1.0, 0.6, self.ease(0.3)));
        }
        let stiff = (
            lie * 0.6 * self.ease(0.5),
            one * lerp(1.0, 0.85, self.ease(0.5)),
        );
        let Some(r) = self.reaction.as_ref().filter(|_| self.style != STIFF) else {
            return stiff;
        };
        match r.pose {
            LIMP => (lie * self.ease(0.5), one * lerp(1.0, 0.85, self.ease(0.5))),
            CRUMPLE => (
                lie * 0.3 * self.ease(0.7),
                one * lerp(1.0, 0.62, self.ease(0.7)),
            ),
            FACE_PLANT => (
                (self.dir.y.atan2(self.dir.x) + PI * 0.5) * self.ease(0.22),
                Vector2::new(
                    lerp(1.0, 1.2, self.ease(0.22)),
                    lerp(1.0, 0.4, self.ease(0.22)),
                ),
            ),
            LAUNCH => {
                let u = (self.age / self.air_time()).clamp(0.0, 1.0) as f32;
                let turn =
                    self.spin * TAU * (0.6 + r.launch_up * 0.1) * (1.0 - (1.0 - u).powf(1.6));
                (turn, one * (1.0 + self.height() * 0.8) * lerp(1.0, 0.85, u))
            }
            _ => (0.0, one),
        }
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Whether the player is back in `world`'s arena, with a piece to stand on.
fn back(world: &Option<Obj>, id: i64) -> bool {
    let Some(monsters) = world
        .as_ref()
        .and_then(|w| read::<VarDictionary>(w, &"_monsters".into()))
    else {
        return false;
    };
    let Some(monster) = monsters.get(id).and_then(|v| v.try_to::<Obj>().ok()) else {
        return false;
    };
    read::<bool>(&monster, &"alive".into()) == Some(true)
        && read::<AnyArray>(&monster, &"pieces".into()).is_some_and(|p| !p.is_empty())
}

/// Gives the rider back: hidden while the player is still dead, untouched once they are back.
fn release(o: &mut Obj, hide: bool) {
    if read::<bool>(o, &"_released".into()) == Some(true) {
        return;
    }
    o.set("_released", &true.to_variant());
    let Some(mut rider) = read::<Gd<Node2D>>(o, &"rider".into()).filter(|r| r.is_instance_valid())
    else {
        return;
    };
    rider.set_rotation(0.0);
    rider.set_scale(read(o, &"_rider_base".into()).unwrap_or(Vector2::ONE));
    rider.set_modulate(Color::WHITE);
    if hide {
        rider.set_visible(false);
    }
}

/// One step of every fall in `falls`: a fall done fading is released and freed. Answers how many are left.
pub fn advance(falls: &AnyArray, world: Option<Obj>, delta: f64) -> i64 {
    let mut left = 0;
    for body in falls.iter_shared() {
        let Ok(mut node) = body.try_to::<Gd<Node2D>>() else {
            continue;
        };
        if !node.is_instance_valid() || node.is_queued_for_deletion() {
            continue;
        }
        let mut o: Obj = node.clone().upcast();
        let mut fall = Fall::of(&o);
        fall.age += delta;
        o.set("age", &fall.age.to_variant());
        if !fall.expiring && fall.age >= MOTION_SEC + num(&o, "lifetime") {
            fall.expiring = true;
            fall.fade_from = fall.age;
            fall.fade_sec = num(&o, "fade").max(0.05);
            o.set("expiring", &true.to_variant());
            o.set("_fade_from", &fall.fade_from.to_variant());
            o.set("_fade_sec", &fall.fade_sec.to_variant());
        }

        let damp = (-2.4 * delta).exp() as f32;
        if let Some(bits) = read::<AnyArray>(&o, &"_bits".into()) {
            for bit in bits.iter_shared() {
                let Ok(mut bit) = bit.try_to::<VarDictionary>() else {
                    continue;
                };
                let of = |key: &str| {
                    bit.get(key)
                        .and_then(|v| v.try_to::<Vector2>().ok())
                        .unwrap_or_default()
                };
                let vel = of("vel") * damp;
                let pos = of("pos") + vel * delta as f32;
                bit.set("vel", vel);
                bit.set("pos", pos);
            }
        }

        if read::<bool>(&o, &"_landed".into()) != Some(true) && fall.age >= fall.land_time() {
            o.set("_landed", &true.to_variant());
            if let Some(r) = fall.reaction.as_ref().filter(|r| !r.land_sound.is_empty()) {
                let volume = (0.5 + fall.damage as f64 / 200.0).clamp(0.5, 1.0);
                node.emit_signal(
                    "sound",
                    &[
                        r.land_sound.to_variant(),
                        fall.rider_point().to_variant(),
                        volume.to_variant(),
                    ],
                );
            }
        }

        let released = read::<bool>(&o, &"_released".into()) == Some(true);
        let rider = read::<Gd<Node2D>>(&o, &"rider".into()).filter(|r| r.is_instance_valid());
        if let (false, Some(mut rider)) = (released, rider) {
            if back(&world, num(&o, "player_id") as i64) {
                // Back in the arena: the renderer draws them again.
                release(&mut o, false);
            } else {
                let (turn, size) = fall.rider_pose();
                let base: Vector2 = read(&o, &"_rider_base".into()).unwrap_or(Vector2::ONE);
                rider.set_visible(true);
                rider.set_position(fall.rider_point());
                rider.set_rotation(turn);
                rider.set_scale(base * size);
                rider.set_modulate(Color::from_rgba(1.0, 1.0, 1.0, fall.alpha()));
            }
        }

        if fall.expiring && fall.age >= fall.fade_from + fall.fade_sec {
            let hide = !back(&world, num(&o, "player_id") as i64);
            release(&mut o, hide);
            node.queue_free();
        } else {
            left += 1;
        }
    }
    left
}

fn faded(colour: Color, a: f32) -> Color {
    Color::from_rgba(colour.r, colour.g, colour.b, a)
}

/// A living piece's own look: corona, body, darker rim.
fn disc(canvas: &mut Gd<CanvasItem>, centre: Vector2, r: f32, body: Color, rim: Color, a: f32) {
    if r <= 0.5 {
        return;
    }
    canvas.draw_circle(centre, r * 1.15, faded(body, 0.13 * a));
    canvas.draw_circle(centre, r, body);
    canvas
        .draw_arc_ex(centre, r, 0.0, TAU, 40, rim)
        .width(2.0)
        .done();
}

fn outlined(canvas: &mut Gd<CanvasItem>, mut points: Vec<Vector2>, body: Color, rim: Color) {
    canvas.draw_colored_polygon(&PackedVector2Array::from(&points[..]), body);
    points.push(points[0]);
    canvas
        .draw_polyline_ex(&PackedVector2Array::from(&points[..]), rim)
        .width(2.0)
        .done();
}

/// Every fall in `falls`, oldest first, onto `canvas`.
pub fn draw(canvas: &mut Gd<CanvasItem>, falls: &AnyArray) {
    for body in falls.iter_shared() {
        let Ok(node) = body.try_to::<Gd<Node2D>>() else {
            continue;
        };
        if !node.is_instance_valid() || node.is_queued_for_deletion() {
            continue;
        }
        let o: Obj = node.upcast();
        let fall = Fall::of(&o);
        let a = fall.alpha();
        if a <= 0.0 {
            continue;
        }
        let colour: Color = read(&o, &"colour".into()).unwrap_or(Color::WHITE);
        let body = faded(colour, colour.a * a);
        let darker = 1.0 - 0.45;
        let rim = Color::from_rgba(
            colour.r * darker,
            colour.g * darker,
            colour.b * darker,
            colour.a * a,
        );
        // The fade closes in on one point: the parts together.
        let closing = if fall.expiring {
            lerp(1.0, 0.35, 1.0 - a)
        } else {
            1.0
        };
        let (at, dir, radius) = (fall.at, fall.dir, fall.radius);

        if fall.style == TOPPLE {
            disc(
                canvas,
                at,
                radius * lerp(1.0, 0.55, fall.ease(0.3)) * closing,
                body,
                rim,
                a,
            );
            continue;
        }
        let pose = fall.pose().filter(|_| fall.style != STIFF);
        match pose {
            None => {
                let centre = at + dir * fall.slide() * fall.ease(0.5);
                disc(
                    canvas,
                    centre,
                    radius * lerp(1.0, 0.8, fall.ease(0.5)) * closing,
                    body,
                    rim,
                    a,
                );
            }
            Some(LIMP) => {
                let r = radius * lerp(1.0, 0.62, fall.ease(0.45)) * closing;
                disc(
                    canvas,
                    at + dir * fall.slide() * fall.ease(0.5),
                    r,
                    body,
                    rim,
                    a,
                );
            }
            Some(CRUMPLE) => {
                let centre = at + dir * radius * 0.1 * fall.ease(0.6);
                let r = radius * lerp(1.0, 0.55, fall.ease(0.7)) * closing;
                let fold = fall.ease(0.7);
                let folds: PackedFloat32Array = read(&o, &"_folds".into()).unwrap_or_default();
                let count = folds.len().max(1) as f32;
                let points: Vec<Vector2> = folds
                    .as_slice()
                    .iter()
                    .enumerate()
                    .map(|(i, &f)| {
                        let angle = TAU * i as f32 / count + fold * 0.4;
                        centre
                            + Vector2::new(angle.cos(), angle.sin()) * r * (1.0 - f * 0.38 * fold)
                    })
                    .collect();
                if points.len() > 2 {
                    outlined(canvas, points, body, rim);
                }
            }
            Some(FACE_PLANT) => {
                // Slammed flat along the push: an ellipse long across it, short along it.
                let centre = at + dir * radius * 0.35 * fall.ease(0.22);
                let r = radius * closing;
                let slam = fall.ease(0.22);
                let (along, across) = (lerp(1.0, 0.42, slam), lerp(1.0, 1.45, slam));
                let side = dir.orthogonal();
                let points = (0..32)
                    .map(|i| {
                        let angle = TAU * i as f32 / 32.0;
                        centre + dir * angle.cos() * r * along + side * angle.sin() * r * across
                    })
                    .collect();
                outlined(canvas, points, body, rim);
            }
            Some(LAUNCH) => {
                // The cell bursts: a ring going out, and its pieces thrown along the push.
                let pop = (fall.age / 0.3).clamp(0.0, 1.0) as f32;
                if pop < 1.0 {
                    canvas
                        .draw_arc_ex(
                            at,
                            radius * (1.0 + pop * 0.8),
                            0.0,
                            TAU,
                            48,
                            faded(body, (1.0 - pop) * 0.7 * a),
                        )
                        .width(4.0)
                        .done();
                    disc(canvas, at, radius * (1.0 - pop) * 0.9, body, rim, a);
                }
                if let Some(bits) = read::<AnyArray>(&o, &"_bits".into()) {
                    let shrink = lerp(1.0, 0.6, fall.ease(1.0)) * closing;
                    for bit in bits.iter_shared() {
                        let Ok(bit) = bit.try_to::<VarDictionary>() else {
                            continue;
                        };
                        let pos = bit
                            .get("pos")
                            .and_then(|v| v.try_to::<Vector2>().ok())
                            .unwrap_or_default();
                        let r = bit
                            .get("r")
                            .and_then(|v| v.try_to_relaxed::<f64>().ok())
                            .unwrap_or_default() as f32;
                        disc(canvas, pos, r * shrink, body, rim, a);
                    }
                }
                // The thrown rider's shadow, left on the floor under where it is.
                let h = fall.height();
                if h > 0.02 {
                    canvas.draw_circle(
                        fall.rider_point() + Vector2::new(h, h) * radius * 0.25,
                        radius * 0.4,
                        Color::from_rgba(0.10, 0.12, 0.30, 0.18 * a),
                    );
                }
            }
            Some(_) => {}
        }
    }
}
