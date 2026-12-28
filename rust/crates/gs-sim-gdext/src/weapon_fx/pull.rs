//! `GSSimViewPull`: keeps a drawn first-person gun out of the world and off the eye, one call a frame. It probes the
//! gun as posed, pulls it toward the eye until the world is behind it, slides it off the near plane and off the eye,
//! and says whether it is still in the world, which is when the pass that draws it over a wall runs.
//!
//! The wall push before it (`_advance_wall`) stays a hook of the view model.

use godot::builtin::AnyDictionary;
use godot::classes::{Camera3D, Engine, MeshInstance3D, Node, Node3D, RefCounted};
use godot::prelude::*;
use gs_sim_math::Vec3;

use crate::gun_wall::{Stops, Tools};
use crate::names::{held, names, read, write};
use crate::posed_box::{cut_of_pull, deepest_cut, slide_off, whole_box};
use crate::world_hold::{v3, xf};

names!(PullNames {
    // The view model.
    art = "_art",
    arms = "_arms",
    animated = "_animated",
    aim_node = "_aim_node",
    holder = "_holder",
    weapon = "_weapon",
    muzzle = "_muzzle",
    seq = "_seq",
    aim_fraction = "_aim_fraction",
    reload_fraction = "_reload_fraction",
    clip_left = "_clip_left",
    pull = "_pull",
    pull_drawn = "_pull_drawn",
    hands_scale,
    world_pull,
    world_pull_release,
    world_pull_attack,
    body_min_distance,
    aimed_body_min_distance,
    wall_mask,
    wall_ignore_characters,
    // The art.
    view_pull_min,
    view_aim_keep,
    ads_cut,
    hands_life,
    world_scale,
    // On a part that is no body: a grenade's pin.
    pin_rest,
});

thread_local! {
    static KEYS: PullNames = PullNames::default();
}

/// Seconds the gun counts as in the world after it last reached into it, so the pass does not flicker at the edge.
const CLIP_HOLD: f64 = 0.25;
/// Share of the way to the world the pulled gun stops at, so it stays a little in front of it.
const PULL_MARGIN: f64 = 0.92;
/// How far the pull goes (1 - pull) before the gun is cleared of the near plane by the whole of its cut.
const PULL_CLEAR_RAMP: f64 = 0.2;
/// The most the gun's net slide along the line of sight may change in a reload, metres per second: props popping into
/// view would step it.
const RELOAD_SLIDE_RATE: f64 = 0.4;
/// Metres past the near plane the gun and the hands are kept.
const NEAR_CLEAR: f64 = 0.02;
/// How far a skinned mesh's skin reaches past its bones, metres.
const SKIN_PAD: f64 = 0.04;
/// Frames a walked mesh list is kept before the tree is walked again: a part added mid-weapon is picked up within them.
const WALK_FRAMES: u64 = 30;
const MOST_WALKS: usize = 8;

fn smoothstep(from: f64, to: f64, x: f64) -> f64 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn toward(from: f64, to: f64, step: f64) -> f64 {
    if (to - from).abs() <= step {
        to
    } else {
        from + (to - from).signum() * step
    }
}

fn lerp(from: f64, to: f64, weight: f64) -> f64 {
    from + (to - from) * weight
}

fn camera_of(view: &Gd<Node3D>) -> Option<Gd<Camera3D>> {
    view.get_parent()?.try_cast::<Camera3D>().ok()
}

/// The way straight back from what `camera` looks at.
fn back(camera: &Gd<Camera3D>) -> Vector3 {
    camera.get_global_transform().basis.col_c()
}

/// Moves `gun` `metres` away from the eye along the line of sight.
fn push_off(gun: &mut Gd<Node3D>, camera: &Gd<Camera3D>, metres: f64) {
    let at = gun.get_global_position() - back(camera) * metres as f32;
    gun.set_global_position(at);
}

fn gather(node: &Gd<Node>, out: &mut Vec<Gd<MeshInstance3D>>) {
    if let Ok(mesh) = node.clone().try_cast::<MeshInstance3D>() {
        out.push(mesh);
    }
    for child in node.get_children().iter_shared() {
        gather(&child, out);
    }
}

