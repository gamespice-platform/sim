//! `GSSimChargeFx`: the energy ball a charging weapon gathers at its muzzle, drawn once per frame. The pack's script
//! makes the nodes and keeps the signals; the state of the ball lives here.

use std::f64::consts::{PI, TAU};

use godot::classes::light_3d::Param;
use godot::classes::{
    AudioStreamPlayer3D, MeshInstance3D, Node3D, OmniLight3D, StandardMaterial3D,
};
use godot::prelude::*;

/// Charge at which the ball counts as full.
const READY: f64 = 0.98;
/// Seconds the ball takes to burst when the shot goes off, and how recent a shot makes it a burst.
const COLLAPSE: f64 = 0.22;
const SHOT_IS_RECENT: f64 = 0.25;

const BECAME_READY: i64 = 1;
const MAY_SLEEP: i64 = 2;

/// How one pack draws the ball. The numbers come from the pack as one row, in this order.
#[derive(Clone, Copy, Default)]
struct Look {
    fizzle: f64,
    flicker: bool,
    radius: [f64; 2],
    halo: [f64; 2],
    alpha: [f64; 2],
    energy: [f64; 2],
    range: [f64; 2],
    orbit: [f64; 2],
    mote: f64,
}

const LOOK: usize = 15;

fn grow(pair: [f64; 2], level: f64) -> f64 {
    pair[0] + pair[1] * level
}

/// One per charge ball.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimChargeFx {
    look: Look,
    charge: f64,
    shown: f64,
    peak: f64,
    time: f64,
    #[init(val = -1.0)]
    collapse: f64,
    fizzling: bool,
    #[init(val = 99.0)]
    fired_ago: f64,
    was_ready: bool,
    ball: Option<Gd<MeshInstance3D>>,
    halo: Option<Gd<MeshInstance3D>>,
    light: Option<Gd<OmniLight3D>>,
    voice: Option<Gd<AudioStreamPlayer3D>>,
    motes: Vec<Gd<MeshInstance3D>>,
}

#[godot_api]
impl GSSimChargeFx {
    /// Seconds a fizzle takes, 1 for a flickering fizzle, then pairs: radius empty and full, and base plus per level of
    /// halo size, halo alpha, light energy and light range, the motes' orbit and its swing, and the mote size.
    #[func]
    pub(crate) fn set_look(&mut self, row: PackedFloat64Array) -> bool {
        crate::calls::hit("GSSimChargeFx.set_look");
        let r = row.as_slice();
        if r.len() != LOOK {
            return false;
        }
        self.look = Look {
            fizzle: r[0],
            flicker: r[1] > 0.0,
            radius: [r[2], r[3]],
            halo: [r[4], r[5]],
            alpha: [r[6], r[7]],
            energy: [r[8], r[9]],
            range: [r[10], r[11]],
            orbit: [r[12], r[13]],
            mote: r[14],
        };
        true
    }

    /// The nodes the pack made. `voice` may be null.
    #[func]
    pub(crate) fn hold(
        &mut self,
        ball: Gd<MeshInstance3D>,
        halo: Gd<MeshInstance3D>,
        light: Gd<OmniLight3D>,
        motes: Array<Gd<MeshInstance3D>>,
        voice: Option<Gd<AudioStreamPlayer3D>>,
    ) {
        crate::calls::hit("GSSimChargeFx.hold");
        self.ball = Some(ball);
        self.halo = Some(halo);
        self.light = Some(light);
        self.motes = motes.iter_shared().collect();
        self.voice = voice;
    }

