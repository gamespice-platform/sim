//! `GSSimViewFollow`: a player's own arms on the drawn weapon, one call a frame. It reads the view model, the arms and
//! the game's tuning statics by name and writes what the arms draw from. `GSSimViewArmsGuard` watches that they draw.

pub(crate) mod dress;
mod grip;
mod reached;
use crate::mesh_bounds::measure;
use crate::vehicle_game::{float, num, object};
use crate::view_magazine::{self, MagazineHand};
use godot::builtin::{AnyDictionary, EulerOrder};
use godot::classes::{Camera3D, MeshInstance3D, Node, Node3D, Script, ShaderMaterial};
use godot::prelude::*;
use std::hash::{Hash, Hasher};

/// Nearest a held grip comes to the eye at the hip, metres; an aimed long gun's has no least.
const HANDS_MIN_DISTANCE: f64 = 0.36;
/// The hand size of a weapon whose profile does not say.
const DEFAULT_HAND_SCALE: f64 = 0.45;
/// The most weapons one bounds memo keeps.
const BOXES: usize = 32;
/// The launcher's two-hand kind, rolled by its own setting.
const LAUNCHER_TUBE: &str = "launcher_tube";

fn node3(of: &Gd<Object>, name: &str) -> Option<Gd<Node3D>> {
    object(of, name)?.try_cast::<Node3D>().ok()
}

fn flag(of: &Gd<Object>, name: &str) -> bool {
    of.get(name).try_to_relaxed::<bool>().unwrap_or(false)
}

fn has(of: &Gd<Object>, name: &str) -> bool {
    !of.get(name).is_nil()
}

fn dict(of: &Gd<Object>, name: &str) -> AnyDictionary {
    of.get(name)
        .try_to::<AnyDictionary>()
        .unwrap_or_else(|_| VarDictionary::new().upcast_any_dictionary())
}

fn ask(of: &mut Gd<Object>, name: &str) -> f64 {
    num(&of.call(name, &[])).unwrap_or(0.0)
}

/// How much of the running stride shows and where in it the hand is: off the model's pose, or asked of a model without one.
fn stride(model: &mut Gd<Object>) -> (f64, f64) {
    let pose = object(model, "_pose").filter(|p| !p.get("_run_shown").is_nil());
    let Some(pose) = pose else {
        return (ask(model, "run_amount"), ask(model, "run_phase"));
    };
    let shown = float(&pose, "_run_shown") * (1.0 - float(&pose, "_aim"));
    (shown, (float(&pose, "_bob_distance") * 0.5).rem_euclid(1.0))
}

fn yes(of: &mut Gd<Object>, name: &str) -> bool {
    of.call(name, &[]).try_to_relaxed::<bool>().unwrap_or(false)
}

fn lerp(from: f64, to: f64, t: f64) -> f64 {
    from + (to - from) * t
}

/// `basis` without its scale; a flat one (a node scaled to nothing) turns nothing.
fn turn(basis: Basis) -> Basis {
    if basis.determinant() == 0.0 {
        Basis::IDENTITY
    } else {
        basis.orthonormalized()
    }
}

/// The view model `host`'s body draws its weapon with.
pub(crate) fn model_of(host: &Gd<Object>) -> Option<Gd<Object>> {
    object(&object(&object(host, "body")?, "weapons")?, "_view")
}

/// `aim_fraction` of `model`: an `AwViewModel`'s eased, any other's as it answers.
fn aim_of(model: &mut Gd<Object>) -> f64 {
    if crate::view_frame::native(model).is_none() {
        return ask(model, "aim_fraction");
    }
    let t = float(model, "_aim_fraction").clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub(crate) fn holding(host: &Gd<Object>, arms: &Gd<Object>) -> bool {
    flag(arms, "shown") && object(host, "_grip").is_some_and(|mut g| reached::valid(&mut g))
}

fn world(node: &Gd<Node3D>) -> Transform3D {
    node.get_global_transform()
}

/// One frame of a player's own arms; [method setup] comes first.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimViewFollow {
    /// The script whose static vars tune the arms, read each frame.
    script: Option<Gd<Object>>,
    /// The script that fits a hand pose to a handle's radius.
    curl: Option<Gd<Object>>,
    /// The script of the bodies a side wears: `forced` and a `version` counted up with every change.
    bodies: Option<Gd<Object>>,
    /// How far the support hand is into a carried magazine's grip.
    magazine: MagazineHand,
}

