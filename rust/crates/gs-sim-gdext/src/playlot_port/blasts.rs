//! `GSSimPlaylotProjectiles`, the native half of `playlot_projectiles.gd`: launching, a client's predicted throws, what a
//! blast hurts and shoves, who hears it, and how a projectile and its flash are drawn. The flight itself is `flight.rs`.
//!
//! The script keeps the settings (`authority`, `game`, `catalogue`, `rules`, `effects`, `_boards`) and the signals.

use std::collections::HashMap;

use godot::builtin::AnyArray;
use godot::classes::base_material_3d::{ShadingMode, Transparency};
use godot::classes::geometry_instance_3d::ShadowCastingSetting;
use godot::classes::{
    MeshInstance3D, Node3D, PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D,
    PhysicsShapeQueryParameters3D, RigidBody3D, SphereMesh, SphereShape3D, StandardMaterial3D,
    StaticBody3D,
};
use godot::prelude::*;

use super::{child, flag, number, object, vector};
use crate::gs_fx::lights::GSSimFxMeshPool;
use crate::gs_weapon::grenade::GSSimGrenade;
use crate::gs_weapon::grenade_effects::blast_seen;
use crate::stock::Stock;

type Obj = Gd<Object>;

static PLAYER: Stock = Stock::new("playlot_player.gd", &[]);

/// `GSNpcAiSounds.Kind`.
const COMBAT: i64 = 2;
const DANGER: i64 = 3;

const DANGER_SECONDS: f64 = 0.25;
/// How far away an NPC notices a projectile, and how much further than the splash it keeps away: one that stops exactly
/// at the splash edge is in it a tick later.
const DANGER_HEARD: f64 = 25.0;
const DANGER_MARGIN: f64 = 1.5;
/// How far a detonation is heard.
const BLAST_HEARD: f64 = 50.0;
/// Push on a loose prop per point of splash damage. More than a bullet's: it should throw the crate it went off under.
const BLAST_IMPULSE: f64 = 1.2;
/// Things one blast can reach; past this in a crowded sandbox they are ignored.
const BLAST_MAX_RESULTS: i32 = 64;

const BODY_COLOUR: Color = Color::from_rgb(0.22, 0.26, 0.2);
const FLASH_COLOUR: Color = Color::from_rgb(1.0, 0.62, 0.2);

/// One projectile, mid-air, rolling, or stuck to something.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPlaylotFlying {
    #[var]
    pub(super) serial: i64,
    #[var]
    pub(super) spawn: Option<Obj>,
    #[var]
    pub(super) position: Vector3,
    #[var]
    pub(super) velocity: Vector3,
    #[var]
    pub(super) age_ticks: i64,
    /// A candidate id: a player (`u3`), an armed NPC, or empty.
    #[var]
    pub(super) owner_id: StringName,
    /// The thrower's body, ignored for the first few ticks.
    #[var]
    #[init(val = Rid::Invalid)]
    pub(super) owner_rid: Rid,
    #[var]
    pub(super) sticks: bool,
    #[var]
    pub(super) resting: bool,
    /// The body it rides, which may be freed under it.
    #[var]
    pub(super) stuck_to: Variant,
    #[var]
    pub(super) stuck_offset: Vector3,
    /// Set while `stuck_to` carries it, so a freed one is told apart from none.
    #[var]
    pub(super) rides: bool,
    /// Null for a rocket: it flies straight and goes off on the first thing it meets.
    #[var]
    pub(super) grenade: Option<Obj>,
    /// The grenade's count, 0 for a rocket.
    #[var]
    pub(super) bounces: i64,
    #[var]
    pub(super) view: Variant,
}

impl GSSimPlaylotFlying {
    fn undraw(&mut self) {
        if let Some(mut view) = object(&self.view).and_then(|v| v.try_cast::<Node3D>().ok()) {
            view.queue_free();
        }
        self.view = Variant::nil();
    }
}

type Flying = Gd<GSSimPlaylotFlying>;

/// One detonation's flash while it grows and fades.
pub(super) struct Flash {
    pub(super) node: Gd<MeshInstance3D>,
    pub(super) material: Gd<StandardMaterial3D>,
    pub(super) age: f64,
    pub(super) radius: f64,
    /// From the pool: given back there, never freed.
    pooled: bool,
}

/// The reused flash spheres (`cl_fx_pool`), built on the first flash.
struct FlashPool {
    root: Gd<Node3D>,
    pool: Gd<GSSimFxMeshPool>,
    /// Each sphere's own material: its alpha is that flash's fade.
    materials: HashMap<InstanceId, Gd<StandardMaterial3D>>,
}

