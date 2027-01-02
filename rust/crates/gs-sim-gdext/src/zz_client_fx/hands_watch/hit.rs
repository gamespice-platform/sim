//! Confirmation comes from the network or the local server. Only the confirmed hit shows a marker.
#[cfg(not(feature = "npc_limbs"))]
mod wound;
use super::{GSSimZzHandsWatch, Obj, object, says_again};
use crate::game_frame::obj;
use crate::stock::Stock;
use godot::prelude::*;

static RIG: Stock = Stock::new("zee_weapon_rig.gd", &["shot_fx"]);
static FX: Stock = Stock::new("zee_shot_fx.gd", &["play_body_hit"]);
static WORLD: Stock = Stock::new("zz_world_view.gd", &["kind_of", "wound_near"]);
static AUDIO: Stock = Stock::new("zz_audio.gd", &["gore_at", "cue_at", "cue", "at"]);
static HUD: Stock = Stock::new("zz_hud_base.gd", &["confirm_hit"]);
static BLOOD: Stock = Stock::new("zz_blood.gd", &["on_body_hit", "splat_behind", "splat_ray"]);

#[godot_api(secondary)]
impl GSSimZzHandsWatch {
    #[func]
    #[allow(clippy::too_many_arguments)] // The arguments are the script API.
    fn local_hit(
        &self,
        id: StringName,
        victim: i64,
        amount: f64,
        point: Vector3,
        killed: bool,
        headshot: bool,
        client: Obj,
    ) {
        if id == "local" {
            self.confirmed(victim, amount, point, killed, headshot, client);
        }
    }

    #[func]
    fn confirmed(
        &self,
        victim: i64,
        amount: f64,
        point: Vector3,
        killed: bool,
        headshot: bool,
        mut client: Obj,
    ) {
        if says_again(&client, &["_on_hit"]) {
            client.call("_on_hit", vslice![victim, amount, point, killed, headshot]);
        } else {
            Self::hit_stock(client, victim, amount, point, killed, headshot);
        }
    }

    #[func]
    fn hit_stock(
        mut client: Obj,
        victim: i64,
        amount: f64,
        point: Vector3,
        killed: bool,
        headshot: bool,
    ) {
        if let Some(mut hud) = obj(&client, "hud") {
            hud.set("hit_numbers_enabled", &client.get("_hit_numbers"));
            if !HUD.extends(&hud) || HUD.own(&hud) != 0 {
                hud.call(
                    "confirm_hit",
                    vslice![victim, amount, point, killed, headshot],
                );
            } else {
                Self::marker(hud, victim, amount, point, killed, headshot);
            }
        }
        let rig = obj(&client, "weapons");
        if says_again(&client, &["_draw_body_hit"]) {
            client.call("_draw_body_hit", vslice![rig, point]);
        } else {
            Self::draw_body_hit(client.clone(), rig, point);
        }
        if let Some(mut hands) = obj(&client, "hands")
            && let Some(player) = obj(&client, "player")
        {
            super::hit(&mut hands, &player, point);
        }
        if let Some(mut world) = obj(&client, "world_view") {
            if !killed {
                if !WORLD.extends(&world) || WORLD.own(&world) & 2 != 0 {
                    world.call("wound_near", vslice![point]);
                } else {
                    Self::wound_near(world.clone(), point);
                }
            }
            if let Some(audio) = obj(&client, "audio") {
                let kind = if !WORLD.extends(&world) || WORLD.own(&world) & 1 != 0 {
                    world.call("kind_of", vslice![victim]).to::<StringName>()
                } else {
                    world
                        .get("_zombies")
                        .to::<VarDictionary>()
                        .get(victim)
                        .and_then(|row| crate::any_dict::element(&row).get("kind"))
                        .map_or_else(StringName::default, |kind| kind.to())
                };
                if !kind.is_empty() {
                    sound(audio, kind, point, killed, headshot);
                }
            }
        }
        let camera = client
            .clone()
            .try_cast::<Node>()
            .ok()
            .and_then(|node| node.get_viewport())
            .and_then(|viewport| viewport.get_camera_3d());
        if let (Some(camera), Some(mut blood)) = (camera, obj(&client, "blood")) {
            let from = camera.get_global_position();
            if !BLOOD.extends(&blood) || BLOOD.own(&blood) != 0 {
                blood.call("on_body_hit", vslice![victim, point, from]);
            } else {
                Self::blood(blood, victim, point, from, 4.0);
            }
        }
    }