#[godot_api]
impl GSSimViewFollow {
    /// `script` holds the tuning statics (`hand_scale_mult`, `hand_min_depth`, ...), `curl` `fit(rig, kind, radius)`
    /// and `bare(kind)`, `bodies` the static vars `forced` and `version` of the bodies a side wears.
    #[func]
    fn setup(&mut self, script: Gd<Script>, curl: Gd<Script>, bodies: Gd<Script>) {
        crate::calls::hit("GSSimViewFollow.setup");
        self.script = Some(script.upcast());
        self.curl = Some(curl.upcast());
        self.bodies = Some(bodies.upcast());
    }

    /// Everything the arms node `host` follows this frame: the camera, the gun's kick, the weapon's fit, whether it
    /// shows, the stride and the throw's grip. The body's speed over the ground, -1 while it is dead, or NAN with no
    /// camera or arms. The host's `_wear_look()` runs when what the arms may be dressed by has changed, `_worn` its number.
    #[func]
    fn frame(&self, host: Gd<Node3D>) -> f64 {
        crate::calls::hit("GSSimViewFollow.frame");
        self.follow_frame(host).unwrap_or(f64::NAN)
    }

    /// The per-frame fit of `rig` to the weapon `model` holds, for the live view and the kill view alike.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn fit(
        &self,
        rig: Gd<Object>,
        model: Option<Gd<Object>>,
        depth: f64,
        pose: StringName,
        own_lean: f64,
        min_depth: bool,
        draw_depth: bool,
    ) {
        crate::calls::hit("GSSimViewFollow.fit");
        self.fit_rig(rig, model, depth, &pose, own_lean, min_depth, draw_depth);
    }

    /// Tells `model` the drawn size of `rig`'s arms and how near the eye its hands may come.
    #[func]
    fn size(&self, rig: Gd<Object>, model: Option<Gd<Object>>, aim: f64, pose: StringName) {
        crate::calls::hit("GSSimViewFollow.size");
        if let Some(model) = model {
            self.size_hands(&rig, model, aim, &pose);
        }
    }

    /// How many times further off than `anchor` the weapon is drawn; 1 for any other anchor than the hands frame.
    #[func]
    fn depth(&self, anchor: Option<Gd<Node3D>>) -> f64 {
        crate::calls::hit("GSSimViewFollow.depth");
        anchor.map_or(1.0, |a| depth_of(&a))
    }

    /// The drawn weapon's box in the frame its grips are given in; `boxes` keeps each weapon's own by instance id.
    #[func]
    fn bounds(&self, model: Option<Gd<Object>>, boxes: VarDictionary) -> Aabb {
        crate::calls::hit("GSSimViewFollow.bounds");
        model.and_then(|m| bounds_of(m, boxes)).unwrap_or_default()
    }

    /// The pose `grip` closes into (`kind`, fitted to the handle) and the gun's axes it closes round.
    #[func]
    fn fingers(
        &self,
        rig: Gd<Object>,
        grip: Gd<Object>,
        kind: StringName,
        model: Option<Gd<Object>>,
    ) {
        crate::calls::hit("GSSimViewFollow.fingers");
        self.fit_fingers(&rig, grip, kind, model);
    }

    /// A frame's grips from the view model, on the arms node `host` whose `_grip` is already `anchor`'s: the points, the
    /// box the elbows keep out of, the fingers, and each hand's own turn.
    #[func]
    fn hands(
        &self,
        host: Gd<Node3D>,
        anchor: Gd<Node3D>,
        at: Vector3,
        fore: Vector3,
        pose: StringName,
        kind: StringName,
    ) {
        crate::calls::hit("GSSimViewFollow.hands");
        let node = host.clone();
        let mut held = 0.0;
        let mut host: Gd<Object> = host.upcast();
        host.set("_depth", &depth_of(&anchor).to_variant());
        let (Some(mut grip), Some(arms)) = (object(&host, "_grip"), object(&host, "arms")) else {
            return;
        };
        let two = reached::two(&mut grip);
        grip.set("grip", &at.to_variant());
        if two {
            grip.set("support", &fore.to_variant());
        }
        let model = model_of(&host);
        // A knife's handle is inside the fist: keeping the arm out of its box swings the elbow out beside the eye.
        let bounds = model
            .clone()
            .filter(|_| pose != "melee")
            .and_then(|m| bounds_of(m, host.get("_boxes").try_to::<VarDictionary>().ok()?))
            .unwrap_or_default();
        grip.set("bounds", &bounds.to_variant());
        self.fit_fingers(&arms, grip.clone(), kind, model.clone());
        if two {
            let magazine = model
                .clone()
                .is_some_and(|mut m| view_magazine::held(&mut m));
            let delta = node.get_process_delta_time();
            let coming = model
                .clone()
                .is_some_and(|mut m| self.magazine.coming(&mut m, delta));
            held = self
                .magazine
                .follow(node.instance_id().to_i64(), magazine || coming, delta);
            let poses = arms.get("hand_poses").try_to::<VarDictionary>().ok();
            let named = view_magazine::pose(poses, &grip.get("kind"), held);
            grip.set("support_kind", &StringName::from(named).to_variant());
        }
        if !flag(&host, "_bolt_axes") {
            return;
        }
        if two {
            let up = self.support_up(&host, &grip, &anchor, 1.0 - held);
            grip.set("support_up", &up.unwrap_or(Vector3::INF).to_variant());
        }
        let turned = model.clone().and_then(|m| bolt_axes(m, &anchor));
        let (forward, up) = turned.unwrap_or((Vector3::INF, Vector3::INF));
        grip.set("grip_forward", &forward.to_variant());
        grip.set("grip_up", &up.to_variant());
        if let Some(model) = model
            && flag(&host, "_has_bolt_grip")
        {
            close_bolt(arms, model);
        }
    }
}