/// The meshes found under one root.
struct Walk {
    root: InstanceId,
    frame: u64,
    meshes: Vec<Gd<MeshInstance3D>>,
}

/// One per view model.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimViewPull {
    tools: Option<Tools>,
    walks: Vec<Walk>,
    /// False until the first pull after the gun was drawn: that one takes its target at once, so a gun drawn beside a
    /// wall starts already pulled.
    primed: bool,
    /// The slide the gun was last held off the eye by at the hip, metres.
    hip_slide: f64,
    /// The net slide along the line of sight as drawn, and whether it still eases on after a reload ended: let go at
    /// once, a held-back slide moved the launcher 0.07 m in that frame.
    reload_slide: f64,
    settling: bool,
}

#[godot_api]
impl GSSimViewPull {
    /// One frame, after the wall push moved the gun from `rest` (world). `scoped` while the scope is drawn as its body;
    /// `exclude` is the carrier's own body. True while the gun counts as in the world.
    #[func]
    fn advance(
        &mut self,
        mut view: Gd<Node3D>,
        delta: f64,
        rest: Vector3,
        scoped: bool,
        exclude: Array<Rid>,
    ) -> bool {
        crate::calls::hit("GSSimViewPull.advance");
        KEYS.with(|k| {
            let left = if self.pull_out(&mut view, delta, scoped, exclude, k) {
                CLIP_HOLD
            } else {
                (read::<f64>(&view, &k.clip_left) - delta).max(0.0)
            };
            write(&mut view, &k.clip_left, left);
            self.ease_slide(&view, delta, rest, k);
            left > 0.0
        })
    }

    /// The view stopped being drawn or run: the next pull takes its target at once.
    #[func]
    fn rest(&mut self) {
        crate::calls::hit("GSSimViewPull.rest");
        self.primed = false;
    }

    /// Slides the gun away from the eye until no part of its body is nearer than the view model allows. Returns metres.
    #[func]
    fn keep_off_eye(&mut self, view: Gd<Node3D>) -> f64 {
        crate::calls::hit("GSSimViewPull.keep_off_eye");
        KEYS.with(|k| self.off_eye(&view, k))
    }

    /// The nearest thing in front of the gun as it stands, as a share of the way to the part behind it; 1 for none.
    #[func]
    fn world_share(&mut self, view: Gd<Node3D>, exclude: Array<Rid>) -> f64 {
        crate::calls::hit("GSSimViewPull.world_share");
        KEYS.with(|k| self.share(&view, &exclude, k))
    }

    /// Slides the gun away from the eye until the near plane cuts neither the hands (`hand`: metres from the eye to the
    /// nearest, infinite for none) nor the gun. The gun's share is at most what the wall pulled it back from `rest`
    /// (world; infinite skips the gun), so this only undoes that.
    #[func]
    fn keep_off_plane(&mut self, view: Gd<Node3D>, rest: Vector3, hand: f64) {
        crate::calls::hit("GSSimViewPull.keep_off_plane");
        KEYS.with(|k| {
            let (Some(camera), Some(mut gun)) =
                (camera_of(&view), held::<Node3D>(&view, &k.animated))
            else {
                return;
            };
            let clear = f64::from(camera.get_near()) + NEAR_CLEAR;
            let short = clear - hand;
            let mut off = if short < 1.0 { short } else { 0.0 };
            if rest.is_finite() {
                let to_eye = camera.get_global_transform().affine_inverse();
                let pulled = (to_eye * rest).z - (to_eye * gun.get_global_position()).z;
                let cut = self.cut(&view, &camera, clear, true, k);
                off = off.max(cut.min(-f64::from(pulled)));
            }
            if off > 0.0 {
                push_off(&mut gun, &camera, off);
            }
        });
    }

    /// How far the gun must move away from `camera` so the plane `clear` metres ahead of it cuts no drawn mesh, counting
    /// with `in_view_only` only the cuts inside the picture (and a margin round it).
    #[func]
    fn cut_depth(
        &mut self,
        view: Gd<Node3D>,
        camera: Gd<Camera3D>,
        clear: f64,
        in_view_only: bool,
    ) -> f64 {
        crate::calls::hit("GSSimViewPull.cut_depth");
        KEYS.with(|k| self.cut(&view, &camera, clear, in_view_only, k))
    }

