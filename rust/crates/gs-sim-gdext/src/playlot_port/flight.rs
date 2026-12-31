//! `GSSimPlaylotFlight`: every projectile Playlot has in the air, one tick (`playlot_projectiles.gd`). Detonating,
//! announcing the danger and freeing a view stay with the script, which is told which rows need it.

use godot::classes::{
    Node3D, PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D, StaticBody3D,
};
use godot::prelude::*;
use gs_sim_playlot::flight::{Grenade, Rules, fall, step};

use super::{child, flag, number, object, vector};

/// An event is `index * 4 + one of these`.
const DETONATE: i64 = 0;
const LOST: i64 = 1;
const DANGER: i64 = 2;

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
    thrower_grace: i64,
}

impl Tick {
    /// The ray from `from` to `to`, past the thrower while `row` is younger than `grace`.
    fn cast(
        &mut self,
        row: &Gd<Object>,
        from: Vector3,
        to: Vector3,
        grace: i64,
    ) -> Option<VarDictionary> {
        if from == to {
            return None;
        }
        let space = self.space.as_mut()?;
        let owner = row.get("owner_rid").try_to::<Rid>().unwrap_or(Rid::Invalid);
        let mut exclude: Array<Rid> = Array::new();
        if owner.is_valid() && int(row, "age_ticks") <= grace {
            exclude.push(owner);
        }
        self.query.set_from(from);
        self.query.set_to(to);
        self.query.set_exclude(&exclude);
        let hit = space.intersect_ray(&self.query);
        (!hit.is_empty()).then_some(hit)
    }

    /// One step of a fused one. True once its fuse has run out.
    fn grenade(&mut self, row: &mut Gd<Object>, g: &mut Gd<Object>) -> bool {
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
                let grace = self.thrower_grace;
                match self.cast(row, from, gd(to), grace) {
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
                row.set("stuck_to", &body.to_variant());
                row.set("stuck_offset", &offset.to_variant());
                row.set("rides", &true.to_variant());
            }
        }
        if state.stuck && flag(row, "rides") {
            let body = object(&row.get("stuck_to"))
                .and_then(|o| o.try_cast::<Node3D>().ok())
                .filter(|b| b.is_inside_tree());
            match body {
                Some(body) => {
                    state.position = v3(body.get_global_position() + vector(row, "stuck_offset"));
                }
                None => {
                    // What it stuck to is gone. It falls from where it was rather than hanging in air.
                    row.set("stuck_to", &Variant::nil());
                    row.set("rides", &false.to_variant());
                    state.stuck = false;
                }
            }
        }

