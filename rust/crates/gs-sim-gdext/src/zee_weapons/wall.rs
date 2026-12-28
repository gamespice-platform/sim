//! `GSSimZeeWallView`: one frame of the Zee first-person gun against a wall, read from and written to the view model
//! (`ZeeViewModel`) and its `ZeeWallSlam`. Presentation only: a shot still leaves the eye.

use godot::classes::{Camera3D, CollisionObject3D, MeshInstance3D, Node, Node3D, RefCounted};
use godot::prelude::*;
use gs_sim_arms::wall::reach_of;
use gs_sim_arms::wall_spring::{Give, Push, Spring};
use gs_sim_hold::smoothstep01;
use gs_sim_math::{Vec3, Xform, maxf, minf};

use crate::gun_wall::{Stops, Tools, number, numbers};
use crate::names::{held, names, read, write};
use crate::posed_box::deepest_cut;
use crate::world_hold::{gt, v3, xf};

/// Metres past the camera's near plane that nothing drawn may come nearer than, and a hand's radius.
const NEAR_CLEAR: f64 = 0.02;
const HAND_RADIUS: f64 = 0.06;
/// The view rectangle's margin.
const VIEW_MARGIN: f64 = 1.25;
/// The drawn gun's size over life size where no aim rules say.
const DEFAULT_SCALE: f64 = 2.0;

names!(ViewNames {
    ads_rules,
    feel_rules,
    wall_mask,
    wall_ignore_characters,
    wall = "_wall",
    excluded = "_wall_excluded",
    art = "_art",
    weapon = "_weapon",
    muzzle = "_muzzle",
    animated = "_animated",
    holder = "_holder",
    arms = "_arms",
    speed = "_speed",
    strafe = "_strafe_now",
    sprint = "_sprint",
    aim = "_aim_fraction",
    default_numbers = "_wall_numbers",
});

names!(PartNames {
    id,
    state,
    wall_retract,
    wall_tilt,
    wall_for,
    last_hands,
    wall_cache = "_wall_cache",
});

/// One per view model.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZeeWallView {
    tools: Option<Tools>,
    view: ViewNames,
    part: PartNames,
}

#[godot_api]
impl GSSimZeeWallView {
    /// Pulls the gun back and up when its muzzle would be inside a wall. The probe is cast against the pose as it was
    /// before the push, so the answer does not feed back into itself.
    #[func]
    fn step(&mut self, view: Gd<Node3D>, delta: f64) {
        crate::calls::hit("GSSimZeeWallView.step");
        let Some(mut slam) = held::<RefCounted>(&view, &self.view.wall) else {
            return;
        };
        let row: PackedFloat64Array = read(&slam, &self.part.state);
        let Some(mut spring) = Spring::read(row.as_slice()) else {
            return;
        };
        let w = self.wall_numbers(&view);
        let feel = held::<Object>(&view, &self.view.feel_rules);
        let of_feel =
            |name: &StringName| feel.as_ref().map_or(0.0, |rules| read::<f64>(rules, name));
        let retract = of_feel(&self.part.wall_retract);
        let speed: f64 = read(&view, &self.view.speed);
        let (mut hit, mut eye, mut to_muzzle) = ([0.0; 8], Xform::IDENTITY, Vec3::default());
        let mut seen = false;
        if retract > 0.0 && view.is_inside_tree() {
            if let Some(weapon) = held::<Node3D>(&view, &self.view.weapon) {
                eye = eye_of(&view);
                let muzzle: Vector3 = read(&view, &self.view.muzzle);
                to_muzzle = xf(weapon.get_global_transform()).xform(v3(muzzle)) - eye.origin;
                if let Some(found) = self.probe(&view, &eye, to_muzzle, &w) {
                    hit = found;
                    seen = true;
                }
            }
        }
        let push = Push {
            seen,
            speed,
            strafe: read(&view, &self.view.strafe),
            impulse: number(&w, "impulse"),
            cap: number(&w, "max"),
            lean: number(&w, "lean"),
            stiffness: number(&w, "stiffness"),
            damping: number(&w, "damping"),
            lean_rate: number(&w, "lean_rate"),
            delta,
        };
        spring.settle(&hit, &eye, to_muzzle, &push);
        write(
            &mut slam,
            &self.part.state,
            PackedFloat64Array::from(spring.write()),
        );
        if spring.amount <= 0.0 {
            return;
        }
        let Some(mut animated) = held::<Node3D>(&view, &self.view.animated) else {
            return;
        };
        let rest = animated.get_global_position();
        // The sprint carry already holds the gun off the wall; the push on top of it swings the gun into the eye.
        let guard = maxf(
            read(&view, &self.view.aim),
            smoothstep01(read(&view, &self.view.sprint)),
        );
        let give = Give {
            retract,
            tilt: of_feel(&self.part.wall_tilt),
            push: number(&w, "push"),
            nudge: number(&w, "nudge"),
            guard,
            impulse: number(&w, "impulse"),
            lens_share: 1.0,
        };
        let pushed = spring.carry(&give, &xf(animated.get_transform()), Vec3::default());
        animated.set_transform(gt(pushed));
        self.keep_clear(&view, &mut animated, Some(v3(rest)));
    }

