//! The rig's live use signal. Replay stays silent and predicted hits wait for the server.
use super::{GSSimFcRecoil, kick_spring};
use crate::any_dict::AnyPush as _;
use crate::game_frame::obj;
use crate::gs_fx::{desk::GSSimFxDesk, shake::GSSimFxShake};
use crate::stock::Stock;
use godot::classes::{
    Decal, PhysicsDirectSpaceState3D, PhysicsPointQueryParameters3D, PhysicsRayQueryParameters3D,
};
use godot::prelude::*;

type Obj = Gd<Object>;

static PLAYER: Stock = Stock::new("fc_player_build.gd", &["_on_used"]);
static CLIENT: Stock = Stock::new("fc_client_hud_and_camera.gd", &["_on_local_used"]);
static RECOIL: Stock = Stock::new("fc_recoil_view.gd", &["kick"]);
static PREWARM: Stock = Stock::new("fc_client_prewarm.gd", &["weapon_draws_shots"]);
static RIG: Stock = Stock::new("aw_weapon_rig.gd", &["shot_fx"]);
static PRESENT: Stock = Stock::new(
    "fc_presentation_vars_and_frame.gd",
    &["on_used", "_space", "on_fired", "on_impact"],
);
static FX: Stock = Stock::new(
    "gs_fx_manager.gd",
    &[
        "spawn",
        "spawn_decal",
        "spawn_on_surface",
        "spawn_penetration_decals",
        "spawn_ricochet_decals",
    ],
);

#[godot_api(secondary)]
impl GSSimFcRecoil {
    #[func]
    fn player_used(&self, outcome: Option<Obj>, mut player: Obj) {
        if PLAYER.own(&player) != 0 {
            player.call("_on_used", &[outcome.to_variant()]);
            return;
        }
        Self::player_stock(outcome, player);
    }

    #[func]
    fn player_stock(outcome: Option<Obj>, mut player: Obj) {
        if obj(&player, "camera").is_some()
            && let Some(mut view) = obj(&player, "recoil_view")
        {
            if !RECOIL.extends(&view) || RECOIL.own(&view) != 0 {
                view.call("kick", &[outcome.to_variant()]);
            } else {
                Self::kick(view, outcome.clone());
            }
        }
        player.emit_signal("used", &[outcome.to_variant()]);
    }

    #[func]
    fn client_used(&self, outcome: Option<Obj>, mut client: Obj) {
        if CLIENT.own(&client) != 0 {
            client.call("_on_local_used", &[outcome.to_variant()]);
            return;
        }
        Self::client_stock(outcome, client);
    }

    #[func]
    fn client_stock(outcome: Option<Obj>, mut client: Obj) {
        let (Some(mut present), Some(shot)) = (obj(&client, "presentation"), outcome) else {
            return;
        };
        if !shot.get("used").booleanize() {
            return;
        }
        let draws = if PREWARM.own(&client) != 0 {
            client.call("weapon_draws_shots", &[]).booleanize()
        } else {
            Self::draws_shots(client)
        };
        if !PRESENT.extends(&present) || PRESENT.own(&present) & 1 != 0 {
            present.call("on_used", vslice![shot, draws]);
        } else {
            Self::present(present, Some(shot), draws);
        }
    }

    #[func]
    fn kick(view: Obj, outcome: Option<Obj>) {
        let (Some(mut spring), Some(shot)) = (obj(&view, "_recoil"), outcome) else {
            return;
        };
        spring.set("max_pitch", &view.get("max_pitch"));
        kick_spring(&mut spring, &shot);
    }

    #[func]
    pub(crate) fn draws_shots(client: Obj) -> bool {
        let Some(mut rig) = obj(&client, "player").and_then(|player| obj(&player, "weapons"))
        else {
            return false;
        };
        if RIG.extends(&rig) && RIG.own(&rig) == 0 {
            return obj(&rig, "_fx").is_some();
        }
        rig.has_method("shot_fx") && !rig.call("shot_fx", &[]).is_nil()
    }

