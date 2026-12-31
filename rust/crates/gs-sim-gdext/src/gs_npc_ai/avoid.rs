//! `GSSimNpcAiAvoid`: `GSNpcAiAvoidance`'s agent table and both its backends, held natively.
//!
//! [method advance] reads where every source stands once a tick; velocities, forgetting, the grid,
//! the calm-tier rules and the navigation server's RVO agents are all here. An agent is named by the
//! script's key and taken in by its first [method steer].
//! The own pass is [`gs_sim_npcai::avoid::Avoid`].

use std::collections::HashMap;

use godot::classes::NavigationServer3D;
use godot::prelude::*;
use gs_sim_npcai::avoid::{Avoid, Settings};

use super::npc;

struct Agent {
    id: i64,
    /// The script's name for it, and the object that says where it stands.
    key: Variant,
    source: Variant,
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
    /// Each agent's id by its key.
    keys: VarDictionary,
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
    _base: Base<RefCounted>,
}

fn setup(owner: &mut Gd<Object>, config: &Gd<Object>) {
    static AVOID: crate::stock::Stock = crate::stock::Stock::new(
        "gs_npc_ai_avoidance.gd",
        &["backend", "_setup_backend", "_setup_native", "_make_map"],
    );
    let hooks = AVOID.own(owner);
    if !AVOID.extends(owner) || hooks != 0 {
        if owner.get("_backend").to_string().is_empty() {
            owner.call("backend", &[]);
        }
        if !owner.get("_native_tried").booleanize() {
            owner.call("_setup_native", &[]);
        }
        return;
    }
    if owner.get("_backend").to_string().is_empty() {
        let probe = owner
            .get("rvo_probe")
            .try_to::<Callable>()
            .ok()
            .filter(Callable::is_valid);
        let supported = probe.map_or_else(rvo_supported, |probe| probe.call(&[]).booleanize());
        let backend =
            if supported && matches!(config.get("backend").to_string().as_str(), "auto" | "rvo") {
                "rvo"
            } else {
                "separation"
            };
        owner.set("_backend", &StringName::from(backend).to_variant());
    }
    if owner.get("_native_tried").booleanize() {
        return;
    }
    owner.set("_native_tried", &true.to_variant());
    let mut native = GSSimNpcAiAvoid::new_gd();
    if owner.get("_backend").stringify() == "rvo" {
        let world = owner
            .clone()
            .try_cast::<godot::classes::Node>()
            .ok()
            .filter(|node| node.is_inside_tree())
            .and_then(|node| node.get_viewport())
            .and_then(|viewport| viewport.get_world_3d());
        let map = if let Some(world) = world {
            world.get_navigation_map()
        } else {
            let mut server = NavigationServer3D::singleton();
            let map = server.map_create();
            server.map_set_active(map, true);
            owner.set("_own_map", &true.to_variant());
            map
        };
        owner.set("_map", &map.to_variant());
        native.bind_mut().use_rvo(map);
    }
    owner.set("_native", &native.to_variant());
}

fn rvo_supported() -> bool {
    static SUPPORTED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *SUPPORTED.get_or_init(|| {
        let mut server = NavigationServer3D::singleton();
        let map = server.map_create();
        let agent = server.agent_create();
        if agent.is_valid() {
            server.free_rid(agent);
        }
        if map.is_valid() {
            server.free_rid(map);
        }
        map.is_valid() && agent.is_valid()
    })
}