#[derive(GodotClass)]
#[class(base=Node3D, init)]
pub struct GSSimPlaylotProjectiles {
    live: Array<Flying>,
    /// The thrower's own launches flown before the server said (negative serials), until it does.
    predicted: Vec<Flying>,
    #[init(val = -1)]
    next_predicted: i64,
    #[init(val = 1)]
    next_serial: i64,
    pub(super) flashes: Vec<Flash>,
    pool: Option<FlashPool>,
    sphere: Option<Gd<SphereMesh>>,
    /// serial -> `{fx, seconds}` of a smoke or fire that went off, until the bridge sends it.
    told: HashMap<i64, VarDictionary>,
    query: Option<Gd<PhysicsRayQueryParameters3D>>,
    base: Base<Node3D>,
}

impl GSSimPlaylotProjectiles {
    pub(super) fn rows(&self) -> Vec<Flying> {
        self.live.iter_shared().collect()
    }

    pub(super) fn ray(&mut self) -> Gd<PhysicsRayQueryParameters3D> {
        self.query
            .get_or_insert_with(PhysicsRayQueryParameters3D::new_gd)
            .clone()
    }

    /// Takes `row` out of the air without a blast.
    pub(super) fn forget(&mut self, row: &Flying) {
        row.clone().bind_mut().undraw();
        self.live.erase(row);
    }

    /// Drops the predicted throws the server never confirmed within `limit` ticks, or that are gone.
    pub(super) fn drop_stale(&mut self, limit: i64) {
        for index in (0..self.predicted.len()).rev() {
            let row = self.predicted[index].clone();
            let old = row.bind().age_ticks > limit;
            if old || !self.live.contains(&row) {
                self.forget(&row);
                self.predicted.remove(index);
            }
        }
    }

    pub(super) fn retire(&mut self, mut flash: Flash) {
        if !flash.node.is_instance_valid() {
            return;
        }
        match self.pool.as_mut().filter(|_| flash.pooled) {
            Some(held) => held.pool.bind_mut().release(flash.node.to_variant(), -1),
            None => flash.node.queue_free(),
        }
    }
}

#[godot_api]
impl GSSimPlaylotProjectiles {
    /// One tick: fly, bounce, stick, detonate what is due, and announce the danger.
    #[func(gd_self)]
    fn tick(this: Gd<Self>, delta: f64) {
        crate::calls::hit("GSSimPlaylotProjectiles.tick");
        super::flight::turn(this.upcast(), delta);
    }

    /// Puts one projectile in the air. `serial` 0 allocates one, which is what the authority does; a client passes the
    /// server's.
    #[func(gd_self)]
    fn launch(
        this: Gd<Self>,
        spawn: Obj,
        owner_id: StringName,
        #[opt(default=Variant::nil())] owner_rid: Variant,
        #[opt(default = 0)] serial: i64,
    ) -> Flying {
        crate::calls::hit("GSSimPlaylotProjectiles.launch");
        launch(&this, spawn, owner_id, rid(&owner_rid), serial)
    }

    /// Takes every spawn of a weapon's outcome, thrown by `owner_id` from the body `owner_rid`. A spawn's fuse and life
    /// arrive in this server's ticks (gs-weapon scales them), so they are flown as given.
    #[func(gd_self)]
    fn launch_all(this: Gd<Self>, spawns: AnyArray, owner_id: StringName, owner_rid: Rid) -> i64 {
        crate::calls::hit("GSSimPlaylotProjectiles.launch_all");
        for spawn in spawns.iter_shared().filter_map(|spawn| object(&spawn)) {
            launch(&this, spawn, owner_id.clone(), owner_rid, 0);
        }
        spawns.len() as i64
    }

    /// A client flies its own throws now rather than after the round trip. `launch_told` adopts them.
    #[func(gd_self)]
    fn predict_all(
        this: Gd<Self>,
        spawns: AnyArray,
        owner_id: StringName,
        owner_rid: Rid,
    ) -> i64 {
        crate::calls::hit("GSSimPlaylotProjectiles.predict_all");
        for spawn in spawns.iter_shared().filter_map(|spawn| object(&spawn)) {
            let mut row = launch(&this, spawn, owner_id.clone(), owner_rid, 0);
            let mut held = this.clone();
            let mut layer = held.bind_mut();
            row.bind_mut().serial = layer.next_predicted;
            layer.next_predicted -= 1;
            layer.predicted.push(row);
        }
        spawns.len() as i64
    }