    /// Takes the weapon's charge, 0 to 1. True when a held charge was let go without a shot, so the ball fizzles.
    #[func]
    pub(crate) fn charge_to(
        &mut self,
        mut node: Gd<Node3D>,
        fraction: f64,
        follow: Callable,
    ) -> bool {
        crate::calls::hit("GSSimChargeFx.charge_to");
        let f = fraction.clamp(0.0, 1.0);
        let mut fizzled = false;
        if f <= 0.0 && self.charge > 0.02 && self.collapse < 0.0 {
            self.collapse = 0.0;
            self.peak = self.charge;
            self.fizzling = self.fired_ago > SHOT_IS_RECENT;
            fizzled = self.fizzling;
        }
        self.charge = f;
        if f <= 0.0 {
            self.hush();
            return fizzled;
        }
        self.collapse = -1.0;
        self.fizzling = false;
        if !node.is_visible() {
            // Placed before it shows, or its first frame is drawn at the map's origin.
            follow_to(&mut node, &follow);
            node.set_visible(true);
        }
        self.whine(&node, f);
        fizzled
    }

    /// One frame. The answer is bits: 1 the charge just became full, 2 nothing is left to draw.
    #[func]
    pub(crate) fn step(
        &mut self,
        mut node: Gd<Node3D>,
        delta: f64,
        follow: Callable,
        with_light: bool,
        dark_when: Callable,
    ) -> i64 {
        crate::calls::hit("GSSimChargeFx.step");
        self.fired_ago += delta;
        self.time += delta;
        if !node.is_visible_in_tree() {
            self.hush();
        }
        let mut out = 0;
        if node.is_visible() {
            follow_to(&mut node, &follow);
            match self.level(delta) {
                Some((level, punch)) => {
                    self.shown = level;
                    let ready = self.charge >= READY && self.collapse < 0.0;
                    if ready && !self.was_ready {
                        out |= BECAME_READY;
                    }
                    self.was_ready = ready;
                    let lit = with_light && !dark(&dark_when);
                    self.draw(level, punch, ready, lit);
                }
                None => {
                    node.set_visible(false);
                    self.collapse = -1.0;
                    self.shown = 0.0;
                    self.peak = 0.0;
                }
            }
        }
        if !node.is_visible() && self.fired_ago > SHOT_IS_RECENT {
            out |= MAY_SLEEP;
        }
        out
    }

    /// The gun fired: a ball that is already collapsing bursts instead of fizzling.
    #[func]
    pub(crate) fn note_fired(&mut self) {
        crate::calls::hit("GSSimChargeFx.note_fired");
        self.fired_ago = 0.0;
        if self.collapse >= 0.0 {
            self.fizzling = false;
        }
    }

    #[func]
    pub(crate) fn reset(&mut self) {
        crate::calls::hit("GSSimChargeFx.reset");
        self.charge = 0.0;
        self.shown = 0.0;
        self.collapse = -1.0;
        self.was_ready = false;
        self.hush();
    }

    #[func]
    fn shown(&self) -> f64 {
        crate::calls::hit("GSSimChargeFx.shown");
        self.shown
    }

    #[func]
    fn is_ready(&self) -> bool {
        crate::calls::hit("GSSimChargeFx.is_ready");
        self.charge >= READY
    }

    #[func]
    fn is_fizzling(&self) -> bool {
        crate::calls::hit("GSSimChargeFx.is_fizzling");
        self.collapse >= 0.0 && self.fizzling
    }

    /// Seconds the present way of going out takes.
    #[func]
    fn collapse_time(&self) -> f64 {
        crate::calls::hit("GSSimChargeFx.collapse_time");
        if self.fizzling {
            self.look.fizzle
        } else {
            COLLAPSE
        }
    }
}

impl GSSimChargeFx {
    /// How full the ball is drawn and how far the burst swells it, or `None` once it has gone out.
    fn level(&mut self, delta: f64) -> Option<(f64, f64)> {
        if self.collapse < 0.0 {
            return Some((self.charge, 1.0));
        }
        self.collapse += delta;
        let length = if self.fizzling {
            self.look.fizzle
        } else {
            COLLAPSE
        };
        let t = self.collapse / length;
        if t >= 1.0 {
            return None;
        }
        let level = self.peak * (1.0 - t);
        if !self.fizzling {
            return Some((level, 1.0 + 1.4 * (t * PI).sin()));
        }
        let level = level * (1.0 - t);
        if !self.look.flicker {
            return Some((level, 1.0));
        }
        let level = level * (0.35 + 0.65 * (self.collapse * 150.0).sin().abs());
        (level >= 0.05).then_some((level, 1.0))
    }

