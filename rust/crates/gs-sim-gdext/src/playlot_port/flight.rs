//! Every projectile Playlot has in the air, one tick: the swept ray, the bounce, the stick and the rocket. What a blast
//! does and how it is drawn is `blasts.rs`; `playlot_projectiles.gd` holds the settings and the signals.

use godot::classes::{
    Node3D, PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D, StaticBody3D,
};
use godot::prelude::*;
use gs_sim_playlot::flight::{Grenade, Rules, fall, step};

use super::blasts::{Flash, GSSimPlaylotFlying, GSSimPlaylotProjectiles};
use super::{child, flag, number, object, vector};

/// Ticks a thrown grenade ignores its thrower, against one for a rocket: one lobbed while running forward is overtaken
/// by the thrower's own hull on the second or third tick.
const THROWER_GRACE: i64 = 8;
/// How often a live projectile is announced as a danger, in ticks. Short and repeated, so it follows a rolling grenade.
const DANGER_EVERY: i64 = 8;
/// Ticks past its life a client's copy waits for the server's word.
const LOST_AFTER: i64 = 64;
/// How long a detonation's flash is drawn, in seconds.
const FLASH_SECONDS: f64 = 0.3;

/// What a row needs once it has flown.
enum Due {
    Detonate,
    Lost,
    Danger,
}

fn v3(v: Vector3) -> [f32; 3] {
    [v.x, v.y, v.z]
}

fn gd(v: [f32; 3]) -> Vector3 {
    Vector3::new(v[0], v[1], v[2])
}

fn int(of: &Gd<Object>, name: &str) -> i64 {
    of.get(name).try_to::<i64>().unwrap_or(0)
}

fn real(of: &Gd<Object>, name: &str) -> f64 {
    number(&of.get(name)).unwrap_or(0.0)
}

struct Tick {
    space: Option<Gd<PhysicsDirectSpaceState3D>>,
    query: Gd<PhysicsRayQueryParameters3D>,
    gravity: f64,
    delta: f64,
    rate: i64,
    authority: bool,
}

impl Tick {
    /// The ray from `from` to `to`, past the thrower while `row` is younger than `grace`.
    fn cast(
        &mut self,
        row: &GSSimPlaylotFlying,
        from: Vector3,
        to: Vector3,
        grace: i64,
    ) -> Option<VarDictionary> {
        if from == to {
            return None;
        }
        let space = self.space.as_mut()?;
        let mut exclude: Array<Rid> = Array::new();
        if row.owner_rid.is_valid() && row.age_ticks <= grace {
            exclude.push(row.owner_rid);
        }
        self.query.set_from(from);
        self.query.set_to(to);
        self.query.set_exclude(&exclude);
        let hit = space.intersect_ray(&self.query);
        (!hit.is_empty()).then_some(hit)
    }

    /// One step of a fused one. True once its fuse has run out.
    fn grenade(&mut self, row: &mut GSSimPlaylotFlying, g: &mut Gd<Object>) -> bool {
        let mut state = Grenade {
            position: v3(vector(g, "position")),
            velocity: v3(vector(g, "velocity")),
            fuse: int(g, "fuse"),
            stuck: flag(g, "stuck"),
            bounces: int(g, "bounces"),
        };
        let was_stuck = state.stuck;
        let thrown_still =
            child(g, "spawn").is_some_and(|spawn| vector(&spawn, "velocity") == Vector3::ZERO);
        let mut done = state.fuse <= 0 && thrown_still;
        let mut met: Option<Variant> = None;
        if !done {
            let rules = child(g, "rules");
            let damping = rules.as_ref().map_or(0.0, |r| real(r, "damping"));
            let from = gd(state.position);
            let dt = 1.0 / self.rate as f64;
            let mut exploded = false;
            if let Some(to) = state.begin(real(g, "gravity"), damping, dt) {
                match self.cast(row, from, gd(to), THROWER_GRACE) {
                    None => state.position = to,
                    Some(hit) => {
                        let at = |key: &str| hit.get(key).and_then(|v| v.try_to::<Vector3>().ok());
                        state.position = v3(at("position").unwrap_or(from));
                        state.bounces += 1;
                        met = hit.get("collider");
                        if flag(g, "explode_on_impact") {
                            exploded = true;
                        } else if flag(g, "sticks") {
                            state.stick();
                        } else if let Some(r) = &rules {
                            let rules = Rules {
                                bounce: real(r, "bounce"),
                                friction: real(r, "friction"),
                                rest_speed: real(r, "rest_speed"),
                                max_bounces: real(r, "max_bounces"),
                                damping,
                            };
                            state.bounce(v3(at("normal").unwrap_or(Vector3::UP)), &rules);
                        }
                    }
                }
            }
            done = exploded || state.fuse <= 0;
        }

        if state.stuck && !was_stuck {
            // Stuck to a crate it rides the crate, and stuck to a person it is on the person.
            if let Some(body) = met
                .and_then(|v| v.try_to::<Gd<Node3D>>().ok())
                .filter(|b| b.clone().try_cast::<StaticBody3D>().is_err())
            {
                let offset = gd(state.position) - body.get_global_position();
                row.stuck_to = body.to_variant();
                row.stuck_offset = offset;
                row.rides = true;
            }
        }
        if state.stuck && row.rides {
            let body = object(&row.stuck_to)
                .and_then(|o| o.try_cast::<Node3D>().ok())
                .filter(|b| b.is_inside_tree());
            match body {
                Some(body) => {
                    state.position = v3(body.get_global_position() + row.stuck_offset);
                }
                None => {
                    // What it stuck to is gone. It falls from where it was rather than hanging in air.
                    row.stuck_to = Variant::nil();
                    row.rides = false;
                    state.stuck = false;
                }
            }
        }

        g.set("position", &gd(state.position).to_variant());
        g.set("velocity", &gd(state.velocity).to_variant());
        g.set("fuse", &state.fuse.to_variant());
        g.set("stuck", &state.stuck.to_variant());
        g.set("bounces", &state.bounces.to_variant());
        row.position = gd(state.position);
        row.velocity = gd(state.velocity);
        row.bounces = state.bounces;
        row.resting = state.stuck || (state.bounces > 0 && state.velocity == [0.0; 3]);
        done
    }