    /// The server's launch on a client. `mine` adopts the thrower's predicted copy of the same spawn (taking the
    /// server's serial) instead of flying a second one.
    #[func(gd_self)]
    pub(crate) fn launch_told(
        mut this: Gd<Self>,
        spawn: Obj,
        owner_id: StringName,
        serial: i64,
        mine: bool,
    ) -> Flying {
        crate::calls::hit("GSSimPlaylotProjectiles.launch_told");
        if mine {
            let id = spawn.get("id");
            let mut layer = this.bind_mut();
            let found = layer.predicted.iter().position(|p| {
                layer.live.contains(p) && p.bind().spawn.as_ref().is_some_and(|s| s.get("id") == id)
            });
            if let Some(index) = found {
                let mut row = layer.predicted.remove(index);
                row.bind_mut().serial = serial;
                return row;
            }
        }
        launch(&this, spawn, owner_id, Rid::Invalid, serial)
    }

    #[func]
    fn live_count(&self) -> i64 {
        crate::calls::hit("GSSimPlaylotProjectiles.live_count");
        self.live.len() as i64
    }

    /// Everything in the air or on the ground.
    #[func]
    fn flying(&self) -> Array<Flying> {
        crate::calls::hit("GSSimPlaylotProjectiles.flying");
        self.live.clone()
    }

    #[func]
    fn resting_count(&self) -> i64 {
        crate::calls::hit("GSSimPlaylotProjectiles.resting_count");
        self.live.iter_shared().filter(|f| f.bind().resting).count() as i64
    }

    /// Each live projectile as a launch a joining client can fly on from where it is now: `{serial, spawn, owner_id,
    /// sticks}`, with the fuse and life left rather than the ones it left the hand with.
    #[func(gd_self)]
    pub(crate) fn join_launches(this: Gd<Self>) -> Array<VarDictionary> {
        crate::calls::hit("GSSimPlaylotProjectiles.join_launches");
        let host: Obj = this.clone().upcast();
        let mut out = Array::new();
        for row in this.bind().rows() {
            let row = row.bind();
            let (Some(from), Some(mut spawn)) = (row.spawn.as_ref(), made(&host, "WeaponSpawn"))
            else {
                continue;
            };
            for name in ["id", "gravity_scale", "radius", "splash_radius"] {
                spawn.set(name, &from.get(name));
            }
            spawn.set("origin", &row.position.to_variant());
            spawn.set("velocity", &row.velocity.to_variant());
            let fuse = row.grenade.as_ref().map_or(0, |g| int(g, "fuse").max(0));
            spawn.set("fuse_ticks", &fuse.to_variant());
            let life = (int(from, "life_ticks") - row.age_ticks).max(1);
            spawn.set("life_ticks", &life.to_variant());
            let mut told = VarDictionary::new();
            told.set("serial", row.serial);
            told.set("spawn", &spawn.to_variant());
            told.set("owner_id", &row.owner_id.to_variant());
            told.set("sticks", row.sticks);
            out.push(&told);
        }
        out
    }

    /// Takes everything out of the air without detonating any of it, for a map change.
    #[func(gd_self)]
    fn clear(mut this: Gd<Self>) {
        crate::calls::hit("GSSimPlaylotProjectiles.clear");
        {
            let mut layer = this.bind_mut();
            for mut row in layer.rows() {
                row.bind_mut().undraw();
            }
            layer.live.clear();
            layer.predicted.clear();
            layer.told.clear();
        }
        if let Some(mut effects) = child(&this.upcast(), "effects") {
            effects.call("clear", &[]);
        }
    }

    /// A client's half of a detonation: the server said `serial` went off at `at`. The local copy goes and the flash is
    /// drawn where the server put it. `fx` is `GSUtilityZones.Fx` plus one, so 0 is a blast that leaves nothing.
    #[func(gd_self)]
    pub(crate) fn detonate_remote(
        mut this: Gd<Self>,
        serial: i64,
        at: Vector3,
        radius: f64,
        #[opt(default = 0)] fx: i64,
        #[opt(default = 0.0)] seconds: f64,
    ) {
        crate::calls::hit("GSSimPlaylotProjectiles.detonate_remote");
        {
            let mut layer = this.bind_mut();
            let gone = layer
                .rows()
                .into_iter()
                .rev()
                .find(|row| row.bind().serial == serial);
            if let Some(row) = gone {
                layer.forget(&row);
            }
        }
        flash(&this, at, radius);
        if fx > 0 {
            let info = utility(fx - 1, at, radius, seconds);
            this.emit_signal("utility", &[info.to_variant()]);
        }
        this.emit_signal(
            "detonated",
            &[serial.to_variant(), at.to_variant(), radius.to_variant()],
        );
    }

