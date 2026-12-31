//! `GSSimRounds`, `GSSimRoundView` and `GSSimKnifeView`: what a client draws of rockets, grenades and thrown knives each
//! frame (`gs_sim_present::thrown`), for FC's `fc_projectile_view.gd` and gs-weapon's `GSWeaponKnives`.
//! The scripts make, keep and free the nodes.

use crate::flights::{GSSimFlights, Seen};
use crate::ribbons::v;
use godot::classes::Node3D;
use godot::prelude::*;
use gs_sim_math::{Vec3, Xform};
use gs_sim_present::thrown::{self, Ease};

pub(crate) fn g(p: Vec3) -> Vector3 {
    Vector3::new(p.x, p.y, p.z)
}

pub(crate) fn placed(x: &Xform) -> Transform3D {
    Transform3D::new(
        Basis::from_rows(g(x.rows[0]), g(x.rows[1]), g(x.rows[2])),
        g(x.origin),
    )
}

/// One drawn round: its nodes and what a frame remembers.
#[derive(Default)]
struct Round {
    node: Option<Gd<Node3D>>,
    trail: Option<Gd<Node3D>>,
    light: Option<Gd<Node3D>>,
    half: f32,
    least: f64,
    back: f64,
    ease: Ease,
    heard: thrown::Heard,
    normal: Vector3,
}

impl Round {
    fn new(node: Gd<Node3D>, trail: Option<Gd<Node3D>>, least: f64, back: f64) -> Self {
        let extents = trail.as_ref().map(|t| t.get("emission_box_extents"));
        // A launcher's own `Missile` under the node puts its motor at its own tail, sized to the round.
        let back = trail
            .as_ref()
            .and_then(|t| crate::motor_fit::fit(&node, t.clone(), least))
            .unwrap_or(back);
        Self {
            half: extents
                .and_then(|e| e.try_to::<Vector3>().ok())
                .map_or(0.0, |e| e.z),
            node: Some(node),
            trail,
            least,
            back,
            ..Self::default()
        }
    }

    fn ease(&mut self, offset: Vector3, seconds: f64, light: Option<Gd<Node3D>>) {
        self.ease = Ease::new(v(offset), seconds);
        self.light = light;
    }

    /// See `GSSimRoundView.step`.
    fn step(&mut self, seen: &Seen, fresh: bool, near: f64, delta: f64) -> f64 {
        let &Seen {
            position,
            velocity,
            fused,
            resting,
            ..
        } = seen;
        let Some(node) = self.node.as_mut().filter(|n| n.is_instance_valid()) else {
            return 0.0;
        };
        let (heard, normal) = if fused {
            self.heard.step(v(velocity), fresh, resting, delta)
        } else {
            (0.0, Vec3::default())
        };
        if heard > 0.0 {
            self.normal = g(normal);
        }
        let was = node.get_global_position();
        let easing = self.ease.running();
        node.set_global_position(position + g(self.ease.step(delta)));
        if easing && !self.ease.running() {
            let light = self.light.take().filter(|l| l.is_instance_valid());
            if let Some(mut light) = light {
                light.set_visible(true);
            }
        }
        let at = node.get_global_position();
        if let Some(trail) = self.trail.as_mut().filter(|t| t.is_instance_valid()) {
            let moved = if fresh {
                0.0
            } else {
                v(was).distance_to(v(at))
            };
            if let Some(half) = thrown::trail_half(self.half, moved, self.least) {
                self.half = half as f32;
                let extents = Vector3::new(0.02, 0.02, self.half);
                trail.set("emission_box_extents", &extents.to_variant());
                let mut place = trail.get_position();
                place.z = (self.back + half) as f32;
                trail.set_position(place);
            }
        }
        let hidden = !fused && self.ease.running() && at_the_eye(node, at, near);
        node.set_visible(!hidden);
        if !fused && f64::from(v(velocity).length_squared()) > 0.01 {
            let up = g(thrown::flight_up(v(velocity)));
            node.look_at_ex(position + velocity).up(up).done();
        } else if !resting {
            // Tumbles as fast as it travels, whatever the frame rate.
            let turn = (f64::from(velocity.length()) * delta * 1.4).min(0.5);
            node.rotate_x(turn as f32);
        }
        heard
    }
}

/// What a `GSSimRounds.step` has to tell the script, kept until nothing is borrowed: a handler calls `add`.
enum Told {
    Fresh(i64),
    Knocked(Vector3, f64, Vector3),
    Parked(Gd<Node3D>),
}

/// Every round a client draws: which are new, where each is, and the smoke a landed one leaves.
#[derive(GodotClass)]
#[class(base = RefCounted)]
pub struct GSSimRounds {
    /// By the row's id in the flights.
    drawn: Vec<(i64, Round)>,
    /// Landed rounds still smoking, and the seconds left of it.
    landed: Vec<(Gd<Node3D>, f64)>,
    seen: Vec<Seen>,
    least: f64,
    back: f64,
    near: f64,
    linger: f64,
    base: Base<RefCounted>,
}