    /// The meshes under `root`, kept between frames.
    #[func]
    fn meshes(&mut self, root: Gd<Node>) -> Array<Gd<MeshInstance3D>> {
        crate::calls::hit("GSSimViewPull.meshes");
        self.walked(&root).iter().cloned().collect()
    }

    /// Forgets the kept mesh lists: a new weapon, or one dressed again.
    #[func]
    fn forget(&mut self) {
        crate::calls::hit("GSSimViewPull.forget");
        self.walks.clear();
    }
}

impl GSSimViewPull {
    fn walked(&mut self, root: &Gd<Node>) -> &[Gd<MeshInstance3D>] {
        let id = root.instance_id();
        let frame = Engine::singleton().get_process_frames();
        let kept = self.walks.iter().position(|w| w.root == id);
        if let Some(at) = kept {
            let walk = &self.walks[at];
            let whole = frame.saturating_sub(walk.frame) < WALK_FRAMES
                && walk
                    .meshes
                    .iter()
                    .all(|m| m.is_instance_valid() && m.is_inside_tree());
            if whole {
                return &self.walks[at].meshes;
            }
            self.walks.swap_remove(at);
        }
        if self.walks.len() >= MOST_WALKS {
            self.walks.clear();
        }
        let mut meshes = Vec::new();
        gather(root, &mut meshes);
        self.walks.push(Walk {
            root: id,
            frame,
            meshes,
        });
        self.walks.last().map_or(&[], |w| &w.meshes)
    }

    /// Pulls the gun toward the eye out of the world it reaches into, so every point keeps its place in the picture.
    /// True while it is still in the world after.
    fn pull_out(
        &mut self,
        view: &mut Gd<Node3D>,
        delta: f64,
        scoped: bool,
        exclude: Array<Rid>,
        k: &PullNames,
    ) -> bool {
        let gun = held::<Node3D>(view, &k.animated);
        let camera = camera_of(view);
        let drawn = gun.as_ref().is_some_and(|g| g.is_visible());
        let share = if drawn && camera.is_some() && view.is_inside_tree() {
            self.share(view, &exclude, k)
        } else {
            1.0
        };
        let target = if share < 1.0 {
            (share * PULL_MARGIN).max(nearest_pull(view, k)).min(1.0)
        } else {
            1.0
        };
        let primed = std::mem::replace(&mut self.primed, true);
        let was: f64 = read(view, &k.pull);
        let pull = if target < was {
            let attack: f64 = read(view, &k.world_pull_attack);
            if attack <= 0.0 || !primed {
                target
            } else {
                target.max(was - attack * delta)
            }
        } else {
            let release: f64 = read(view, &k.world_pull_release);
            if release <= 0.0 {
                target
            } else {
                toward(was, target, release * delta)
            }
        };
        write(view, &k.pull, pull);
        // A scope body is grown about the eye on purpose, its stock past the near plane: the pull fades out over the aim.
        let aim: f64 = read(view, &k.aim_fraction);
        let scoped = scoped && aim > 0.0;
        let pulled = if scoped {
            lerp(pull, 1.0, aim.clamp(0.0, 1.0))
        } else {
            pull
        };
        write(view, &k.pull_drawn, pulled);
        if pulled < 1.0
            && let Some(mut gun) = gun
        {
            let at = view.get_transform();
            let about = Transform3D::new(
                Basis::from_scale(Vector3::ONE * pulled as f32),
                Vector3::ZERO,
            );
            let now = at.affine_inverse() * about * at * gun.get_transform();
            gun.set_transform(now);
            // A long gun pulled to life size against a wall comes back through the plane the wall push cleared.
            if !scoped && let Some(camera) = &camera {
                self.clear_plane(view, &mut gun, camera, pulled, k);
            }
        }
        if !scoped && self.off_eye(view, k) > 0.0 && share < 1.0 {
            // Slid away from the eye the gun may reach further into the wall: probe it as it stands.
            return self.share(view, &exclude, k) < 1.0;
        }
        share < 1.0 && pulled > share * 0.995
    }