    #[func]
    fn present(mut view: Obj, outcome: Option<Obj>, draws: bool) {
        let Some(outcome) = outcome.filter(|shot| shot.get("used").booleanize()) else {
            return;
        };
        if view.get("_first_shot").booleanize() {
            view.set("_first_shot", &false.to_variant());
            view.call_deferred("_record_first_shot", &[]);
        }
        let hooks = PRESENT.own(&view);
        for row in outcome.get("shots").to::<AnyArray>().iter_shared() {
            let Ok(shot) = row.try_to::<Obj>() else {
                continue;
            };
            let id = shot.get("weapon_id").to::<StringName>();
            let direction = shot.get("direction").to::<Vector3>();
            if !draws {
                let mut muzzle = facing(shot.get("origin").to(), direction);
                muzzle.origin += muzzle.basis * Vector3::new(0.12, -0.14, -0.55);
                let gun = if id.is_empty() {
                    StringName::from("rifle")
                } else {
                    id.clone()
                };
                if hooks & 4 != 0 {
                    view.call("on_fired", vslice![gun, muzzle, true]);
                } else {
                    Self::fired(view.clone(), gun, muzzle, true);
                }
            }
            let space = if hooks & 2 != 0 {
                view.call("_space", &[]).try_to().ok()
            } else {
                view.clone()
                    .try_cast::<Node>()
                    .ok()
                    .filter(|node| node.is_inside_tree())
                    .and_then(|node| node.get_viewport())
                    .and_then(|viewport| viewport.find_world_3d())
                    .and_then(|world| world.get_direct_space_state())
            };
            let mut sky = Sky::new(space, direction);
            for point in shot.get("impacts").to::<AnyArray>().iter_shared() {
                let at = point.to::<Vector3>();
                if sky.contains(at) {
                    continue;
                }
                let transform = facing(at, direction);
                if draws {
                    hole(&view, transform, &id);
                } else if hooks & 8 != 0 {
                    view.call("on_impact", vslice![transform, false, id]);
                } else {
                    Self::impact(view.clone(), transform, false, id.clone());
                }
            }
            if let Some(fx) = obj(&view, "fx") {
                marks(&fx, sky.filter(shot.get("penetrations").to()), true);
                marks(&fx, sky.filter(shot.get("ricochets").to()), false);
            }
        }
    }

    #[func]
    fn fired(view: Obj, id: StringName, muzzle: Transform3D, mine: bool) {
        if !layered(&view, &id, muzzle.origin) {
            play(
                &view,
                StringName::from(&format!("fire_{id}")),
                muzzle.origin,
            );
        }
        let Some(mut fx) = obj(&view, "fx") else {
            return;
        };
        spawn(&mut fx, "muzzle_flash", muzzle, false);
        if mine && let Some(mut shake) = obj(&fx, "shake") {
            if let Ok(mut native) = shake.get("_n").try_to::<Gd<GSSimFxShake>>() {
                native.bind_mut().hit(0.08);
            } else {
                shake.call("add", vslice![0.08]);
            }
        }
    }

    #[func]
    fn impact(view: Obj, at: Transform3D, player: bool, id: StringName) {
        if !player && !hole(&view, at, &id) {
            return;
        }
        play(&view, StringName::from("impact"), at.origin);
        if let Some(mut fx) = obj(&view, "fx") {
            let surface = !player && fx.has_method("spawn_on_surface");
            spawn(&mut fx, "impact_spark", at, surface);
        }
    }

    #[func]
    fn fit_hole(hole: Option<Gd<Node>>, id: StringName, sizes: VarDictionary) {
        let Some(mut decal) = hole
            .and_then(|node| node.get_node_or_null("Decal"))
            .and_then(|node| node.try_cast::<Decal>().ok())
        else {
            return;
        };
        let width = sizes
            .get(&id)
            .and_then(|size| size.try_to_relaxed::<f64>().ok())
            .unwrap_or(0.06) as f32;
        let depth = decal.get_size().y;
        decal.set_size(Vector3::new(width, depth, width));
    }
}

fn facing(at: Vector3, direction: Vector3) -> Transform3D {
    let forward = if direction.length_squared() > 0.0 {
        direction.normalized_or_zero()
    } else {
        Vector3::FORWARD
    };
    let up = if forward.dot(Vector3::UP).abs() > 0.99 {
        Vector3::RIGHT
    } else {
        Vector3::UP
    };
    Transform3D::new(Basis::looking_at_ex(forward).up(up).done(), at)
}

#[cfg(feature = "audio")]
fn layered(view: &Obj, id: &StringName, at: Vector3) -> bool {
    let Some(mut shots) = obj(view, "shots") else {
        return false;
    };
    let class = match id.to_string().as_str() {
        "rifle" => "shot_rifle",
        "shotgun" => "shot_shotgun",
        "rail" => "shot_sniper",
        _ => return false,
    };
    let class = StringName::from(class);
    static SHOTS: Stock = Stock::new("gs_shot_player.gd", &["fire"]);
    if !SHOTS.extends(&shots) || SHOTS.own(&shots) != 0 {
        let result = shots.call("fire", vslice![class, at]);
        return result
            .try_to::<Obj>()
            .is_ok_and(|r| r.get("ok").booleanize());
    }
    crate::shot_report::play_layers(&shots, &class, at, false, 1.0).is_some()
}

#[cfg(not(feature = "audio"))]
fn layered(_: &Obj, _: &StringName, _: Vector3) -> bool {
    false
}