impl GSSimViewFollow {
    fn tuned(&self, name: &str) -> f64 {
        self.script.as_ref().map_or(0.0, |s| float(s, name))
    }

    pub(crate) fn follow_frame(&self, mut host: Gd<Node3D>) -> Option<f64> {
        let fields: Gd<Object> = host.clone().upcast();
        let mut body = object(&fields, "body")?;
        let camera = object(&body, "camera")?.try_cast::<Camera3D>().ok()?;
        let mut arms = object(&fields, "arms")?;
        let model = model_of(&fields);
        let holds = holding(&fields, &arms);
        // Built fresh every frame: turning the last one keeps its scale, and the kick carries a little each time.
        let look = camera.get_global_rotation();
        let pitch = if holds { look.x } else { 0.0 };
        let mut place = Transform3D::new(
            Basis::from_euler(EulerOrder::YXZ, Vector3::new(pitch, look.y, 0.0)),
            camera.get_global_position(),
        );
        // The shoulders ride the recoil with the gun, or the forearm swings into it on every shot.
        if let Some(model) = model
            .clone()
            .filter(|m| holds && crate::view_frame::native(m).is_some())
            .and_then(|m| m.try_cast::<Node3D>().ok())
        {
            let kick = crate::view_hands::kick(&model);
            place = kick * place;
            place.basis = turn(place.basis);
        }
        // The lean is kept in world axes, or a turn or a respawn leaves the elbows leaning where the last view faced.
        let was = host.get_global_basis();
        if let Ok(leaned) = arms.get("_leaned").try_to::<Vector3>()
            && was.determinant() != 0.0
        {
            let leaned = place.basis * (was.inverse() * leaned);
            arms.set("_leaned", &leaned.to_variant());
        }
        host.set_global_transform(place);
        let pose = fields
            .get("_pose")
            .try_to_relaxed::<StringName>()
            .unwrap_or_default();
        self.fit_rig(
            arms.clone(),
            model.clone(),
            float(&fields, "_depth"),
            &pose,
            float(&fields, "_own_lean"),
            flag(&fields, "_has_min_depth"),
            flag(&fields, "_has_draw_depth"),
        );
        #[cfg(feature = "motor")]
        let alive = crate::fc_tick::who::living(&mut body);
        #[cfg(not(feature = "motor"))]
        let alive = yes(&mut body, "is_alive");
        let shows = model.clone().is_some_and(|mut m| {
            flag(&m, "visible")
                && !crate::view_frame::arms_hidden(&m)
                    .unwrap_or_else(|| yes(&mut m, "arms_hidden_by_scope"))
        });
        host.set_visible(shows && alive);
        if flag(&fields, "_look_override") {
            let worn = self.look_number(&fields, &body, &arms);
            if fields.get("_worn").try_to::<i64>().ok() != Some(worn) {
                let mut dressed = fields.clone();
                dressed.set("_worn", &worn.to_variant());
                self.wear_look(&mut dressed, &body, &mut arms);
            }
        }
        if flag(&fields, "_has_debug_pose") {
            let debug = self.script.as_ref().is_some_and(|s| flag(s, "debug_pose"));
            if flag(&arms, "debug_pose") != debug {
                arms.set("debug_pose", &debug.to_variant());
            }
        }
        // The empty hands' and the knife's stride: how much shows, and where in it.
        if let Some(mut model) = model {
            let (run, phase) = stride(&mut model);
            arms.set("run", &run.to_variant());
            arms.set("run_phase", &phase.to_variant());
        }
        // The knife throw's wind-back turns the fist into the throw's pinch; the body has -1 out of one.
        if flag(&fields, "_has_throw_grip") {
            let windup = if flag(&fields, "_body_windup") {
                float(&body, "windup")
            } else {
                0.0
            };
            arms.set("throw_grip", &windup.clamp(0.0, 1.0).to_variant());
        }
        if !alive {
            return Some(-1.0);
        }
        let v = object(&object(&body, "controller")?, "state")?
            .get("velocity")
            .try_to::<Vector3>()
            .unwrap_or_default();
        Some(f64::from(Vector2::new(v.x, v.z).length()))
    }

