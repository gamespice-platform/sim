//! `GSSimWipeoutHands`: what every player of a Wipeout world does with their hands each tick, and what a map's own
//! logic is told about them: the use key, the trigger, the carried prop, the bodies a map's volumes see, the hurt
//! volumes a fresh body is spared, and the machinery's bodies written to the physics server. One call each for the
//! whole roster; the answers are only what happened.

use crate::roster_tick::{field, put};
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::physics_server_3d::BodyState;
use godot::classes::{
    CollisionObject3D, PhysicsDirectSpaceState3D, PhysicsRayQueryParameters3D, PhysicsServer3D,
    RigidBody3D,
};
use godot::obj::InstanceId;
use godot::prelude::*;
use gs_sim_math::clampf;

type Obj = Gd<Object>;

/// `WoPlayer.EYE_HEIGHT`.
const EYE: Vector3 = Vector3::new(0.0, 1.63, 0.0);
/// The body a player without tunables stands with.
const RADIUS: f64 = 0.35;
const HEIGHT: f64 = 1.8;

/// `GSFpsCommand.BUTTON_USER_0..2`: the trigger, the second trigger, the reload key.
const TRIGGER: i64 = 1 << 5;
const SECOND: i64 = 1 << 6;
const RELOAD: i64 = 1 << 7;
/// `GSWeaponCommand.BUTTON_ATTACK`, `_ALT` and `_RELOAD`.
const ATTACK: i64 = 1 << 0;
const ALT: i64 = 1 << 1;
const LOAD: i64 = 1 << 2;

/// `WoGame.Hand`: what a row of [`GSSimWipeoutHands::grabs`] asks the script for.
const EMPTY: i32 = 0;
const DROP: i32 = 1;
const PULL: i32 = 2;
const THROW: i32 = 3;
const LOST: i32 = 4;

struct Names {
    controller: StringName,
    state: StringName,
    current_command: StringName,
    tunables: StringName,
    stand_height: StringName,
    radius: StringName,
    position: StringName,
    pitch: StringName,
    yaw: StringName,
    buttons: StringName,
    slot: StringName,
    wanted_slot: StringName,
    health: StringName,
    alive: StringName,
    watching: StringName,
    finished: StringName,
    wants_grab: StringName,
    use_held: StringName,
    grab_held: StringName,
    grab: StringName,
    weapons: StringName,
    weapon_command: StringName,
    weapon_command_last: StringName,
    carried: StringName,
    carry_distance: StringName,
    stiffness: StringName,
    max_speed: StringName,
    player_id: StringName,
    is_alive: StringName,
    body: StringName,
    volume: StringName,
    #[cfg(not(all(feature = "volumes", feature = "movers")))]
    touches_column: StringName,
}

impl Names {
    fn new() -> Self {
        let n = |s: &str| StringName::from(s);
        Self {
            controller: n("controller"),
            state: n("state"),
            current_command: n("current_command"),
            tunables: n("tunables"),
            stand_height: n("stand_height"),
            radius: n("radius"),
            position: n("position"),
            pitch: n("pitch"),
            yaw: n("yaw"),
            buttons: n("buttons"),
            slot: n("slot"),
            wanted_slot: n("wanted_slot"),
            health: n("health"),
            alive: n("alive"),
            watching: n("watching"),
            finished: n("finished"),
            wants_grab: n("wants_grab"),
            use_held: n("use_held"),
            grab_held: n("grab_held"),
            grab: n("grab"),
            weapons: n("weapons"),
            weapon_command: n("weapon_command"),
            weapon_command_last: n("weapon_command_last"),
            carried: n("carried"),
            carry_distance: n("carry_distance"),
            stiffness: n("stiffness"),
            max_speed: n("max_speed"),
            player_id: n("player_id"),
            is_alive: n("is_alive"),
            body: n("body"),
            volume: n("volume"),
            #[cfg(not(all(feature = "volumes", feature = "movers")))]
            touches_column: n("touches_column"),
        }
    }
}