    #[func]
    fn wound_near(world: Obj, point: Vector3) {
        #[cfg(all(feature = "zombie", feature = "figure", feature = "present"))]
        {
            let Ok(views) = world
                .get("_views")
                .try_to::<Gd<crate::zz::views::GSSimZombieViews>>()
            else {
                return;
            };
            let hit = views.bind().nearest(point, 1.4);
            if let Some(mut view) = hit {
                static VIEW: Stock = Stock::new("zz_zombie_view.gd", &["wound_at"]);
                if !VIEW.extends(&view) || VIEW.own(&view) != 0 {
                    view.call("wound_at", vslice![point]);
                } else {
                    Self::wound(view, point, 0.09);
                }
            }
        }
    }

    #[func]
    fn wound(view: Gd<Node3D>, point: Vector3, size: f64) {
        let Ok(skeleton) = view
            .get("_skeleton")
            .try_to::<Gd<godot::classes::Skeleton3D>>()
        else {
            return;
        };
        if !view.get("kind").to::<StringName>().is_empty() {
            #[cfg(feature = "npc_limbs")]
            crate::npc_limbs::gibs::wounds::mark(skeleton, point, size);
            #[cfg(not(feature = "npc_limbs"))]
            wound::mark(skeleton, point, size);
        }
    }

    #[func]
    fn marker(hud: Obj, victim: i64, amount: f64, point: Vector3, killed: bool, headshot: bool) {
        let Some(feedback) = obj(&hud, "hit_fx") else {
            return;
        };
        if let Some(marker) = obj(&feedback, "marker")
            && let Ok(mut control) = marker.try_cast::<godot::classes::Control>()
        {
            crate::hud_piece::marker::flash(&mut control, killed, headshot);
        }
        if amount > 0.0
            && hud.get("hit_numbers_enabled").booleanize()
            && let Some(numbers) = obj(&feedback, "numbers")
            && let Ok(mut control) = numbers.try_cast::<godot::classes::Control>()
        {
            crate::hud_piece::marker::add(
                &mut control,
                victim,
                amount,
                point,
                Vector2::new(f32::NAN, f32::NAN),
                headshot,
            );
        }
    }

    #[func]
    fn blood(
        blood: Obj,
        victim: i64,
        point: Vector3,
        from: Vector3,
        reach: f64,
    ) -> Option<Gd<Node3D>> {
        crate::gs_fx::blood::body(&blood, victim, point, from, reach, 1.0)
    }

    #[func]
    fn remote_splat(&self, point: Vector3, normal: Vector3, client: Obj) {
        let Some(mut blood) = obj(&client, "blood") else {
            return;
        };
        static SPLATS: Stock = Stock::new("gs_fx_blood.gd", &["splat_at"]);
        if !SPLATS.extends(&blood) || SPLATS.own(&blood) != 0 {
            blood.call("splat_at", vslice![point, normal]);
        } else {
            crate::gs_fx::blood::splat_at(&mut blood, point, normal, 60.0);
        }
    }

    #[func]
    fn remote_marks(&self, marks: AnyArray, client: Obj) {
        let fx = obj(&client, "game").and_then(|game| obj(&game, "effects"));
        Self::marks(fx, marks);
    }