    /// One number for everything the arms' look is picked by: side, player, avatar, the sides' bodies, the server's
    /// `fp_arms` rule and the arms' own look. Never 0, so a host starts undressed.
    fn look_number(&self, host: &Gd<Object>, body: &Gd<Object>, arms: &Gd<Object>) -> i64 {
        let whole = |of: &Gd<Object>, name: &str| of.get(name).try_to_relaxed::<i64>().unwrap_or(0);
        let id =
            |of: &Gd<Object>, name: &str| object(of, name).map_or(0, |o| o.instance_id().to_i64());
        let rule = reached::rule(host);
        let sides = self.bodies.as_ref();
        let mut hash = std::hash::DefaultHasher::new();
        [
            whole(body, "team"),
            whole(body, "player_id"),
            id(body, "avatar"),
            sides.map_or(0, |s| whole(s, "version")),
            i64::from(sides.is_some_and(|s| flag(s, "forced"))),
            rule as i64,
            id(arms, "own_look"),
        ]
        .hash(&mut hash);
        (hash.finish() | 1).cast_signed()
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn fit_rig(
        &self,
        mut rig: Gd<Object>,
        model: Option<Gd<Object>>,
        depth: f64,
        pose: &StringName,
        own_lean: f64,
        min_depth: bool,
        draw_depth: bool,
    ) {
        if let Some(mut model) = model.clone() {
            let comp = self.tuned("hold_depth_comp");
            model.set("hands_depth_comp", &comp.to_variant());
            let aim = aim_of(&mut model);
            self.size_hands(&rig, model, aim, pose);
            if min_depth {
                rig.set("hand_min_depth", &self.least_depth(aim).to_variant());
            }
        }
        if draw_depth {
            let at_gun = self
                .script
                .as_ref()
                .is_some_and(|s| flag(s, "draw_at_gun_depth"));
            let drawn = if at_gun { depth } else { 1.0 };
            rig.set("draw_depth", &drawn.to_variant());
        }
        let Some(mut model) = model else {
            return;
        };
        let art = object(&model, "_art");
        let own = art.as_ref().map_or(0.0, |a| float(a, "hand_scale"));
        let own = if own > 0.0 { own } else { DEFAULT_HAND_SCALE };
        let by_id = art
            .as_ref()
            .zip(self.script.as_ref())
            .and_then(|(art, s)| dict(s, "hand_scale_by_id").get(&art.get("id")))
            .and_then(|v| num(&v))
            .unwrap_or(1.0);
        let hand = own * by_id * self.tuned("hand_scale_mult") * self.tuned("hands_gun_ratio")
            / self.tuned("hand_gun_ratio");
        rig.set("hand_scale", &hand.to_variant());
        let fore = art.as_ref().map_or(0.0, |a| float(a, "forearm_scale"));
        let fore = if fore > 0.0 { fore } else { 1.0 };
        rig.set(
            "forearm_scale",
            &(fore * self.tuned("forearm_scale_mult")).to_variant(),
        );
        model.set(
            "scope_arms_hide_override",
            &self.tuned("scope_arms_hide_override").to_variant(),
        );
        let forced = self.tuned("max_lean_override");
        let art = art.map_or(-1.0, |a| float(&a, "max_lean"));
        let lean = [forced, art].into_iter().find(|l| *l >= 0.0);
        rig.set("max_lean", &lean.unwrap_or(own_lean).to_variant());
    }

    /// The nearest a wrist comes to the eye along the view, eased to its aimed value.
    fn least_depth(&self, aim: f64) -> f64 {
        lerp(
            self.tuned("hand_min_depth"),
            self.tuned("aimed_hand_min_depth"),
            aim.clamp(0.0, 1.0),
        )
    }

    pub(crate) fn size_hands(
        &self,
        rig: &Gd<Object>,
        mut model: Gd<Object>,
        aim: f64,
        pose: &StringName,
    ) {
        if !has(&model, "hands_scale") {
            return;
        }
        model.set("hands_scale", &rig.get("held_scale"));
        // A pistol's two hands meet at the grip, so no fore-end outreaches the arm: aimed, only it keeps a least.
        let aimed = if *pose == "pistol" {
            self.tuned("aimed_sidearm_min_distance")
        } else {
            0.0
        };
        let nearest = lerp(HANDS_MIN_DISTANCE, aimed, aim.clamp(0.0, 1.0));
        let setback = if flag(rig, "real_hands") {
            self.tuned("real_hand_setback")
        } else {
            0.0
        };
        let ratio = self.tuned("hands_gun_ratio");
        model.set(
            "hands_min_distance",
            &((nearest + setback) / ratio).to_variant(),
        );
        // The frame keeps the hands as deep as the arms keep the wrists, so no hand slides off a hip grip.
        if has(&model, "hands_min_depth") {
            let least = (self.least_depth(aim) + setback) / ratio;
            model.set("hands_min_depth", &least.to_variant());
        }
    }

    pub(crate) fn fit_fingers(
        &self,
        rig: &Gd<Object>,
        mut grip: Gd<Object>,
        kind: StringName,
        model: Option<Gd<Object>>,
    ) {
        if !has(&grip, "kind") {
            return;
        }
        let Some(anchor) = node3(&grip, "anchor") else {
            return;
        };
        let held = model.map_or_else(VarDictionary::new, |mut m| grip::art(&mut m));
        let basis = anchor.get_global_basis();
        let to_anchor = turn(basis).inverse();
        let axis = |name: &str| {
            held.get(name)
                .and_then(|v| v.try_to::<Vector3>().ok())
                .and_then(|v| (to_anchor * v).try_normalized())
        };
        // A grenade's art forward is its own up (the fuse): no gun axis to close round, so the view's own.
        let (forward, up) = axis("forward")
            .zip(axis("up"))
            .filter(|(f, u)| f.dot(*u).abs() < 0.9)
            .unwrap_or((Vector3::FORWARD, Vector3::UP));
        grip.set("forward", &forward.to_variant());
        grip.set("up", &up.to_variant());
        let radius = held.get("radius").and_then(|v| num(&v)).unwrap_or(0.0)
            * f64::from(basis.col_b().length());
        let fitted = self
            .curl
            .as_ref()
            .and_then(|curl| grip::fit(curl, rig, &kind, radius))
            .unwrap_or(kind)
            .to_variant();
        grip.set("kind", &fitted);
    }

    /// The support hand's up, rolled round the barrel onto the flank that faces the eye with the palm toward the gun;
    /// None keeps the gun's own. `weight` is how much of the hand is still on the gun, not on a magazine.
    fn support_up(
        &self,
        host: &Gd<Object>,
        grip: &Gd<Object>,
        anchor: &Gd<Node3D>,
        weight: f64,
    ) -> Option<Vector3> {
        let script = self.script.as_ref()?;
        let bare = grip::bare(self.curl.as_ref()?, grip.get("kind"));
        let roll = if bare.to_string() == LAUNCHER_TUBE {
            self.tuned("tube_support_roll")
        } else {
            dict(script, "support_rolls")
                .get(&bare)
                .and_then(|v| num(&v))
                .unwrap_or(0.0)
        };
        if roll == 0.0 || weight <= 0.0 {
            return None;
        }
        let eye = host
            .clone()
            .try_cast::<Node3D>()
            .ok()?
            .get_viewport()
            .and_then(|v| v.get_camera_3d())
            .filter(|_| world(anchor).basis.determinant() != 0.0)
            .map_or(Vector3::ZERO, |c| {
                world(anchor).affine_inverse() * c.get_global_position()
            });
        let read = |name: &str| grip.get(name).try_to::<Vector3>().ok();
        let away = if eye.x < read("support")?.x {
            1.0
        } else {
            -1.0
        };
        let about = read("forward")?.try_normalized()?;
        let up = read("up")?.try_normalized()?;
        Some(up.rotated(about, (roll.to_radians() * away * weight) as f32))
    }
}

pub(crate) fn depth_of(anchor: &Gd<Node3D>) -> f64 {
    if !anchor.is_inside_tree() || anchor.get_name() != "HandsFrame" {
        return 1.0;
    }
    let drawn = anchor
        .get_parent()
        .and_then(|p| p.get_node_or_null("Animated"))
        .and_then(|n| n.try_cast::<Node3D>().ok());
    let Some(drawn) = drawn else {
        return 1.0;
    };
    let tall = |n: &Gd<Node3D>| f64::from(n.get_global_basis().col_b().length());
    let times = tall(&drawn) / tall(anchor).max(0.000001);
    if times.is_finite() && times >= 1.0 {
        times
    } else {
        1.0
    }
}

pub(crate) fn bounds_of(mut model: Gd<Object>, mut boxes: VarDictionary) -> Option<Aabb> {
    let weapon = node3(&model, "_weapon").filter(|w| w.is_inside_tree())?;
    // The animated node, the model's child the weapon hangs from: the grips are given in its frame.
    let mut animated = weapon.clone();
    loop {
        let parent = animated.get_parent()?;
        if parent.instance_id() == model.instance_id() {
            break;
        }
        animated = parent.try_cast::<Node3D>().ok()?;
    }
    let key = weapon.instance_id().to_i64();
    let own = match boxes.get(key).and_then(|v| v.try_to::<Aabb>().ok()) {
        Some(own) => own,
        None => {
            if boxes.len() > BOXES {
                boxes.clear();
            }
            // An art with its own clearance box (a mesh whose bounds take in the air behind the grip) names it.
            let art = grip::box_of(&mut model);
            let own = if art.has_volume() {
                art
            } else {
                measure(
                    &weapon.clone().upcast(),
                    Transform3D::IDENTITY,
                    Aabb::default(),
                )
            };
            boxes.set(key, own);
            own
        }
    };
    (own.has_volume() && world(&animated).basis.determinant() != 0.0)
        .then(|| (world(&animated).affine_inverse() * world(&weapon)) * own)
}

/// The firing hand's own axes while it works a turn-bolt, in `anchor`'s frame.
fn bolt_axes(mut model: Gd<Object>, anchor: &Gd<Node3D>) -> Option<(Vector3, Vector3)> {
    static MODEL: crate::stock::Stock = crate::stock::Stock::new(
        "aw_view_model_hands.gd",
        &["bolt_hand_forward", "bolt_hand_up"],
    );
    let (forward, up) = if MODEL.extends(&model) && MODEL.own(&model) == 0 {
        (
            model.get("_bolt_fwd").try_to::<Vector3>().ok()?,
            model.get("_bolt_up").try_to::<Vector3>().ok()?,
        )
    } else {
        let mut read = |name: &str| model.call(name, &[]).try_to::<Vector3>().ok();
        (read("bolt_hand_forward")?, read("bolt_hand_up")?)
    };
    if !forward.is_finite() {
        return None;
    }
    let to_anchor = turn(anchor.get_global_basis()).inverse();
    Some((
        (to_anchor * forward).normalized_or_zero(),
        (to_anchor * up).normalized_or_zero(),
    ))
}

/// How far the hands have closed on a turn-bolt's knob: the model's own arms are hidden and never reach these.
fn close_bolt(mut arms: Gd<Object>, mut model: Gd<Object>) {
    if crate::view_frame::native(&model).is_some() {
        let cycle = if float(&model, "_cycle_t") >= 0.0 {
            float(&model, "_cycle_grip")
        } else {
            0.0
        };
        arms.set("bolt_grip", &float(&model, "_bolt_w").to_variant());
        arms.set("cycle_grip", &cycle.to_variant());
    } else if model.has_method("bolt_grip_amount") {
        for (to, from) in [
            ("bolt_grip", "bolt_grip_amount"),
            ("cycle_grip", "cycle_grip_amount"),
        ] {
            arms.set(to, &ask(&mut model, from).to_variant());
        }
    }
}

/// [method GSSimViewArmsGuard.guard]'s answers.
const DRAWN: i64 = 0;
const WAITING: i64 = 1;
const STEP: i64 = 2;
const PLAIN: i64 = 3;

/// Watches that a pair of arms draws, and keeps the copies of their materials (made for a renderer with no
/// per-instance uniforms) at the frame's depth and eye.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimViewArmsGuard {
    frames: i64,
    key: (i64, i32),
    plain: Vec<Gd<ShaderMaterial>>,
}

