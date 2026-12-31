//! Native carrier motion, posture and eye queries for GSWeaponPlayerBridge.
use crate::names::names;
use crate::stock::Stock;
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

static PLAYER: Stock = Stock::new(
    "gs_player.gd",
    &["component", "components", "_gather_components", "body"],
);
static ZZ: Stock = Stock::new("zz_player.gd", &["component"]);
static PROP: Stock = Stock::new("ph_player.gd", &["component"]);
static WIPEOUT: Stock = Stock::new("wo_player.gd", &["component"]);
static SWITCH: Stock = Stock::new("gs_player_controller_switch.gd", &["active_controller"]);
static CONTROLLER: Stock = Stock::new("gs_player_controller.gd", &[]);
static CHARACTER: Stock = Stock::new("gs_player_char.gd", &["eye_height"]);
static FPS: Stock = Stock::new("gs_fps_controller.gd", &["motion", "eye_transform"]);
static STATE: Stock = Stock::new("gs_fps_state.gd", &["is_sliding"]);
static TPS: Stock = Stock::new(
    "gs_tps_controller.gd",
    &[
        "motion",
        "eye_transform",
        "_read_transform",
        "character_body",
    ],
);
static TPS_STATE: Stock = Stock::new("gs_tps_state.gd", &["speed"]);
static TPS_RIG: Stock = Stock::new("gs_tps_camera_rig.gd", &["camera_transform"]);

fn find(node: &Gd<Node>, stock: &Stock) -> Option<Gd<Object>> {
    for child in node.get_children().iter_shared() {
        if stock.extends(&child) {
            return Some(child.upcast());
        }
        if !PLAYER.extends(&child)
            && let Some(found) = find(&child, stock)
        {
            return Some(found);
        }
    }
    None
}