    #[func]
    fn marks(fx: Option<Obj>, marks: AnyArray) -> i64 {
        let Some(mut fx) = fx else { return 0 };
        if !obj(&fx, "config").is_some_and(|cfg| cfg.get("penetration_decals").booleanize()) {
            return 0;
        }
        static MANAGER: Stock = Stock::new("gs_fx_manager.gd", &["spawn_decal"]);
        let native = MANAGER.extends(&fx) && MANAGER.own(&fx) == 0;
        let desk = if native {
            fx.get("_desk")
                .try_to::<Gd<crate::gs_fx::desk::GSSimFxDesk>>()
                .ok()
        } else {
            None
        };
        let id = StringName::from("bullet_hole");
        let mut placed = 0;
        for row in marks.iter_shared() {
            let Ok(mark) = row.try_to::<AnyArray>() else {
                continue;
            };
            if mark.len() < 2 {
                continue;
            }
            let normal = mark.at(1).to::<Vector3>();
            let point = mark.at(0).to::<Vector3>();
            let up = if normal.y.abs() < 0.99 {
                Vector3::UP
            } else {
                Vector3::RIGHT
            };
            let at = Transform3D::new(
                Basis::looking_at_ex(-normal).up(up).done(),
                point + normal * 0.05,
            );
            let made = if let Some(desk) = desk.as_ref() {
                crate::gs_fx::desk::GSSimFxDesk::spawn_on(desk.clone(), id.clone(), at, true)
                    .is_some()
            } else {
                !fx.call("spawn_decal", vslice![id, at]).is_nil()
            };
            if made {
                placed += 1;
            }
        }
        placed
    }

    #[func]
    fn draw_body_hit(client: Obj, rig: Option<Obj>, point: Vector3) {
        let Some(mut rig) = rig.filter(Gd::is_instance_valid) else {
            return;
        };
        let fx = if RIG.extends(&rig) && RIG.own(&rig) == 0 {
            obj(&rig, "_fx")
        } else if rig.has_method("shot_fx") {
            object(rig.call("shot_fx", &[]))
        } else {
            None
        };
        let Some(mut fx) = fx else { return };
        let from = obj(&client, "player").map_or(point + Vector3::UP, |player| {
            player.get("global_position").to::<Vector3>() + Vector3::UP * 1.6
        });
        if FX.extends(&fx)
            && FX.own(&fx) == 0
            && let Ok(mut node) = fx.clone().try_cast::<Node3D>()
        {
            crate::gs_weapon::zee::fx::body_hit(&mut node, point, point - from);
        } else if fx.has_method("play_body_hit") {
            fx.call("play_body_hit", vslice![point, point - from]);
        }
    }
}

fn sound(mut audio: Obj, kind: StringName, point: Vector3, killed: bool, headshot: bool) {
    let hooks = AUDIO.own(&audio);
    if killed {
        if !AUDIO.extends(&audio) || hooks & 1 != 0 {
            audio.call("gore_at", vslice![point, headshot]);
            return;
        }
        let sound = if headshot {
            "real_gore_bone"
        } else {
            "real_gore_splat"
        };
        play(&mut audio, StringName::from(sound), point, 0.9);
        return;
    }
    let hurt = StringName::from("hurt");
    if !AUDIO.extends(&audio) || hooks & 2 != 0 {
        audio.call("cue_at", vslice![kind, hurt, point, 0.8]);
        return;
    }
    let sound = if hooks & 4 != 0 {
        audio.call("cue", vslice![kind, hurt]).to::<StringName>()
    } else {
        let cues = audio.get("_cues").to::<VarDictionary>();
        let Some(row) = cues.get(&kind) else { return };
        let Some(id) = crate::any_dict::element(&row).get("hurt") else {
            return;
        };
        let sound = StringName::from(&id.stringify());
        if sound.is_empty() {
            return;
        }
        let Some(catalogue) = obj(&audio, "manager").and_then(|manager| obj(&manager, "catalogue"))
        else {
            return;
        };
        if !catalogue
            .get("_by_id")
            .to::<VarDictionary>()
            .contains_key(&sound)
        {
            return;
        }
        sound
    };
    if !sound.is_empty() {
        play(&mut audio, sound, point, 0.8);
    }
}

fn play(audio: &mut Obj, id: StringName, point: Vector3, volume: f64) {
    #[cfg(feature = "audio")]
    if AUDIO.own(audio) & 8 == 0
        && let Some(manager) = obj(audio, "manager")
        && let Ok(node) = manager.try_cast::<Node>()
        && let Some(desk) = crate::shot_player::desk_of(&node)
    {
        desk.bind().play_at(&id, point, volume, 1.0);
        return;
    }
    audio.call("at", vslice![id, point, volume]);
}