#[godot_api]
impl IRefCounted for GSSimRounds {
    fn init(base: Base<RefCounted>) -> Self {
        Self {
            drawn: Vec::new(),
            landed: Vec::new(),
            seen: Vec::new(),
            least: 0.0,
            back: 0.0,
            near: 0.0,
            linger: 0.0,
            base,
        }
    }
}

#[godot_api]
impl GSSimRounds {
    /// The round `id` is new: give it its nodes with [method add].
    #[signal]
    fn fresh(id: i64);

    /// A fused round knocked into something at `heard` metres a second or, below 0, rolls at that speed; `away` points
    /// off the surface.
    #[signal]
    fn knocked(at: Vector3, heard: f64, away: Vector3);

    /// The drawn `node` is done with.
    #[signal]
    fn parked(node: Gd<Node3D>);

    /// Smoke is born along no less than [param least] metres either way and starts [param back] metres behind a round's
    /// middle; a round without a fuse is hidden within [param near] metres of the camera while it eases; one that
    /// landed keeps its smoke [param linger] seconds.
    #[func]
    fn setup(&mut self, least: f64, back: f64, near: f64, linger: f64) {
        crate::calls::hit("GSSimRounds.setup");
        self.least = least;
        self.back = back;
        self.near = near;
        self.linger = linger;
    }

    /// One frame of every round in [param flights] (null: none are in the air). Mostly it tells the script nothing; else
    /// [signal fresh], [signal knocked] and [signal parked], after every node is placed.
    #[func(gd_self)]
    pub(crate) fn step(mut this: Gd<Self>, flights: Option<Gd<GSSimFlights>>, delta: f64) {
        crate::calls::hit("GSSimRounds.step");
        let told = this.bind_mut().advance(flights, delta);
        for t in told {
            match t {
                Told::Fresh(id) => this.emit_signal("fresh", &[id.to_variant()]),
                Told::Knocked(at, heard, away) => this.emit_signal(
                    "knocked",
                    &[at.to_variant(), heard.to_variant(), away.to_variant()],
                ),
                Told::Parked(node) => this.emit_signal("parked", &[node.to_variant()]),
            };
        }
    }

    /// Draws the round [param id] of [param flights] on [param node] from now on, its first frame included. [param trail]
    /// is its CPUParticles3D or null. It starts [param offset] off its path and is back on it after [param seconds],
    /// when [param light] (or null) is shown.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn add(
        &mut self,
        flights: Gd<GSSimFlights>,
        id: i64,
        node: Gd<Node3D>,
        trail: Option<Gd<Node3D>>,
        offset: Vector3,
        seconds: f64,
        light: Option<Gd<Node3D>>,
        delta: f64,
    ) {
        crate::calls::hit("GSSimRounds.add");
        let mut round = Round::new(node, trail, self.least, self.back);
        if light.is_some() || offset != Vector3::ZERO {
            round.ease(offset, seconds, light);
        }
        let mut seen = Vec::new();
        flights.bind().seen(&mut seen);
        if let Some(s) = seen.iter().find(|s| s.id == id) {
            round.step(s, true, self.near, delta);
        }
        self.drawn.push((id, round));
    }

    /// Lets go of every round, smoke and all; answers their nodes.
    #[func]
    fn clear(&mut self) -> Array<Gd<Node3D>> {
        crate::calls::hit("GSSimRounds.clear");
        for (node, _) in &self.landed {
            show_parts(node, None);
        }
        let landed = self.landed.drain(..).map(|(node, _)| node);
        let drawn = self.drawn.drain(..).filter_map(|(_, r)| r.node);
        landed
            .chain(drawn)
            .filter(|node| node.is_instance_valid())
            .collect()
    }

    /// How many rounds in the air are drawn.
    #[func]
    fn count(&self) -> i64 {
        crate::calls::hit("GSSimRounds.count");
        self.drawn.len() as i64
    }
}

impl GSSimRounds {
    fn advance(&mut self, flights: Option<Gd<GSSimFlights>>, delta: f64) -> Vec<Told> {
        let mut told = Vec::new();
        self.fade(delta, &mut told);
        let mut seen = std::mem::take(&mut self.seen);
        seen.clear();
        if let Some(flights) = flights {
            flights.bind().seen(&mut seen);
        }
        let mut i = 0;
        while i < self.drawn.len() {
            if seen.iter().any(|s| s.id == self.drawn[i].0) {
                i += 1;
            } else {
                let (_, round) = self.drawn.remove(i);
                self.land(round, &mut told);
            }
        }
        for s in &seen {
            let Some((_, round)) = self.drawn.iter_mut().find(|d| d.0 == s.id) else {
                told.push(Told::Fresh(s.id));
                continue;
            };
            let heard = round.step(s, false, self.near, delta);
            if heard != 0.0 {
                told.push(Told::Knocked(s.position, heard, round.normal));
            }
        }
        self.seen = seen;
        told
    }