    /// The server said this client was blinded for `seconds`. Only ever the local player.
    #[func(gd_self)]
    pub(crate) fn blind_remote(
        mut this: Gd<Self>,
        seconds: f64,
        #[opt(default = 1.0)] strength: f64,
    ) {
        crate::calls::hit("GSSimPlaylotProjectiles.blind_remote");
        // GSUtilityZones.Fx.BLIND
        let mut info = utility(2, Vector3::ZERO, 0.0, seconds);
        info.set("strength", strength);
        this.emit_signal("utility", &[info.to_variant()]);
    }

    /// What `serial`'s smoke or fire told, once: `{fx, seconds}` with fx as on the wire, else empty.
    #[func]
    pub(crate) fn take_told(&mut self, serial: i64) -> VarDictionary {
        crate::calls::hit("GSSimPlaylotProjectiles.take_told");
        self.told.remove(&serial).unwrap_or_default()
    }

    /// What a blast can reach: bodies that are not the map, and not a toy, which is the toy box's.
    #[func(gd_self)]
    fn colliders_in(this: Gd<Self>, at: Vector3, radius: f64) -> VarArray {
        crate::calls::hit("GSSimPlaylotProjectiles.colliders_in");
        reached(&this, at, radius)
            .iter()
            .map(|body| body.to_variant())
            .collect()
    }

    /// Damage to `body` from `owner_id`: an armed NPC takes it, a player takes it through the arena, a breakable prop
    /// takes it as a prop. `at` is the blast centre, when there is one.
    #[func(gd_self)]
    fn hurt(
        this: Gd<Self>,
        body: Gd<Node3D>,
        damage: f64,
        owner_id: StringName,
        distance: f64,
        #[opt(default=Variant::nil())] at: Variant,
    ) {
        crate::calls::hit("GSSimPlaylotProjectiles.hurt");
        let game = child(&this.upcast(), "game");
        hurt(
            game.as_ref(),
            &body,
            damage,
            &owner_id,
            distance,
            at.try_to::<Vector3>().ok(),
        );
    }

    /// Spheres the flash pool has built (in use or idle); 0 before the first pooled flash.
    #[func]
    fn flash_pool_built(&self) -> i64 {
        crate::calls::hit("GSSimPlaylotProjectiles.flash_pool_built");
        self.pool
            .as_ref()
            .map_or(0, |held| held.pool.bind().built())
    }

    #[func]
    fn flashes_live(&self) -> i64 {
        crate::calls::hit("GSSimPlaylotProjectiles.flashes_live");
        self.flashes.len() as i64
    }
}

fn int(of: &Obj, name: &str) -> i64 {
    of.get(name).try_to::<i64>().unwrap_or(0)
}

fn real(of: &Obj, name: &str) -> f64 {
    number(&of.get(name)).unwrap_or(0.0)
}

fn rid(value: &Variant) -> Rid {
    value.try_to::<Rid>().unwrap_or(Rid::Invalid)
}

/// The script the layer names `name` in its constants.
fn class(host: &Obj, name: &str) -> Option<Obj> {
    let constants = host.get_script()?.get_script_constant_map();
    object(&constants.get(name)?)
}

/// A new object of the class the layer names `name`.
fn made(host: &Obj, name: &str) -> Option<Obj> {
    object(&class(host, name)?.call("new", &[]))
}

/// The live world's space, or none while the layer is out of the tree.
pub(super) fn space(
    layer: &Gd<GSSimPlaylotProjectiles>,
) -> Option<Gd<PhysicsDirectSpaceState3D>> {
    if !layer.is_inside_tree() {
        return None;
    }
    layer.get_world_3d()?.get_direct_space_state()
}

/// The weapon definition behind `spawn`, from this game's catalogue or a pack's.
fn def_of(host: &Obj, spawn: &Obj) -> Option<Obj> {
    let id = spawn.get("id");
    child(host, "catalogue")
        .and_then(|mut catalogue| object(&catalogue.call("get_def", std::slice::from_ref(&id))))
        .or_else(|| object(&class(host, "PlaylotZee")?.call("pack_def", &[id])))
}

fn params_of(def: &Obj) -> VarDictionary {
    def.get("params").try_to().unwrap_or_default()
}

fn sticks(spawn: &Obj, def: Option<&Obj>) -> bool {
    let meta = spawn
        .get("meta")
        .try_to::<VarDictionary>()
        .unwrap_or_default();
    match meta.get("sticks") {
        Some(own) => own.booleanize(),
        None => def.is_some_and(|def| {
            params_of(def)
                .get("sticks")
                .is_some_and(|v| v.booleanize())
        }),
    }
}