    /// A rocket: straight, and off on the first thing it meets. True when it did, and a client's stops there to wait for
    /// the server.
    fn rocket(&mut self, row: &mut GSSimPlaylotFlying, spawn: &Gd<Object>) -> bool {
        if row.resting {
            return false;
        }
        let from = row.position;
        let mut velocity = v3(row.velocity);
        let scale = real(spawn, "gravity_scale");
        if scale > 0.0 {
            fall(&mut velocity, self.gravity * scale, self.delta);
            row.velocity = gd(velocity);
        }
        let to = gd(step(v3(from), velocity, self.delta));
        let Some(hit) = self.cast(row, from, to, 1) else {
            row.position = to;
            return false;
        };
        if let Some(at) = hit
            .get("position")
            .and_then(|v| v.try_to::<Vector3>().ok())
        {
            row.position = at;
        }
        if !self.authority {
            row.velocity = Vector3::ZERO;
            row.resting = true;
            return false;
        }
        true
    }
}

/// Flies every row one tick, newest first, and answers what is still to do, newest first.
fn fly(tick: &mut Tick, live: &[Gd<GSSimPlaylotFlying>]) -> Vec<(Gd<GSSimPlaylotFlying>, Due)> {
    let mut due = Vec::new();
    for entry in live.iter().rev() {
        let mut held = entry.clone();
        let mut row = held.bind_mut();
        let Some(spawn) = row.spawn.clone() else {
            continue;
        };
        row.age_ticks += 1;
        let age = row.age_ticks;
        let done = match row.grenade.clone() {
            Some(mut g) => tick.grenade(&mut row, &mut g),
            None => tick.rocket(&mut row, &spawn),
        };
        let life = int(&spawn, "life_ticks");
        if tick.authority && (done || age >= life) {
            due.push((entry.clone(), Due::Detonate));
            continue;
        }
        if !tick.authority && age >= life + LOST_AFTER {
            due.push((entry.clone(), Due::Lost));
            continue;
        }
        if tick.authority && age % DANGER_EVERY == 1 {
            due.push((entry.clone(), Due::Danger));
        }
        let view = object(&row.view).and_then(|v| v.try_cast::<Node3D>().ok());
        if let Some(mut view) = view.filter(|v| v.is_inside_tree()) {
            view.set_global_position(row.position);
        }
    }
    due
}

/// Grows and fades every flash, and answers those that are over.
fn age_flashes(flashes: &mut Vec<Flash>, delta: f64) -> Vec<Flash> {
    let mut over = Vec::new();
    for index in (0..flashes.len()).rev() {
        let entry = &mut flashes[index];
        entry.age += delta;
        let t = entry.age / FLASH_SECONDS;
        if t >= 1.0 || !entry.node.is_instance_valid() {
            over.push(flashes.remove(index));
            continue;
        }
        #[allow(clippy::cast_possible_truncation)] // a Vector3's and a Color's width
        let (size, alpha) = ((entry.radius * (0.3 + 0.7 * t)) as f32, (1.0 - t) as f32);
        entry.node.set_scale(Vector3::ONE * size);
        let mut colour = entry.material.get_albedo();
        colour.a = alpha;
        entry.material.set_albedo(colour);
    }
    over
}

/// One tick of the layer: drop the throws the server never confirmed, fly, then do what each row came to.
/// No borrow of the layer is held over a blast or a signal: both come back into it.
pub(super) fn turn(host: Gd<Object>, delta: f64) {
    let Ok(mut layer) = host.clone().try_cast::<GSSimPlaylotProjectiles>() else {
        return;
    };
    #[allow(clippy::cast_possible_truncation)] // a tick rate
    let rate = ((1.0 / delta).round() as i64).max(1);
    layer.bind_mut().drop_stale(rate.saturating_mul(2));

    let live = layer.bind().rows();
    if !live.is_empty() {
        let mut tick = Tick {
            space: super::blasts::space(&layer),
            query: layer.bind_mut().ray(),
            gravity: real(&host, "_gravity"),
            delta,
            rate,
            authority: flag(&host, "authority"),
        };
        for (row, due) in fly(&mut tick, &live) {
            match due {
                Due::Detonate => {
                    let at = row.bind().position;
                    super::blasts::detonate(&layer, &row, at);
                    layer.bind_mut().forget(&row);
                }
                Due::Lost => layer.bind_mut().forget(&row),
                Due::Danger => super::blasts::announce_danger(&layer, &row),
            }
        }
    }

    if let Some(effects) = child(&host, "effects") {
        if let Some(mut zones) = child(&effects, "zones") {
            zones.call("tick", &[delta.to_variant()]);
        }
        if let Ok(native) = effects
            .get("_ages")
            .try_to::<Gd<super::held::GSSimPlaylotHeld>>()
        {
            native.bind().age_zones(effects, delta);
        }
    }

    let mut this = layer.bind_mut();
    for over in age_flashes(&mut this.flashes, delta) {
        this.retire(over);
    }
}
