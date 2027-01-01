//! `GSSimZzBallistics`: Zombie Zone's per-shot and per-tick bullet hooks, a child of its `zz_ballistics.gd` node
//! (the host). The authority's flight is stepped by the game; a client steps its mirrors of the server's bullets
//! here. The bullets themselves are gs-weapon's (`bridge`, `mirrors` on the host).
//!
//! What a shot touches on the game (toys, impact marks) is told at once for a hitscan shot and, for a flown one, when
//! each of its bullets hits or runs out.

use crate::stock::Stock;
use crate::zz_bullet_wire::{self, Spawned};
use crate::zz_shot_hits::{self, Fired};
use godot::classes::{INode, Node, Node3D};
use godot::prelude::*;
use gs_sim_zombie::hands::Mirrors;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

/// An override hook: a game that declares `_shoot_toys(shot: GSShot)` is asked instead of the stock push, which it can
/// still run as `ballistics.native.shoot_toys(self, shot)`.
static HOST: Stock = Stock::new("zz_ballistics.gd", &["_trace", "_build_mirrors"]);
static GAME: Stock = Stock::new("zz_game.gd", &["_shoot_toys"]);

/// The straight path a flown bullet of `shot` took, as a shot of its own for the hook.
fn leg_shot(shot: &Gd<Object>, leg: &Fired) -> Option<Variant> {
    let mut script = shot.get_script()?;
    let made = script.call("new", &[]);
    let mut out = made.try_to::<Gd<Object>>().ok()?;
    out.set("origin", &leg.origin.to_variant());
    out.set("direction", &leg.directions.first()?.to_variant());
    out.set("max_range", &leg.max_range.to_variant());
    out.set("damage", &leg.damage.to_variant());
    out.set("weapon_id", &leg.weapon_id);
    out.set("attacker", &shot.get("attacker"));
    Some(made)
}

#[derive(GodotClass)]
#[class(base = Node)]
pub struct GSSimZzBallistics {
    base: Base<Node>,
    pub(crate) host: Option<Gd<Node>>,
    tick_rate: i64,
    // Cells, since a bullet step fires signals and casts that come back in here.
    traced: Cell<bool>,
    mirrors: RefCell<Mirrors>,
    /// The shot being resolved and whether any of its bullets took off.
    firing: RefCell<Option<Variant>>,
    flew: Cell<bool>,
    /// Bullet id -> its shot and direction.
    flying: RefCell<HashMap<i64, (Variant, Vector3)>>,
    /// The net bridge the server's bullets are told on, the event kind and the positions' extent.
    pub(crate) wire: RefCell<Option<(Gd<Node>, i64, f64)>>,
}

fn part(host: &Gd<Node>, name: &str) -> Option<Gd<Object>> {
    host.get(name).try_to().ok()
}

fn point(of: &Gd<Object>, name: &str) -> Vector3 {
    of.get(name).try_to().unwrap_or_default()
}