    /// Slides the gun pulled to `pull` away until the near plane does not cut it: what the pull itself brought through,
    /// and the whole cut faded in over the pull. Either alone popped the gun in the frame the pull started.
    fn clear_plane(
        &mut self,
        view: &Gd<Node3D>,
        gun: &mut Gd<Node3D>,
        camera: &Gd<Camera3D>,
        pull: f64,
        k: &PullNames,
    ) {
        let Some(holder) = held::<Node>(view, &k.holder) else {
            return;
        };
        if pull <= 0.0 {
            return;
        }
        let clear = f64::from(camera.get_near()) + NEAR_CLEAR;
        let fade = smoothstep(0.0, PULL_CLEAR_RAMP, 1.0 - pull);
        let to_eye = xf(camera.get_global_transform().affine_inverse());
        let meshes = self.walked(&holder).iter().cloned();
        let cut = cut_of_pull(meshes, &to_eye, clear, pull, fade);
        if cut > 0.0 {
            push_off(gun, camera, cut);
        }
    }

    fn off_eye(&mut self, view: &Gd<Node3D>, k: &PullNames) -> f64 {
        let art = held::<Object>(view, &k.art);
        let aim: f64 = read(view, &k.aim_fraction);
        let aimed = read::<f64>(view, &k.aimed_body_min_distance)
            .max(art.as_ref().map_or(0.0, |a| read(a, &k.view_aim_keep)));
        let hip: f64 = read(view, &k.body_min_distance);
        let keep = lerp(hip, aimed, aim.clamp(0.0, 1.0));
        let (Some(camera), Some(mut gun)) = (camera_of(view), held::<Node3D>(view, &k.animated))
        else {
            return 0.0;
        };
        if keep <= 0.0 || !gun.is_visible() {
            return 0.0;
        }
        let arms = held::<Node>(view, &k.arms);
        let eye = xf(camera.get_global_transform());
        let root = gun.clone().upcast::<Node>();
        let mut total = 0.0;
        // A box's nearest point shifts along it as it slides: a second look takes up what the first fell short by.
        for _ in 0..2 {
            let meshes = self.walked(&root).iter().cloned();
            let slide = slide_off(meshes, &eye, keep, arms.as_ref(), &k.pin_rest);
            if slide <= 0.0 {
                break;
            }
            push_off(&mut gun, &camera, slide);
            total += slide;
        }
        if aim <= 0.0 {
            self.hip_slide = total;
        } else if art.is_some_and(|a| {
            a.get(&k.ads_cut)
                .try_to::<AnyDictionary>()
                .is_ok_and(|cut| cut.contains_key("past"))
        }) {
            // The tube the hip is held off the eye for is gone from the aim: the hip's slide goes with the aim's own
            // travel, else it all came back in the last third of the way down.
            let eased = self.hip_slide * (1.0 - smoothstep(0.0, 1.0, aim)) - total;
            if eased > 0.0 {
                push_off(&mut gun, &camera, eased);
                total += eased;
            }
        }
        total
    }

    /// Rays from the eye to the muzzle and to each corner of the box round the drawn gun.
    fn share(&mut self, view: &Gd<Node3D>, exclude: &Array<Rid>, k: &PullNames) -> f64 {
        let (Some(eye), Some(gun)) = (
            view.get_parent().and_then(|p| p.try_cast::<Node3D>().ok()),
            held::<Node>(view, &k.animated),
        ) else {
            return 1.0;
        };
        let Some(b) = whole_box(self.walked(&gun).iter().cloned(), SKIN_PAD) else {
            return 1.0;
        };
        let Some(mut space) = view
            .get_world_3d()
            .and_then(|mut w| w.get_direct_space_state())
        else {
            return 1.0;
        };
        let muzzle = held::<Node3D>(view, &k.weapon).map_or_else(
            || view.get_global_position(),
            |w| w.get_global_transform() * read::<Vector3>(view, &k.muzzle),
        );
        let (from, to) = (b.position, b.end());
        let mut points = [v3(muzzle); 9];
        for (i, point) in points[1..].iter_mut().enumerate() {
            *point = Vec3::new(
                if i & 4 == 0 { from.x } else { to.x },
                if i & 2 == 0 { from.y } else { to.y },
                if i & 1 == 0 { from.z } else { to.z },
            );
        }
        let stops = Stops {
            mask: read::<i64>(view, &k.wall_mask) as u32,
            ignore_characters: read(view, &k.wall_ignore_characters),
            exclude: exclude.clone(),
        };
        self.tools.get_or_insert_with(Tools::new).world_share(
            &mut space,
            &stops,
            v3(eye.get_global_position()),
            &points,
        )
    }