    /// Slides the view model away from the eye until no part of the hands is nearer than the near plane plus a margin.
    #[func]
    fn keep_hands_clear(&self, view: Gd<Node3D>) {
        crate::calls::hit("GSSimZeeWallView.keep_hands_clear");
        if let Some(mut animated) = held::<Node3D>(&view, &self.view.animated) {
            self.keep_clear(&view, &mut animated, None);
        }
    }

    /// How far ahead of the eye the nearest hand's skin is; infinite with no hands.
    #[func]
    fn hand_depth(&self, view: Gd<Node3D>) -> f64 {
        crate::calls::hit("GSSimZeeWallView.hand_depth");
        self.nearest_hand(&view, &eye_of(&view).affine_inverse())
    }
}

impl GSSimZeeWallView {
    /// The held gun's `wall_*` numbers: the aim rules keep them made until a rule changes, and only then is a script asked.
    fn wall_numbers(&self, view: &Gd<Node3D>) -> VarDictionary {
        let rules = held::<Object>(view, &self.view.ads_rules);
        let art = held::<Object>(view, &self.view.art);
        let (Some(mut rules), Some(art)) = (rules, art) else {
            return view
                .clone()
                .call(&self.view.default_numbers, &[])
                .try_to()
                .unwrap_or_default();
        };
        let id: StringName = read(&art, &self.part.id);
        let made: VarDictionary = read(&rules, &self.part.wall_cache);
        made.get(&GString::from(&id))
            .and_then(|row| row.try_to().ok())
            .unwrap_or_else(|| {
                rules
                    .call(&self.part.wall_for, &[id.to_variant()])
                    .try_to()
                    .unwrap_or_default()
            })
    }

    /// The probe's row, or `None` for a gun with no length.
    fn probe(
        &mut self,
        view: &Gd<Node3D>,
        eye: &Xform,
        to_muzzle: Vec3,
        w: &VarDictionary,
    ) -> Option<[f64; 8]> {
        let long = f64::from(to_muzzle.length());
        if long <= 0.01 {
            return None;
        }
        let mut space = view.get_world_3d()?.get_direct_space_state()?;
        let scale = if w.contains_key("view_scale") {
            number(w, "view_scale")
        } else {
            DEFAULT_SCALE
        };
        let stops = Stops {
            mask: read::<i64>(view, &self.view.wall_mask) as u32,
            ignore_characters: read(view, &self.view.wall_ignore_characters),
            exclude: self.excluded(view),
        };
        let tools = self.tools.get_or_insert_with(Tools::new);
        Some(tools.probed(
            &mut space,
            &stops,
            eye,
            reach_of(long, scale, number(w, "reach")),
            to_muzzle.normalized(),
            &numbers(w),
            number(w, "spread") / maxf(scale, 0.1),
            true,
        ))
    }