fn component(player: &mut Gd<Object>, type_name: &StringName, k: &Keys) -> Option<Gd<Object>> {
    if WIPEOUT.extends(player) && WIPEOUT.own(player) == 0
        || ZZ.extends(player) && ZZ.own(player) == 0
        || PROP.extends(player) && PROP.own(player) == 0
    {
        return if type_name == &k.controller_type {
            player.get("controller").try_to().ok()
        } else {
            None
        };
    }
    if PLAYER.extends(player) && PLAYER.own(player) & 7 == 0 {
        let node = player.clone().try_cast::<Node>().ok()?;
        let stock = if type_name == &k.switch_type {
            &SWITCH
        } else if type_name == &k.controller_type {
            &CONTROLLER
        } else {
            &CHARACTER
        };
        return find(&node, stock);
    }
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
        if SWITCH.extends(&switch) && SWITCH.own(&switch) == 0 {
            return switch
                .get("_controllers")
                .to::<VarDictionary>()
                .get(switch.get("_active"))?
                .try_to()
                .ok();
        }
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
    if FPS.extends(&node)
        && FPS.own(&node) & 1 == 0
        && let Ok(state) = node.get("state").try_to::<Gd<Object>>()
    {
        let velocity = state.get("velocity").to::<Vector3>();
        let sliding = if STATE.own(&state) != 0 {
            state.clone().call("is_sliding", &[]).booleanize()
        } else {
            state.get("_f").to::<PackedFloat64Array>().as_slice()[17] >= 0.0
        };
        let tuning = node.get("tunables").try_to::<Gd<Object>>().ok();
        let flag = |key: &str| tuning.as_ref().is_some_and(|t| t.get(key).booleanize());
        return Motion {
            speed: f64::from(Vector2::new(velocity.x, velocity.z).length()),
            airborne: state.get("mode").to::<i64>() != 0,
            crouched: state.get("crouch_fraction").to::<f64>() > 0.5,
            sliding,
            sprinting: state.get("sprinting").booleanize(),
            sprint_blocks_aim: flag("sprint_blocks_aim"),
            sprint_blocks_fire: tuning.is_some() && !flag("sprint_can_shoot"),
            sprint_shot_follows_barrel: flag("sprint_shot_follows_barrel"),
            ..Motion::default()
        };
    }
    if TPS.extends(&node)
        && TPS.own(&node) & 1 == 0
        && let Ok(mut state) = node.get("state").try_to::<Gd<Object>>()
    {
        let velocity = state.get("velocity").to::<Vector3>();
        let speed = if TPS_STATE.own(&state) != 0 {
            state.call("speed", &[]).to()
        } else {
            f64::from(Vector2::new(velocity.x, velocity.z).length())
        };
        return Motion {
            speed,
            airborne: !state.get("on_floor").booleanize(),
            crouched: state.get("crouched").booleanize(),
            ..Motion::default()
        };
    }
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
    if PLAYER.extends(player)
        && PLAYER.own(player) & 8 == 0
        && let Ok(body) = player.get("_body").try_to::<Gd<Node3D>>()
    {
        return body.get_global_transform();
    }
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

fn height(character: &mut Gd<Object>) -> f64 {
    static VISUAL: Stock = Stock::new("gs_player_char_visual.gd", &["eye_offset"]);
    static MODEL: Stock = Stock::new("gs_player_model_visual.gd", &["eye_offset"]);
    static RIG: Stock = Stock::new("gs_player_model_rig.gd", &["eye_height", "mount"]);
    static DEF: Stock = Stock::new("gs_player_char_def.gd", &["eye_for"]);
    if let Ok(node) = character.clone().try_cast::<Node>() {
        for mut visual in node.get_children().iter_shared() {
            if !VISUAL.extends(&visual) || !visual.get("visual_enabled").booleanize() {
                continue;
            }
            let offered = if MODEL.extends(&visual) && MODEL.own(&visual) == 0 {
                let Some(mut rig) = visual.get("rig").try_to::<Gd<Node3D>>().ok() else {
                    continue;
                };
                if RIG.own(&rig) != 0 {
                    rig.call("eye_height", &[]).to()
                } else {
                    let Some(def) = rig.get("def").try_to::<Gd<Object>>().ok() else {
                        continue;
                    };
                    let slot = def.get("eye_mount").to::<StringName>();
                    if slot.is_empty() {
                        continue;
                    }
                    let mut mounts = rig.get("_mounts").to::<VarDictionary>();
                    let mount = if let Some(cached) = mounts.get(&slot) {
                        cached.try_to::<Gd<Node3D>>().ok()
                    } else {
                        let path = def
                            .get("mounts")
                            .to::<VarDictionary>()
                            .get(GString::from(&slot))
                            .map(|v| v.stringify())
                            .unwrap_or_default();
                        if path.is_empty() {
                            continue;
                        }
                        let root = rig
                            .get("instance")
                            .try_to::<Gd<Node>>()
                            .unwrap_or_else(|_| rig.clone().upcast());
                        let mount = root
                            .get_node_or_null(&NodePath::from(&path.to_string()))
                            .and_then(|n| n.try_cast::<Node3D>().ok());
                        mounts.set(&slot, &mount);
                        mount
                    };
                    let Some(mount) = mount.filter(Gd::is_instance_valid) else {
                        continue;
                    };
                    f64::from((mount.get_global_position().y - rig.get_global_position().y).max(0.))
                }
            } else if VISUAL.own(&visual) != 0 {
                visual.call("eye_offset", &[]).to()
            } else {
                continue;
            };
            if offered >= 0. {
                return offered;
            }
        }
    }
    let Some(mut def) = character.get("_def").try_to::<Gd<Object>>().ok() else {
        return 1.65;
    };
    let crouched = character.get("_crouched").booleanize();
    if DEF.own(&def) != 0 {
        return def.call("eye_for", &vslice![crouched]).to();
    }
    def.get(if crouched {
        "crouch_eye_height"
    } else {
        "eye_height"
    })
    .to()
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
        if FPS.extends(&node) && FPS.own(&node) & 2 == 0 {
            let state = node.get("state").try_to::<Gd<Object>>().ok()?;
            let pos = state.get("position").to::<Vector3>();
            let height = if let Ok(motor) = node.get("motor").try_to::<Gd<Object>>() {
                crate::script_answers::eye(&motor, &state)?.y - pos.y
            } else {
                let tuning = node.get("tunables").try_to::<Gd<Object>>().ok()?;
                (tuning.get("stand_height").to::<f64>() - tuning.get("radius").to::<f64>() * 0.5)
                    as f32
            };
            let yaw = state.get("yaw").to::<f64>().to_radians() as f32;
            let pitch = state.get("pitch").to::<f64>().to_radians() as f32;
            let basis = Basis::from_axis_angle(Vector3::UP, yaw)
                * Basis::from_axis_angle(Vector3::RIGHT, pitch);
            return Some(Transform3D {
                basis,
                origin: pos + Vector3::UP * height,
            });
        }
        if TPS.extends(&node) && TPS.own(&node) & 14 == 0 {
            if let Ok(mut rig) = node.get("rig").try_to::<Gd<Node3D>>() {
                if TPS_RIG.own(&rig) != 0 {
                    return rig.call("camera_transform", &[]).try_to().ok();
                }
                return Some(
                    rig.get("camera")
                        .try_to::<Gd<Node3D>>()
                        .unwrap_or(rig)
                        .get_global_transform(),
                );
            }
            if let Ok(body) = node.get("_body").try_to::<Gd<Node3D>>() {
                return Some(body.get_global_transform());
            }
        }
        return node
            .call(&k.eye_transform, &[])
            .try_to::<Transform3D>()
            .ok();
    }
    let mut character = component(player, &k.char_type, k)?;
    if !character.has_method(&k.eye_height) {
        return None;
    }
    let height = if CHARACTER.extends(&character) && CHARACTER.own(&character) == 0 {
        height(&mut character)
    } else {
        character
            .call(&k.eye_height, &[])
            .try_to::<f64>()
            .unwrap_or(0.)
    };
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

static ZEE_POSTURE: Stock = Stock::new("zee_weapon_rig.gd", &["_posture_now"]);
static POSTURE: Stock = Stock::new("aw_weapon_rig.gd", &["_posture_now"]);

fn bridge(call: &Callable, method: &str) -> Option<(Gd<Object>, i64)> {
    if call.method_name()? != StringName::from(method) {
        return None;
    }
    let script = call.object()?.try_cast::<godot::classes::Script>().ok()?;
    if !script
        .get_path()
        .to_string()
        .ends_with("/gs_weapon_player.gd")
    {
        return None;
    }
    let args = call
        .to_variant()
        .call("get_bound_arguments", &[])
        .try_to::<godot::builtin::AnyArray>()
        .ok()?;
    let player = args.get(0)?.try_to::<Gd<Object>>().ok()?;
    let tick = args.get(1).map_or(0, |value| value.to());
    Some((player, tick))
}

pub(super) fn still(call: &Callable) -> bool {
    if let Some((mut player, _)) = bridge(call, "still_for") {
        return KEYS.with(|k| motion(&controllers(&mut player, k), k).settled());
    }
    call.call(&[]).booleanize()
}

pub(super) fn posture(call: &Callable, unless_still: bool) -> Option<Gd<Object>> {
    let method = if unless_still {
        "posture_unless_still"
    } else {
        "posture_for"
    };
    let carrier = if let Some((player, tick)) = bridge(call, method) {
        Some((player, tick, None))
    } else if !unless_still
        && call.method_name() == Some(StringName::from("_posture_now"))
        && let Some(rig) = call.object()
        && (POSTURE.extends(&rig) && POSTURE.own(&rig) == 0
            || ZEE_POSTURE.extends(&rig) && ZEE_POSTURE.own(&rig) == 0)
    {
        rig.get("_player")
            .try_to::<Gd<Object>>()
            .ok()
            .map(|player| {
                (
                    player,
                    rig.get("_last_tick").to(),
                    Some(rig.get("authority")),
                )
            })
    } else {
        None
    };
    let Some((mut player, tick, authority)) = carrier else {
        return call.call(&[]).try_to().ok();
    };
    KEYS.with(|k| {
        let motion = motion(&controllers(&mut player, k), k);
        if unless_still && motion.settled() {
            return None;
        }
        let mut script = godot::tools::try_load::<godot::classes::Script>(
            "res://addons/gs_weapon/core/gs_weapon_context.gd",
        )
        .ok()?;
        let mut ctx = script.call("new", &[]).try_to::<Gd<Object>>().ok()?;
        ctx.set("tick", &tick.to_variant());
        if let Some(authority) = authority {
            ctx.set("authority", &authority)
        }
        write_posture(&mut ctx, &motion, k);
        Some(ctx)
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
