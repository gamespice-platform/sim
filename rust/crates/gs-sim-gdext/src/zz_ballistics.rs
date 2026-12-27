//! `GSSimZzBallistics`: Zombie Zone's per-shot and per-tick bullet hooks, a child of its `zz_ballistics.gd` node
//! (the host). The authority's flight is stepped by the game; a client steps its mirrors of the server's bullets
//! here. The bullets themselves are gs-weapon's (`bridge`, `mirrors` on the host).

use godot::classes::{INode, Node};
use godot::prelude::*;
use gs_sim_zombie::hands::Mirrors;
use std::cell::{Cell, RefCell};

#[derive(GodotClass)]
#[class(base = Node)]
pub struct GSSimZzBallistics {
    base: Base<Node>,
    host: Option<Gd<Node>>,
    tick_rate: i64,
    // Cells, since a bullet step fires signals and casts that come back in here.
    traced: Cell<bool>,
    mirrors: RefCell<Mirrors>,
}

fn part(host: &Gd<Node>, name: &str) -> Option<Gd<Object>> {
    host.get(name).try_to().ok()
}

fn count(of: &mut Gd<Object>) -> i64 {
    of.call("count", &[]).try_to().unwrap_or_default()
}

#[godot_api]
impl INode for GSSimZzBallistics {
    fn init(base: Base<Node>) -> Self {
        Self {
            base,
            host: None,
            tick_rate: 0,
            traced: Cell::default(),
            mirrors: RefCell::default(),
        }
    }

    fn physics_process(&mut self, delta: f64) {
        let Some(host) = self.host.clone() else {
            return;
        };
        if !part(&host, "mirrors").is_some_and(|mut m| count(&mut m) > 0) {
            self.mirrors.borrow_mut().rest();
            return;
        }
        let ticks = self.mirrors.borrow_mut().advance(delta, self.tick_rate);
        let this = self.to_gd();
        // Lets the flight's signals and casts back into this object.
        let _reentrant = self.base_mut();
        for now in ticks {
            this.bind().step(now as f64);
        }
    }
}

#[godot_api]
impl GSSimZzBallistics {
    #[constant]
    const API: i64 = 1;

    /// `host` is the game's ballistics node; a client (`authoritative` false) steps its mirrors each physics frame.
    #[func]
    fn setup(&mut self, host: Gd<Node>, tick_rate: i64, authoritative: bool) {
        crate::calls::hit("GSSimZzBallistics.setup");
        self.host = Some(host);
        self.tick_rate = tick_rate;
        self.base_mut().set_physics_process(!authoritative);
    }

    /// One tick of the flight: the authority's bullets, or a client's mirrors.
    #[func]
    fn step(&self, now_tick: f64) {
        crate::calls::hit("GSSimZzBallistics.step");
        self.fly(now_tick);
    }

    /// `GSCombatManager.resolve_shot` with the shot's bullets flown when `def` has flight data.
    #[func]
    fn resolve_shot(&self, shot: Variant, def: Option<Gd<Object>>) -> Variant {
        crate::calls::hit("GSSimZzBallistics.resolve_shot");
        let Some(host) = self.host.as_ref() else {
            return shot;
        };
        if let Some(mut bridge) = part(host, "bridge") {
            let tuning = def.map_or_else(Variant::nil, |d| d.get("tuning"));
            return bridge.call("resolve_shot", &[shot, tuning]);
        }
        match part(host, "combat") {
            Some(mut combat) => combat.call("resolve_shot", &[shot]),
            None => shot,
        }
    }

    /// Client: a bullet the server announced flies the same path here, for its tracer.
    #[func]
    fn mirror(
        &self,
        server_id: i64,
        weapon_id: StringName,
        origin: Vector3,
        velocity: Vector3,
        owner_id: i64,
    ) {
        crate::calls::hit("GSSimZzBallistics.mirror");
        let Some(mut host) = self.host.clone() else {
            return;
        };
        if part(&host, "bridge").is_some() || velocity.length_squared() < 0.000001 {
            return;
        }
        let Some(mut catalogue) = part(&host, "catalogue") else {
            return;
        };
        if !catalogue
            .call("has", &[weapon_id.to_variant()])
            .booleanize()
        {
            return;
        }
        let tuning = catalogue
            .call("get_def", &[weapon_id.to_variant()])
            .try_to::<Gd<Object>>()
            .map_or_else(|_| Variant::nil(), |d| d.get("tuning"));
        if tuning.is_nil() {
            return;
        }
        if part(&host, "mirrors").is_none() {
            host.call("_build_mirrors", &[]);
        }
        let Some(mut bullets) = part(&host, "mirrors") else {
            return;
        };
        bullets.set("rules", &host.get("rules"));
        let id: i64 = bullets
            .call(
                "spawn",
                &[
                    owner_id.to_variant(),
                    origin.to_variant(),
                    velocity.to_variant(),
                    tuning,
                ],
            )
            .try_to()
            .unwrap_or_default();
        if id > 0 {
            self.mirrors.borrow_mut().link(server_id, id);
        }
    }