fn play(view: &Obj, id: StringName, at: Vector3) {
    let Some(mut audio) = obj(view, "audio") else {
        return;
    };
    #[cfg(feature = "audio")]
    if let Ok(manager) = audio.clone().try_cast::<Node>()
        && let Some(desk) = crate::shot_player::desk_of(&manager)
    {
        desk.bind().play_at(&id, at, 1.0, 1.0);
        return;
    }
    audio.call("play_at", vslice![id, at]);
}

fn desk(fx: &Obj, hook: u32) -> Option<Gd<GSSimFxDesk>> {
    if !FX.extends(fx) || FX.own(fx) & hook != 0 {
        return None;
    }
    fx.get("_desk").try_to().ok()
}

fn spawn(fx: &mut Obj, id: &str, at: Transform3D, surface: bool) {
    let id = StringName::from(id);
    if let Some(desk) = desk(fx, if surface { 4 } else { 1 }) {
        if surface {
            GSSimFxDesk::spawn_on(desk, id, at, false);
        } else {
            GSSimFxDesk::spawn(desk, id, at, 1.0);
        }
    } else {
        fx.call(
            if surface { "spawn_on_surface" } else { "spawn" },
            vslice![id, at],
        );
    }
}

fn hole(view: &Obj, at: Transform3D, id: &StringName) -> bool {
    let Some(mut fx) = obj(view, "fx") else {
        return false;
    };
    let name = StringName::from("bullet_hole");
    let node = if let Some(desk) = desk(&fx, 2) {
        GSSimFxDesk::spawn_on(desk, name, at, true)
    } else {
        fx.call("spawn_decal", vslice![name, at]).try_to().ok()
    };
    if node.is_none() {
        return false;
    }
    GSSimFcRecoil::fit_hole(node, id.clone(), view.get("_hole_sizes").to());
    true
}

fn marks(fx: &Obj, rows: AnyArray, penetration: bool) {
    if rows.is_empty() {
        return;
    }
    let Some(desk) = desk(fx, if penetration { 8 } else { 16 }) else {
        fx.clone().call(
            if penetration {
                "spawn_penetration_decals"
            } else {
                "spawn_ricochet_decals"
            },
            &[rows.to_variant()],
        );
        return;
    };
    let id = StringName::from("bullet_hole");
    if penetration {
        GSSimFxDesk::penetrations(desk, rows, id);
    } else {
        GSSimFxDesk::ricochets(desk, rows, id);
    }
}

const SKY_BIT: u32 = 1 << 21;
struct Sky {
    space: Option<Gd<PhysicsDirectSpaceState3D>>,
    direction: Vector3,
    point: Gd<PhysicsPointQueryParameters3D>,
    ray: Gd<PhysicsRayQueryParameters3D>,
}

impl Sky {
    fn new(space: Option<Gd<PhysicsDirectSpaceState3D>>, direction: Vector3) -> Self {
        let mut point = PhysicsPointQueryParameters3D::new_gd();
        point.set_collision_mask(SKY_BIT);
        point.set_collide_with_bodies(false);
        point.set_collide_with_areas(true);
        let mut ray = PhysicsRayQueryParameters3D::new_gd();
        ray.set_collision_mask(SKY_BIT);
        ray.set_collide_with_bodies(false);
        ray.set_collide_with_areas(true);
        Self {
            space,
            direction: direction.normalized_or_zero(),
            point,
            ray,
        }
    }

    fn is_sky(hit: &VarDictionary) -> bool {
        hit.get("collider")
            .and_then(|value| value.try_to::<Gd<Node>>().ok())
            .is_some_and(|node| node.is_in_group("arena_sky"))
    }

    fn contains(&mut self, at: Vector3) -> bool {
        let Some(space) = self.space.as_mut() else {
            return false;
        };
        if !at.is_finite() {
            return false;
        }
        let dir = self.direction;
        self.point.set_position(at + dir * 0.05);
        if space
            .intersect_point_ex(&self.point)
            .max_results(4)
            .done()
            .iter_shared()
            .any(|hit| Self::is_sky(&hit))
        {
            return true;
        }
        if !dir.is_finite() || dir == Vector3::ZERO {
            return false;
        }
        self.ray.set_from(at - dir * 0.1);
        self.ray.set_to(at + dir * 0.2);
        Self::is_sky(&space.intersect_ray(&self.ray))
    }

    fn filter(&mut self, rows: AnyArray) -> AnyArray {
        let kept = crate::any_dict::no_array();
        for row in rows.iter_shared() {
            let mark = crate::any_dict::element(&row);
            let sky = ["entry", "exit", "point"]
                .into_iter()
                .filter_map(|key| mark.get(key))
                .any(|point| self.contains(point.to()));
            if !sky {
                kept.push(&row);
            }
        }
        kept
    }
}
