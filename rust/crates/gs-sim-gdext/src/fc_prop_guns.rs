//! `FcProps`' physics and gravity guns, one tick: every prop in a player's hand moved to where they look, in one call.

use godot::builtin::AnyDictionary;
use godot::classes::{Node3D, RigidBody3D};
use godot::prelude::*;
use gs_sim_snapshot::net_rest::aim_direction;

use crate::names::{alive, held, names, read};
use crate::stock::Stock;
use crate::zz_own::says_again;

static PHYS: Stock = Stock::new("gs_phys_gun.gd", &["hold"]);
static GRAV: Stock = Stock::new("gs_grav_gun.gd", &["carry"]);
static PROP: Stock = Stock::new("gs_prop_instance.gd", &["is_alive", "body"]);

/// Share of a carried prop's spin the gravity gun takes off, a second.
const SPIN_DAMPING: f64 = 6.0;

names!(Keys {
    _command, _players, body, carried, carry, carry_distance, controller, damping, drop, health, held, hold,
    hold_distance, hold_rotation, is_alive, living = "alive", max_speed, muzzle_position, node, pitch, player_for,
    release, rotating, state, stiffness, turned = "aim_direction", view, yaw,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// Moves what the players' prop guns hold.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcPropGuns {}

#[godot_api]
impl GSSimFcPropGuns {
    /// One tick of [param phys] and [param grav] (player id to `GSPhysGun` and `GSGravGun`). A gun whose player is gone
    /// or dead lets go; one with a `hold` or `carry` of its own is asked. [param eye_height] is
    /// `FcPlayer.eye_height()`.
    #[func]
    pub(crate) fn carry(
        &self,
        phys: AnyDictionary,
        grav: AnyDictionary,
        game: Gd<Object>,
        eye_height: f64,
        delta: f64,
    ) {
        crate::calls::hit("GSSimFcPropGuns.carry");
        KEYS.with(|k| {
            let hands = Hands {
                k,
                game: &game,
                eye_height: eye_height as f32,
            };
            for (id, mut gun) in guns(&phys) {
                let Some(prop) = held::<Object>(&gun, &k.held) else {
                    continue;
                };
                if !is_there(k, &prop) {
                    continue;
                }
                let Some((from, aim)) = hands.of(&id) else {
                    gun.call(&k.release, &[]);
                    continue;
                };
                let view = look_basis(aim);
                if PHYS.own(&gun) != 0 {
                    let told = [
                        from.to_variant(),
                        aim.to_variant(),
                        view.to_variant(),
                        delta.to_variant(),
                    ];
                    gun.call(&k.hold, &told);
                    continue;
                }
                match body_of(k, &prop) {
                    Some(body) => hold(k, &gun, body, from, aim, view, delta),
                    None => {
                        gun.call(&k.release, &[]);
                    }
                }
            }
            for (id, mut gun) in guns(&grav) {
                let Some(prop) = held::<Object>(&gun, &k.carried) else {
                    continue;
                };
                let Some((from, aim)) = hands.of(&id) else {
                    gun.call(&k.drop, &[]);
                    continue;
                };
                if GRAV.own(&gun) != 0 {
                    gun.call(
                        &k.carry,
                        &[from.to_variant(), aim.to_variant(), delta.to_variant()],
                    );
                    continue;
                }
                match body_of(k, &prop).filter(|_| is_there(k, &prop)) {
                    Some(body) => carry(k, &gun, body, from, aim, delta),
                    None => {
                        gun.call(&k.drop, &[]);
                    }
                }
            }
        });
    }
}

#[godot_api(secondary)]
impl GSSimFcPropGuns {
    /// One tick of [param guns] (player id to `GSPhysGun`) held by [param players] who only need to be there: Airdrift's
    /// admins, who carry a block from the eye.
    #[func]
    pub(crate) fn follow(&self, guns: AnyDictionary, players: AnyDictionary, delta: f64) {
        crate::calls::hit("GSSimFcPropGuns.follow");
        KEYS.with(|k| {
            for (id, mut gun) in self::guns(&guns) {
                let Some(prop) = held::<Object>(&gun, &k.held).filter(|p| is_there(k, p)) else {
                    continue;
                };
                let eye = players
                    .get(&id)
                    .and_then(|p| p.try_to::<Gd<Object>>().ok())
                    .filter(|p| p.is_instance_valid())
                    .and_then(|mut p| {
                        let aim: Vector3 = p.call(&k.turned, &[]).try_to().ok()?;
                        let from: Vector3 = p.call("eye_position", &[]).try_to().ok()?;
                        Some((from, aim))
                    });
                let body = body_of(k, &prop);
                let (Some((from, aim)), Some(body)) = (eye, body) else {
                    gun.call(&k.release, &[]);
                    continue;
                };
                let view = look_basis(aim);
                if PHYS.own(&gun) == 0 {
                    hold(k, &gun, body, from, aim, view, delta);
                    continue;
                }
                let told = [
                    from.to_variant(),
                    aim.to_variant(),
                    view.to_variant(),
                    delta.to_variant(),
                ];
                gun.call(&k.hold, &told);
            }
        });
    }
}

/// The players the guns belong to.
struct Hands<'a> {
    k: &'a Keys,
    game: &'a Gd<Object>,
    eye_height: f32,
}

impl Hands<'_> {
    /// Where the living player `id` holds from and looks; `None` when they are gone or dead.
    fn of(&self, id: &Variant) -> Option<(Vector3, Vector3)> {
        let k = self.k;
        let player = self.player(id)?;
        let living = if says_again(&player, &["is_alive"]) {
            player.clone().call(&k.is_alive, &[]).booleanize()
        } else {
            read(&held::<Object>(&player, &k.health)?, &k.living)
        };
        if !living {
            return None;
        }
        let aim = if says_again(&player, &["aim_direction"]) {
            player
                .clone()
                .call(&k.turned, &[])
                .try_to()
                .unwrap_or_default()
        } else {
            let command = held::<Object>(&player, &k._command)?;
            let [x, y, z] = aim_direction(read(&command, &k.yaw), read(&command, &k.pitch));
            Vector3::new(x, y, z)
        };
        Some((self.muzzle(&player)?, aim))
    }

    fn player(&self, id: &Variant) -> Option<Gd<Object>> {
        let found = if says_again(self.game, &["player_for"]) {
            self.game
                .clone()
                .call(&self.k.player_for, std::slice::from_ref(id))
        } else {
            self.game
                .get(&self.k._players)
                .try_to::<AnyDictionary>()
                .ok()?
                .get(id)?
        };
        found
            .try_to::<Gd<Object>>()
            .ok()
            .filter(|p| p.is_instance_valid())
    }

    /// `FcPlayer.muzzle_position`.
    fn muzzle(&self, player: &Gd<Object>) -> Option<Vector3> {
        let k = self.k;
        if says_again(player, &["muzzle_position"]) {
            return player.clone().call(&k.muzzle_position, &[]).try_to().ok();
        }
        if let Some(view) = alive::<Node3D>(player, &k.view).filter(|v| v.is_inside_tree()) {
            return Some(view.get_global_position());
        }
        let state = held::<Object>(&held::<Object>(player, &k.controller)?, &k.state)?;
        Some(
            crate::fps_state::read::<Vector3>(&state, "position")
                + Vector3::new(0.0, self.eye_height, 0.0),
        )
    }
}