    fn draw(&mut self, level: f64, punch: f64, ready: bool, lit: bool) {
        let look = self.look;
        let pulse = if ready {
            1.0 + 0.18 * (self.time * 22.0).sin()
        } else {
            1.0
        };
        let radius = (look.radius[0] + (look.radius[1] - look.radius[0]) * level) * punch * pulse;
        let whiter = |from: f64| (from + (1.0 - from) * level) as f32;
        if let Some(ball) = self.ball.as_mut() {
            ball.set_scale(even(radius));
            paint(ball, Color::from_rgba(whiter(0.6), whiter(0.9), 1.0, 1.0));
        }
        if let Some(halo) = self.halo.as_mut() {
            halo.set_scale(even(radius * grow(look.halo, level)));
            let alpha = grow(look.alpha, level) as f32;
            paint(halo, Color::from_rgba(0.25, 0.65, 1.0, alpha));
        }
        if let Some(light) = self.light.as_mut() {
            light.set_visible(lit);
            let energy = grow(look.energy, level) * punch * pulse;
            light.set_param(Param::ENERGY, energy as f32);
            light.set_param(Param::RANGE, grow(look.range, level) as f32);
        }
        let spin = self.time * (4.0 + 12.0 * level);
        let count = self.motes.len().max(1) as f64;
        for (i, mote) in self.motes.iter_mut().enumerate() {
            let a = spin + TAU * i as f64 / count;
            let r = radius * (look.orbit[0] + look.orbit[1] * (self.time * 7.0 + i as f64).sin());
            let tilt = (i % 3) as f64 * 0.9;
            let (across, along) = (a.sin() * r, a.cos() * r);
            mote.set_position(Vector3::new(
                along as f32,
                (across * tilt.cos()) as f32,
                (across * tilt.sin()) as f32,
            ));
            mote.set_scale(even(radius * look.mote));
            mote.set_visible(level > 0.12);
        }
    }

    fn whine(&mut self, node: &Gd<Node3D>, level: f64) {
        let Some(voice) = self.voice.as_mut().filter(|_| node.is_inside_tree()) else {
            return;
        };
        voice.set_pitch_scale((0.7 + 1.7 * level) as f32);
        voice.set_volume_db((-18.0 + 14.0 * level) as f32);
        if !voice.is_playing() && node.is_visible_in_tree() {
            voice.play();
        }
    }

    fn hush(&mut self) {
        if let Some(voice) = self.voice.as_mut().filter(|voice| voice.is_playing()) {
            voice.stop();
        }
    }
}

fn even(size: f64) -> Vector3 {
    Vector3::splat(size as f32)
}

fn paint(mesh: &Gd<MeshInstance3D>, colour: Color) {
    let material = mesh
        .get_material_override()
        .and_then(|m| m.try_cast::<StandardMaterial3D>().ok());
    if let Some(mut material) = material {
        material.set_albedo(colour);
    }
}

fn dark(hook: &Callable) -> bool {
    if !hook.is_valid() {
        return false;
    }
    if hook.method_name().is_some_and(|name| name == "is_scoped")
        && let Some(view) = hook.object()
    {
        static ZEE: crate::stock::Stock = crate::stock::Stock::new("zee_view_model_aim.gd", &[]);
        if ZEE.extends(&view) {
            return crate::gs_weapon::zee::aim::is_scoped(&view);
        }
        #[cfg(feature = "net_history")]
        if let Ok(node) = view.try_cast::<Node3D>() {
            return crate::gs_weapon::view_shot::scoped_view(&node);
        }
    }
    hook.call(&[]).booleanize()
}

fn follow_to(node: &mut Gd<Node3D>, follow: &Callable) {
    if !follow.is_valid() || !node.is_inside_tree() {
        return;
    }
    if let Some(at) = crate::gs_weapon::follow(follow) {
        node.set_global_position(at.origin);
    }
}
