//! `ZzHazardView._process`: what clings to a survivor who is burning, electrocuted or plagued, and the areas that ride
//! one. The script builds a status's node (`_dress`).

use std::collections::HashMap;

use godot::classes::{AudioStreamOggVorbis, AudioStreamPlayer3D, Node3D, ShaderMaterial};
use godot::prelude::*;

use super::{feet, object, on_side, state};
use crate::zz_own::eye_position;

/// `ZzHazardView`'s statuses, in its enum's order, by the flag on the player that says so.
const STATUSES: [&str; 3] = ["burning", "zapped", "plagued"];
const BURNING: usize = 0;
const PLAGUED: usize = 2;
/// A survivor this close to the camera is the one looking: nothing is drawn over their eyes.
const OWN_EYE: f32 = 0.8;

fn loop_sound(view: &Gd<Node3D>, node: &mut Gd<Node3D>, sound: &str, reach: f32, volume: f32) {
    let Some(script) = view.get_script() else {
        return;
    };
    let path = script.get_path().to_string();
    let Some((root, _)) = path.rsplit_once("game/") else {
        return;
    };
    let file = format!("{root}sounds/box/{sound}.ogg");
    let Ok(source) = godot::tools::try_load::<AudioStreamOggVorbis>(&file) else {
        return;
    };
    let Some(mut stream) = source
        .duplicate()
        .and_then(|stream| stream.try_cast::<AudioStreamOggVorbis>().ok())
    else {
        return;
    };
    stream.set_loop(true);
    let mut audio = AudioStreamPlayer3D::new_alloc();
    audio.set_stream(&stream);
    audio.set_bus("SFX");
    audio.set_volume_db(volume);
    audio.set_max_distance(reach);
    audio.set_unit_size(reach * 0.15);
    audio.set_autoplay(true);
    node.add_child(&audio);
}

fn dress(view: &Gd<Node3D>, status: usize) -> Option<Gd<Node3D>> {
    match status {
        BURNING => {
            let mut node = crate::gs_fx::body::engulf(1.8, 0.38)?;
            if let Ok(mut mat) = node.get("_material").try_to::<Gd<ShaderMaterial>>() {
                mat.set_shader_parameter("fade", &1f64.to_variant());
            }
            loop_sound(view, &mut node, "fire_loop", 20., -6.);
            Some(node)
        }
        1 => {
            let mut node = crate::gs_fx::body::shock(1.8, 0.4, 14)?;
            loop_sound(view, &mut node, "zap", 30., 0.);
            Some(node)
        }
        _ => Some(crate::gs_fx::sparks::emitter(30, Color::from_rgb(0.45, 0.6, 0.12)).upcast()),
    }
}

struct Worn {
    node: Gd<Node3D>,
    frame: u64,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzWorn {
    worn: [HashMap<StringName, Worn>; 3],
    frame: u64,
    /// The hazard nodes that ride a survivor, and that survivor's player id.
    riders: Vec<(InstanceId, StringName)>,
}

fn id_of(player: &Gd<Object>) -> StringName {
    player.get("player_id").try_to().unwrap_or_default()
}

/// Whether the camera at `lens` is `player`'s own eye.
fn is_own(player: &Gd<Object>, lens: Option<Vector3>) -> bool {
    match (lens, state(player)) {
        (Some(lens), Some(state)) => lens.distance_to(eye_position(player, &state)) < OWN_EYE,
        _ => false,
    }
}

#[godot_api]
impl GSSimZzWorn {
    /// Keeps `node` on the survivor of `game` (side `side`) standing nearest it now, for as long as both last.
    #[func]
    fn dress(view: Gd<Node3D>, status: i64) -> Option<Gd<Node3D>> {
        dress(&view, status as usize)
    }

    #[func]
    fn ride(&mut self, node: Gd<Node3D>, game: Gd<Object>, side: i64) {
        crate::calls::hit("GSSimZzWorn.ride");
        let from = node.get_global_position();
        let mut nearest = None;
        let mut best = f32::INFINITY;
        for player in on_side(&game, side) {
            let away = feet(&player).distance_squared_to(from);
            if away < best {
                best = away;
                nearest = Some(id_of(&player));
            }
        }
        if let Some(id) = nearest.filter(|id| !id.is_empty()) {
            self.riders
                .retain(|(rider, _)| *rider != node.instance_id());
            self.riders.push((node.instance_id(), id));
        }
    }

    /// One frame for everybody on side `side` of `game`, under `view`.
    #[func]
    pub(super) fn frame(&mut self, mut view: Gd<Node3D>, game: Gd<Object>, side: i64) {
        crate::calls::hit("GSSimZzWorn.frame");
        self.frame += 1;
        let survivors = on_side(&game, side);
        let lens = view
            .get_viewport()
            .and_then(|v| v.get_camera_3d())
            .map(|c| c.get_global_position());

        for player in &survivors {
            for (status, flag) in STATUSES.iter().enumerate() {
                if player.get(*flag).booleanize() {
                    self.wear(&mut view, player, status, lens);
                }
            }
        }
        self.sweep();
        self.carry(&survivors);
    }
}

impl GSSimZzWorn {
    fn wear(
        &mut self,
        view: &mut Gd<Node3D>,
        player: &Gd<Object>,
        status: usize,
        lens: Option<Vector3>,
    ) {
        let id = id_of(player);
        let worn = &mut self.worn[status];
        if !worn.get(&id).is_some_and(|w| w.node.is_instance_valid()) {
            static VIEW: crate::stock::Stock =
                crate::stock::Stock::new("zz_hazard_view.gd", &["_dress"]);
            let made = if VIEW.extends(view) && VIEW.own(view) == 0 {
                dress(view, status)
            } else {
                object(view.call("_dress", &[(status as i64).to_variant()]))
                    .and_then(|made| made.try_cast::<Node3D>().ok())
            };
            let Some(node) = made else {
                return;
            };
            view.add_child(&node);
            worn.insert(id.clone(), Worn { node, frame: 0 });
        }
        let Some(it) = worn.get_mut(&id) else { return };
        it.frame = self.frame;
        let up = if status == PLAGUED {
            Vector3::UP
        } else {
            Vector3::ZERO
        };
        it.node.set_global_position(feet(player) + up);
        it.node.set_visible(!is_own(player, lens));
    }

    /// Takes off what nothing wore this frame.
    fn sweep(&mut self) {
        let now = self.frame;
        for (status, worn) in self.worn.iter_mut().enumerate() {
            worn.retain(|_, it| {
                if it.frame == now {
                    return true;
                }
                if it.node.is_instance_valid() {
                    if status == BURNING {
                        static FIRE: crate::stock::Stock =
                            crate::stock::Stock::new("gs_fx_fire.gd", &["put_out"]);
                        if FIRE.extends(&it.node) && FIRE.own(&it.node) == 0 {
                            crate::gs_fx::body::put_out(&mut it.node, 0.6);
                        } else {
                            it.node.call("put_out", &[]);
                        }
                    } else {
                        it.node.queue_free();
                    }
                }
                false
            });
        }
    }

    fn carry(&mut self, survivors: &[Gd<Object>]) {
        self.riders.retain(|(rider, id)| {
            let Ok(mut node) = Gd::<Node3D>::try_from_instance_id(*rider) else {
                return false;
            };
            if let Some(player) = survivors.iter().find(|player| id_of(player) == *id) {
                node.set_global_position(feet(player));
            }
            true
        });
    }
}