        g.set("position", &gd(state.position).to_variant());
        g.set("velocity", &gd(state.velocity).to_variant());
        g.set("fuse", &state.fuse.to_variant());
        g.set("stuck", &state.stuck.to_variant());
        g.set("bounces", &state.bounces.to_variant());
        row.set("position", &gd(state.position).to_variant());
        row.set("velocity", &gd(state.velocity).to_variant());
        let resting = state.stuck || (state.bounces > 0 && state.velocity == [0.0; 3]);
        row.set("resting", &resting.to_variant());
        done
    }

    /// A rocket: straight, and off on the first thing it meets. True when it did, and a client's stops there to wait for
    /// the server.
    fn rocket(&mut self, row: &mut Gd<Object>, spawn: &Gd<Object>) -> bool {
        if flag(row, "resting") {
            return false;
        }
        let from = vector(row, "position");
        let mut velocity = v3(vector(row, "velocity"));
        let scale = real(spawn, "gravity_scale");
        if scale > 0.0 {
            fall(&mut velocity, self.gravity * scale, self.delta);
            row.set("velocity", &gd(velocity).to_variant());
        }
        let to = gd(step(v3(from), velocity, self.delta));
        let Some(hit) = self.cast(row, from, to, 1) else {
            row.set("position", &to.to_variant());
            return false;
        };
        if let Some(at) = hit.get("position") {
            row.set("position", &at);
        }
        if !self.authority {
            row.set("velocity", &Vector3::ZERO.to_variant());
            row.set("resting", &true.to_variant());
            return false;
        }
        true
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPlaylotFlight {
    query: Option<Gd<PhysicsRayQueryParameters3D>>,
}

#[godot_api]
impl GSSimPlaylotFlight {
    /// Flies every row of `live` one tick, newest first, and answers what the script must still do, newest first:
    /// `index * 4` + 0 to detonate, 1 for one lost by a client, 2 to announce the danger. `rules` is
    /// `[gravity, delta, rate, thrower_grace, danger_every, lost_after]`.
    #[func]
    pub(crate) fn fly(
        &mut self,
        live: AnyArray,
        space: Option<Gd<PhysicsDirectSpaceState3D>>,
        rules: PackedFloat64Array,
        authority: bool,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimPlaylotFlight.fly");
        let mut events = PackedInt32Array::new();
        let &[
            gravity,
            delta,
            rate,
            thrower_grace,
            danger_every,
            lost_after,
        ] = rules.as_slice()
        else {
            return events;
        };
        let query = self
            .query
            .get_or_insert_with(PhysicsRayQueryParameters3D::new_gd)
            .clone();
        let mut tick = Tick {
            space,
            query,
            gravity,
            delta,
            rate: rate as i64,
            authority,
            thrower_grace: thrower_grace as i64,
        };
        let mut event = |index: usize, kind: i64| events.push((index as i64 * 4 + kind) as i32);
        for index in (0..live.len()).rev() {
            let Some(mut row) = object(&live.at(index)) else {
                continue;
            };
            let Some(spawn) = child(&row, "spawn") else {
                continue;
            };
            let age = int(&row, "age_ticks") + 1;
            row.set("age_ticks", &age.to_variant());
            let done = match child(&row, "grenade") {
                Some(mut g) => tick.grenade(&mut row, &mut g),
                None => tick.rocket(&mut row, &spawn),
            };
            if done && authority {
                event(index, DETONATE);
                continue;
            }
            let life = int(&spawn, "life_ticks");
            if age >= life {
                if authority {
                    event(index, DETONATE);
                    continue;
                }
                if age >= life + lost_after as i64 {
                    event(index, LOST);
                    continue;
                }
            }
            if authority && age % (danger_every as i64).max(1) == 1 {
                event(index, DANGER);
            }
            let view = object(&row.get("view")).and_then(|v| v.try_cast::<Node3D>().ok());
            if let Some(mut view) = view.filter(|v| v.is_inside_tree()) {
                view.set_global_position(vector(&row, "position"));
            }
        }
        events
    }

    /// The predicted throws the server never confirmed within `limit` ticks, or that are gone from `live`, newest first.
    #[func]
    pub(crate) fn stale(
        &self,
        predicted: AnyArray,
        live: AnyArray,
        limit: i64,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimPlaylotFlight.stale");
        let mut out = PackedInt32Array::new();
        for index in (0..predicted.len()).rev() {
            let entry = predicted.at(index);
            let old = object(&entry).is_some_and(|p| int(&p, "age_ticks") > limit);
            if old || !live.iter_shared().any(|row| row == entry) {
                out.push(index as i32);
            }
        }
        out
    }

    /// Grows and fades every detonation flash, and answers those that are over, newest first.
    #[func]
    pub(crate) fn age_flashes(
        &self,
        flashes: AnyArray,
        delta: f64,
        lifetime: f64,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimPlaylotFlight.age_flashes");
        let mut over = PackedInt32Array::new();
        for index in (0..flashes.len()).rev() {
            let Some(mut entry) = object(&flashes.at(index)) else {
                continue;
            };
            let age = real(&entry, "age") + delta;
            entry.set("age", &age.to_variant());
            let t = age / lifetime;
            let node = object(&entry.get("node")).and_then(|n| n.try_cast::<Node3D>().ok());
            let Some(mut node) = node.filter(|_| t < 1.0) else {
                over.push(index as i32);
                continue;
            };
            let size = (real(&entry, "radius") * (0.3 + 0.7 * t)) as f32;
            node.set_scale(Vector3::ONE * size);
            if let Some(mut material) = child(&entry, "material") {
                let mut colour = material
                    .get("albedo_color")
                    .try_to::<Color>()
                    .unwrap_or(Color::WHITE);
                colour.a = (1.0 - t) as f32;
                material.set("albedo_color", &colour.to_variant());
            }
        }
        over
    }
}

#[derive(GodotClass)]
#[class(base=Node3D)]
pub struct GSSimPlaylotProjectiles {
    base: Base<Node3D>,
}

#[godot_api]
impl INode3D for GSSimPlaylotProjectiles {
    fn init(base: Base<Node3D>) -> Self {
        Self { base }
    }
}

#[godot_api]
impl GSSimPlaylotProjectiles {
    #[func(gd_self)]
    fn tick(this: Gd<Self>, delta: f64) {
        turn(this.upcast(), delta);
    }
}

pub(super) fn turn(mut host: Gd<Object>, delta: f64) {
    let Ok(native) = host.get("_native").try_to::<Gd<GSSimPlaylotFlight>>() else {
        return;
    };
    let (Ok(live), Ok(predicted)) = (
        host.get("_live").try_to::<AnyArray>(),
        host.get("_predicted").try_to::<AnyArray>(),
    ) else {
        return;
    };
    let rate = ((1.0 / delta).round() as i64).max(1);
    let stale = native
        .bind()
        .stale(predicted.clone(), live.clone(), rate.saturating_mul(2));
    for index in stale.as_slice() {
        let row = predicted.at(*index as usize);
        host.call("_undraw", std::slice::from_ref(&row));
        live.to_variant().call("erase", &[row]);
        predicted
            .to_variant()
            .call("remove_at", &[index.to_variant()]);
    }
    if !live.is_empty() {
        let space = host
            .clone()
            .try_cast::<Node3D>()
            .ok()
            .filter(|node| node.is_inside_tree())
            .and_then(|node| node.get_world_3d())
            .and_then(|world| world.get_direct_space_state());
        let rules =
            PackedFloat64Array::from([real(&host, "_gravity"), delta, rate as f64, 8.0, 8.0, 64.0]);
        let events = native
            .bind_mut()
            .fly(live.clone(), space, rules, flag(&host, "authority"));
        let due: Vec<_> = events
            .as_slice()
            .iter()
            .filter_map(|event| live.get((*event >> 2) as usize))
            .collect();
        for (event, row) in events.as_slice().iter().zip(due) {
            match event & 3 {
                0 => {
                    let pos = object(&row).map(|f| f.get("position")).unwrap_or_default();
                    host.call("_detonate", &[row.clone(), pos]);
                    live.to_variant().call("erase", &[row]);
                }
                1 => {
                    host.call("_undraw", std::slice::from_ref(&row));
                    live.to_variant().call("erase", &[row]);
                }
                2 => {
                    host.call("_announce_danger", &[row]);
                }
                _ => {}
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
    let Ok(flashes) = host.get("_flashes").try_to::<AnyArray>() else {
        return;
    };
    if flashes.is_empty() {
        return;
    }
    let over = native.bind().age_flashes(flashes.clone(), delta, 0.3);
    for index in over.as_slice() {
        host.call("_retire", &[flashes.at(*index as usize)]);
        flashes
            .to_variant()
            .call("remove_at", &[index.to_variant()]);
    }
}
