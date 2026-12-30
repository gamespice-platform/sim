//! `GSWeaponPlayerBridge`'s per-player reads: the carrier's eye and motion, gathered and written into a
//! `GSWeaponContext` in one call. `component`, `active_controller`, `motion`, `eye_transform`, `eye_height` and
//! `body` stay the player's and controller's own methods, so an override still answers.

use crate::names::names;
use godot::builtin::AnyDictionary;
use godot::prelude::*;

names!(Keys {
    component, active_controller, motion, eye_transform, eye_height, body, player_key,
    switch_type = "GSPlayerControllerSwitch", controller_type = "GSPlayerController", char_type = "GSPlayerChar",
    speed, on_floor, airborne, crouched, sliding, wall_running, sprinting, sprint_blocks_aim, sprint_blocks_fire,
    sprint_shot_follows_barrel, entity, origin, direction,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

fn component(player: &mut Gd<Object>, type_name: &StringName, k: &Keys) -> Option<Gd<Object>> {
    if !player.has_method(&k.component) {
        return None;
    }
    player
        .call(&k.component, &[type_name.to_variant()])
        .try_to::<Option<Gd<Object>>>()
        .ok()
        .flatten()
}

/// The switch's active controller, then the player's controller. Either may be missing.
fn controllers(player: &mut Gd<Object>, k: &Keys) -> [Option<Gd<Object>>; 2] {
    let active = component(player, &k.switch_type, k).and_then(|mut switch| {
        if !switch.has_method(&k.active_controller) {
            return None;
        }
        switch
            .call(&k.active_controller, &[])
            .try_to::<Option<Gd<Object>>>()
            .ok()
            .flatten()
    });
    [active, component(player, &k.controller_type, k)]
}

#[derive(Default, Clone, Copy)]
struct Motion {
    speed: f64,
    airborne: bool,
    crouched: bool,
    sliding: bool,
    wall_running: bool,
    sprinting: bool,
    sprint_blocks_aim: bool,
    sprint_blocks_fire: bool,
    sprint_shot_follows_barrel: bool,
}

impl Motion {
    fn settled(&self) -> bool {
        self.speed == 0.0
            && !self.airborne
            && !self.crouched
            && !self.sliding
            && !self.wall_running
            && !self.sprinting
    }
}

fn motion(controllers: &[Option<Gd<Object>>; 2], k: &Keys) -> Motion {
    let Some(mut node) = controllers
        .iter()
        .flatten()
        .find(|c| c.has_method(&k.motion))
        .cloned()
    else {
        return Motion::default();
    };
    let Ok(d) = node.call(&k.motion, &[]).try_to::<AnyDictionary>() else {
        return Motion::default();
    };
    let flag = |key: &StringName, default: bool| {
        d.get(&key.to_variant()).map_or(default, |v| v.booleanize())
    };
    let speed = d
        .get(&k.speed.to_variant())
        .and_then(|v| v.try_to::<f64>().ok())
        .unwrap_or(0.0);
    // The dictionary's keys are Strings; a StringName finds the same entry.
    Motion {
        speed,
        airborne: !flag(&k.on_floor, true),
        crouched: flag(&k.crouched, false),
        sliding: flag(&k.sliding, false),
        wall_running: flag(&k.wall_running, false),
        sprinting: flag(&k.sprinting, false),
        sprint_blocks_aim: flag(&k.sprint_blocks_aim, false),
        sprint_blocks_fire: flag(&k.sprint_blocks_fire, false),
        sprint_shot_follows_barrel: flag(&k.sprint_shot_follows_barrel, false),
    }
}

fn write_posture(ctx: &mut Gd<Object>, m: &Motion, k: &Keys) {
    ctx.set(&k.speed, &m.speed.to_variant());
    ctx.set(&k.airborne, &m.airborne.to_variant());
    ctx.set(&k.crouched, &m.crouched.to_variant());
    ctx.set(&k.sliding, &m.sliding.to_variant());
    ctx.set(&k.wall_running, &m.wall_running.to_variant());
    ctx.set(&k.sprinting, &m.sprinting.to_variant());
}

fn body_transform(player: &mut Gd<Object>, k: &Keys) -> Transform3D {
    if player.has_method(&k.body)
        && let Ok(body) = player.call(&k.body, &[]).try_to::<Gd<Node3D>>()
    {
        return body.get_global_transform();
    }
    player
        .clone()
        .try_cast::<Node3D>()
        .map_or(Transform3D::IDENTITY, |n| n.get_global_transform())
}

/// The controller's eye, else the character's eye height over the body, else `None`.
fn eye(
    player: &mut Gd<Object>,
    controllers: &[Option<Gd<Object>>; 2],
    k: &Keys,
) -> Option<Transform3D> {
    if let Some(mut node) = controllers
        .iter()
        .flatten()
        .find(|c| c.has_method(&k.eye_transform))
        .cloned()
    {
        return node
            .call(&k.eye_transform, &[])
            .try_to::<Transform3D>()
            .ok();
    }
    let mut character = component(player, &k.char_type, k)?;
    if !character.has_method(&k.eye_height) {
        return None;
    }
    let height = character
        .call(&k.eye_height, &[])
        .try_to::<f64>()
        .unwrap_or(0.0);
    let mut feet = body_transform(player, k);
    feet.origin += Vector3::UP * height as real;
    Some(feet)
}

/// Whether the carrier's posture is a sprint.
pub(super) fn sprinting(player: &mut Gd<Object>) -> bool {
    KEYS.with(|k| motion(&controllers(player, k), k).sprinting)
}

/// Writes the carrier's entity, eye and motion into [param ctx]; false when the body's transform stood in for the eye.
pub(super) fn carrier(mut ctx: Gd<Object>, mut player: Gd<Object>) -> bool {
    KEYS.with(|k| {
        let key = player.get(&k.player_key).stringify().to_variant();
        ctx.set(
            &k.entity,
            &i64::from(key.hash_u32() & 0x7FFF_FFFF).to_variant(),
        );
        let controllers = controllers(&mut player, k);
        let found = eye(&mut player, &controllers, k);
        let at = found.unwrap_or_else(|| body_transform(&mut player, k));
        ctx.set(&k.origin, &at.origin.to_variant());
        ctx.set(&k.direction, &(-at.basis.col_c()).to_variant());
        let m = motion(&controllers, k);
        write_posture(&mut ctx, &m, k);
        ctx.set(&k.sprint_blocks_aim, &m.sprint_blocks_aim.to_variant());
        ctx.set(&k.sprint_blocks_fire, &m.sprint_blocks_fire.to_variant());
        ctx.set(
            &k.sprint_shot_follows_barrel,
            &m.sprint_shot_follows_barrel.to_variant(),
        );
        found.is_some()
    })
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimWeaponBridge {}

#[godot_api]
impl GSSimWeaponBridge {
    /// `context_for`'s entity, eye and motion fields. False when neither a controller nor a character gave an
    /// eye and the body's transform stood in, which the caller logs.
    #[func]
    fn aim_into(&self, ctx: Gd<Object>, player: Gd<Object>) -> bool {
        crate::calls::hit("GSSimWeaponBridge.aim_into");
        carrier(ctx, player)
    }

    /// The posture fields of `posture_for`. False when the carrier is settled (see `still`).
    #[func]
    fn posture_into(&self, mut ctx: Gd<Object>, mut player: Gd<Object>) -> bool {
        crate::calls::hit("GSSimWeaponBridge.posture_into");
        KEYS.with(|k| {
            let m = motion(&controllers(&mut player, k), k);
            write_posture(&mut ctx, &m, k);
            !m.settled()
        })
    }

    /// Speed 0, on the ground, not crouched, sliding, wall running or sprinting.
    #[func]
    fn still(&self, mut player: Gd<Object>) -> bool {
        crate::calls::hit("GSSimWeaponBridge.still");
        KEYS.with(|k| motion(&controllers(&mut player, k), k).settled())
    }
}