    fn cut(
        &mut self,
        view: &Gd<Node3D>,
        camera: &Gd<Camera3D>,
        clear: f64,
        in_view_only: bool,
        k: &PullNames,
    ) -> f64 {
        let Some(holder) = held::<Node>(view, &k.holder) else {
            return 0.0;
        };
        let mut seen = PackedVector2Array::new();
        if in_view_only {
            let size = camera
                .get_viewport()
                .map_or(Vector2::new(16.0, 9.0), |v| v.get_visible_rect().size);
            let up = clear * (f64::from(camera.get_fov()).to_radians() * 0.5).tan() * 1.25;
            let side = (up * f64::from(size.x) / f64::from(size.y.max(1.0))) as f32;
            let up = up as f32;
            for (x, y) in [(-side, -up), (side, -up), (side, up), (-side, up)] {
                seen.push(Vector2::new(x, y));
            }
        }
        let to_eye = xf(camera.get_global_transform().affine_inverse());
        let meshes = self.walked(&holder).iter().cloned();
        deepest_cut(meshes, &to_eye, clear, &seen)
    }

    /// In a reload, and until it has caught up after one, the gun's net slide from `rest` changes at a bounded rate.
    fn ease_slide(&mut self, view: &Gd<Node3D>, delta: f64, rest: Vector3, k: &PullNames) {
        let (Some(camera), Some(mut gun)) = (camera_of(view), held::<Node3D>(view, &k.animated))
        else {
            return;
        };
        let along = back(&camera);
        let at = gun.get_global_position();
        let slid = f64::from((at - rest).dot(along));
        let reload: f64 = read(view, &k.reload_fraction);
        let reloading = reload > 0.0 && reload < 1.0 && held::<Object>(view, &k.seq).is_some();
        if !reloading && !self.settling {
            self.reload_slide = slid;
            return;
        }
        self.reload_slide = toward(self.reload_slide, slid, RELOAD_SLIDE_RATE * delta);
        gun.set_global_position(at + along * (self.reload_slide - slid) as f32);
        self.settling = (self.reload_slide - slid).abs() > 0.0005;
    }
}

/// The least share of its distance the gun may be pulled to: its life size, so it never comes in front of the hands.
fn nearest_pull(view: &Gd<Node3D>, k: &PullNames) -> f64 {
    if !read::<bool>(view, &k.world_pull) {
        return 1.0;
    }
    let Some(art) = held::<Object>(view, &k.art) else {
        return 1.0;
    };
    let mut at = view.get_transform();
    for name in [&k.animated, &k.aim_node, &k.holder] {
        let Some(part) = held::<Node3D>(view, name) else {
            return 1.0;
        };
        at = at * part.get_transform();
    }
    let in_hand: f64 = read(&art, &k.hands_life);
    let world = if in_hand > 0.0 {
        in_hand
    } else {
        read(&art, &k.world_scale)
    };
    let world = if world > 0.0 { world } else { 1.0 };
    let across = f64::from(at.basis.col_a().length());
    let life = (across / world).max(0.001) / read::<f64>(view, &k.hands_scale).max(0.01);
    if !life.is_finite() {
        return 1.0;
    }
    let nearest = (1.0 / life).clamp(0.0, 1.0);
    if nearest < 1.0 {
        nearest.max(read(&art, &k.view_pull_min))
    } else {
        nearest
    }
}