#[godot_api]
impl GSSimNpcAiAvoid {
    #[func]
    pub(super) fn step_frame(mut owner: Gd<Object>, delta: f64) {
        use crate::game_frame::{num, obj};
        let Some(config) = obj(&owner, "config") else {
            return;
        };
        if !config.get("enabled").booleanize() {
            return;
        }
        let began = godot::classes::Time::singleton().get_ticks_usec();
        let tick = owner.get("tick").to::<i64>() + 1;
        owner.set("tick", &tick.to_variant());
        if owner.get("_backend").to_string().is_empty() || !owner.get("_native_tried").booleanize()
        {
            setup(&mut owner, &config);
        }
        if let Ok(mut native) = owner.get("_native").try_to::<Gd<Self>>() {
            native.bind_mut().settings(
                num(&config, "horizon"),
                config.get("max_neighbours").to(),
                num(&config, "neighbour_range"),
                config.get("max_scan").to(),
                num(&config, "min_forward"),
                num(&config, "cell_size"),
                config.get("max_tier").to(),
                config.get("calm_interval").to(),
            );
            Self::advance(native, tick, delta, config.get("forget_ticks").to());
        }
        let elapsed = godot::classes::Time::singleton()
            .get_ticks_usec()
            .saturating_sub(began);
        owner.set("used_us", &(elapsed as i64).to_variant());
    }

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

    /// How many agents are known.
    #[func]
    fn agent_count(&self) -> i64 {
        crate::calls::hit("GSSimNpcAiAvoid.agent_count");
        self.agents.len() as i64
    }

    /// The tick's upkeep: every agent's velocity from where its source stands now. An agent whose source is gone, or
    /// that was not steered for [param forget_ticks], is dropped.
    #[func(gd_self)]
    fn advance(mut this: Gd<Self>, tick: i64, delta: f64, forget_ticks: i64) {
        crate::calls::hit("GSSimNpcAiAvoid.advance");
        let sources: Vec<Variant> = this
            .bind()
            .agents
            .iter()
            .map(|a| a.source.clone())
            .collect();
        // A source may be script: nothing is borrowed while it answers.
        let now: Vec<Option<Vector3>> = sources
            .iter()
            .map(|s| s.try_to::<Gd<Object>>().ok().map(|s| npc::position(&s)))
            .collect();
        this.bind_mut().moved(tick, delta, forget_ticks, now);
    }

    /// The velocity [param key]'s agent in scheduler [param tier] should use instead of [param want]; a key not seen
    /// yet is taken in, standing where [param source] is.
    #[func(gd_self)]
    pub(crate) fn steer(
        mut this: Gd<Self>,
        key: Variant,
        source: Gd<Object>,
        want: Vector3,
        tier: i64,
        radius: f64,
        tick: i64,
    ) -> Vector3 {
        crate::calls::hit("GSSimNpcAiAvoid.steer");
        let known = this
            .bind()
            .keys
            .get(&key)
            .and_then(|id| id.try_to::<i64>().ok());
        let id = known.unwrap_or_else(|| {
            let at = npc::position(&source);
            this.bind_mut().add(key, source.to_variant(), at, radius)
        });
        this.bind_mut().turned(id, want, tier, tick)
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
        self.keys = VarDictionary::new();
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
    fn add(&mut self, key: Variant, source: Variant, pos: Vector3, radius: f64) -> i64 {
        self.serial += 1;
        let id = self.serial;
        self.index.insert(id, self.agents.len());
        self.keys.set(&key, id);
        self.agents.push(Agent {
            id,
            key,
            source,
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

    fn moved(&mut self, tick: i64, delta: f64, forget_ticks: i64, mut now: Vec<Option<Vector3>>) {
        self.tick = tick;
        // One taken in while the sources answered is new this tick.
        for a in self.agents.iter().skip(now.len()) {
            now.push(Some(a.pos));
        }
        let inv = (1.0 / delta.max(0.0001)) as f32;
        let mut nav = NavigationServer3D::singleton();
        let mut i = 0;
        while i < self.agents.len() {
            let a = &mut self.agents[i];
            let p = match now[i] {
                Some(p) if tick - a.seen <= forget_ticks => p,
                _ => {
                    self.keys.remove(&a.key);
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
    }

    fn turned(&mut self, id: i64, want: Vector3, tier: i64, tick: i64) -> Vector3 {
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