    /// Client: the server ended bullet `server_id`.
    #[func]
    fn end_mirror(&self, server_id: i64) {
        crate::calls::hit("GSSimZzBallistics.end_mirror");
        let Some(mirror) = self.mirrors.borrow_mut().unlink_server(server_id) else {
            return;
        };
        if let Some(mut bullets) = self.host.as_ref().and_then(|h| part(h, "mirrors")) {
            bullets.call("despawn", &[mirror.to_variant()]);
        }
    }

    /// The mirrors' `expired`.
    #[func]
    fn forget(&self, mirror_id: i64) {
        crate::calls::hit("GSSimZzBallistics.forget");
        self.mirrors.borrow_mut().unlink_mirror(mirror_id);
    }

    /// The mirrors' `hit`.
    #[func]
    fn forget_hit(
        &self,
        mirror_id: i64,
        _owner: Variant,
        _info: Variant,
        _distance: Variant,
        _mult: Variant,
        _tuning: Variant,
    ) {
        crate::calls::hit("GSSimZzBallistics.forget_hit");
        self.mirrors.borrow_mut().unlink_mirror(mirror_id);
    }

    /// A new map: every id is forgotten.
    #[func]
    fn clear(&self) {
        crate::calls::hit("GSSimZzBallistics.clear");
        self.mirrors.borrow_mut().clear();
    }

    /// The mirrors' `cast_fn` where gs-weapon has no native bullet world.
    #[func]
    fn mirror_cast(&self, from: Vector3, to: Vector3, owner_id: i64) -> VarDictionary {
        crate::calls::hit("GSSimZzBallistics.mirror_cast");
        let offset = to - from;
        let dist = offset.length();
        let out = VarDictionary::new();
        let Some(mut combat) = self.host.as_ref().and_then(|h| part(h, "combat")) else {
            return out;
        };
        if dist <= 0.0 {
            return out;
        }
        let shooter = combat.call("hitboxes_of", &[owner_id.to_variant()]);
        let Ok(mut trace) = combat.get("trace").try_to::<Gd<Object>>() else {
            return out;
        };
        let mut skip = VarArray::new();
        if !shooter.is_nil() {
            skip.push(&shooter);
        }
        trace.set("exclude", &skip.to_variant());
        let sets = combat.call("hitbox_sets", &[]);
        let Ok(mut hit) = trace
            .call(
                "ray",
                &[
                    from.to_variant(),
                    (offset / dist).to_variant(),
                    f64::from(dist).to_variant(),
                    sets,
                ],
            )
            .try_to::<Gd<Object>>()
        else {
            return out;
        };
        let mut out = out;
        if hit.call("ok", &[]).booleanize() {
            out.set("position", &hit.get("point"));
        }
        out
    }
}

impl GSSimZzBallistics {
    fn fly(&self, now_tick: f64) {
        let Some(mut host) = self.host.clone() else {
            return;
        };
        if let Some(mut bridge) = part(&host, "bridge") {
            let Ok(mut bullets) = bridge.get("bullets").try_to::<Gd<Object>>() else {
                return;
            };
            if count(&mut bullets) > 0 {
                if !self.traced.replace(true) {
                    host.call("_trace", &[bullets.to_variant()]);
                }
                bridge.call("tick", &[now_tick.to_variant()]);
            }
        } else if let Some(mut bullets) = part(&host, "mirrors")
            && count(&mut bullets) > 0
        {
            if let Some(mut world) = part(&host, "_world") {
                world.set("combat", &host.get("combat"));
            }
            bullets.call("step", &[now_tick.to_variant()]);
        }
    }
}
