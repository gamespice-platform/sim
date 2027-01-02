//! game-zombie-zone's two per-tick holds: the survivors a monster has slowed (`zz_monster_host.tick`) and the zombie
//! bodies turned players drive (`zz_possession.tick`).

use godot::classes::{Node, Node3D};
use godot::prelude::*;

/// `ZzPlayer.SCRIPT_HOOKS` bits read here.
const OWN_ALIVE: i64 = 1 << 4;
const OWN_UP: i64 = 1 << 9;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzHolds;

fn object(of: &Gd<Object>, property: &str) -> Option<Gd<Object>> {
    of.get(property)
        .try_to::<Gd<Object>>()
        .ok()
        .filter(|o| o.is_instance_valid())
}

fn whole(of: &Gd<Object>, property: &str) -> i64 {
    of.get(property).try_to_relaxed::<i64>().unwrap_or(0)
}

fn found(of: &VarDictionary, key: &Variant) -> Option<Gd<Object>> {
    of.get(key)?
        .try_to::<Gd<Object>>()
        .ok()
        .filter(|o| o.is_instance_valid())
}

static POSSESSION: crate::stock::Stock =
    crate::stock::Stock::new("zz_possession.gd", &["_body_lost", "release", "body_of"]);
static DRIVE: crate::stock::Stock = crate::stock::Stock::new("gs_npc_drive.gd", &["release"]);

fn release(possession: &mut Gd<Object>, player: &Variant) {
    if POSSESSION.own(possession) & 6 != 0 {
        possession.call("release", std::slice::from_ref(player));
        return;
    }
    let mut holds = possession.get("holds").to::<VarDictionary>();
    let id = holds.get(player).map_or(0, |v| v.to::<i64>());
    if id == 0 {
        return;
    }
    holds.remove(player);
    let brain = object(possession, "game")
        .and_then(|game| object(&game, "horde"))
        .and_then(|horde| object(&horde, "spawner"))
        .and_then(|spawner| crate::gs_npc_ai::npc::by_id(&spawner, id))
        .and_then(|npc| object(&npc, "brain"));
    if let Some(mut drive) = brain.and_then(|brain| object(&brain, "drive")) {
        if DRIVE.extends(&drive) && DRIVE.own(&drive) == 0 {
            drive.set("active", &false.to_variant());
            drive.set("holder", &StringName::default().to_variant());
            drive.set("move", &Vector2::ZERO.to_variant());
            drive.set("buttons", &0i64.to_variant());
            drive.set("_pressed", &0i64.to_variant());
        } else {
            drive.call("release", &[]);
        }
    }
    possession.emit_signal("changed", vslice![*player, 0i64]);
}

pub(crate) fn body_lost(possession: &mut Gd<Object>, player: &Variant) {
    if !POSSESSION.extends(possession) || POSSESSION.own(possession) & 1 != 0 {
        possession.call("_body_lost", std::slice::from_ref(player));
        return;
    }
    let Some(game) = object(possession, "game") else {
        return;
    };
    let survivor = found(&game.get("players").to::<VarDictionary>(), player);
    let last = survivor
        .as_ref()
        .map_or(Vector3::ZERO, |p| p.get("global_position").to());
    release(possession, player);
    if !survivor.is_some_and(|p| whole(&p, "life") == 2) || !game.get("authoritative").booleanize()
    {
        return;
    }
    let (Some(mut spec), Some(map)) = (object(&game, "spectate"), object(&game, "map")) else {
        return;
    };
    let height = crate::zz_asks::kill_height(&map) + 8.;
    let tick = whole(&game, "_tick");
    #[cfg(all(feature = "motor", feature = "players"))]
    crate::spectate::zz_died(
        &mut spec,
        player,
        &StringName::default(),
        false,
        last,
        height,
        tick,
    );
    #[cfg(not(all(feature = "motor", feature = "players")))]
    spec.call(
        "on_died",
        vslice![player, StringName::default(), false, last, height, tick],
    );
}

pub(crate) fn camera_at(
    camera: &Gd<godot::classes::Camera3D>,
    mask: i64,
    focus: Vector3,
    look: Basis,
    back: f64,
    exclude: &Array<Rid>,
) -> Transform3D {
    use godot::classes::PhysicsRayQueryParameters3D;
    let want = focus + look.col_c() * back as f32;
    let mut at = want;
    if let Some(mut space) = camera
        .get_world_3d()
        .and_then(|world| world.get_direct_space_state())
    {
        let mut query = PhysicsRayQueryParameters3D::new_gd();
        query.set_from(focus);
        query.set_to(want);
        query.set_collision_mask(mask as u32);
        query.set_exclude(exclude);
        if let Some(hit) = space.intersect_ray(&query).get("position") {
            let room = (focus.distance_to(hit.to()) - 0.3).max(0.);
            at = focus + (want - focus).try_normalized().unwrap_or_default() * room;
        }
    }
    Transform3D::new(look, at)
}