/// The fused one behind `spawn`. No definition is a plain frag, which is what an empty one describes.
fn grenade(host: &Obj, spawn: &Obj, def: Option<&Obj>) -> Option<Obj> {
    let def = def.cloned().or_else(|| made(host, "WeaponDef"))?;
    Some(GSSimGrenade::from_spawn(
        class(host, "Grenade")?,
        spawn.clone(),
        def,
        child(host, "rules")?,
    ))
}

fn launch(
    layer: &Gd<GSSimPlaylotProjectiles>,
    spawn: Obj,
    owner_id: StringName,
    owner_rid: Rid,
    serial: i64,
) -> Flying {
    let host: Obj = layer.clone().upcast();
    let def = def_of(&host, &spawn);
    let sticks = sticks(&spawn, def.as_ref());
    let velocity = vector(&spawn, "velocity");
    let fused = int(&spawn, "fuse_ticks") > 0 || velocity == Vector3::ZERO;
    let mut grenade = if fused {
        grenade(&host, &spawn, def.as_ref())
    } else {
        None
    };
    if let Some(g) = grenade.as_mut() {
        g.set("sticks", &sticks.to_variant());
    }

    let mut row = GSSimPlaylotFlying::new_gd();
    let mut held = layer.clone();
    {
        let mut this = held.bind_mut();
        let serial = if serial > 0 { serial } else { this.next_serial };
        this.next_serial = this.next_serial.max(serial) + 1;
        let mut f = row.bind_mut();
        f.serial = serial;
        f.position = vector(&spawn, "origin");
        f.velocity = velocity;
        f.owner_id = owner_id;
        f.owner_rid = owner_rid;
        f.sticks = sticks;
        f.grenade = grenade;
        f.spawn = Some(spawn);
    }
    held.bind_mut().live.push(&row);
    draw(&mut held, &mut row);
    held.emit_signal("launched", &[row.to_variant()]);
    row
}

fn utility(fx: i64, at: Vector3, radius: f64, seconds: f64) -> VarDictionary {
    let mut info = VarDictionary::new();
    info.set("fx", fx);
    info.set("position", at);
    info.set("radius", radius);
    info.set("seconds", seconds);
    info.set("victim", 0);
    info
}

/// The definition a blast is worked out from: the weapon's own params (`kind`, `effect_radius`) over the splash this
/// spawn carries, which is what the weapon's modifiers left of it.
fn blast_def(host: &Obj, spawn: &Obj) -> Option<Obj> {
    let mut def = made(host, "WeaponDef")?;
    def.set("id", &spawn.get("id"));
    if let Some(source) = def_of(host, spawn) {
        def.set("params", &source.get("params"));
    }
    let mut tuning = made(host, "WeaponBallistics")?;
    for name in ["splash_radius", "splash_damage"] {
        tuning.set(name, &spawn.get(name));
    }
    def.set("tuning", &tuning.to_variant());
    Some(def)
}

/// What a blast does, on the authority: who is hurt (linear falloff, nothing through cover), what is thrown, what smoke
/// or fire is left. The thrower is not spared.
pub(super) fn detonate(layer: &Gd<GSSimPlaylotProjectiles>, row: &Flying, at: Vector3) {
    let host: Obj = layer.clone().upcast();
    let (serial, owner, spawn, own) = {
        let f = row.bind();
        let Some(spawn) = f.spawn.clone() else {
            return;
        };
        (f.serial, f.owner_id.clone(), spawn, f.grenade.clone())
    };
    let Some(def) = blast_def(&host, &spawn) else {
        return;
    };
    let params = params_of(&def);
    let radius = params
        .get("effect_radius")
        .and_then(|v| number(&v))
        .unwrap_or_else(|| real(&spawn, "splash_radius"));

    if radius > 0.0
        && let Some(space) = space(layer)
    {
        let game = child(&host, "game");
        if let Some(mut g) = own.or_else(|| grenade(&host, &spawn, Some(&def))) {
            g.set("position", &at.to_variant());
            strike(layer, &space, &g, &def, game.as_ref(), &owner, at, radius);
            let kind = params
                .get("kind")
                .map(|v| v.stringify().to_string())
                .unwrap_or_default();
            if matches!(kind.as_str(), "flash" | "smoke" | "incendiary")
                && let Some(mut effects) = child(&host, "effects")
            {
                let told = effects
                    .call(
                        "detonate",
                        &[
                            g.to_variant(),
                            def.to_variant(),
                            owner.to_variant(),
                            radius.to_variant(),
                        ],
                    )
                    .try_to::<VarDictionary>()
                    .unwrap_or_default();
                if !told.is_empty() {
                    let of = |key: &str| told.get(key).and_then(|v| number(&v)).unwrap_or(0.0);
                    let mut wire = VarDictionary::new();
                    #[allow(clippy::cast_possible_truncation)] // a small enum
                    wire.set("fx", of("fx") as i64 + 1);
                    wire.set("seconds", of("seconds"));
                    layer.clone().bind_mut().told.insert(serial, wire);
                }
            }
        }
        if let Some(mut game) = game {
            // Map panes too (glass), which the shape query does not return: they are world.
            if game.has_method("hurt_panes_in") {
                game.call(
                    "hurt_panes_in",
                    &[
                        at.to_variant(),
                        radius.to_variant(),
                        spawn.get("splash_damage"),
                        owner.to_variant(),
                    ],
                );
            }
            // The map's toys by gs-props' own blast: a damage-sized impulse sends a beach ball off at a hundred m/s.
            if game.has_method("blast_toys") {
                game.call("blast_toys", &[at.to_variant(), radius.to_variant()]);
            }
        }
    }

    hear(&host, COMBAT, at, BLAST_HEARD, 0.5, &owner, -1.0);
    row.clone().bind_mut().undraw();
    flash(layer, at, radius);
    layer.clone().emit_signal(
        "detonated",
        &[serial.to_variant(), at.to_variant(), radius.to_variant()],
    );
}