fn guns(of: &AnyDictionary) -> Vec<(Variant, Gd<Object>)> {
    of.iter_shared()
        .filter_map(|(id, gun)| Some((id, gun.try_to::<Gd<Object>>().ok()?)))
        .collect()
}

/// `GSPhysGun.hold` of one gun; the gun's own when its class has one, or the prop is gone and has to be let go.
pub(crate) fn hold_one(gun: &mut Gd<Object>, from: Vector3, aim: Vector3, view: Basis, delta: f64) {
    KEYS.with(|k| {
        let Some(prop) = held::<Object>(gun, &k.held) else {
            return;
        };
        let body = (PHYS.own(gun) == 0 && is_there(k, &prop))
            .then(|| body_of(k, &prop))
            .flatten();
        if let Some(body) = body {
            hold(k, gun, body, from, aim, view, delta);
            return;
        }
        let told = [
            from.to_variant(),
            aim.to_variant(),
            view.to_variant(),
            delta.to_variant(),
        ];
        gun.call(&k.hold, &told);
    });
}

/// `GSGravGun.carry` of one gun, as [`hold_one`].
pub(crate) fn carry_one(gun: &mut Gd<Object>, from: Vector3, aim: Vector3, delta: f64) {
    KEYS.with(|k| {
        let Some(prop) = held::<Object>(gun, &k.carried) else {
            return;
        };
        let body = (GRAV.own(gun) == 0 && is_there(k, &prop))
            .then(|| body_of(k, &prop))
            .flatten();
        if let Some(body) = body {
            carry(k, gun, body, from, aim, delta);
            return;
        }
        let told = [from.to_variant(), aim.to_variant(), delta.to_variant()];
        gun.call(&k.carry, &told);
    });
}

