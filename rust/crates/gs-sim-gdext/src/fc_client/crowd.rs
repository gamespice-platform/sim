//! `GSSimFcCrowd`: one rendered frame of Fatal Contact's bodies (`game/fc_player.gd`), from the thinning to the arming
//! of the settled ones. The eye's own body and every other plain player are presented here; a body whose script extends
//! the player's presents itself, so its overrides still run. The rest of a remote body's present waits in this object
//! until [method GSSimFcCrowd.close]. Nothing is bound across a script call.

use crate::fc_client::figure::GSSimFcFigures;
use crate::fc_client::held::{self, GSSimFcHeld};
use crate::fc_client::own_view::{self, GSSimFcOwnView};
use crate::fc_client::view_model;
use crate::killview_roster::names;
use crate::local_eye::GSSimLocalEye;
use crate::present::GSSimPresentLod;
use crate::remote_close::{self, Waiting};
use crate::remote_render::GSSimRemoteRender;
use crate::roster_tick::{field, put};
use godot::builtin::AnyArray;
use godot::classes::Engine;
use godot::prelude::*;
use std::f64::consts::TAU;
use std::rc::Rc;

names! {
    _anim_min_dt, _apply_near_hide, _eye, _near_hide_due, _present_view_model, _row_armed, _row_drop, _tag_watched,
    _yaw_before_tick, bind_name_tag, body_mesh, camera, clear_name_tag, controller, figure, interpolate_body, position,
    present, render_state, state, yaw,
}

thread_local! {
    static NAMES: Rc<Names> = Rc::new(Names::new());
}

type Script = Gd<Object>;