/// Hurts and throws everything the blast of `g` reaches.
#[allow(clippy::too_many_arguments)]
fn strike(
    layer: &Gd<GSSimPlaylotProjectiles>,
    space: &Gd<PhysicsDirectSpaceState3D>,
    g: &Obj,
    def: &Obj,
    game: Option<&Obj>,
    owner: &StringName,
    at: Vector3,
    radius: f64,
) {
    let bodies = reached(layer, at, radius);
    let mut victims = VarArray::new();
    for (id, body) in bodies.iter().enumerate() {
        let target = centre(body);
        let mut victim = VarDictionary::new();
        victim.set("id", id as i64);
        victim.set("position", target);
        victim.set("eye", target);
        victim.set("forward", -body.get_global_basis().col_c());
        victims.push(&victim.to_variant());
    }
    let events = blast_seen(g, def, victims, |_, eye| clear_to(space, at, eye));
    for event in events.iter_shared() {
        if event
            .get("event")
            .is_none_or(|name| name.stringify() != GString::from("damage"))
        {
            continue;
        }
        let body = event
            .get("victim")
            .and_then(|v| v.try_to::<i64>().ok())
            .and_then(|index| usize::try_from(index).ok())
            .and_then(|index| bodies.get(index));
        // One the blast broke a moment ago is not there to hurt or throw.
        let Some(body) = body.filter(|body| body.is_instance_valid()) else {
            continue;
        };
        let damage = event.get("damage").and_then(|v| number(&v)).unwrap_or(0.0);
        let distance = f64::from(at.distance_to(centre(body)));
        hurt(game, body, damage, owner, distance, Some(at));
        shove(body, damage, at);
    }
}

fn reached(layer: &Gd<GSSimPlaylotProjectiles>, at: Vector3, radius: f64) -> Vec<Gd<Node3D>> {
    let mut out: Vec<Gd<Node3D>> = Vec::new();
    let Some(mut space) = space(layer) else {
        return out;
    };
    let mut sphere = SphereShape3D::new_gd();
    #[allow(clippy::cast_possible_truncation)] // a shape's width
    sphere.set_radius(radius as f32);
    let mut query = PhysicsShapeQueryParameters3D::new_gd();
    query.set_shape(&sphere);
    query.set_transform(Transform3D::new(Basis::IDENTITY, at));
    query.set_collide_with_areas(false);
    let found = space
        .intersect_shape_ex(&query)
        .max_results(BLAST_MAX_RESULTS)
        .done();
    for hit in found.iter_shared() {
        let Some(body) = hit
            .get("collider")
            .and_then(|v| object(&v))
            .and_then(|o| o.try_cast::<Node3D>().ok())
        else {
            continue;
        };
        let still = body.clone().try_cast::<StaticBody3D>().is_ok();
        let toy = body.has_meta("gs_prop_toy") && object(&body.get_meta("gs_prop_toy")).is_some();
        if !still && !toy && !out.contains(&body) {
            out.push(body);
        }
    }
    out
}

fn is_player(body: &Gd<Node3D>) -> bool {
    PLAYER.extends(body)
}

