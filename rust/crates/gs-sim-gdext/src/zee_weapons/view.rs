//! `GSSimZeeView`: one frame of the Zee first-person gun around its pose: how it was carried, a cut reload on its way
//! home, the sprint carry, the way between the hip and the sights, and what a scope hides. Read from and written to the
//! view model (`ZeeViewModel`); the script says which rules and sight the gun has, which change on a switch.

use std::rc::Rc;

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{Camera3D, CanvasLayer, Engine, Node3D, Script};
use godot::prelude::*;

use super::hands::GSSimZeeHands;
use super::pose::GSSimZeePose;
use super::wall::GSSimZeeWallView;
use crate::gs_core::view_lens;
use crate::names::{held, names, read, read_dict, write};
use crate::stock::Stock;
use crate::weapon_fx::aim::{
    Carry, degrees, ease, fade_dot, orientation, scaled, surround, toward, track,
};
use crate::weapon_fx::overlay::GSSimViewOverlay;

names!(ViewNames {
    art = "_art",
    pose = "_pose",
    aim_node = "_aim_node",
    animated = "_animated",
    holder = "_holder",
    arms = "_arms",
    aim_held = "_aim_held",
    aim_fraction = "_aim_fraction",
    reload_fraction = "_reload_fraction",
    release = "_release",
    release_at = "_release_at",
    release_seconds = "reload_release_seconds",
    seq = "_seq",
    seq_ran = "_seq_ran",
    end_sequence = "_end_sequence",
    strafe = "_strafe_now",
    sprinting = "_sprinting",
    sprint_pose,
    sprint = "_sprint",
    sight = "_sight",
    sight_line = "_sight_line",
    sight_aim = "_sight_aim",
    // The art.
    view_offset,
    view_rotation,
    view_scale,
    aim_offset,
    aim_rotation,
    aim_time,
    model_forward,
    // The pose.
    set_reload_release,
    pose_aim = "_aim",
    pose_sprint = "_sprint",
    pivot,
    aim_sway_scale,
    gun_strafe,
    // The whole frame.
    built = "_built",
    belt = "_belt",
    motion = "_motion",
    speed = "_speed",
    on_floor = "_on_floor",
    crouched = "_crouched",
    wall = "_wall",
    wall_view = "_wall_view",
    wall_state = "state",
    overlay = "_overlay",
    drawn = "_drawn",
    canvas = "_canvas",
    size_scale,
    size_to_picture,
    strip_post_fx,
    release_idle_sec,
    hands_fov,
    hands_depth_comp,
    hand_places = "_hand_places",
    ads_rules,
    view_rows = "_view_rows",
    id,
    aim_enabled,
    aim_scoped,
    dressed = "_dressed",
    scope_arms_hide_override,
    scope_arms_hide,
    can_aim,
    has_scope,
    scope_arms_hide_at,
    apply_hands_lens = "_apply_hands_lens",
    place_hands = "_place_hands",
});

/// The parts of a frame a game's view model may answer itself.
static VIEW: Stock = Stock::new(
    "zee_view_model.gd",
    &[
        "can_aim",
        "has_scope",
        "scope_arms_hide_at",
        "_apply_hands_lens",
        "_place_hands",
    ],
);
const CAN_AIM: u32 = 1;
const HAS_SCOPE: u32 = 2;
const ARMS_HIDE: u32 = 4;
const LENS: u32 = 8;
const PLACE_HANDS: u32 = 16;

/// Where `ZeeWallSlam.state` holds the depth, and the depths (metres) the wall-free pass comes on at and stays on to.
const WALL_AMOUNT: usize = 1;
const OVERLAY_ON: f64 = 0.02;
const OVERLAY_KEEP: f64 = 0.002;

thread_local! {
    static KEYS: Rc<ViewNames> = Rc::new(ViewNames::default());
}

/// The aim time of a view with no art, and where a scope's picture starts with no rules.
const BARE_AIM_TIME: f64 = 0.16;
const SCOPE_START: f64 = 0.6;
/// Seconds to blend the sprint carry in or out (smoothstepped); 0.2 hopped 0.2 m in three frames at 15 fps, 0.4 still
/// popped 0.189 m (the limit is 0.15), 0.6 reads 0.124.
const SPRINT_SECONDS: f64 = 0.6;
/// Through a scope from this aim fraction, and the gun hidden from this share of the scope's picture.
const SCOPED_AT: f64 = 0.95;
const GUN_HIDE_FRACTION: f64 = 0.5;