/// The four objects that do the work, shared with the player script.
#[derive(Clone)]
struct Sides {
    render: Gd<GSSimRemoteRender>,
    held: Gd<GSSimFcHeld>,
    view: Gd<GSSimFcOwnView>,
    figures: Gd<GSSimFcFigures>,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcCrowd {
    sides: Option<Sides>,
    /// A dead figure's state, and the wrap of the shot counter.
    dead: StringName,
    wrap: i64,
    /// Remote bodies' figures, clips and tails wait for [method close].
    open: bool,
    queue: Vec<Waiting>,
    /// The crowd the armed rows were stepped for this frame, empty when they were not.
    rows: VarArray,
}

fn yes(of: &Script, name: &StringName) -> bool {
    field(of, name).unwrap_or(false)
}

/// Godot's `lerp_angle`, radians.
fn lerp_angle(from: f64, to: f64, weight: f64) -> f64 {
    let apart = (to - from) % TAU;
    from + ((2.0 * apart) % TAU - apart) * weight
}

/// What the ray hides among the bodies the last `classify_nodes` marked, in the crowd's own world.
fn hidden(
    lod: &mut Gd<GSSimPresentLod>,
    bodies: &VarArray,
    eye: Vector3,
    mask: u32,
    now_msec: i64,
    recheck_msec: i64,
) -> PackedInt32Array {
    let space = bodies
        .get(0)
        .and_then(|b| b.try_to::<Gd<Node3D>>().ok())
        .filter(|b| b.is_inside_tree())
        .and_then(|b| b.get_world_3d())
        .and_then(|w| w.get_direct_space_state());
    match space {
        Some(space) => lod
            .bind_mut()
            .hidden_behind(space, eye, mask, now_msec, recheck_msec),
        None => PackedInt32Array::new(),
    }
}

/// One body, by its own script when that extends the player's.
fn body_frame(this: &Gd<GSSimFcCrowd>, sides: &Sides, body: &mut Script, delta: f64, k: &Names) {
    let plain = sides.render.clone().bind_mut().plain_body(body);
    if plain {
        one(this, sides, body, delta, k);
    } else {
        body.call(&k.present, &[delta.to_variant()]);
    }
}

/// `FcPlayer.present`: the eye's own body from its view, any other one turned the way it faces.
fn one(this: &Gd<GSSimFcCrowd>, sides: &Sides, player: &mut Script, delta: f64, k: &Names) {
    let Some(controller) = field::<Script>(player, &k.controller) else {
        return;
    };
    if yes(player, &k._row_armed) {
        put(player, &k._row_armed, false);
        let mut render = sides.render.clone();
        let mut render = render.bind_mut();
        if player.get("_clip_armed").booleanize() {
            render.crowd_clip_take_back(player.clone())
        }
        let min_dt = render.crowd_drop(player.instance_id().to_i64());
        if !min_dt.is_nan() {
            put(player, &k._anim_min_dt, min_dt)
        }
    }
    if field::<Script>(player, &k.camera).is_some() {
        let Some(mut eye) = field::<Gd<GSSimLocalEye>>(player, &k._eye) else {
            return;
        };
        let seen = eye.bind_mut().frame(player.clone(), delta);
        let Some(seen) = seen else { return };
        view_model::present(player, &seen);
        GSSimFcOwnView::aim(sides.view.clone(), player.clone(), seen.clone(), delta);
        if yes(player, &k._tag_watched) {
            player.call(&k.clear_name_tag, &[]);
        }
        rest(this, sides, player, delta, &seen);
        return;
    }
    let between = yes(player, &k.interpolate_body);
    let drawn = if between {
        crate::player_controller::controller_draw::render_state(controller)
            .try_to()
            .ok()
    } else {
        field::<Script>(&controller, &k.state)
    };
    let Some(drawn) = drawn else { return };
    if let Some(mut mesh) = field::<Gd<Node3D>>(player, &k.body_mesh) {
        // The node stays where the tick put it: the hitboxes hang off it and are the simulation's.
        let mut yaw: f64 = field(&drawn, &k.yaw).unwrap_or(0.0);
        if !yes(player, &k._tag_watched) {
            player.call(&k.bind_name_tag, &[]);
        }
        if yes(player, &k._near_hide_due) {
            player.call(&k._apply_near_hide, &[]);
        }
        if between {
            let at: Vector3 = field(&drawn, &k.position).unwrap_or_default();
            if mesh.get_global_position() != at {
                mesh.set_global_position(at);
            }
            let alpha = Engine::singleton()
                .get_physics_interpolation_fraction()
                .clamp(0.0, 1.0);
            let from: f64 = field(player, &k._yaw_before_tick).unwrap_or(yaw);
            yaw = lerp_angle(from.to_radians(), yaw.to_radians(), alpha).to_degrees();
        }
        let open = this.bind().open;
        own_view::pose_body(&mut sides.view.clone(), player, &drawn, yaw, delta, open);
        held::present(&sides.held, player.clone(), true);
        let mut me = this.clone();
        let mut me = me.bind_mut();
        if me.open {
            me.queue.push(Waiting {
                body: player.clone(),
                drawn,
                delta,
            });
            return;
        }
    }
    rest(this, sides, player, delta, &drawn);
}

/// The figure and what follows it, for a body outside the frame's batch.
fn rest(this: &Gd<GSSimFcCrowd>, sides: &Sides, player: &mut Script, delta: f64, drawn: &Script) {
    let wrap = this.bind().wrap;
    remote_close::step_figure(
        &mut sides.render.clone(),
        &mut sides.figures.clone(),
        player,
        drawn,
        delta,
        wrap,
    );
    held::tail(player, delta, drawn);
}

#[godot_api]
impl GSSimFcCrowd {
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn setup(
        &mut self,
        render: Gd<GSSimRemoteRender>,
        held: Gd<GSSimFcHeld>,
        view: Gd<GSSimFcOwnView>,
        figures: Gd<GSSimFcFigures>,
        dead: StringName,
        wrap: i64,
    ) {
        crate::calls::hit("GSSimFcCrowd.setup");
        self.sides = Some(Sides {
            render,
            held,
            view,
            figures,
        });
        self.dead = dead;
        self.wrap = wrap;
    }

    /// From here to [method close] remote bodies' turns, guns, figures and tails are done together.
    #[func]
    pub(crate) fn open(&mut self) {
        crate::calls::hit("GSSimFcCrowd.open");
        let Some(sides) = &mut self.sides else { return };
        sides.held.bind_mut().begin();
        self.open = true;
    }

    #[func]
    pub(crate) fn is_open(&self) -> bool {
        crate::calls::hit("GSSimFcCrowd.is_open");
        self.open
    }

    /// One body now. The rest of a remote one waits while the batch is open.
    #[func(gd_self)]
    fn present_body(this: Gd<Self>, player: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimFcCrowd.present_body");
        let sides = this.bind().sides.clone();
        if let Some(sides) = sides {
            let mut player = player;
            let k = NAMES.with(Rc::clone);
            one(&this, &sides, &mut player, delta, &k);
        }
    }