#[godot_api]
impl GSSimViewArmsGuard {
    /// Whether the figure `fig` has something to draw: a skinned body with a mesh, not a missing body's capsule.
    #[func]
    fn drawable(&self, fig: Option<Gd<Object>>) -> bool {
        crate::calls::hit("GSSimViewArmsGuard.drawable");
        drawn_mesh(fig).is_some()
    }

    /// One frame of `arms`, whose figure is `fig`: 0 they draw, 1 they do not yet, 2 they have not for `after` frames
    /// (counted again from here), 3 they draw but `plain` copies must be made first ([method set_plain]).
    #[func]
    pub(crate) fn guard(
        &mut self,
        arms: Gd<Node>,
        fig: Option<Gd<Object>>,
        after: i64,
        plain: bool,
        depth: f64,
        eye: Vector3,
    ) -> i64 {
        crate::calls::hit("GSSimViewArmsGuard.guard");
        let Some(mesh) = drawn_mesh(fig) else {
            self.frames += 1;
            if self.frames < after {
                return WAITING;
            }
            self.frames = 0;
            return STEP;
        };
        self.frames = 0;
        if !plain {
            return DRAWN;
        }
        let key = (mesh.instance_id().to_i64(), arms.get_child_count());
        if key != self.key {
            self.key = key;
            return PLAIN;
        }
        self.dress(depth, eye);
        DRAWN
    }