/// Whether a scoped gun is hidden at an aim of `fraction`: the scope is the view, and the glass must not show the gun.
fn gun_hidden(scoped: bool, start: f64, fraction: f64) -> bool {
    scoped && (fraction >= SCOPED_AT || surround(true, start, fraction) >= GUN_HIDE_FRACTION)
}

/// The aim rules' numbers: aim time (0 = the art's), sway, and where the scope's picture starts.
fn ruled(rules: &AnyArray) -> Option<[f64; 3]> {
    if rules.len() < 2 {
        return None;
    }
    let row = rules.at(0).try_to::<PackedFloat64Array>().ok()?;
    row.as_slice().try_into().ok()
}

/// One per view model.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZeeView {
    carry: Carry,
}

#[godot_api]
impl GSSimZeeView {
    /// `ZeeAdsRules.view_row_for`: `[[aim time (0 = the art's), sway, where the scope's picture starts], strafe row,
    /// whether it can be aimed]` of `id`, kept in the rules' own `_view_rows`, which the rules empty when a value changes.
    #[func]
    fn view_row_for(mut rules: Gd<Object>, mut kept: VarDictionary, id: StringName) -> VarArray {
        crate::calls::hit("GSSimZeeView.view_row_for");
        if let Some(hit) = kept.get(&id.to_variant())
            && let Ok(row) = hit.try_to::<VarArray>()
        {
            return row;
        }
        let key = id.to_variant();
        let number = |value: Variant| value.try_to_relaxed::<f64>().unwrap_or_default();
        let numbers = PackedFloat64Array::from(
            &[
                number(rules.call("aim_time_for", &[key.clone(), 0.0.to_variant()])),
                number(rules.call("sway_for", std::slice::from_ref(&key))),
                number(rules.call("scope_fade_start_for", std::slice::from_ref(&key))),
            ][..],
        );
        let mut out = VarArray::new();
        out.push(&numbers.to_variant());
        out.push(&rules.call("strafe_for", std::slice::from_ref(&key)));
        out.push(&rules.call("enabled_for", std::slice::from_ref(&key)));
        kept.set(&key, &out.to_variant());
        out
    }

    /// `ZeeViewModel.advance`: one whole frame of the view, `delta` seconds long.
    #[func(gd_self)]
    fn frame(mut this: Gd<Self>, mut view: Gd<Node3D>, delta: f64) {
        crate::calls::hit("GSSimZeeView.frame");
        let k = &KEYS.with(Rc::clone);
        if Engine::singleton().is_editor_hint() || !read::<bool>(&view, &k.built) {
            return;
        }
        if let Some(mut belt) = held::<Object>(&view, &k.belt) {
            crate::view_frame::advance_belt(&mut belt, delta);
        }
        let own = VIEW.own(&view);
        // Not bound past this line: the end of a reload is the script's, and it may ask this object back.
        let carried = this.bind_mut().carry.step(&mut view, delta);
        write(&mut view, &k.strafe, f64::from(carried.z));
        release(&mut view, delta, k);

        let pose = held::<RefCounted>(&view, &k.pose);
        let motion = pose
            .as_ref()
            .and_then(|pose| held::<GSSimZeePose>(pose, &k.motion));
        if let (Some(pose), Some(mut motion)) = (pose.clone(), motion.clone()) {
            motion.bind_mut().advance(
                pose,
                delta,
                Vector2::new(carried.x, carried.y),
                read(&view, &k.speed),
                read(&view, &k.on_floor),
                read(&view, &k.crouched),
                f64::from(carried.z),
            );
        }

        let art = held::<Object>(&view, &k.art);
        let rules = frame_rules(&view, art.as_ref(), k);
        let can_aim = if own & CAN_AIM != 0 {
            view.call(&k.can_aim, &[]).booleanize()
        } else {
            art.as_ref()
                .is_some_and(|art| read::<bool>(art, &k.aim_enabled))
                && (rules.len() < 3 || rules.at(2).booleanize())
        };
        this.bind()
            .advance(view.clone(), delta, can_aim, rules.clone());
        if let (Some(pose), Some(motion), Some(mut animated)) =
            (pose, motion, held::<Node3D>(&view, &k.animated))
        {
            let offset = motion.bind().offset(pose);
            animated.set_transform(offset);
        }

        if let Some(mut wall) = held::<GSSimZeeWallView>(&view, &k.wall_view) {
            wall.bind_mut().step(view.clone(), delta);
        }
        let camera = view
            .get_parent()
            .and_then(|parent| parent.try_cast::<Camera3D>().ok());
        overlay(&view, camera.clone(), k);

        // The lens before the hands: they are handed out in world space, and must not get a grip at the unscaled size.
        if own & LENS != 0 {
            view.call(&k.apply_hands_lens, &[]);
        } else {
            let (hands, comp) = (read(&view, &k.hands_fov), read(&view, &k.hands_depth_comp));
            view_lens::place(&mut view, camera.as_ref(), hands, comp, 0.0);
        }
        if own & PLACE_HANDS != 0 {
            view.call(&k.place_hands, &[]);
        } else if !view.get(&k.hand_places).is_nil() {
            GSSimZeeHands::place(view.clone());
        }

        let scoped = if own & HAS_SCOPE != 0 {
            view.call(&k.has_scope, &[]).booleanize()
        } else {
            art.as_ref().is_some_and(|art| {
                read::<bool>(art, &k.aim_scoped)
                    || read_dict(&view, &k.dressed)
                        .get("scoped")
                        .is_some_and(|on| on.booleanize())
            })
        };
        let arms_hide_at = if own & ARMS_HIDE != 0 {
            view.call(&k.scope_arms_hide_at, &[])
                .try_to_relaxed()
                .unwrap_or(1.0)
        } else {
            arms_hide_at(&view, art.as_ref(), k)
        };
        this.bind().finish(view, scoped, arms_hide_at, rules);
    }

