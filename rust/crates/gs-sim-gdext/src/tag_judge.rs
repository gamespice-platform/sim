//! `GSSimTagJudge`: whether the tag over a remote body draws this frame, how faded, how large and where (Fatal
//! Contact's `_tag_shown`, `_under_cursor` and `_tag_distance_fade`). The script tells it the rules when they change
//! and keeps the tag nodes, their text and their bars.

use godot::classes::{Node3D, PhysicsRayQueryParameters3D};
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_present::nametag::TagLook;
use gs_sim_present::tag_judge::{Rules, Shown};

const BAR: i64 = 1;
const NAMED: i64 = 2;
const DRAWN: i64 = 4;

/// How far up a body the ray that looks for walls ends.
const CHEST: f64 = 0.6;

fn v(a: Vector3) -> Vec3 {
    Vec3::new(a.x, a.y, a.z)
}

/// The rules every tag is judged by, and where they are seen from.
#[derive(Default)]
pub(crate) struct TagView {
    pub rules: Rules,
    /// Walls the crosshair does not see through (0 is none).
    occluders: u32,
    ray: Option<Gd<PhysicsRayQueryParameters3D>>,
    /// None without a camera: no tag fades and nothing is under the crosshair.
    pub eye: Option<Vector3>,
    pub forward: Vector3,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimTagJudge {
    view: TagView,
    hover_age: f64,
    shown_opacity: f64,
    opacity: f64,
    scale: f64,
    at: Vector3,
}

impl TagView {
    pub(crate) fn under_cursor(&mut self, body: &Gd<Node3D>, feet: Vector3, height: f64) -> bool {
        let Some(eye) = self.eye else {
            return false;
        };
        if !self
            .rules
            .under_cursor(v(eye), v(self.forward), v(feet), height)
        {
            return false;
        }
        if self.occluders == 0 || !body.is_inside_tree() {
            return true;
        }
        let Some(mut space) = body.get_world_3d().and_then(|w| w.get_direct_space_state()) else {
            return true;
        };
        let ray = self
            .ray
            .get_or_insert_with(PhysicsRayQueryParameters3D::new_gd);
        ray.set_from(eye);
        ray.set_to(feet + Vector3::new(0.0, (height * CHEST) as f32, 0.0));
        ray.set_collision_mask(self.occluders);
        space.intersect_ray(&*ray).is_empty()
    }

    /// Takes the rules as [method GSSimTagJudge.set_rules] gets them; false when either list has another length.
    pub(crate) fn tell(&mut self, modes: &[i64], numbers: &[f64]) -> bool {
        let (
            &[
                client_bars,
                server_bars,
                client_names,
                server_names,
                enemy_bar_mode,
                enemy_name_mode,
                names,
                occluders,
            ],
            &[
                hover_hold,
                hover_fade,
                hover_range,
                tag_height,
                team_offset,
                team_floor,
                base,
                scale_min,
                scale_max,
                fade_start,
                fade_end,
            ],
        ) = (modes, numbers)
        else {
            return false;
        };
        self.occluders = occluders as u32;
        self.rules = Rules {
            client_bars,
            server_bars,
            client_names,
            server_names,
            enemy_bar_mode,
            enemy_name_mode,
            team_names: names != 0,
            hover_hold,
            hover_fade,
            hover_range,
            tag_height,
            team_offset,
            team_floor,
            look: TagLook {
                base,
                scale_min,
                scale_max,
                fade_start,
                fade_end,
            },
        };
        true
    }

    /// Metres from the eye to `to`; 0 without one.
    pub(crate) fn far(&self, to: Vector3) -> f64 {
        self.eye
            .map_or(0.0, |eye| f64::from(v(eye).distance_to(v(to))))
    }
}

#[godot_api]
impl GSSimTagJudge {
    /// The rules every tag is judged by. [param modes]: the client's and server's bar masks, their name masks, the
    /// enemy bar and name modes, team names (0 or 1), the occluder mask. [param numbers]: hover hold, fade and range,
    /// tag height, team offset, the team-mates' fade floor, then size, its least and most, fade start and end.
    #[func]
    fn set_rules(&mut self, modes: PackedInt64Array, numbers: PackedFloat64Array) -> bool {
        crate::calls::hit("GSSimTagJudge.set_rules");
        self.view.tell(modes.as_slice(), numbers.as_slice())
    }

    /// Where the tags judged next are seen from; without a camera none fades and nothing is under the crosshair.
    #[func]
    fn look_from(&mut self, there: bool, eye: Vector3, forward: Vector3) {
        crate::calls::hit("GSSimTagJudge.look_from");
        self.view.eye = there.then_some(eye);
        self.view.forward = forward;
    }

    /// Judges the tag of [param body], standing [param height] tall and drawn as [param mesh] (null draws as itself),
    /// last under the crosshair [param age] seconds ago. Returns 1 for a bar and 2 for a name the rules ask for, plus 4
    /// when they are near enough to draw.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn judge(
        &mut self,
        body: Gd<Node3D>,
        mesh: Option<Gd<Node3D>>,
        friend: bool,
        hurt: bool,
        age: f64,
        delta: f64,
        height: f64,
    ) -> i64 {
        crate::calls::hit("GSSimTagJudge.judge");
        self.hover_age = age;
        self.shown_opacity = 1.0;
        if mesh.as_ref().is_some_and(|m| !m.is_visible_in_tree()) {
            return 0;
        }
        let root = body.get_global_position();
        let over = mesh.map_or(root, |m| m.get_global_position());
        let shown: Shown = if friend {
            self.view.rules.friend(hurt)
        } else {
            if self.view.rules.hovers() {
                self.hover_age = if self.view.under_cursor(&body, over, height) {
                    0.0
                } else {
                    age + delta
                };
            }
            self.view.rules.enemy(self.hover_age)
        };
        self.shown_opacity = shown.opacity;
        let mut bits = i64::from(shown.bar) * BAR + i64::from(shown.named) * NAMED;
        if bits == 0 {
            return 0;
        }
        if let Some(opacity) = self.view.rules.faded(shown, friend, self.view.far(root)) {
            let lift = self.view.rules.lift(friend);
            self.at = over + Vector3::new(lift.x, lift.y, lift.z);
            self.scale = self.view.rules.look.scale(self.view.far(self.at));
            self.opacity = opacity;
            bits |= DRAWN;
        }
        bits
    }

    /// Seconds since the last judged body was under the crosshair.
    #[func]
    fn hover_age(&self) -> f64 {
        crate::calls::hit("GSSimTagJudge.hover_age");
        self.hover_age
    }

    /// The last judged tag's opacity before its distance fades it.
    #[func]
    fn shown_opacity(&self) -> f64 {
        crate::calls::hit("GSSimTagJudge.shown_opacity");
        self.shown_opacity
    }

    /// The last drawn tag's opacity.
    #[func]
    fn opacity(&self) -> f64 {
        crate::calls::hit("GSSimTagJudge.opacity");
        self.opacity
    }

    /// The last drawn tag's world scale.
    #[func]
    fn scale(&self) -> f64 {
        crate::calls::hit("GSSimTagJudge.scale");
        self.scale
    }

    /// Where the last drawn tag hangs.
    #[func]
    fn at(&self) -> Vector3 {
        crate::calls::hit("GSSimTagJudge.at");
        self.at
    }
}