fn centre(body: &Gd<Node3D>) -> Vector3 {
    let up = if is_player(body) {
        Vector3::UP * 0.9
    } else {
        Vector3::ZERO
    };
    body.get_global_position() + up
}

/// Whether nothing static stands between the blast and `to`. Only static geometry blocks, so a blast is not stopped by
/// the prop it is about to throw.
fn clear_to(space: &Gd<PhysicsDirectSpaceState3D>, at: Vector3, to: Vector3) -> bool {
    let mut query = PhysicsRayQueryParameters3D::new_gd();
    query.set_from(at + Vector3::UP * 0.05);
    query.set_to(to);
    let found = space.clone().intersect_ray(&query);
    found
        .get("collider")
        .and_then(|v| object(&v))
        .is_none_or(|o| o.try_cast::<StaticBody3D>().is_err())
}

fn hurt(
    game: Option<&Obj>,
    body: &Gd<Node3D>,
    damage: f64,
    owner: &StringName,
    distance: f64,
    at: Option<Vector3>,
) {
    let mut target: Obj = body.clone().upcast();
    if target.has_method("take_damage") {
        target.call("take_damage", &[damage.to_variant(), owner.to_variant()]);
    } else if !hurt_monster(game, body, damage, owner, at)
        && is_player(body)
        && let Some(game) = game
        && let Ok(arena) = game.get("arena_hurt").try_to::<Callable>()
        && arena.is_valid()
    {
        let victim = StringName::from(&target.get("player_id").stringify());
        arena.call(&[
            owner.to_variant(),
            victim.to_variant(),
            damage.to_variant(),
            distance.to_variant(),
        ]);
    }

    if let Some(game) = game
        && body.is_instance_valid()
        && body.clone().try_cast::<RigidBody3D>().is_ok()
        && game.has_method("hurt_prop")
    {
        game.clone().call(
            "hurt_prop",
            &[body.to_variant(), damage.to_variant(), owner.to_variant()],
        );
    }
}

/// An addon's own monster takes it, with the way the blast pushed.
fn hurt_monster(
    game: Option<&Obj>,
    body: &Gd<Node3D>,
    damage: f64,
    owner: &StringName,
    at: Option<Vector3>,
) -> bool {
    let Some(game) = game else {
        return false;
    };
    let Some(mut addons) = child(game, "addons") else {
        return false;
    };
    let point = centre(body);
    let push = at.map_or(Vector3::ZERO, |at| unit(point - at));
    addons
        .call(
            "hurt_monster",
            &[
                game.to_variant(),
                body.to_variant(),
                damage.to_variant(),
                owner.to_variant(),
                point.to_variant(),
                push.to_variant(),
            ],
        )
        .booleanize()
}

/// GDScript's `normalized`: zero stays zero.
fn unit(v: Vector3) -> Vector3 {
    v.try_normalized().unwrap_or(Vector3::ZERO)
}

fn shove(body: &Gd<Node3D>, damage: f64, at: Vector3) {
    if !body.is_instance_valid() || body.is_queued_for_deletion() {
        return;
    }
    let Ok(mut rigid) = body.clone().try_cast::<RigidBody3D>() else {
        return;
    };
    if rigid.is_freeze_enabled() {
        return;
    }
    let away = centre(body) - at;
    let away = if f64::from(away.length_squared()) > 0.0001 {
        unit(away)
    } else {
        Vector3::UP
    };
    #[allow(clippy::cast_possible_truncation)] // a Vector3's width, one product at a time as the engine does
    let push = unit(away + Vector3::UP * 0.3) * damage as f32 * BLAST_IMPULSE as f32;
    rigid.apply_central_impulse(push);
}

/// Makes `row` a danger on every board, reaching as far as its splash plus a margin: what `flee_danger` acts on.
pub(super) fn announce_danger(layer: &Gd<GSSimPlaylotProjectiles>, row: &Flying) {
    let (at, owner, splash) = {
        let f = row.bind();
        let splash = f.spawn.as_ref().map_or(0.0, |s| real(s, "splash_radius"));
        (f.position, f.owner_id.clone(), splash)
    };
    hear(
        &layer.clone().upcast(),
        DANGER,
        at,
        DANGER_HEARD,
        DANGER_SECONDS,
        &owner,
        splash.max(1.0) + DANGER_MARGIN,
    );
}

