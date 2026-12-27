//! `GSSimNpcAiAvoid`: `GSNpcAiAvoidance`'s agent table and both its backends, held natively.
//!
//! The avoidance node gathers each source's `position()` once a tick and hands the batch to
//! [method advance]; velocities, forgetting, the grid, the calm-tier rules and the navigation
//! server's RVO agents are all here. Each agent is named by the handle [method add] returned.
//! The own pass is [`gs_sim_npcai::avoid::Avoid`].

use std::collections::HashMap;

use godot::classes::NavigationServer3D;
use godot::prelude::*;
use gs_sim_npcai::avoid::{Avoid, Settings};

struct Agent {
    id: i64,
    pos: Vector3,
    vel: Vector3,
    radius: f64,
    seen: i64,
    out_tick: i64,
    out: Vector3,
    rid: Option<Rid>,
    safe: Option<Vector3>,
    speed: f32,
}

/// The agent table, its grid, the RVO agents and the counters.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimNpcAiAvoid {
    avoid: Avoid,
    agents: Vec<Agent>,
    index: HashMap<i64, usize>,
    serial: i64,
    tick: i64,
    max_tier: i64,
    calm_interval: i64,
    rvo: bool,
    map: Option<Rid>,
    steered: i64,
    skipped: i64,
    reused: i64,
    rvo_avoided: i64,
    base: Base<RefCounted>,
}

#[godot_api]
impl GSSimNpcAiAvoid {
    /// `GSNpcAiAvoidanceConfig`'s numbers.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn settings(
        &mut self,
        horizon: f64,
        max_neighbours: i64,
        neighbour_range: f64,
        max_scan: i64,
        min_forward: f64,
        cell_size: f64,
        max_tier: i64,
        calm_interval: i64,
    ) {
        crate::calls::hit("GSSimNpcAiAvoid.settings");
        self.avoid.settings = Settings {
            horizon,
            max_neighbours,
            neighbour_range,
            max_scan,
            min_forward,
            cell_size,
        };
        self.max_tier = max_tier;
        self.calm_interval = calm_interval;
    }

    /// Uses the navigation server's RVO agents on [param map] instead of the own pass.
    #[func]
    fn use_rvo(&mut self, map: Rid) {
        crate::calls::hit("GSSimNpcAiAvoid.use_rvo");
        self.rvo = true;
        self.map = Some(map);
    }

    /// Takes in an agent standing at [param pos]; returns its handle.
    #[func]
    fn add(&mut self, pos: Vector3, radius: f64) -> i64 {
        crate::calls::hit("GSSimNpcAiAvoid.add");
        self.serial += 1;
        let id = self.serial;
        self.index.insert(id, self.agents.len());
        self.agents.push(Agent {
            id,
            pos,
            vel: Vector3::ZERO,
            radius,
            seen: self.tick,
            out_tick: -1000,
            out: Vector3::ZERO,
            rid: None,
            safe: None,
            speed: -1.0,
        });
        if self.rvo {
            let i = self.agents.len() - 1;
            self.make_rvo(i);
        }
        id
    }

    /// The tick's upkeep: [param positions] are where the agents named by [param ids] stand now. An
    /// agent left out of [param ids] (its source is gone) or not steered for [param forget_ticks] is
    /// dropped; returns the dropped handles.
    #[func]
    fn advance(
        &mut self,
        tick: i64,
        delta: f64,
        forget_ticks: i64,
        ids: PackedInt64Array,
        positions: PackedVector3Array,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimNpcAiAvoid.advance");
        self.tick = tick;
        let mut now: Vec<Option<Vector3>> = vec![None; self.agents.len()];
        for (id, pos) in ids.as_slice().iter().zip(positions.as_slice()) {
            if let Some(&i) = self.index.get(id) {
                now[i] = Some(*pos);
            }
        }
        let inv = (1.0 / delta.max(0.0001)) as f32;
        let mut dropped = Vec::new();
        let mut nav = NavigationServer3D::singleton();
        let mut i = 0;
        while i < self.agents.len() {
            let a = &mut self.agents[i];
            let p = match now[i] {
                Some(p) if tick - a.seen <= forget_ticks => p,
                _ => {
                    dropped.push(a.id);
                    now.swap_remove(i);
                    self.remove_at(i);
                    continue;
                }
            };
            a.vel = (p - a.pos) * inv;
            a.pos = p;
            if let Some(rid) = a.rid {
                nav.agent_set_position(rid, p);
            }
            i += 1;
        }
        if !self.rvo {
            let px: Vec<f32> = self.agents.iter().map(|a| a.pos.x).collect();
            let pz: Vec<f32> = self.agents.iter().map(|a| a.pos.z).collect();
            let vx: Vec<f32> = self.agents.iter().map(|a| a.vel.x).collect();
            let vz: Vec<f32> = self.agents.iter().map(|a| a.vel.z).collect();
            let rr: Vec<f32> = self.agents.iter().map(|a| a.radius as f32).collect();
            self.avoid.load(&px, &pz, &vx, &vz, &rr, self.agents.len());
        }
        PackedInt64Array::from(dropped)
    }

    /// The velocity agent [param id] in scheduler [param tier] should use instead of [param want].
    #[func]
    fn steer(&mut self, id: i64, want: Vector3, tier: i64, tick: i64) -> Vector3 {
        crate::calls::hit("GSSimNpcAiAvoid.steer");
        let Some(&i) = self.index.get(&id) else {
            return want;
        };
        let (max_tier, calm, rvo) = (self.max_tier, self.calm_interval, self.rvo);
        let a = &mut self.agents[i];
        a.seen = tick;
        if tier > max_tier {
            self.skipped += 1;
            return want;
        }
        if tier > 0 && tick - a.out_tick < calm && a.out.dot(want) > 0.0 {
            self.reused += 1;
            return a.out;
        }
        self.steered += 1;
        let out = if rvo {
            self.steer_rvo(i, want)
        } else {
            let (pos, radius) = (a.pos, a.radius);
            let v = self
                .avoid
                .steer(i as i64, pos.x, pos.z, radius, [want.x, want.y, want.z]);
            Vector3::new(v[0], v[1], v[2])
        };
        let a = &mut self.agents[i];
        a.out = out;
        a.out_tick = tick;
        out
    }

    /// Steered, skipped, reused, scanned, avoided and pushed since the start.
    #[func]
    fn counts(&self) -> PackedInt64Array {
        crate::calls::hit("GSSimNpcAiAvoid.counts");
        let s = self.avoid.stats;
        PackedInt64Array::from(vec![
            self.steered,
            self.skipped,
            self.reused,
            s.scanned,
            s.avoided + self.rvo_avoided,
            s.pushed,
        ])
    }

    /// Forgets every agent, freeing its RVO agent, and goes back to the own pass.
    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimNpcAiAvoid.clear");
        let mut nav = NavigationServer3D::singleton();
        for a in self.agents.drain(..) {
            if let Some(rid) = a.rid {
                nav.free_rid(rid);
            }
        }
        self.index.clear();
        self.rvo = false;
        self.map = None;
    }

    /// The navigation server's answer for agent [param id].
    #[func]
    fn on_safe(&mut self, velocity: Vector3, id: i64) {
        if let Some(&i) = self.index.get(&id) {
            self.agents[i].safe = Some(velocity);
        }
    }
}