    /// A round that is over: one with a trail loses all but its smoke, any other is done with.
    fn land(&mut self, round: Round, told: &mut Vec<Told>) {
        let Some(node) = round.node.filter(|n| n.is_instance_valid()) else {
            return;
        };
        let Some(mut trail) = round.trail.filter(|t| t.is_instance_valid()) else {
            told.push(Told::Parked(node));
            return;
        };
        trail.set("emitting", &false.to_variant());
        show_parts(&node, Some(&trail));
        self.landed.push((node, self.linger));
    }

    /// Counts the smoke of the landed ones down by `delta` seconds.
    fn fade(&mut self, delta: f64, told: &mut Vec<Told>) {
        self.landed.retain_mut(|(node, left)| {
            if !node.is_instance_valid() {
                return false;
            }
            *left -= delta;
            if *left > 0.0 {
                return true;
            }
            show_parts(node, None);
            told.push(Told::Parked(node.clone()));
            false
        });
    }
}

/// Shows every part of `node`, or `only` one of them.
fn show_parts(node: &Gd<Node3D>, only: Option<&Gd<Node3D>>) {
    if !node.is_instance_valid() {
        return;
    }
    for part in node.get_children().iter_shared() {
        if let Ok(mut part) = part.try_cast::<Node3D>() {
            let shown = only.is_none_or(|o| o.instance_id() == part.instance_id());
            part.set_visible(shown);
        }
    }
}

/// One drawn round, for a script that keeps the list itself (Fatal Contact before `GSSimRounds`).
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimRoundView {
    round: Round,
}

#[godot_api]
impl GSSimRoundView {
    /// Draws on [param node]. [param trail] is its CPUParticles3D or null, never born along less than [param least]
    /// metres either way and starting [param back] metres behind the middle.
    #[func]
    fn bind(&mut self, node: Gd<Node3D>, trail: Option<Gd<Node3D>>, least: f64, back: f64) {
        crate::calls::hit("GSSimRoundView.bind");
        self.round = Round::new(node, trail, least, back);
    }

    /// Starts the round [param offset] off its path, back on it after [param seconds]; [param light] (or null) is shown then.
    #[func]
    fn ease(&mut self, offset: Vector3, seconds: f64, light: Option<Gd<Node3D>>) {
        crate::calls::hit("GSSimRoundView.ease");
        self.round.ease(offset, seconds, light);
    }

    /// One frame: the place, the smoke's length, whether it shows and the turn. A round with a fuse ([param fused]) tumbles
    /// until it is [param resting]; one without points along [param velocity], hidden within [param near] metres of the
    /// camera while it eases. [param fresh] is its first frame. Answers what there is to hear of a fused one: above 0
    /// the speed it just knocked into something with ([method impact_normal] points away from it), below 0 the speed it
    /// is rolling at (now and then, not every frame), 0 nothing.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn step(
        &mut self,
        position: Vector3,
        velocity: Vector3,
        fused: bool,
        resting: bool,
        fresh: bool,
        near: f64,
        delta: f64,
    ) -> f64 {
        crate::calls::hit("GSSimRoundView.step");
        let seen = Seen {
            id: 0,
            position,
            velocity,
            fused,
            resting,
        };
        self.round.step(&seen, fresh, near, delta)
    }

    /// Away from what the last knock [method step] answered was against.
    #[func]
    fn impact_normal(&self) -> Vector3 {
        crate::calls::hit("GSSimRoundView.impact_normal");
        self.round.normal
    }
}

/// Whether `at` is within `near` metres of the camera that draws `node`.
fn at_the_eye(node: &Gd<Node3D>, at: Vector3, near: f64) -> bool {
    let camera = node.get_viewport().and_then(|w| w.get_camera_3d());
    camera.is_some_and(|c| {
        let away = v(c.get_global_position()) - v(at);
        f64::from(away.length_squared()) < near * near
    })
}

/// A knife in flight.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimKnifeView {}

#[godot_api]
impl GSSimKnifeView {
    /// Places [param holder] at [param at] along [param facing] and turns [param model] in it by [param spun] radians, end
    /// over end about its own [param centre].
    #[func]
    fn fly(
        &self,
        mut holder: Gd<Node3D>,
        mut model: Gd<Node3D>,
        at: Vector3,
        facing: Vector3,
        centre: Vector3,
        spun: f64,
    ) {
        crate::calls::hit("GSSimKnifeView.fly");
        holder.set_global_transform(placed(&thrown::knife_holder(v(facing), v(at))));
        model.set_transform(placed(&thrown::knife_tumble(spun, v(centre))));
    }
}
