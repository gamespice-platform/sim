//! `GSSimFlagView`: Fatal Contact's flag markers (`game/fc_flag_view.gd`). One call a frame reads the mode's flags and
//! places each team's marker: the flight ease, the floor under a resting flag, what shows, the metres on the label, the
//! pose in the carrier's hand and that hand's grip, and what a flag was just seen doing. It builds the nodes
//! (`flag_view_parts`), traces the floor when a flag moved and words the label; a view with its own `_add_flag`,
//! `_drop_flag`, `_grounded` or `_format_distance` is asked instead. Nothing is bound across a script call.

use crate::figure_direct;
use crate::flag_view_parts as parts;
use crate::killview_roster::names;
use crate::roster_tick::{field, put};
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::label_3d::DrawFlags as LabelFlag;
use godot::classes::sprite_base_3d::DrawFlags as SpriteFlag;
use godot::classes::{Label3D, Node, Node3D, Sprite3D};
use godot::prelude::*;
use gs_sim_math::Vec3;
use gs_sim_present::flag::{Eye, carried, ease, tenth};
use std::rc::Rc;

names! {
    // The view.
    game, ctf, _own_marks, _mark, _add_flag, _drop_flag, _grounded, _format_distance,
    // The floor under a flag.
    combat, trace, ray, ok, point,
    // The mode and its flags.
    manager, flags, def, initial_team, state, carrier, at,
    // The game.
    ctf_view, ctf_seen, objectives, flag_motion, _players, indicator, see_through, taken, dropped, captured, returned,
    // The carrier.
    controller, _f, figure, set_support_grip, support_point, _grip_age, _support_local, _skeleton, flag_grip,
}

thread_local! {
    static NAMES: Rc<Names> = Rc::new(Names::new());
}

type Script = Gd<Object>;

/// The label is empty: there is no camera to measure from.
const NO_CAMERA: i64 = -1;
/// The label stands as it is.
const SAME: i64 = -2;

/// `GSObjectiveFlag.State`.
const STATE_HOME: i64 = 0;
const STATE_CARRIED: i64 = 1;
const STATE_DROPPED: i64 = 2;

/// A carried flag is held smaller, in the hand.
const CARRIED_SCALE: f64 = 0.55;

/// Where a motor's state block holds how far it is crouched.
const CROUCH: usize = 30;

const FLYING: i64 = 1;
const CARRIED: i64 = 2;
const MARKED: i64 = 4;
const THROUGH: i64 = 8;
const CROUCHED: i64 = 16;
const LEFT: i64 = 32;

fn v(a: Vector3) -> Vec3 {
    Vec3::new(a.x, a.y, a.z)
}

fn g(a: Vec3) -> Vector3 {
    Vector3::new(a.x, a.y, a.z)
}

struct Marker {
    team: i64,
    view: Gd<Node3D>,
    plate: Gd<Node3D>,
    icon: Gd<Sprite3D>,
    label: Gd<Label3D>,
    tenth: i64,
    grip: Vector3,
    first: bool,
    /// What it was last seen doing, and in whose hands; `None` before the first sight.
    seen: Option<(i64, GString)>,
    /// Who holds it, to let go of their arm.
    holder: Option<Gd<Node3D>>,
    /// The point it rests at and the floor under it: traced again only when the point moves.
    ground: Option<(Vector3, Vector3)>,
}

impl Marker {
    fn alive(&self) -> bool {
        self.view.is_instance_valid()
            && self.plate.is_instance_valid()
            && self.icon.is_instance_valid()
            && self.label.is_instance_valid()
    }