impl GSSimNpcAiAvoid {
    fn remove_at(&mut self, i: usize) {
        let a = self.agents.swap_remove(i);
        self.index.remove(&a.id);
        if let Some(moved) = self.agents.get(i) {
            self.index.insert(moved.id, i);
        }
        if let Some(rid) = a.rid {
            NavigationServer3D::singleton().free_rid(rid);
        }
    }

    fn make_rvo(&mut self, i: usize) {
        let Some(map) = self.map else {
            return;
        };
        let callback = self
            .to_gd()
            .callable("on_safe")
            .bindv(&varray![self.agents[i].id]);
        let s = self.avoid.settings;
        let mut nav = NavigationServer3D::singleton();
        let rid = nav.agent_create();
        nav.agent_set_map(rid, map);
        nav.agent_set_radius(rid, self.agents[i].radius as f32);
        nav.agent_set_neighbor_distance(rid, s.neighbour_range as f32);
        nav.agent_set_max_neighbors(rid, s.max_neighbours as i32);
        nav.agent_set_time_horizon_agents(rid, s.horizon as f32);
        nav.agent_set_use_3d_avoidance(rid, false);
        nav.agent_set_avoidance_enabled(rid, true);
        nav.agent_set_position(rid, self.agents[i].pos);
        nav.agent_set_avoidance_callback(rid, &callback);
        self.agents[i].rid = Some(rid);
    }

    fn steer_rvo(&mut self, i: usize, want: Vector3) -> Vector3 {
        if self.agents[i].rid.is_none() {
            self.make_rvo(i);
        }
        let a = &mut self.agents[i];
        let Some(rid) = a.rid else {
            return want;
        };
        let mut nav = NavigationServer3D::singleton();
        let speed = Vector2::new(want.x, want.z).length();
        if (speed - a.speed).abs() > 0.05 {
            a.speed = speed;
            nav.agent_set_max_speed(rid, speed.max(0.01));
        }
        nav.agent_set_velocity(rid, want);
        match a.safe {
            Some(safe) => {
                self.rvo_avoided += 1;
                Vector3::new(safe.x, want.y, safe.z)
            }
            None => want,
        }
    }
}