/// A sound on every board, each stamped in the clock that board keeps.
fn hear(
    host: &Obj,
    kind: i64,
    at: Vector3,
    radius: f64,
    seconds: f64,
    owner: &StringName,
    extent: f64,
) {
    let boards = host.get("_boards").try_to::<VarArray>().unwrap_or_default();
    for entry in boards.iter_shared() {
        let Ok(entry) = entry.try_to::<VarArray>() else {
            continue;
        };
        let Some(mut board) = entry.get(0).and_then(|v| object(&v)) else {
            continue;
        };
        let now = entry
            .get(1)
            .and_then(|v| v.try_to::<Callable>().ok())
            .filter(Callable::is_valid)
            .and_then(|clock| number(&clock.call(&[])))
            .unwrap_or(0.0);
        #[cfg(feature = "npc_ai_world")]
        crate::npc_ai_world::sound(
            &mut board,
            kind,
            at,
            radius,
            now,
            seconds,
            owner.clone(),
            extent,
        );
        #[cfg(not(feature = "npc_ai_world"))]
        board.call(
            "emit",
            &[
                kind.to_variant(),
                at.to_variant(),
                radius.to_variant(),
                now.to_variant(),
                seconds.to_variant(),
                owner.to_variant(),
                extent.to_variant(),
            ],
        );
    }
}

/// A small dark sphere per projectile.
fn draw(layer: &mut Gd<GSSimPlaylotProjectiles>, row: &mut Flying) {
    let (at, wide) = {
        let f = row.bind();
        let wide = f.spawn.as_ref().map_or(0.0, |s| real(s, "radius"));
        (f.position, wide.max(0.06))
    };
    let mut material = StandardMaterial3D::new_gd();
    material.set_albedo(BODY_COLOUR);
    let mut mesh = sphere(wide, 8, 4);
    mesh.set_material(&material);
    let mut view = instance(&mesh);
    layer.add_child(&view);
    if view.is_inside_tree() {
        view.set_global_position(at);
    }
    row.bind_mut().view = view.to_variant();
}

#[allow(clippy::cast_possible_truncation)] // a mesh's width
fn sphere(radius: f64, segments: i32, rings: i32) -> Gd<SphereMesh> {
    let mut mesh = SphereMesh::new_gd();
    mesh.set_radius(radius as f32);
    mesh.set_height((radius * 2.0) as f32);
    mesh.set_radial_segments(segments);
    mesh.set_rings(rings);
    mesh
}

fn instance(mesh: &Gd<SphereMesh>) -> Gd<MeshInstance3D> {
    let mut node = MeshInstance3D::new_alloc();
    node.set_mesh(mesh);
    node.set_as_top_level(true);
    node.set_cast_shadows_setting(ShadowCastingSetting::OFF);
    node
}

fn flash_material() -> Gd<StandardMaterial3D> {
    let mut material = StandardMaterial3D::new_gd();
    material.set_shading_mode(ShadingMode::UNSHADED);
    material.set_transparency(Transparency::ALPHA);
    material.set_albedo(FLASH_COLOUR);
    material
}

/// A growing, fading sphere where something went off, from the pool while the script's `fx_pool` is on.
fn flash(layer: &Gd<GSSimPlaylotProjectiles>, at: Vector3, radius: f64) {
    if !layer.is_inside_tree() {
        return;
    }
    let mut held = layer.clone();
    let pooled = layer.get("fx_pool").booleanize();
    let small = Transform3D::new(Basis::from_scale(Vector3::ONE * 0.1), at);
    if pooled && held.bind().pool.is_none() {
        let mut root = Node3D::new_alloc();
        root.set_name("FlashPool");
        root.set_as_top_level(true);
        held.add_child(&root);
        held.bind_mut().pool = Some(FlashPool {
            root,
            pool: GSSimFxMeshPool::new_gd(),
            materials: HashMap::new(),
        });
    }

    let (node, material) = if pooled {
        let mut this = held.bind_mut();
        let mesh = this
            .sphere
            .get_or_insert_with(|| sphere(1.0, 16, 8))
            .clone();
        let Some(pool) = this.pool.as_mut() else {
            return;
        };
        let root = pool.root.clone().upcast();
        let mut node = pool
            .pool
            .bind_mut()
            .acquire(root, Some(mesh.upcast()), small, None);
        let mut material = pool
            .materials
            .entry(node.instance_id())
            .or_insert_with(flash_material)
            .clone();
        material.set_albedo(FLASH_COLOUR);
        node.set_material_override(&material);
        (node, material)
    } else {
        let mut mesh = sphere(1.0, 16, 8);
        let material = flash_material();
        mesh.set_material(&material);
        let mut node = instance(&mesh);
        held.add_child(&node);
        node.set_global_transform(small);
        (node, material)
    };
    held.bind_mut().flashes.push(Flash {
        node,
        material,
        age: 0.0,
        radius: radius.max(1.0),
        pooled,
    });
}