    /// The carrier's own body, so the probe never stops on the player it hangs from; looked up again after a reset.
    fn excluded(&self, view: &Gd<Node3D>) -> Array<Rid> {
        let mut kept: Array<Rid> = read(view, &self.view.excluded);
        if kept.is_empty() {
            let mut node = view.get_parent();
            while let Some(at) = node {
                node = at.get_parent();
                if let Ok(body) = at.try_cast::<CollisionObject3D>() {
                    kept.push(body.get_rid());
                    break;
                }
            }
        }
        kept
    }

    fn nearest_hand(&self, view: &Gd<Node3D>, to_eye: &Xform) -> f64 {
        let Some(arms) = held::<Node3D>(view, &self.view.arms) else {
            return f64::INFINITY;
        };
        let hands: VarDictionary = read(&arms, &self.part.last_hands);
        let place = to_eye.mul(&xf(arms.get_global_transform()));
        ["left", "right"]
            .into_iter()
            .filter_map(|side| hands.get(side)?.try_to::<Vector3>().ok())
            .map(|at| -f64::from(place.xform(v3(at)).z) - HAND_RADIUS)
            .fold(f64::INFINITY, minf)
    }

    /// Nothing drawn may cross the near plane: a sliced hand or shroud shows flat insides. A stock passing the plane out
    /// of view does not count. With `rest`, where the gun was before the push, its own slide is capped at what the wall
    /// pulled it back, so it only undoes that.
    fn keep_clear(&self, view: &Gd<Node3D>, animated: &mut Gd<Node3D>, rest: Option<Vec3>) {
        let Some(camera) = view
            .get_parent()
            .and_then(|parent| parent.try_cast::<Camera3D>().ok())
        else {
            return;
        };
        let eye = camera.get_global_transform();
        let to_eye = xf(eye).affine_inverse();
        let clear = f64::from(camera.get_near()) + NEAR_CLEAR;
        let mut short = 0.0;
        let hand = clear - self.nearest_hand(view, &to_eye);
        if hand < 1.0 {
            short = hand;
        }
        if let Some(rest) = rest {
            let now = to_eye.xform(v3(animated.get_global_position()));
            let pulled = f64::from(to_eye.xform(rest).z) - f64::from(now.z);
            short = maxf(
                short,
                minf(self.gun_cut(view, &camera, &to_eye, clear), -pulled),
            );
        }
        if short > 0.0 {
            let at = animated.get_global_position() - eye.basis.col_c() * short as f32;
            animated.set_global_position(at);
        }
    }

    /// How far the gun must move away so none of its drawn meshes crosses the plane `clear` ahead of the eye in view.
    fn gun_cut(&self, view: &Gd<Node3D>, camera: &Gd<Camera3D>, to_eye: &Xform, clear: f64) -> f64 {
        let Some(holder) = held::<Node>(view, &self.view.holder) else {
            return 0.0;
        };
        let size = camera
            .get_viewport()
            .map_or(Vector2::new(16.0, 9.0), |port| port.get_visible_rect().size);
        let high = clear * (f64::from(camera.get_fov()).to_radians() * 0.5).tan() * VIEW_MARGIN;
        let wide = (high * f64::from(size.x) / maxf(f64::from(size.y), 1.0)) as f32;
        let high = high as f32;
        let rect = PackedVector2Array::from([
            Vector2::new(-wide, -high),
            Vector2::new(wide, -high),
            Vector2::new(wide, high),
            Vector2::new(-wide, high),
        ]);
        let mut meshes = Vec::new();
        gather(holder, &mut meshes);
        deepest_cut(meshes.into_iter(), to_eye, clear, &rect)
    }
}

/// The camera the gun hangs from, or the gun's own place with none.
fn eye_of(view: &Gd<Node3D>) -> Xform {
    let parent = view
        .get_parent()
        .and_then(|parent| parent.try_cast::<Node3D>().ok());
    xf(parent.as_ref().unwrap_or(view).get_global_transform())
}

fn gather(node: Gd<Node>, into: &mut Vec<Gd<MeshInstance3D>>) {
    for child in node.get_children().iter_shared() {
        gather(child, into);
    }
    if let Ok(mesh) = node.try_cast::<MeshInstance3D>() {
        into.push(mesh);
    }
}