    /// Shows or hides the icon and its metres; the new tenth where the label must be told.
    fn mark(&mut self, bits: i64, eye: Option<Vector3>) -> i64 {
        let on = bits & MARKED != 0;
        let through = bits & THROUGH != 0;
        self.icon.set_visible(on);
        self.label.set_visible(on);
        // Rebuilds the material: written only when it changes.
        if self.icon.get_draw_flag(SpriteFlag::DISABLE_DEPTH_TEST) != through {
            self.icon
                .set_draw_flag(SpriteFlag::DISABLE_DEPTH_TEST, through);
        }
        if self.label.get_draw_flag(LabelFlag::DISABLE_DEPTH_TEST) != through {
            self.label
                .set_draw_flag(LabelFlag::DISABLE_DEPTH_TEST, through);
        }
        if !on {
            return SAME;
        }
        let now = eye.map_or(NO_CAMERA, |eye| {
            tenth(v(eye), v(self.icon.get_global_position()))
        });
        if now == self.tenth {
            return SAME;
        }
        self.tenth = now;
        now
    }
}

/// What a flag is doing this frame.
struct Flag {
    team: i64,
    state: i64,
    carrier: GString,
    at: Vector3,
}

impl Flag {
    fn read(flag: &Script, k: &Names) -> Option<Self> {
        Some(Self {
            team: field::<Script>(flag, &k.def)
                .and_then(|d| field(&d, &k.initial_team))
                .unwrap_or(0),
            state: field(flag, &k.state)?,
            carrier: field(flag, &k.carrier).unwrap_or_default(),
            at: field(flag, &k.at)?,
        })
    }
}

/// What every flag of a frame shares.
struct Frame {
    game: Option<Script>,
    players: Option<AnyDictionary>,
    motion: Option<VarDictionary>,
    camera: Option<Transform3D>,
    bits: i64,
    delta: f64,
}

impl Frame {
    fn read(view: &Script, delta: f64, left_handed: bool, k: &Names) -> Self {
        let game = field::<Script>(view, &k.game);
        let settings = game
            .as_ref()
            .and_then(|g| field::<VarDictionary>(g, &k.ctf_view));
        let on = |name: &StringName| {
            settings
                .as_ref()
                .and_then(|s| s.get(name))
                .is_none_or(|v| v.booleanize())
        };
        let mut bits = 0;
        if on(&k.indicator) {
            bits |= MARKED;
        }
        if on(&k.see_through) {
            bits |= THROUGH;
        }
        if left_handed {
            bits |= LEFT;
        }
        let objectives = game
            .as_ref()
            .and_then(|g| field::<Script>(g, &k.objectives));
        Self {
            players: game.as_ref().and_then(|g| field(g, &k._players)),
            motion: objectives.and_then(|o| field(&o, &k.flag_motion)),
            camera: view
                .clone()
                .try_cast::<Node3D>()
                .ok()
                .filter(|v| v.is_inside_tree())
                .and_then(|v| v.get_viewport())
                .and_then(|v| v.get_camera_3d())
                .map(|c| c.get_global_transform()),
            game,
            bits,
            delta,
        }
    }

    /// Whether [param team]'s dropped flag is moving, where the server sends its flight.
    fn flying(&self, team: i64) -> bool {
        self.motion
            .as_ref()
            .and_then(|m| m.get(team))
            .and_then(|v| v.try_to::<Vector3>().ok())
            .is_some_and(|v| v != Vector3::INF)
    }

    /// The body that holds [param flag], when it is here to be drawn.
    fn carrier(&self, flag: &Flag) -> Option<Gd<Node3D>> {
        if flag.state != STATE_CARRIED || !flag.carrier.is_valid_int() {
            return None;
        }
        self.players
            .as_ref()?
            .get(&flag.carrier.to_int().to_variant())?
            .try_to::<Gd<Node3D>>()
            .ok()
            .filter(|p| p.is_inside_tree())
    }
}