    /// Takes the copies [method guard] asked for, at this frame's depth and eye.
    #[func]
    pub(crate) fn set_plain(
        &mut self,
        materials: Array<Gd<ShaderMaterial>>,
        depth: f64,
        eye: Vector3,
    ) {
        crate::calls::hit("GSSimViewArmsGuard.set_plain");
        self.plain = materials.iter_shared().collect();
        self.dress(depth, eye);
    }

    /// The arms were built again: their copies are made again too.
    #[func]
    pub(crate) fn reset(&mut self) {
        crate::calls::hit("GSSimViewArmsGuard.reset");
        self.key = (0, 0);
    }
}

impl GSSimViewArmsGuard {
    fn dress(&mut self, depth: f64, eye: Vector3) {
        for mat in &mut self.plain {
            mat.set_shader_parameter("draw_depth", &depth.to_variant());
            mat.set_shader_parameter("draw_eye", &eye.to_variant());
        }
    }
}

fn drawn_mesh(fig: Option<Gd<Object>>) -> Option<Gd<MeshInstance3D>> {
    let mut fig = fig.filter(|f| flag(f, "from_art"))?;
    static FIGURE: crate::stock::Stock =
        crate::stock::Stock::new("gs_humanoid_figure.gd", &["skeleton", "mesh"]);
    if FIGURE.extends(&fig) && FIGURE.own(&fig) == 0 {
        if fig.get("_skeleton").is_nil() {
            return None;
        }
        let mesh = fig.get("_mesh").try_to::<Gd<MeshInstance3D>>().ok()?;
        return (mesh.get_mesh()?.get_surface_count() > 0).then_some(mesh);
    }
    fig.call("skeleton", &[])
        .try_to::<Option<Gd<Object>>>()
        .ok()
        .flatten()?;
    let mesh = fig
        .call("mesh", &[])
        .try_to::<Option<Gd<MeshInstance3D>>>()
        .ok()
        .flatten()?;
    let drawn = mesh.get_mesh()?;
    (drawn.get_surface_count() > 0).then_some(mesh)
}
