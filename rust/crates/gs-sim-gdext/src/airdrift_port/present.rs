//! `GSSimAirdriftPresent`: what a frame does to every runner, one call a frame: the rig turned and told how it moves, the
//! local player's cameras, the beacon, and, once the figures are posed, the hat on the crown.

use godot::builtin::AnyDictionary;
use godot::classes::{Node, Node3D};
use godot::prelude::*;

use crate::names::{held, names, read, write};
use crate::player_present::{self as present, Motion, Moving, Posed};
use crate::stock::Stock;

names!(Keys {
    show_own_body,
    arm,
    beacon,
    beacon_marker,
    beacon_pulsed,
    camera,
    crouch = "_crouch",
    crown = "_crown",
    drawn_offset,
    first,
    has_camera,
    hat,
    hat_mount,
    attachment,
    local_view,
    mode,
    motor,
    new_marker = "_new_beacon_marker",
    owner_sees_head,
    person,
    present,
    render_state,
    rig,
    spring_length,
    third_person_distance,
    view_now,
    visible_to_owner,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

static PLAYERS: Stock = Stock::new("airdrift_player.gd", &["present"]);

/// Half life of the arm easing back out, `1 - exp(-8 dt)` a frame (`AirdriftCamera.ARM_RETURN_HALF_LIFE`).
const ARM_RETURN_HALF_LIFE: f64 = 0.086_643_4;
/// `AirdriftCamera.Mode.THIRD_PERSON`.
const THIRD_PERSON: i64 = 1;
/// How far under the person's full height a hat sits (`AirdriftRig.HAT_DROP`).
const HAT_DROP: f32 = 0.3;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimAirdriftPresent {
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimAirdriftPresent {
    /// Presents every player in `players` (id to player). Returns `[figures, speeds, deltas]` for
    /// `GSHumanoidFigureBatch.animate_all`; `hats` follows it. A player whose class overrides `present` is presented by
    /// it, unless `stock` (the stock method itself is asking).
    #[func]
    pub(crate) fn present(&self, players: AnyDictionary, delta: f64, stock: bool) -> VarArray {
        crate::calls::hit("GSSimAirdriftPresent.present");
        let mut posed = Posed::default();
        KEYS.with(|k| {
            for value in players
                .iter_shared()
                .map(|(_, player)| player)
                .collect::<Vec<_>>()
            {
                let Some(mut player) = node(&value) else {
                    continue;
                };
                if !stock && PLAYERS.own(&player) != 0 {
                    player.call(&k.present, &[delta.to_variant()]);
                } else {
                    one(k, &mut player, delta, &mut posed);
                }
            }
        });
        varray![&posed.figures, &posed.speeds, &posed.deltas]
    }

    /// Puts every player's hat on its posed crown: down with a crouch, nodding with the head.
    #[func]
    pub(crate) fn hats(&self, players: AnyDictionary) {
        crate::calls::hit("GSSimAirdriftPresent.hats");
        KEYS.with(|k| {
            for value in players
                .iter_shared()
                .map(|(_, player)| player)
                .collect::<Vec<_>>()
            {
                if let Some(rig) = node(&value).and_then(|p| held::<Node3D>(&p, &k.rig)) {
                    hat(k, &rig);
                }
            }
        });
    }
}

fn node(value: &Variant) -> Option<Gd<Node>> {
    value.try_to::<Option<Gd<Node>>>().ok().flatten()
}

/// What this frame draws of `player`: the state between two ticks for the player simulated here, the interpolated one for
/// everybody else, and the state object it came from.
fn drawn(k: &Keys, controller: &Gd<Object>, local: bool) -> Option<(Moving, Gd<Object>)> {
    let state = if local {
        // The controller blends the last two ticks; one call a frame, for the one local player.
        controller
            .clone()
            .call(&k.render_state, &[])
            .try_to::<Option<Gd<Object>>>()
            .ok()
            .flatten()?
    } else {
        present::state(controller)?
    };
    Some((present::moving(&state), state))
}

fn up(degrees: f64) -> Basis {
    #[allow(clippy::cast_possible_truncation)] // the engine's own angles
    Basis::from_axis_angle(Vector3::UP, degrees.to_radians() as f32)
}

fn one(k: &Keys, player: &mut Gd<Node>, delta: f64, posed: &mut Posed) {
    let local: bool = read(player, &k.has_camera);
    let as_object = player.clone().upcast::<Object>();
    let Some(controller) = present::controller(&as_object) else {
        return;
    };
    let Some((moving, state)) = drawn(k, &controller, local) else {
        return;
    };
    // The view as of this frame's mouse, not as of the last tick.
    let view = if local {
        player.get(&k.view_now).try_to::<Vector2>().ok()
    } else {
        None
    };
    let (yaw, pitch) = view.map_or((moving.yaw, moving.pitch), |v| {
        (f64::from(v.x), f64::from(v.y))
    });
    let offset = if local {
        read::<Vector3>(player, &k.drawn_offset)
    } else {
        Vector3::ZERO
    };
    let camera = held::<Node3D>(player, &k.camera);

    if let Some(mut rig) = held::<Node3D>(player, &k.rig) {
        write(&mut rig, &k.crouch, moving.crouch);
        rig.set_global_basis(up(yaw));
        // The rig hangs off a node that only moves on a tick, so the local one is placed where the frame draws it.
        if local {
            rig.set_global_position(moving.position + offset);
        }
        if let Some(mut person) = held::<Node>(&rig, &k.person) {
            present::set_motion(
                &mut person,
                &Motion {
                    speed: moving.speed(),
                    vertical: f64::from(moving.velocity.y),
                    on_floor: moving.grounded,
                    crouched: moving.crouch > 0.5,
                    downed: false,
                    seated: false,
                    aim: moving.pitch.to_radians(),
                },
            );
            posed.add(&person, moving.speed(), delta);
        }
        if let Some(camera) = &camera {
            own_body(k, player, &mut rig, camera);
        }
    }

    if let Some(mut camera) = camera.clone() {
        let eye = held::<Object>(&controller, &k.motor)
            .and_then(|motor| crate::script_answers::eye(&motor, &state))
            .unwrap_or(moving.position);
        camera.set_global_position(eye + offset);
        camera.set_global_basis(up(yaw));
        look(k, &camera, pitch, delta);
    }

    beacon(k, player, moving.position, camera.is_some(), delta);
}

/// Aims both cameras, and eases the third-person arm back out.
fn look(k: &Keys, camera: &Gd<Node3D>, pitch: f64, delta: f64) {
    #[allow(clippy::cast_possible_truncation)] // the engine's own angles
    let turn = Vector3::new(pitch.to_radians() as f32, 0.0, 0.0);
    if let Some(mut first) = held::<Node3D>(camera, &k.first) {
        first.set_rotation(turn);
    }
    if let Some(mut arm) = held::<Node3D>(camera, &k.arm) {
        arm.set_rotation(turn);
        let length: f64 = read(&arm, &k.spring_length);
        let wanted: f64 = read(camera, &k.third_person_distance);
        let blend = 1.0 - 0.5_f64.powf(delta.max(0.0) / ARM_RETURN_HALF_LIFE);
        // The boom's setter is a script's: only while the length is moving.
        if (wanted - length).abs() > 1e-6 {
            write(
                &mut arm,
                &k.spring_length,
                length + (wanted - length) * blend,
            );
        }
    }
}

/// What the owner's camera draws of their own rig: all of it in third person, the body only in first person with the
/// setting on, nothing otherwise. The setters walk the rig, so only a change is written.
fn own_body(k: &Keys, player: &Gd<Node>, rig: &mut Gd<Node3D>, camera: &Gd<Node3D>) {
    let third = read::<i64>(camera, &k.mode) == THIRD_PERSON;
    let shown = third || read::<bool>(player, &k.show_own_body);
    if read::<bool>(rig, &k.owner_sees_head) != third {
        write(rig, &k.owner_sees_head, third);
    }
    if read::<bool>(rig, &k.visible_to_owner) != shown {
        write(rig, &k.visible_to_owner, shown);
    }
}

fn beacon(k: &Keys, player: &mut Gd<Node>, at: Vector3, local_view: bool, delta: f64) {
    let marker = held::<Node3D>(player, &k.beacon_marker);
    if !read::<bool>(player, &k.beacon) {
        if let Some(mut old) = marker {
            old.queue_free();
            player.set(&k.beacon_marker, &Variant::nil());
        }
        return;
    }
    let marker = marker.or_else(|| {
        let mut made = player
            .call(&k.new_marker, &[])
            .try_to::<Option<Gd<Node3D>>>()
            .ok()
            .flatten()?;
        made.set_name("Beacon");
        player.add_child(&made);
        write(player, &k.beacon_marker, made.clone());
        Some(made)
    });
    let Some(mut marker) = marker else {
        return;
    };
    if read::<bool>(&marker, &k.local_view) != local_view {
        write(&mut marker, &k.local_view, local_view);
    }
    marker.set_global_position(at);
    if present::advance(&mut marker, delta) {
        player.emit_signal(&k.beacon_pulsed, &[at.to_variant()]);
    }
}

fn hat(k: &Keys, rig: &Gd<Node3D>) {
    let Some(mut person) = held::<Node>(rig, &k.person) else {
        return;
    };
    let crown = held::<Node3D>(&person, &k.crown).or_else(|| {
        // The figure builds the mount on the first ask.
        person
            .call(&k.attachment, &[k.hat.to_variant()])
            .try_to::<Option<Gd<Node3D>>>()
            .ok()
            .flatten()
    });
    if let (Some(crown), Some(mut mount)) = (crown, held::<Node3D>(rig, &k.hat_mount))
        && crown.is_inside_tree()
    {
        let drop = Transform3D::new(Basis::IDENTITY, Vector3::new(0.0, -HAT_DROP, 0.0));
        mount.set_global_transform(crown.get_global_transform() * drop);
    }
}