/// The floor under [param at], by the game's shot trace; [param at] itself where there is none.
fn floor_under(view: &Script, at: Vector3, k: &Names) -> Vector3 {
    let trace = field::<Script>(view, &k.game)
        .and_then(|g| field::<Script>(&g, &k.combat))
        .and_then(|c| field::<Script>(&c, &k.trace));
    let Some(mut trace) = trace else {
        return at;
    };
    let args = [
        (at + Vector3::UP * 0.6).to_variant(),
        Vector3::DOWN.to_variant(),
        4.0_f64.to_variant(),
    ];
    let Ok(Some(mut hit)) = trace.call(&k.ray, &args).try_to::<Option<Script>>() else {
        return at;
    };
    if !hit.call(&k.ok, &[]).booleanize() {
        return at;
    }
    field::<Vector3>(&hit, &k.point).map_or(at, |p| Vector3::new(at.x, p.y, at.z))
}

/// Lays the carrier's support hand on the pole at [param grip], or lets it go (`None`) where this view put it there.
fn hold(carrier: &Gd<Node3D>, grip: Option<Vector3>, k: &Names) {
    let carrier = carrier.clone().upcast::<Object>();
    let Some(mut figure) = field::<Script>(&carrier, &k.figure) else {
        return;
    };
    if !figure.has_method(&k.set_support_grip) {
        return;
    }
    let mut local = Vector3::INF;
    if let Some(at) = grip {
        figure.set_meta(&k.flag_grip, &true.to_variant());
        let skeleton = field::<Gd<Node3D>>(&figure, &k._skeleton).filter(|s| s.is_inside_tree());
        if let Some(skeleton) = skeleton.filter(|_| at.is_finite()) {
            local = skeleton.get_global_transform().affine_inverse() * at;
        }
    } else {
        if !figure.has_meta(&k.flag_grip) {
            return;
        }
        figure.remove_meta(&k.flag_grip);
    }
    put(&mut figure, &k.support_point, grip.unwrap_or(Vector3::INF));
    if !figure_direct::grip_fresh_now(&mut figure) {
        put(&mut figure, &k._grip_age, 0_i64);
    }
    put(&mut figure, &k._support_local, local);
}

fn player_id(carrier: &GString) -> i64 {
    if carrier.is_valid_int() {
        carrier.to_int()
    } else {
        0
    }
}

impl Marker {
    /// Builds [param team]'s marker, or has the view's own `_add_flag` build it.
    fn build(view: &mut Script, team: i64, k: &Names) -> Option<Self> {
        let (root, plate, icon, label) = if view.has_method(&k._add_flag) {
            let built = view
                .call(&k._add_flag, &[team.to_variant()])
                .try_to::<VarArray>()
                .ok()?;
            (
                built.get(0)?.try_to().ok()?,
                built.get(1)?.try_to().ok()?,
                built.get(2)?.try_to().ok()?,
                built.get(3)?.try_to().ok()?,
            )
        } else {
            parts::build(&mut view.clone().try_cast::<Node>().ok()?, team)
        };
        Some(Self {
            team,
            view: root,
            plate,
            icon,
            label,
            tenth: NO_CAMERA,
            grip: Vector3::ZERO,
            first: false,
            seen: None,
            holder: None,
            ground: None,
        })
    }

    /// Frees the marker of a flag the mode no longer has.
    fn free(&mut self, view: &mut Script, k: &Names) {
        if view.has_method(&k._drop_flag) {
            view.call(&k._drop_flag, &[self.team.to_variant()]);
        } else if self.view.is_instance_valid() {
            self.view.queue_free();
        }
    }

    /// Where the pole stands: at its carrier (the hand's pose then places it), where it is in flight, or on the floor
    /// under where it fell or under its stand (whose own point floats a metre up).
    fn target(
        &mut self,
        view: &mut Script,
        flag: &Flag,
        flying: bool,
        carrier: Option<&Gd<Node3D>>,
        k: &Names,
    ) -> Vector3 {
        if let Some(carrier) = carrier {
            return carrier.get_global_position();
        }
        if flying {
            return flag.at;
        }
        if let Some((at, floor)) = self.ground
            && at == flag.at
        {
            return floor;
        }
        let floor = if view.has_method(&k._grounded) {
            view.call(&k._grounded, &[flag.at.to_variant()])
                .try_to()
                .unwrap_or(flag.at)
        } else {
            floor_under(view, flag.at, k)
        };
        self.ground = Some((flag.at, floor));
        floor
    }