fn count(of: &mut Gd<Object>) -> i64 {
    #[cfg(feature = "weapon")]
    return crate::gs_weapon::bullet_bridge::count(of);
    #[cfg(not(feature = "weapon"))]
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
            firing: RefCell::default(),
            flew: Cell::default(),
            flying: RefCell::default(),
            wire: RefCell::default(),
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

    #[func]
    fn build_mirrors(mut host: Gd<Node>) {
        crate::calls::hit("GSSimZzBallistics.build_mirrors");
        build_mirrors(&mut host)
    }
    #[func]
    fn trace(mut host: Gd<Node>, bullets: Gd<Object>) {
        crate::calls::hit("GSSimZzBallistics.trace");
        let _entered = crate::stock::entered(&host, "_trace");
        trace(&mut host, &bullets)
    }

    /// One tick of the flight: the authority's bullets, or a client's mirrors.
    #[func]
    pub(crate) fn step(&self, now_tick: f64) {
        crate::calls::hit("GSSimZzBallistics.step");
        self.fly(now_tick);
    }

    /// `GSCombatManager.resolve_shot` with the shot's bullets flown when `def` has flight data. A hitscan shot's toys
    /// are pushed and its marks told on `game` at once; a flown one's as its bullets land.
    #[func]
    pub(crate) fn resolve_shot(
        &self,
        mut game: Gd<Node>,
        shot: Variant,
        def: Option<Gd<Object>>,
    ) -> Variant {
        crate::calls::hit("GSSimZzBallistics.resolve_shot");
        let Some(host) = self.host.as_ref() else {
            return shot;
        };
        self.flew.set(false);
        let resolved = if let Some(mut bridge) = part(host, "bridge") {
            let tuning = def.map_or_else(Variant::nil, |d| d.get("tuning"));
            self.firing.replace(Some(shot.clone()));
            #[cfg(feature = "weapon")]
            let resolved = if let Ok(round) = shot.try_to::<Gd<Object>>() {
                crate::gs_weapon::bullet_bridge::resolve_shot(
                    &mut bridge,
                    round,
                    tuning.try_to().ok(),
                    -1.0,
                )
                .to_variant()
            } else {
                shot.clone()
            };
            #[cfg(not(feature = "weapon"))]
            let resolved = bridge.call("resolve_shot", &[shot.clone(), tuning]);
            self.firing.replace(None);
            resolved
        } else {
            match part(host, "combat") {
                #[cfg(feature = "weapon")]
                Some(combat) => {
                    if let Ok(round) = shot.try_to::<Gd<Object>>() {
                        crate::gs_weapon::bullet_bridge::resolve_combat(combat, round, -1.0)
                            .to_variant()
                    } else {
                        shot.clone()
                    }
                }
                #[cfg(not(feature = "weapon"))]
                Some(mut combat) => combat.call("resolve_shot", std::slice::from_ref(&shot)),
                None => shot.clone(),
            }
        };
        if !self.flew.get()
            && let Ok(shot) = shot.try_to::<Gd<Object>>()
        {
            if GAME.own(&game) == 0 {
                zz_shot_hits::shoot_toys(&mut game, &zz_shot_hits::fired(&shot));
            } else {
                game.call("_shoot_toys", &[shot.to_variant()]);
            }
            zz_shot_hits::mark_shot(&mut game, &shot);
        }
        resolved
    }

    /// The bridge's `bullet_spawned`.
    #[func]
    fn on_spawned(
        &self,
        id: i64,
        _owner: Variant,
        _weapon: Variant,
        _origin: Variant,
        velocity: Vector3,
    ) {
        crate::calls::hit("GSSimZzBallistics.on_spawned");
        if let Some(shot) = self.firing.borrow().clone() {
            self.flew.set(true);
            self.flying
                .borrow_mut()
                .insert(id, (shot, velocity.normalized_or_zero()));
        }
    }

    /// The bullets' `hit`, connected after the bridge's own handler so the damage is dealt first.
    #[func]
    fn on_hit(
        &self,
        id: i64,
        _owner: Variant,
        info: VarDictionary,
        _distance: Variant,
        mult: Variant,
        _tuning: Variant,
    ) {
        crate::calls::hit("GSSimZzBallistics.on_hit");
        let Some((shot, along)) = self.flying.borrow_mut().remove(&id) else {
            return;
        };
        let Ok(shot) = shot.try_to::<Gd<Object>>() else {
            return;
        };
        let end = info
            .get("position")
            .and_then(|p| p.try_to().ok())
            .unwrap_or_else(|| point(&shot, "origin"));
        // Only a blocked hit (a wall) has a face to mark. A physics prop takes the bullet itself, and wears no mark: it
        // moves on.
        let wall = info
            .get("trace")
            .and_then(|t| t.try_to::<Gd<Object>>().ok())
            .filter(|t| t.get("blocked").booleanize());
        let normal = match wall {
            Some(t) if self.shoot_prop(&t, &shot, end, along, &mult) => Vector3::ZERO,
            Some(t) => point(&t, "normal"),
            None => Vector3::ZERO,
        };
        self.land(&shot, end, normal);
    }

    /// The bullets' `expired`.
    #[func]
    fn on_expired(&self, id: i64) {
        crate::calls::hit("GSSimZzBallistics.on_expired");
        let Some((shot, along)) = self.flying.borrow_mut().remove(&id) else {
            return;
        };
        if let Ok(shot) = shot.try_to::<Gd<Object>>() {
            let range: f64 = shot.get("max_range").try_to().unwrap_or_default();
            let end = point(&shot, "origin") + along * range as f32;
            self.land(&shot, end, Vector3::ZERO);
        }
    }

    /// Client: a bullet the server announced flies the same path here, for its tracer.
    #[func]
    pub(crate) fn mirror(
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
        let tuning = crate::gs_weapon::inventory::catalogue_def(&mut catalogue, &weapon_id)
            .map_or_else(Variant::nil, |d| d.get("tuning"));
        if tuning.is_nil() {
            return;
        }
        if part(&host, "mirrors").is_none() {
            if !HOST.extends(&host) || HOST.own(&host) & 2 != 0 {
                host.call("_build_mirrors", &[]);
            } else {
                build_mirrors(&mut host)
            }
        }
        let Some(mut bullets) = part(&host, "mirrors") else {
            return;
        };
        bullets.set("rules", &host.get("rules"));
        #[cfg(feature = "weapon")]
        let id = crate::gs_weapon::bullet_bridge::spawn(
            &mut bullets,
            owner_id,
            origin,
            velocity,
            &tuning.to(),
            0.0,
        );
        #[cfg(not(feature = "weapon"))]
        let id: i64 = bullets
            .call("spawn", vslice![owner_id, origin, velocity, tuning])
            .try_to()
            .unwrap_or_default();
        if id > 0 {
            self.mirrors.borrow_mut().link(server_id, id);
        }
    }

    /// Client: the server ended bullet `server_id`.
    #[func]
    pub(crate) fn end_mirror(&self, server_id: i64) {
        crate::calls::hit("GSSimZzBallistics.end_mirror");
        let Some(mirror) = self.mirrors.borrow_mut().unlink_server(server_id) else {
            return;
        };
        if let Some(mut bullets) = self.host.as_ref().and_then(|h| part(h, "mirrors")) {
            #[cfg(feature = "weapon")]
            crate::gs_weapon::bullet_bridge::remove(&mut bullets, mirror);
            #[cfg(not(feature = "weapon"))]
            bullets.call("despawn", vslice![mirror]);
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
        self.flying.borrow_mut().clear();
    }

    #[func]
    fn send_spawned(
        &self,
        id: i64,
        owner: i64,
        weapon: StringName,
        origin: Vector3,
        velocity: Vector3,
    ) {
        crate::calls::hit("GSSimZzBallistics.send_spawned");
        let Some(extent) = self.wire.borrow().as_ref().map(|w| w.2) else {
            return;
        };
        let bullet = Spawned {
            id,
            owner,
            weapon: weapon.to_string(),
            origin,
            velocity,
        };
        self.tell(zz_bullet_wire::write_spawned(&bullet, extent));
    }

    #[func]
    fn send_ended(&self, id: i64) {
        crate::calls::hit("GSSimZzBallistics.send_ended");
        self.tell(zz_bullet_wire::write_ended(id));
    }

    #[func]
    fn send_hit(
        &self,
        id: i64,
        _owner: Variant,
        _info: Variant,
        _distance: Variant,
        _mult: Variant,
        _tuning: Variant,
    ) {
        crate::calls::hit("GSSimZzBallistics.send_hit");
        self.send_ended(id);
    }

    /// A shot against the crates, toys and supports, as `resolve_shot` puts a hitscan one.
    #[func]
    fn shoot_toys(&self, mut game: Gd<Node>, shot: Gd<Object>) {
        crate::calls::hit("GSSimZzBallistics.shoot_toys");
        zz_shot_hits::shoot_toys(&mut game, &zz_shot_hits::fired(&shot));
    }

    /// The first map toy along `direction`, pushed. Its index, or -1.
    #[func]
    fn push_toy(&self, mut game: Gd<Node>, shot: Gd<Object>, direction: Vector3) -> i64 {
        crate::calls::hit("GSSimZzBallistics.push_toy");
        let Some(mut toys) = game
            .get("map")
            .try_to::<Gd<Object>>()
            .ok()
            .and_then(|m| m.get("toys").try_to::<Gd<Object>>().ok())
        else {
            return -1;
        };
        let fired = zz_shot_hits::fired(&shot);
        zz_shot_hits::push_toy(&mut game, &mut toys, &fired, direction)
    }

    /// The first loot crate along `direction`, pushed. Its loot id, or -1.
    #[func]
    fn crate_shoot(
        &self,
        mut game: Gd<Node>,
        origin: Vector3,
        direction: Vector3,
        reach: f64,
        damage: f64,
    ) -> i64 {
        crate::calls::hit("GSSimZzBallistics.crate_shoot");
        let Ok(mut crates) = game.get("crates").try_to::<Gd<Object>>() else {
            return -1;
        };
        zz_shot_hits::crate_shoot(
            &mut game,
            &mut crates,
            origin,
            direction,
            reach,
            damage,
        )
    }

    /// `[[point, normal], ...]`: where a resolved shot left its marks, its pellets' stops re-cast on `mask`.
    #[func]
    fn collect_marks(&self, shot: Gd<Object>, at: Gd<Node3D>, mask: i64) -> VarArray {
        crate::calls::hit("GSSimZzBallistics.collect_marks");
        let space = at.get_world_3d().and_then(|w| w.get_direct_space_state());
        zz_shot_hits::collect(&shot, space, mask as u32)
    }

    /// `shot_marked` for a resolved shot, on the server with someone listening.
    #[func]
    fn mark_shot(&self, mut game: Gd<Node>, shot: Gd<Object>) {
        crate::calls::hit("GSSimZzBallistics.mark_shot");
        zz_shot_hits::mark_shot(&mut game, &shot);
    }

    /// The mirrors' `cast_fn` where gs-weapon has no native bullet world.
    #[func]
    pub(crate) fn mirror_cast(&self, from: Vector3, to: Vector3, owner_id: i64) -> VarDictionary {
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
        #[cfg(feature = "weapon")]
        {
            let mut out = out;
            if let Some(hit) = crate::gs_combat::resolve::bullets::knife(
                &mut combat,
                from,
                offset / dist,
                f64::from(dist),
                owner_id,
                true,
            ) {
                out.set("position", &hit.get("point"));
            }
            out
        }
        #[cfg(not(feature = "weapon"))]
        {
            let shooter = crate::gs_combat::hitboxes_of(&mut combat, owner_id);
            let Ok(mut trace) = combat.get("trace").try_to::<Gd<Object>>() else {
                return out;
            };
            let mut skip = VarArray::new();
            if !shooter.is_nil() {
                skip.push(&shooter)
            }
            trace.set("exclude", &skip.to_variant());
            let sets = crate::gs_combat::hitbox_sets(&mut combat);
            let Ok(mut hit) = trace
                .call("ray", vslice![from, offset / dist, f64::from(dist), sets])
                .try_to::<Gd<Object>>()
            else {
                return out;
            };
            let mut out = out;
            if hit.call("ok", &[]).booleanize() {
                out.set("position", &hit.get("point"))
            }
            out
        }
    }
}

fn trace(host: &mut Gd<Node>, bullets: &Gd<Object>) {
    if !HOST.extends(host) || HOST.own(host) & 1 != 0 {
        host.call("_trace", vslice![*bullets]);
        return;
    }
    #[cfg(feature = "present")]
    {
        let os = godot::classes::Os::singleton();
        if godot::classes::DisplayServer::singleton().get_name() == "headless"
            || os.get_thread_caller_id() != os.get_main_thread_id()
        {
            return;
        }
        let Ok(mut script) = godot::tools::try_load::<godot::classes::Script>(
            "res://addons/gs_weapon/runtime/gs_weapon_tracers.gd",
        ) else {
            return;
        };
        let Ok(mut tracers) = script.call("new", &[]).try_to::<Gd<Node>>() else {
            return;
        };
        tracers.set_name("Tracers");
        host.add_child(&tracers);
        host.set("tracers", &tracers.to_variant());
        let mut bullets = bullets.clone();
        if let Ok(native) = tracers
            .get("_native")
            .try_to::<Gd<crate::ribbons::GSSimTracers>>()
        {
            let add = native.callable("segment").bind(vslice![tracers, bullets]);
            bullets.connect("tracer", &add);
        }
    }
}

fn build_mirrors(host: &mut Gd<Node>) {
    let Ok(mut script) = godot::tools::try_load::<godot::classes::Script>(
        "res://addons/gs_weapon/runtime/gs_weapon_bullets.gd",
    ) else {
        return;
    };
    let Ok(mut mirrors) = script.call("new", &[]).try_to::<Gd<Node>>() else {
        return;
    };
    let Some(native) = part(host, "native") else {
        return;
    };
    mirrors.set_name("BulletMirrors");
    mirrors.set("tick_rate", &host.get("tick_rate"));
    let cast = native.callable("mirror_cast");
    mirrors.set("cast_fn", &cast.to_variant());
    if let Ok(mut world) = godot::tools::try_load::<godot::classes::Script>(
        "res://addons/gs_weapon/runtime/gs_weapon_bullet_world.gd",
    ) {
        let made = world.call("new", &[]);
        host.set("_world", &made);
        mirrors.set("_world", &made);
        mirrors.set("_world_cast", &cast.to_variant());
    }
    mirrors.connect("expired", &native.callable("forget"));
    mirrors.connect("hit", &native.callable("forget_hit"));
    host.set("mirrors", &mirrors.to_variant());
    host.add_child(&mirrors);
    trace(host, &mirrors.clone().upcast());
}

impl GSSimZzBallistics {
    /// Hands a flown bullet that `wall` stopped to the prop it hit, on the authority. False when that is not a prop.
    fn shoot_prop(
        &self,
        wall: &Gd<Object>,
        shot: &Gd<Object>,
        end: Vector3,
        along: Vector3,
        mult: &Variant,
    ) -> bool {
        let Ok(mut prop) = wall.get("collider").try_to::<Gd<Object>>() else {
            return false;
        };
        if !prop.has_meta(zz_shot_hits::PHYS_PROP) {
            return false;
        }
        let Some(host) = self.host.as_ref().filter(|h| part(h, "bridge").is_some()) else {
            return true;
        };
        let scale: f64 = part(host, "combat")
            .and_then(|c| c.get("config").try_to::<Gd<Object>>().ok())
            .and_then(|c| c.get("damage_scale").try_to_relaxed().ok())
            .unwrap_or(1.0);
        let damage: f64 = shot.get("damage").try_to().unwrap_or_default();
        let damage = damage * scale * mult.try_to_relaxed::<f64>().unwrap_or(1.0);
        prop.call(
            "shot",
            &[
                damage.to_variant(),
                end.to_variant(),
                along.to_variant(),
                shot.get("attacker"),
            ],
        );
        true
    }
    /// A flown bullet's end: the toys along its straight path from the muzzle, and the mark on a face.
    fn land(&self, shot: &Gd<Object>, end: Vector3, normal: Vector3) {
        let Some(mut game) = self
            .host
            .as_ref()
            .and_then(|h| h.get("game").try_to::<Gd<Node>>().ok())
        else {
            return;
        };
        let origin = point(shot, "origin");
        let leg = Fired {
            origin,
            directions: vec![(end - origin).normalized_or_zero()],
            max_range: f64::from(origin.distance_to(end)) + 0.05,
            damage: shot.get("damage").try_to().unwrap_or_default(),
            weapon_id: shot.get("weapon_id"),
        };
        if GAME.own(&game) == 0 {
            zz_shot_hits::shoot_toys(&mut game, &leg);
        } else if let Some(leg) = leg_shot(shot, &leg) {
            game.call("_shoot_toys", &[leg]);
        }
        zz_shot_hits::mark_face(&mut game, end, normal);
    }

    pub(crate) fn tell(&self, body: Vec<u8>) {
        let Some((mut net, kind, _)) = self.wire.borrow().clone() else {
            return;
        };
        net.call(
            "_broadcast",
            &[
                kind.to_variant(),
                PackedByteArray::from(body.as_slice()).to_variant(),
            ],
        );
    }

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
                    trace(&mut host, &bullets);
                }
                #[cfg(feature = "weapon")]
                crate::gs_weapon::bullet_bridge::tick(&mut bridge, now_tick as i64);
                #[cfg(not(feature = "weapon"))]
                bridge.call("tick", vslice![now_tick]);
            }
        } else if let Some(mut bullets) = part(&host, "mirrors")
            && count(&mut bullets) > 0
        {
            if let Some(mut world) = part(&host, "_world") {
                world.set("combat", &host.get("combat"));
            }
            #[cfg(feature = "weapon")]
            crate::gs_weapon::bullet_bridge::fly(&mut bullets, now_tick);
            #[cfg(not(feature = "weapon"))]
            bullets.call("step", vslice![now_tick]);
        }
    }
}