    /// `ZeeBeltFeed.advance`: runs the belt on to the rounds fired.
    #[func]
    fn belt_advance(belt: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimZeeView.belt_advance");
        crate::view_frame::advance_belt(&mut belt.clone(), delta);
    }

    /// Places each round of a `ZeeBeltFeed` on its way from the box to the gun.
    #[func]
    fn belt_place(belt: Gd<Object>) {
        crate::calls::hit("GSSimZeeView.belt_place");
        crate::view_frame::place_belt(&belt);
    }

    /// The start of a frame: takes a cut reload one step home, and answers how the view was carried, the look's turn in
    /// x and y (degrees) and the sideways speed in z (m/s).
    #[func]
    fn begin(&mut self, mut view: Gd<Node3D>, delta: f64) -> Vector3 {
        crate::calls::hit("GSSimZeeView.begin");
        let carried = self.carry.step(&mut view, delta);
        KEYS.with(|k| {
            write(&mut view, &k.strafe, f64::from(carried.z));
            release(&mut view, delta, k);
        });
        carried
    }

    /// The sprint carry and the aim. `rules` is empty without aim rules, else `[[aim time (0 = the art's), sway, where
    /// the scope's picture starts], strafe row]`.
    #[func]
    fn advance(&self, mut view: Gd<Node3D>, delta: f64, can_aim: bool, rules: AnyArray) {
        crate::calls::hit("GSSimZeeView.advance");
        KEYS.with(|k| {
            let pose = held::<Object>(&view, &k.pose);
            let running = read::<bool>(&view, &k.sprinting) && read::<bool>(&view, &k.sprint_pose);
            let sprint = toward(
                read(&view, &k.sprint),
                if running { 1.0 } else { 0.0 },
                delta / SPRINT_SECONDS,
            );
            write(&mut view, &k.sprint, sprint);
            let was: f64 = read(&view, &k.aim_fraction);
            if let Some(mut pose) = pose.clone() {
                // The sights win over the sprint carry: both at once turns a raised gun across the view and swings its
                // stock into the eye.
                write(
                    &mut pose,
                    &k.pose_sprint,
                    (ease(sprint) * (1.0 - was)).clamp(0.0, 1.0),
                );
            }

            let mut time =
                held::<Object>(&view, &k.art).map_or(BARE_AIM_TIME, |art| read(&art, &k.aim_time));
            if let Some([own, sway, _]) = ruled(&rules) {
                if own > 0.0 {
                    time = own;
                }
                if let Some(mut pose) = pose.clone() {
                    write(&mut pose, &k.aim_sway_scale, sway);
                    pose.set(&k.gun_strafe, &rules.at(1));
                }
            }
            // A reload lowers the aim: its keys turn the gun about the rear sight, centimetres from the eye.
            let reload: f64 = read(&view, &k.reload_fraction);
            let reloading = reload > 0.0 && reload < 1.0;
            let up = read::<bool>(&view, &k.aim_held) && can_aim && !reloading;
            if !can_aim {
                write(&mut view, &k.aim_held, false);
            }
            let fraction = toward(was, if up { 1.0 } else { 0.0 }, delta / time.max(0.01));
            write(&mut view, &k.aim_fraction, fraction);
            let eased = ease(fraction);
            if let Some(mut pose) = pose {
                write(&mut pose, &k.pose_aim, eased.clamp(0.0, 1.0));
            }
            place(&view, eased, k);
        });
    }