    /// Places the marker at [param target] with this frame's [param bits].
    fn place(
        &mut self,
        target: Vector3,
        bits: i64,
        delta: f64,
        eye: Option<Transform3D>,
        carrier: Option<&Gd<Node3D>>,
    ) {
        let at = if bits & FLYING != 0 {
            g(ease(v(self.view.get_position()), v(target), delta))
        } else {
            target
        };
        let scale = if bits & CARRIED != 0 {
            CARRIED_SCALE
        } else {
            1.0
        };
        let size = Vector3::ONE * scale as f32;
        self.view
            .set_transform(Transform3D::new(Basis::from_scale(size), at));
        self.plate.set_visible(bits & CARRIED == 0);
        self.view.set_visible(true);
        let Some(carrier) = carrier else {
            return;
        };
        let body = carrier.get_global_transform();
        let pose = carried(
            eye.map(|e| Eye {
                at: v(e.origin),
                z: v(e.basis.col_c()),
            }),
            v(body.origin),
            v(body.basis.col_c()),
            bits & CROUCHED != 0,
            bits & LEFT != 0,
            scale,
        );
        let [x, y, z] = pose.columns.map(g);
        self.view
            .set_global_transform(Transform3D::new(Basis::from_cols(x, y, z), g(pose.origin)));
        self.grip = g(pose.grip);
        self.first = pose.first;
    }

    /// Notes what [param flag] is doing; what the game must hear of the change and about whom.
    fn see(&mut self, flag: &Flag, k: &Names) -> Option<(StringName, i64)> {
        let was = self.seen.replace((flag.state, flag.carrier.clone()))?;
        if was.0 == flag.state {
            return None;
        }
        let by = player_id(&was.1);
        match flag.state {
            STATE_CARRIED => Some((k.taken.clone(), player_id(&flag.carrier))),
            STATE_DROPPED => Some((k.dropped.clone(), by)),
            STATE_HOME if was.0 == STATE_CARRIED => Some((k.captured.clone(), by)),
            STATE_HOME => Some((k.returned.clone(), by)),
            _ => None,
        }
    }

    /// The carrier's arm holds the pole; whoever held it before lets go.
    fn hand(&mut self, carrier: Option<Gd<Node3D>>, k: &Names) {
        if let Some(was) = self.holder.take()
            && was.is_instance_valid()
            && carrier.as_ref() != Some(&was)
        {
            hold(&was, None, k);
        }
        if let Some(carrier) = &carrier {
            hold(carrier, (!self.first).then_some(self.grip), k);
        }
        self.holder = carrier;
    }