    /// Every body of [param bodies] in full; with [param own_only] only those a camera looks out of.
    #[func(gd_self)]
    pub(crate) fn present_all(this: Gd<Self>, bodies: AnyArray, delta: f64, own_only: bool) {
        crate::calls::hit("GSSimFcCrowd.present_all");
        let k = NAMES.with(Rc::clone);
        let Some(sides) = this.bind().sides.clone() else {
            return;
        };
        for body in bodies.iter_shared() {
            let Ok(mut body) = body.try_to::<Script>() else {
                continue;
            };
            if !own_only || field::<Script>(&body, &k.camera).is_some() {
                body_frame(&this, &sides, &mut body, delta, &k);
            }
        }
    }

    /// The crowd [param lod] has just classified, thinned: the bodies behind the world from [param eye] (rays against
    /// [param mask], asked again after [param recheck_msec]), the guns and figures that crossed their range, the armed
    /// rows (with [param rows_on], in an open batch) and every body left. [param thinning] are
    /// `GSSimPresentLod.schedule`'s settings, [param rules] and [param step] `GSSimRemoteRender.crowd_step`'s.
    #[allow(clippy::too_many_arguments)]
    #[func(gd_self)]
    pub(crate) fn present(
        this: Gd<Self>,
        lod: Gd<GSSimPresentLod>,
        bodies: AnyArray,
        delta: f64,
        eye: Vector3,
        mask: u32,
        now_msec: i64,
        recheck_msec: i64,
        thinning: PackedFloat64Array,
        rows_on: bool,
        rules: PackedFloat64Array,
        step: PackedFloat64Array,
    ) {
        crate::calls::hit("GSSimFcCrowd.present");
        // The game's list is typed; the rows below keep a plain one.
        let bodies: VarArray = bodies.iter_shared().collect();
        let k = NAMES.with(Rc::clone);
        let (sides, open) = {
            let me = this.bind();
            (me.sides.clone(), me.open)
        };
        let Some(sides) = sides else { return };
        let mut lod = lod;
        let behind = hidden(&mut lod, &bodies, eye, mask, now_msec, recheck_msec);
        let (ids, mut rows, beyond, thin) = {
            let mut lod = lod.bind_mut();
            let ids = lod.gathered_ids();
            let rows = lod.schedule(ids.clone(), behind, delta, thinning);
            (ids, rows, lod.beyond_changes(), lod.held_changes())
        };
        let body_at = |at: usize| bodies.get(at).and_then(|b| b.try_to::<Script>().ok());
        for bit in beyond.as_slice() {
            if let Some(body) = body_at((bit >> 1) as usize) {
                let far = bit & 1 != 0 && field::<Script>(&body, &k.figure).is_some();
                sides.held.bind().beyond(&body, far);
            }
        }
        for bit in thin.as_slice() {
            if let Some(body) = body_at((bit >> 1) as usize) {
                held::thinned(&body, bit & 1 != 0);
            }
        }
        if rows_on && open {
            rows = sides
                .render
                .clone()
                .bind_mut()
                .crowd_step(ids, rows, rules, step);
            this.clone().bind_mut().rows = bodies.clone();
        }
        for [at, owed, anim] in rows.as_slice().as_chunks::<3>().0 {
            let Some(mut body) = body_at(*at as usize) else {
                continue;
            };
            if !anim.is_nan() {
                put(&mut body, &k._anim_min_dt, *anim);
            }
            body_frame(&this, &sides, &mut body, *owed, &k);
        }
    }

    /// Ends the batch: every queued turn, every gun, then every anim gate, clip and tail of the queued and the armed
    /// bodies. [param skip]: a mesh already turned that way is not written again.
    #[func(gd_self)]
    pub(crate) fn close(mut this: Gd<Self>, skip: bool, rules: PackedFloat64Array) {
        crate::calls::hit("GSSimFcCrowd.close");
        let (sides, mut queue, bodies, dead, wrap) = {
            let mut me = this.bind_mut();
            if !me.open {
                return;
            }
            me.open = false;
            (
                me.sides.clone(),
                std::mem::take(&mut me.queue),
                std::mem::take(&mut me.rows),
                me.dead.clone(),
                me.wrap,
            )
        };
        let Some(mut sides) = sides else { return };
        // The turns first: a body's gun was queued after its pose, and is applied after it here too.
        sides.view.bind_mut().apply_queued(skip);
        held::apply_queued(&sides.held);
        remote_close::crowd_play(
            &mut sides.render,
            &bodies,
            &queue,
            &rules,
            wrap,
            &mut sides.figures,
            &dead,
        );
        remote_close::crowd_close(&mut sides.render, &bodies, &queue, &dead);
        // The list keeps its room, not its bodies.
        queue.clear();
        let mut me = this.bind_mut();
        if me.queue.is_empty() {
            me.queue = queue;
        }
    }
}