/// The keys of a `GSMapVolumes` body.
struct Keys {
    id: Variant,
    body: Variant,
    position: Variant,
    height: Variant,
    radius: Variant,
    kind: Variant,
    name: Variant,
    class: Variant,
    team: Variant,
    player: Variant,
    collider: Variant,
}

impl Keys {
    fn new() -> Self {
        let k = |s: &str| GString::from(s).to_variant();
        Self {
            id: k("id"),
            body: k("body"),
            position: k("position"),
            height: k("height"),
            radius: k("radius"),
            kind: k("kind"),
            name: k("name"),
            class: k("class"),
            team: k("team"),
            player: k("player"),
            collider: k("collider"),
        }
    }
}

/// An object a script variable holds, or none when it is null.
fn held(of: &Obj, name: &StringName) -> Option<Obj> {
    field::<Option<Obj>>(of, name).flatten()
}

/// `WoPlayer.aim_direction` for a view in degrees.
fn aim(pitch: f64, yaw: f64) -> Vector3 {
    let turn = Vector3::new(pitch.to_radians() as f32, yaw.to_radians() as f32, 0.0);
    -Basis::from_euler(EulerOrder::YXZ, turn).col_c()
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimWipeoutHands {
    #[init(val = Names::new())]
    n: Names,
    #[init(val = Keys::new())]
    k: Keys,
    #[init(val = PhysicsRayQueryParameters3D::new_gd())]
    ray: Gd<PhysicsRayQueryParameters3D>,
    /// The machinery's bodies, freed ones dropped as they are met.
    machinery: Vec<Gd<CollisionObject3D>>,
}

impl GSSimWipeoutHands {
    fn alive(&self, player: &Obj) -> bool {
        held(player, &self.n.health).is_none_or(|h| field(&h, &self.n.alive).unwrap_or(true))
    }

    fn flag(player: &Obj, name: &StringName) -> bool {
        field(player, name).unwrap_or(false)
    }

    fn state(&self, player: &Obj) -> Option<Obj> {
        held(&held(player, &self.n.controller)?, &self.n.state)
    }

    fn feet(&self, player: &Obj) -> Option<Vector3> {
        field(&self.state(player)?, &self.n.position)
    }

    /// `(stand height, radius)`.
    fn size(&self, player: &Obj) -> (f64, f64) {
        held(player, &self.n.controller)
            .and_then(|c| held(&c, &self.n.tunables))
            .map_or((HEIGHT, RADIUS), |t| {
                (
                    field(&t, &self.n.stand_height).unwrap_or(HEIGHT),
                    field(&t, &self.n.radius).unwrap_or(RADIUS),
                )
            })
    }

    /// Where a player looks from, and which way.
    fn eyes(&self, player: &Obj) -> Option<(Vector3, Vector3)> {
        let state = self.state(player)?;
        let at: Vector3 = crate::fps_state::field(&state, "position")?;
        let pitch = field(&state, &self.n.pitch).unwrap_or(0.0);
        let yaw = crate::fps_state::field(&state, "yaw").unwrap_or(0.0);
        Some((at + EYE, aim(pitch, yaw)))
    }

    fn pending(&self, player: &Obj) -> Option<Obj> {
        held(&held(player, &self.n.controller)?, &self.n.current_command)
    }

    fn carries(&self, player: &Obj) -> bool {
        held(player, &self.n.grab).is_some_and(|g| held(&g, &self.n.carried).is_some())
    }

    /// `GSGravGun.carry`: the prop pulled to a point in front of the eyes. False when there is no prop left to pull.
    fn carry(&self, grab: &Obj, eyes: Vector3, aim: Vector3, delta: f64) -> bool {
        let Some(mut prop) = held(grab, &self.n.carried) else {
            return false;
        };
        if !prop.call(&self.n.is_alive, &[]).booleanize() {
            return false;
        }
        let Ok(mut body) = prop.call(&self.n.body, &[]).try_to::<Gd<RigidBody3D>>() else {
            return false;
        };
        let far: f64 = field(grab, &self.n.carry_distance).unwrap_or(3.0);
        let stiff: f64 = field(grab, &self.n.stiffness).unwrap_or(26.0);
        let limit: f64 = field(grab, &self.n.max_speed).unwrap_or(80.0);
        let pull = (eyes + aim * far as f32 - body.get_global_position()) * stiff as f32;
        let fast = pull.length();
        let pull = if fast > limit as f32 {
            pull / fast * limit as f32
        } else {
            pull
        };
        body.set_linear_velocity(pull);
        let spin = body.get_angular_velocity();
        body.set_angular_velocity(spin.lerp(Vector3::ZERO, clampf(6.0 * delta, 0.0, 1.0) as f32));
        true
    }

    fn describe_body(&self, player: &Obj, feet: Vector3) -> VarDictionary {
        let k = &self.k;
        let id = field::<StringName>(player, &self.n.player_id).unwrap_or_default();
        let id = GString::from(&id).to_variant();
        let (height, radius) = self.size(player);
        let mut out = VarDictionary::new();
        out.set(&k.id, &id);
        out.set(&k.body, &player.to_variant());
        out.set(&k.position, &feet.to_variant());
        out.set(&k.height, &height.to_variant());
        out.set(&k.radius, &radius.to_variant());
        out.set(&k.kind, &k.player);
        out.set(&k.name, &id);
        out.set(&k.class, &k.player);
        out.set(&k.team, &0i64.to_variant());
        out
    }
}

#[godot_api]
impl GSSimWipeoutHands {
    /// A tick of the use key: `[seat, collider]` for each player who pressed it with something within [param reach]
    /// of their eyes. A press is an edge, kept in `use_held`.
    #[func]
    pub(super) fn uses(
        &mut self,
        players: AnyArray,
        space: Option<Gd<PhysicsDirectSpaceState3D>>,
        reach: f64,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimWipeoutHands.uses");
        let mut out: Vec<i64> = Vec::new();
        let Some(mut space) = space else {
            return PackedInt64Array::new();
        };
        for (seat, player) in players.iter_shared().enumerate() {
            let Ok(mut player) = player.try_to::<Obj>() else {
                continue;
            };
            let wants = Self::flag(&player, &self.n.wants_grab);
            let was = Self::flag(&player, &self.n.use_held);
            if wants != was {
                put(&mut player, &self.n.use_held, wants);
            }
            if !wants
                || was
                || !self.alive(&player)
                || Self::flag(&player, &self.n.watching)
                || Self::flag(&player, &self.n.finished)
            {
                continue;
            }
            let Some((eyes, aim)) = self.eyes(&player) else {
                continue;
            };
            let mut own: Array<Rid> = Array::new();
            if let Ok(body) = player.clone().try_cast::<CollisionObject3D>() {
                own.push(body.get_rid());
            }
            self.ray.set_from(eyes);
            self.ray.set_to(eyes + aim * reach as f32);
            self.ray.set_collide_with_areas(false);
            self.ray.set_exclude(&own);
            let met = space
                .intersect_ray(&self.ray)
                .get(&self.k.collider)
                .and_then(|c| c.try_to::<Obj>().ok());
            if let Some(met) = met {
                out.extend([seat as i64, met.instance_id().to_i64()]);
            }
        }
        PackedInt64Array::from(out)
    }

    /// Fills [param out] with the bodies a map's volumes see of [param players], each made once in [param kept] and
    /// then only moved: the volumes keep the dictionaries in them.
    #[func]
    pub(super) fn bodies(&self, players: AnyArray, mut kept: VarDictionary, mut out: VarArray) {
        crate::calls::hit("GSSimWipeoutHands.bodies");
        for player in players.iter_shared() {
            let Ok(player) = player.try_to::<Obj>() else {
                continue;
            };
            if !self.alive(&player)
                || Self::flag(&player, &self.n.watching)
                || Self::flag(&player, &self.n.finished)
            {
                continue;
            }
            let Some(feet) = self.feet(&player) else {
                continue;
            };
            let id = player.get(&self.n.player_id);
            let who = player.to_variant();
            let old = kept
                .get(&id)
                .and_then(|b| b.try_to::<VarDictionary>().ok())
                .filter(|b| b.get(&self.k.body).is_some_and(|b| b == who));
            let body = match old {
                Some(mut body) => {
                    let (height, radius) = self.size(&player);
                    body.set(&self.k.position, &feet.to_variant());
                    body.set(&self.k.height, &height.to_variant());
                    body.set(&self.k.radius, &radius.to_variant());
                    body.to_variant()
                }
                None => {
                    let body = self.describe_body(&player, feet).to_variant();
                    kept.set(&id, &body);
                    body
                }
            };
            out.push(&body);
        }
    }

    /// The body a map's volumes and filters see for [param player].
    #[func]
    pub(super) fn body_of(&self, player: Gd<Object>) -> VarDictionary {
        crate::calls::hit("GSSimWipeoutHands.body_of");
        let feet = self.feet(&player).unwrap_or(Vector3::ZERO);
        self.describe_body(&player, feet)
    }

    /// Drops from [param grace] (player id to the hurt volumes that spare them) each volume its player has left, and
    /// the players who have left them all. [param at] is where each stood when last asked.
    #[func]
    pub(super) fn release(
        &self,
        players: AnyDictionary,
        mut grace: VarDictionary,
        mut at: VarDictionary,
    ) {
        crate::calls::hit("GSSimWipeoutHands.release");
        let ids: Vec<Variant> = grace.keys_array().iter_shared().collect();
        for id in ids {
            let player = players.get(&id).and_then(|p| p.try_to::<Obj>().ok());
            let feet = player.as_ref().and_then(|p| self.feet(p));
            let (Some(player), Some(feet)) = (player, feet) else {
                grace.remove(&id);
                at.remove(&id);
                continue;
            };
            let was = at.get(&id).and_then(|v| v.try_to::<Vector3>().ok());
            if was == Some(feet) {
                continue;
            }
            at.set(&id, &feet.to_variant());
            let Some(mut held) = grace
                .get(&id)
                .and_then(|h| h.try_to::<VarDictionary>().ok())
            else {
                continue;
            };
            let tall = self.size(&player).0;
            let entities: Vec<Variant> = held.keys_array().iter_shared().collect();
            for entity in entities {
                let touches = held
                    .get(&entity)
                    .and_then(|n| n.try_to::<Obj>().ok())
                    .and_then(|n| field::<Obj>(&n, &self.n.volume))
                    .is_some_and(|v| {
                        #[cfg(all(feature = "volumes", feature = "movers"))]
                        return crate::map_geometry::touches(&v, feet, tall);
                        #[cfg(not(all(feature = "volumes", feature = "movers")))]
                        v.clone()
                            .call(
                                &self.n.touches_column,
                                &[feet.to_variant(), tall.to_variant()],
                            )
                            .booleanize()
                    });
                if !touches {
                    held.remove(&entity);
                }
            }
            if held.is_empty() {
                grace.remove(&id);
                at.remove(&id);
            }
        }
    }

    /// The machinery [method mirror] writes, by instance id.
    #[func]
    fn set_machinery(&mut self, ids: PackedInt64Array) {
        crate::calls::hit("GSSimWipeoutHands.set_machinery");
        self.machinery = ids
            .as_slice()
            .iter()
            .filter(|id| **id != 0)
            .filter_map(|id| Gd::try_from_instance_id(InstanceId::from_i64(*id)).ok())
            .collect();
    }

    /// Every piece of machinery into the physics server where its node stands: a node's transform reaches it a frame
    /// late, and a replayed tick would be swept against where the machinery was a frame ago.
    #[func]
    pub(super) fn mirror(&mut self) {
        crate::calls::hit("GSSimWipeoutHands.mirror");
        self.machinery.retain(|body| body.is_instance_valid());
        let mut server = PhysicsServer3D::singleton();
        for body in &self.machinery {
            if body.is_inside_tree() {
                server.body_set_state(
                    body.get_rid(),
                    BodyState::TRANSFORM,
                    &body.get_global_transform().to_variant(),
                );
            }
        }
    }

    /// Writes each fighter's weapon command (`weapon_command`) from the buttons pending for this tick, and answers the
    /// seats whose gun is to be run: armed, alive, playing and with their hands free.
    #[func]
    pub(super) fn triggers(&self, players: AnyArray) -> PackedInt32Array {
        crate::calls::hit("GSSimWipeoutHands.triggers");
        let mut out: Vec<i32> = Vec::new();
        for (seat, player) in players.iter_shared().enumerate() {
            let Ok(player) = player.try_to::<Obj>() else {
                continue;
            };
            if held(&player, &self.n.weapons).is_none()
                || !self.alive(&player)
                || Self::flag(&player, &self.n.watching)
                || self.carries(&player)
            {
                continue;
            }
            self.command(player);
            out.push(seat as i32);
        }
        PackedInt32Array::from(out)
    }

    /// Writes [param player]'s `weapon_command` from the buttons pending for them. The two command objects take turns:
    /// a gun compares the one it is given with the one before.
    #[func]
    fn command(&self, mut player: Gd<Object>) {
        crate::calls::hit("GSSimWipeoutHands.command");
        let last = held(&player, &self.n.weapon_command);
        let (Some(last), Some(mut command)) = (last, held(&player, &self.n.weapon_command_last))
        else {
            return;
        };
        put(&mut player, &self.n.weapon_command_last, last);
        put(&mut player, &self.n.weapon_command, command.clone());
        let (mut buttons, mut yaw, mut pitch, mut slot) = (0i64, 0.0f64, 0.0f64, 0i64);
        if let Some(pending) = self.pending(&player) {
            let pressed: i64 = field(&pending, &self.n.buttons).unwrap_or(0);
            for (key, does) in [(TRIGGER, ATTACK), (SECOND, ALT), (RELOAD, LOAD)] {
                if pressed & key != 0 {
                    buttons |= does;
                }
            }
            yaw = field(&pending, &self.n.yaw).unwrap_or(0.0);
            pitch = field(&pending, &self.n.pitch).unwrap_or(0.0);
            slot = field(&player, &self.n.wanted_slot).unwrap_or(0);
        }
        put(&mut command, &self.n.buttons, buttons);
        put(&mut command, &self.n.yaw, yaw);
        put(&mut command, &self.n.pitch, pitch);
        put(&mut command, &self.n.slot, slot);
    }

    /// A tick of the hands in the final death: carries what is carried, and answers `[seat, WoGame.Hand]` for each
    /// player who needs something rare: a first gravity gun (which runs its press next tick), a prop let go of,
    /// reached for or thrown, or one that is gone. [param throws] is whether a trigger throws.
    #[func]
    pub(super) fn grabs(&self, players: AnyArray, throws: bool, delta: f64) -> PackedInt32Array {
        crate::calls::hit("GSSimWipeoutHands.grabs");
        let mut out: Vec<i32> = Vec::new();
        for (seat, player) in players.iter_shared().enumerate() {
            let Ok(mut player) = player.try_to::<Obj>() else {
                continue;
            };
            if Self::flag(&player, &self.n.watching) || !self.alive(&player) {
                continue;
            }
            let mut say = |what: i32| out.extend([seat as i32, what]);
            let Some(grab) = held(&player, &self.n.grab) else {
                say(EMPTY);
                continue;
            };
            let wants = Self::flag(&player, &self.n.wants_grab);
            let was = Self::flag(&player, &self.n.grab_held);
            if wants != was {
                put(&mut player, &self.n.grab_held, wants);
            }
            let carries = held(&grab, &self.n.carried).is_some();
            if wants && !was {
                say(if carries { DROP } else { PULL });
                continue;
            }
            if !carries {
                continue;
            }
            let Some((eyes, aim)) = self.eyes(&player) else {
                continue;
            };
            if !self.carry(&grab, eyes, aim, delta) {
                say(LOST);
                continue;
            }
            let fires = self
                .pending(&player)
                .and_then(|p| field::<i64>(&p, &self.n.buttons))
                .is_some_and(|b| b & TRIGGER != 0);
            if throws && fires {
                say(THROW);
            }
        }
        PackedInt32Array::from(out)
    }
}