    /// One frame of this marker.
    fn step(&mut self, view: &mut Script, flag: &Flag, frame: &Frame, own_marks: bool, k: &Names) {
        if !self.alive() {
            return;
        }
        let carrier = frame.carrier(flag);
        let mut bits = frame.bits;
        if frame.flying(flag.team) {
            bits |= FLYING;
        }
        if flag.state == STATE_CARRIED {
            bits |= CARRIED;
        }
        let crouched = carrier
            .as_ref()
            .and_then(|c| field::<Script>(&c.clone().upcast(), &k.controller))
            .and_then(|c| field::<Script>(&c, &k.state))
            .and_then(|s| field::<PackedFloat64Array>(&s, &k._f))
            .and_then(|f| f.get(CROUCH))
            .is_some_and(|c| c > 0.001);
        if crouched {
            bits |= CROUCHED;
        }
        let target = self.target(view, flag, bits & FLYING != 0, carrier.as_ref(), k);
        self.place(target, bits, frame.delta, frame.camera, carrier.as_ref());
        if own_marks {
            let args = [
                flag.team.to_variant(),
                self.icon.to_variant(),
                self.label.to_variant(),
            ];
            view.call(&k._mark, &args);
        } else {
            let told = self.mark(bits, frame.camera.map(|c| c.origin));
            if told != SAME {
                let metres = told as f64 * 0.1;
                let text = match field::<Callable>(view, &k._format_distance) {
                    _ if told < 0 => GString::new(),
                    Some(own) => own.call(&[metres.to_variant()]).stringify(),
                    None => parts::distance_text(metres),
                };
                self.label.set_text(&text);
            }
        }
        if let (Some((what, by)), Some(game)) = (self.see(flag, k), &frame.game) {
            let args = [what.to_variant(), flag.team.to_variant(), by.to_variant()];
            game.clone().emit_signal(&k.ctf_seen, &args);
        }
        self.hand(carrier, k);
    }
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFlagView {
    markers: Vec<Marker>,
}

#[godot_api]
impl GSSimFlagView {
    /// One frame of every flag [param view] draws, [param delta] seconds after the last: builds the marker of a flag it
    /// has not seen, places them all, and drops those of flags the mode no longer has.
    #[func(gd_self)]
    pub(crate) fn refresh(this: Gd<Self>, view: Gd<Object>, delta: f64, left_handed: bool) {
        crate::calls::hit("GSSimFlagView.refresh");
        let k = NAMES.with(Rc::clone);
        let mut view = view;
        let Some(mut ctf) = field::<Script>(&view, &k.ctf) else {
            return;
        };
        if field::<Script>(&ctf, &k.manager).is_none() {
            return;
        }
        let Ok(flags) = ctf.call(&k.flags, &[]).try_to::<AnyArray>() else {
            return;
        };
        let frame = Frame::read(&view, delta, left_handed, &k);
        let own_marks = field::<bool>(&view, &k._own_marks).unwrap_or(false);
        let mut this = this;
        // Taken out while the script's hooks run, so nothing is bound across them.
        let mut left = std::mem::take(&mut this.bind_mut().markers);
        let mut kept = Vec::with_capacity(left.len());
        for flag in flags.iter_shared() {
            let Some(flag) = flag
                .try_to::<Script>()
                .ok()
                .and_then(|f| Flag::read(&f, &k))
            else {
                continue;
            };
            let held = left.iter().position(|m| m.team == flag.team);
            let marker = match held {
                Some(i) => Some(left.swap_remove(i)),
                None => Marker::build(&mut view, flag.team, &k),
            };
            if let Some(mut marker) = marker {
                marker.step(&mut view, &flag, &frame, own_marks, &k);
                kept.push(marker);
            }
        }
        for mut gone in left {
            gone.hand(None, &k);
            gone.free(&mut view, &k);
        }
        this.bind_mut().markers = kept;
    }

    /// How many flags are drawn right now.
    #[func]
    fn drawn_count(&self) -> i64 {
        crate::calls::hit("GSSimFlagView.drawn_count");
        self.markers.len() as i64
    }

    /// Where [param team]'s flag is drawn; INF when it is not.
    #[func]
    fn view_position(&self, team: i64) -> Vector3 {
        crate::calls::hit("GSSimFlagView.view_position");
        self.markers
            .iter()
            .find(|m| m.team == team && m.view.is_instance_valid())
            .map_or(Vector3::INF, |m| m.view.get_position())
    }

    /// The name of a team's flag.
    #[func]
    fn name_of(team: i64) -> GString {
        crate::calls::hit("GSSimFlagView.name_of");
        parts::name_of(team)
    }

    /// The colour of a team's flag.
    #[func]
    fn color_of(team: i64) -> Color {
        crate::calls::hit("GSSimFlagView.color_of");
        parts::color_of(team)
    }

    /// "19.4m", as a marker words it.
    #[func]
    fn distance_text(metres: f64) -> GString {
        crate::calls::hit("GSSimFlagView.distance_text");
        parts::distance_text(metres)
    }
}