    /// Puts the gun `f` of the way from its hip hold to its aim hold, and tells the pose where a kick turns it about.
    #[func]
    fn apply(&self, view: Gd<Node3D>, f: f64) {
        crate::calls::hit("GSSimZeeView.apply");
        KEYS.with(|k| place(&view, f, k));
    }

    /// The end of a frame, once the gun is placed: keeps a red dot on its axis as seen from the eye, and hides the gun
    /// and the arms through a scope. The arms go by name too, since a game's own may hang anywhere; `arms_hide_at` is
    /// the aim fraction a `scoped` gun's arms go at.
    #[func]
    fn finish(&self, view: Gd<Node3D>, scoped: bool, arms_hide_at: f64, rules: AnyArray) {
        crate::calls::hit("GSSimZeeView.finish");
        KEYS.with(|k| {
            let Some(mut animated) = held::<Node3D>(&view, &k.animated) else {
                return;
            };
            if let (Some(sight), Some(aim), Some(holder)) = (
                held::<Node3D>(&view, &k.sight),
                held::<Node3D>(&view, &k.aim_node),
                held::<Node3D>(&view, &k.holder),
            ) {
                let at = view.get_transform()
                    * animated.get_transform()
                    * aim.get_transform()
                    * holder.get_transform();
                track(&sight, at.affine_inverse().origin);
            }
            let fraction: f64 = read(&view, &k.aim_fraction);
            let start = ruled(&rules).map_or(SCOPE_START, |row| row[2]);
            let hidden = gun_hidden(scoped, start, fraction);
            animated.set_visible(!hidden);
            if let Some(mut arms) = held::<Node3D>(&view, &k.arms) {
                arms.set_visible(!(hidden || scoped && fraction >= arms_hide_at));
            }
        });
    }
}

/// What the aim rules say of the gun in hand ([`GSSimZeeView::view_row_for`]), empty without any.
fn frame_rules(view: &Gd<Node3D>, art: Option<&Gd<Object>>, k: &ViewNames) -> AnyArray {
    let row = held::<Object>(view, &k.ads_rules)
        .zip(art)
        .map(|(rules, art)| {
            let kept = crate::any_dict::read(read_dict(&rules, &k.view_rows));
            GSSimZeeView::view_row_for(rules, kept, read(art, &k.id))
        });
    row.unwrap_or_default().upcast_any_array()
}

/// The aim fraction the arms hide at: the view's override, else the art's, else the view's own.
fn arms_hide_at(view: &Gd<Node3D>, art: Option<&Gd<Object>>, k: &ViewNames) -> f64 {
    let forced: f64 = read(view, &k.scope_arms_hide_override);
    if forced >= 0.0 {
        return forced;
    }
    art.map(|art| read::<f64>(art, &k.scope_arms_hide))
        .filter(|at| *at >= 0.0)
        .unwrap_or_else(|| read(view, &k.scope_arms_hide))
}