#[godot_api]
impl GSSimZzHolds {
    #[func]
    fn camera_at(
        camera: Gd<godot::classes::Camera3D>,
        mask: i64,
        focus: Vector3,
        look: Basis,
        back: f64,
        exclude: Array<Rid>,
    ) -> Transform3D {
        camera_at(&camera, mask, focus, look, back, &exclude)
    }
    #[func]
    fn lost(mut possession: Gd<Object>, player: StringName) {
        let _entered = crate::stock::entered(&possession, "_body_lost");
        body_lost(&mut possession, &player.to_variant())
    }
    #[func]
    fn release_hold(mut possession: Gd<Object>, player: StringName) {
        let _entered = crate::stock::entered(&possession, "release");
        release(&mut possession, &player.to_variant())
    }
    /// Keeps the slowed survivors of [param slowed] (id to the game time it ends) slowed until then. [param game] is
    /// given only when its script looks players up itself; [param hooks] is each player script's override mask.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn slowed(
        &self,
        mut slowed: VarDictionary,
        players: VarDictionary,
        game: Option<Gd<Object>>,
        now: f64,
        dead: i64,
        up: i64,
        tagged: Variant,
    ) {
        crate::calls::hit("GSSimZzHolds.slowed");
        let ids: Vec<Variant> = slowed.keys_array().iter_shared().collect();
        let mut masks: Vec<(InstanceId, i64)> = Vec::new();
        for id in ids {
            let until = slowed
                .get(&id)
                .and_then(|v| v.try_to_relaxed::<f64>().ok())
                .unwrap_or(0.0);
            let player = match &game {
                Some(game) => crate::zz_asks::player(game, &id),
                None => found(&players, &id),
            };
            let Some(mut player) = player.filter(|p| now < until && p.is_instance_valid()) else {
                slowed.remove(&id);
                continue;
            };
            let hooks = player.get_script().map_or(0, |script| {
                let key = script.instance_id();
                if let Some((_, mask)) = masks.iter().find(|(k, _)| *k == key) {
                    return *mask;
                }
                let mask = player
                    .call("_script_hooks", &[])
                    .try_to_relaxed()
                    .unwrap_or(0);
                masks.push((key, mask));
                mask
            });
            let life = whole(&player, "life");
            let healthy = object(&player, "health").is_none_or(|h| h.get("alive").booleanize());
            let alive = if hooks & OWN_ALIVE != 0 {
                player.call("is_alive", &[]).booleanize()
            } else {
                life != dead && healthy
            };
            if !alive {
                slowed.remove(&id);
                continue;
            }
            let standing = if hooks & OWN_UP != 0 {
                player.call("is_up", &[]).booleanize()
            } else {
                life == up && healthy
            };
            if standing && let Some(mut controller) = object(&player, "controller") {
                controller.call("add_modifier", std::slice::from_ref(&tagged));
            }
        }
    }

    /// Feeds each holder's latest command to the body they took. Returns the holders whose body is gone, for the
    /// script's rules to release.
    #[func]
    pub(crate) fn possessed(
        &self,
        holds: VarDictionary,
        players: VarDictionary,
        npcs: VarDictionary,
        fire: i64,
        shove: i64,
    ) -> VarArray {
        crate::calls::hit("GSSimZzHolds.possessed");
        let mut lost = VarArray::new();
        for (id, held) in holds.iter_shared() {
            let npc = found(&npcs, &held);
            let player = found(&players, &id);
            let body = npc
                .as_ref()
                .filter(|n| n.get("alive").booleanize())
                .and_then(|n| object(n, "node"));
            let brain = npc.as_ref().and_then(|n| object(n, "brain"));
            let (Some(body), Some(mut player), Some(mut brain)) = (body, player, brain) else {
                lost.push(&id);
                continue;
            };

            // The dead player's own position rides the body: interest is by distance from the player.
            if let Some(controller) = object(&player, "controller") {
                let at = match body.clone().try_cast::<Node3D>() {
                    Ok(node) => node.get_global_position(),
                    Err(node) => node
                        .try_cast::<Node>()
                        .ok()
                        .and_then(|n| n.get("global_position").try_to::<Vector2>().ok())
                        .map_or(Vector3::ZERO, |p| Vector3::new(p.x, 0.0, p.y)),
                };
                if let Some(mut state) = object(&controller, "state") {
                    state.set("position", &at.to_variant());
                }
                player.set("global_position", &at.to_variant());
            }

            let Some(command) = object(&player, "input_move") else {
                continue;
            };
            let Some(mut drive) = object(&brain, "drive") else {
                continue;
            };
            let held_buttons = whole(&command, "buttons");
            let mut buttons = 0;
            if held_buttons & fire != 0 {
                buttons |= 1;
            }
            // The shove key is the body's trick: a leap, a charge, a spit.
            if held_buttons & shove != 0 {
                buttons |= 2;
            }
            // `GSNpcDrive.feed`.
            let stick = command
                .get("move")
                .try_to::<Vector2>()
                .unwrap_or(Vector2::ZERO);
            let length = stick.length();
            let stick = if length > 1.0 { stick / length } else { stick };
            let pressed = whole(&drive, "_pressed") | (buttons & !whole(&drive, "buttons"));
            let turn = command
                .get("yaw")
                .try_to_relaxed::<f64>()
                .unwrap_or(0.0)
                .to_radians();
            drive.set("move", &stick.to_variant());
            drive.set("yaw", &turn.to_variant());
            drive.set("_pressed", &pressed.to_variant());
            drive.set("buttons", &buttons.to_variant());
            // Up and down is the game's own (GSNpcDrive is flat): a spit or a rock goes where they look.
            let pitch = command
                .get("pitch")
                .try_to_relaxed::<f64>()
                .unwrap_or(0.0)
                .to_radians();
            brain.set("drive_pitch", &pitch.to_variant());
        }
        lost
    }
}