/// `GSPropInstance.is_alive`.
fn is_there(k: &Keys, prop: &Gd<Object>) -> bool {
    if PROP.own(prop) & 1 != 0 {
        return prop.clone().call(&k.is_alive, &[]).booleanize();
    }
    read::<bool>(prop, &k.living) && alive::<Object>(prop, &k.node).is_some()
}

/// `GSPropInstance.body`.
fn body_of(k: &Keys, prop: &Gd<Object>) -> Option<Gd<RigidBody3D>> {
    if PROP.own(prop) & 2 != 0 {
        return prop.clone().call(&k.body, &[]).try_to().ok();
    }
    alive(prop, &k.node)
}

/// `GSPhysGun.hold`: the prop sprung to the point it is held at, turned with the view.
fn hold(
    k: &Keys,
    gun: &Gd<Object>,
    mut body: Gd<RigidBody3D>,
    from: Vector3,
    aim: Vector3,
    view: Basis,
    delta: f64,
) {
    let goal = from + aim.normalized_or_zero() * read::<f32>(gun, &k.hold_distance);
    let wanted = (goal - body.get_global_position()) * read::<f32>(gun, &k.stiffness);
    let share = (read::<f64>(gun, &k.damping) * delta).clamp(0.0, 1.0) as f32;
    let speed = body.get_linear_velocity().lerp(wanted, share);
    body.set_linear_velocity(capped(speed, read(gun, &k.max_speed)));
    if !read::<bool>(gun, &k.rotating) {
        body.set_angular_velocity(Vector3::ZERO);
        body.set_global_basis(view * read::<Basis>(gun, &k.hold_rotation));
    }
}

/// `GSGravGun.carry`: the prop pulled to the carry point, its spin dying down.
fn carry(
    k: &Keys,
    gun: &Gd<Object>,
    mut body: Gd<RigidBody3D>,
    from: Vector3,
    aim: Vector3,
    delta: f64,
) {
    let goal = from + aim.normalized_or_zero() * read::<f32>(gun, &k.carry_distance);
    let wanted = (goal - body.get_global_position()) * read::<f32>(gun, &k.stiffness);
    body.set_linear_velocity(capped(wanted, read(gun, &k.max_speed)));
    let share = (SPIN_DAMPING * delta).clamp(0.0, 1.0) as f32;
    let spin = body.get_angular_velocity().lerp(Vector3::ZERO, share);
    body.set_angular_velocity(spin);
}

/// `Vector3.limit_length`.
fn capped(v: Vector3, most: f32) -> Vector3 {
    let length = v.length();
    if length > 0.0 && most < length {
        v / length * most
    } else {
        v
    }
}

/// `FcProps._look_basis`.
fn look_basis(aim: Vector3) -> Basis {
    if !aim.is_finite() || aim.is_zero_approx() {
        return Basis::IDENTITY;
    }
    let up = if aim.dot(Vector3::UP).abs() < 0.999 {
        Vector3::UP
    } else {
        Vector3::FORWARD
    };
    Basis::looking_at_ex(aim).up(up).done()
}