/// Turns the wall-free pass on while the gun is against a wall. It stays on to a smaller depth than it came on at, so it
/// does not flicker at the edge of contact.
fn overlay(view: &Gd<Node3D>, camera: Option<Gd<Camera3D>>, k: &ViewNames) {
    let Some(overlay) = held::<Object>(view, &k.overlay) else {
        return;
    };
    let Some(mut drawn) = held::<GSSimViewOverlay>(&overlay, &k.drawn) else {
        return;
    };
    let depth = held::<Object>(view, &k.wall)
        .map(|wall| read::<PackedFloat64Array>(&wall, &k.wall_state))
        .and_then(|state| state.as_slice().get(WALL_AMOUNT).copied())
        .unwrap_or_default();
    let live = held::<CanvasLayer>(&overlay, &k.canvas).is_some_and(|c| c.is_visible());
    let wanted = view.is_visible_in_tree() && depth > if live { OVERLAY_KEEP } else { OVERLAY_ON };
    // Static settings of the script's class.
    let class = overlay.get_script().map(Gd::<Script>::upcast::<Object>);
    let strip = class
        .as_ref()
        .and_then(|c| c.get(&k.strip_post_fx).try_to::<bool>().ok());
    let idle = class
        .as_ref()
        .and_then(|c| c.get(&k.release_idle_sec).try_to_relaxed::<f64>().ok());
    drawn.bind_mut().update(
        wanted,
        camera,
        read(&overlay, &k.size_scale),
        read(&overlay, &k.size_to_picture),
        strip.unwrap_or(true),
        idle.unwrap_or(4.0),
    );
}

/// One frame of a cut reload's way home; the sequence is kept until then, since the cut pose is its.
fn release(view: &mut Gd<Node3D>, delta: f64, k: &ViewNames) {
    let left: f64 = read(view, &k.release);
    if left <= 0.0 {
        return;
    }
    let seconds: f64 = read(view, &k.release_seconds);
    let left = if seconds > 0.0 {
        (left - delta / seconds).max(0.0)
    } else {
        0.0
    };
    write(view, &k.release, left);
    if let Some(mut pose) = held::<Object>(view, &k.pose) {
        let at: f64 = read(view, &k.release_at);
        pose.call(
            &k.set_reload_release,
            &[at.to_variant(), ease(left).to_variant()],
        );
    }
    if left <= 0.0
        && read::<f64>(view, &k.reload_fraction) <= 0.0
        && !view.get(&k.seq).is_nil()
        && read::<bool>(view, &k.seq_ran)
    {
        view.call(&k.end_sequence, &[]);
    }
}

fn place(view: &Gd<Node3D>, f: f64, k: &ViewNames) {
    let (Some(art), Some(mut node)) = (
        held::<Object>(view, &k.art),
        held::<Node3D>(view, &k.aim_node),
    ) else {
        return;
    };
    let turned = orientation(read(&art, &k.model_forward));
    let view_scale: f64 = read(&art, &k.view_scale);
    let hip = Transform3D::new(
        scaled(turned * degrees(read(&art, &k.view_rotation)), view_scale),
        read(&art, &k.view_offset),
    );
    if let Some(sight) = held::<Node3D>(view, &k.sight) {
        fade_dot(&sight, f);
    }
    let pose = held::<Object>(view, &k.pose);
    let pivot = |at: Vector3| {
        if let Some(mut pose) = pose {
            write(&mut pose, &k.pivot, at);
        }
    };
    if f <= 0.0 {
        node.set_transform(Transform3D::IDENTITY);
        pivot(hip.origin);
        return;
    }
    let rear = view
        .get(&k.sight_line)
        .try_to::<AnyDictionary>()
        .ok()
        .and_then(|line| line.get("rear"))
        .and_then(|at| at.try_to::<Vector3>().ok());
    // Down the measured sight line, or the art's written aim hold when there is none.
    let sight = if rear.is_some() {
        read::<Transform3D>(view, &k.sight_aim)
    } else {
        Transform3D::new(
            scaled(turned * degrees(read(&art, &k.aim_rotation)), view_scale),
            read(&art, &k.aim_offset),
        )
    };
    let from = hip.basis.orthonormalized().get_quaternion();
    let turn = from.slerp(sight.basis.orthonormalized().get_quaternion(), f as f32);
    let now = Transform3D::new(
        scaled(Basis::from_quaternion(turn), view_scale),
        hip.origin.lerp(sight.origin, f as f32),
    );
    node.set_transform(now * hip.affine_inverse());
    // Aimed, the kick turns about the rear sight, not the grip, or the sight picture jumps up the screen.
    pivot(rear.map_or(now.origin, |at| now.origin.lerp(now * at, f as f32)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scope_hides_the_gun_once_its_picture_is_half_up() {
        assert!(!gun_hidden(true, 0.6, 0.7));
        assert!(gun_hidden(true, 0.6, 0.8));
        assert!(gun_hidden(true, 0.99, 0.96));
        assert!(!gun_hidden(false, 0.6, 1.0));
    }
}
