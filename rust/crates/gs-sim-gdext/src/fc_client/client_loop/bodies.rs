//! The bodies of a rendered frame: the remote ones judged from the viewer's camera in one pass, then their guns, clips,
//! tags and figures, each queue drained once.

use godot::classes::{Camera3D, Node};
use godot::prelude::*;

use super::hooks::shown_mode;
use super::{Inner, Names, Script, ask, number, tell, yes};
use crate::fc_client::{crowd::GSSimFcCrowd, figure::GSSimFcFigures, held::GSSimFcHeld};
use crate::fc_tick::{late::GSSimFcLate, who};
use crate::names::{alive, read, read_dict};
use crate::present::GSSimPresentLod;
use crate::roster_tick::put;

/// `gs_ui`'s tag rules do not follow a replay's camera, which carries this mark.
const REPLAY_CAMERA: &str = "fc_replay_camera";

/// What the sides' bodies were worked out from (`FcTeamBodies.follow`): the same again changes nothing.
pub(super) type Sides = Vec<Variant>;

// `FcPlayerState`'s tier distances, metres.
const LOD_NEAR: f64 = 6.0;
const LOD_CONE: f64 = 0.2;
const LOD_RADIUS: f64 = 1.6;
const LOD_FAR: f64 = 45.0;
const LOD_FARTHEST: f64 = 90.0;
const ANIM_GATE_NEAR: f64 = 8.0;
const ANIM_GATE_FAR: f64 = 20.0;

/// Where the bodies are judged from.
#[derive(Clone, Copy)]
pub(super) struct Eye {
    pub(super) at: Vector3,
    pub(super) forward: Vector3,
}

/// The distance factor for `players` in the game: `cl_remote_lod_scale`, times the crowd's in a crowd.
pub(super) fn distance_scale(player_script: &Script, players: i64, k: &Names) -> f64 {
    let scale: f64 = read(player_script, &k.lod_scale);
    let crowd: i64 = read(player_script, &k.lod_crowd_players);
    if crowd > 0 && players > crowd {
        scale * read::<f64>(player_script, &k.lod_crowd_scale)
    } else {
        scale
    }
}

/// One code per body from this frame's tier distances, empty without a judge. With `thinned` off no distance thins and
/// nobody is out of sight.
pub(super) fn judge(
    player_script: &mut Script,
    bodies: &Variant,
    eye: Eye,
    frustum: Array<Plane>,
    thinned: bool,
    k: &Names,
) -> PackedInt32Array {
    let lod = alive::<Object>(player_script, &k._crowd_lod)
        .or_else(|| ask(player_script, &k._make_lod, &[]));
    let Some(lod) = lod else {
        return PackedInt32Array::new();
    };
    let scale = distance_scale(player_script, read(player_script, &k._lod_players), k);
    let far = |metres: f64| {
        if thinned {
            metres * metres * (scale * scale)
        } else {
            f64::INFINITY
        }
    };
    let range: f64 = read(player_script, &k.figure_draw_range);
    let flag = |on: bool| f64::from(u8::from(on));
    let settings = PackedFloat64Array::from([
        if thinned {
            LOD_NEAR * LOD_NEAR
        } else {
            f64::INFINITY
        },
        LOD_CONE,
        LOD_RADIUS,
        far(LOD_FARTHEST),
        far(LOD_FAR),
        far(ANIM_GATE_FAR),
        far(ANIM_GATE_NEAR),
        if range > 0.0 { range * range } else { 0.0 },
        flag(!frustum.is_empty() && yes(player_script, &k.lod_frustum)),
        flag(yes(player_script, &k.occlusion_enabled)),
    ]);
    let Ok(mut lod) = lod.try_cast::<GSSimPresentLod>() else {
        return PackedInt32Array::new();
    };
    let Ok(bodies) = bodies.try_to::<AnyArray>() else {
        return PackedInt32Array::new();
    };
    let codes = lod
        .bind_mut()
        .classify_nodes(bodies, eye.at, eye.forward, frustum, settings);
    let ids = lod.bind().gathered_ids().to_variant();
    player_script.set(&k._crowd_ids, &ids);
    codes
}

impl Inner {
    /// Presents every body of the game, seen from the camera the viewer sees through (a spectator's or the death
    /// view's too), so that no body is thinned out in front of it. Without a camera everything is drawn in full.
    pub(super) fn bodies(&self, client: &Script, game: &Script, delta: f64) {
        let k = &*self.k;
        let mut people = self.parts.player.clone();
        let started = super::usec();
        let mut lap = self.probe.lap_start();
        let camera: Option<Gd<Camera3D>> = client
            .clone()
            .try_cast::<Node>()
            .ok()
            .and_then(|n| n.get_viewport())
            .and_then(|v| v.get_camera_3d());
        let thinned = yes(&people, &k.present_lod_enabled);
        self.follow_sides(game);
        let bodies = who::players(&mut game.clone());
        let count = bodies.try_to::<AnyArray>().map_or(0, |b| b.len());
        if read::<i64>(&people, &k._lod_players) != count as i64 {
            put(&mut people, &k._lod_players, count as i64);
        }
        let eye = camera.as_ref().map_or(
            Eye {
                at: Vector3::ZERO,
                forward: Vector3::FORWARD,
            },
            |c| Eye {
                at: c.get_global_position(),
                forward: -c.get_global_transform().basis.col_c(),
            },
        );
        lap = self.probe.lap("b_setup", lap);
        let codes = match &camera {
            Some(camera) => {
                let frustum = if thinned && yes(&people, &k.lod_frustum) {
                    camera.get_frustum()
                } else {
                    Array::new()
                };
                judge(&mut people, &bodies, eye, frustum, thinned, k)
            }
            None => PackedInt32Array::new(),
        };
        lap = self.probe.lap("b_classify", lap);
        self.glow(&people, &bodies);
        self.open_batches(&people, &bodies, count);
        self.probe.lap("b_team", lap);
        self.present_people(&people, &bodies, delta, eye.at, codes.len() == count);
        lap = self.probe.lap_start();
        if let Some(mut port) = alive::<GSSimFcLate>(&people, &k._port_present) {
            port.bind_mut().crowd_close(people.clone());
        }
        #[cfg(feature = "present")]
        self.name_tags(&people, camera.as_ref(), delta);
        let figures = self.probe.lap_start();
        self.step_figures(&people);
        self.probe.lap("b_animate", figures);
        self.probe.lap("b_figures", lap);
        self.probe.add("bodies", started);
    }

    /// Every figure and gun told below is stepped at the close, all in one batch; whoever changed side changes body.
    fn open_batches(&self, people: &Script, bodies: &Variant, count: usize) {
        let k = &*self.k;
        if let Some(mut port) = alive::<GSSimFcLate>(people, &k._port_figures) {
            port.bind_mut().open_figures(self.parts.figure.clone());
        }
        if let Some(mut held) = self.held_side(people) {
            held.bind_mut().open_shots();
        }
        if let Some(mut draw) = self.crowd_draw(people) {
            draw.bind_mut().open();
        }
        let seen = Vector2i::new(
            count as i32,
            read::<i64>(&self.parts.team_bodies, &k.version) as i32,
        );
        let settled = yes(people, &k.follow_events)
            && !yes(people, &k.follow_dirty)
            && read::<Vector2i>(people, &k._follow_seen) == seen;
        if !settled {
            tell(people, &k.follow_team_bodies, std::slice::from_ref(bodies));
        }
    }

    /// No camera, no judge or paused by a probe: every body in full, a paused remote one not at all.
    fn present_people(
        &self,
        people: &Script,
        bodies: &Variant,
        delta: f64,
        eye: Vector3,
        judged: bool,
    ) {
        let k = &*self.k;
        let thinned = judged
            && alive::<GSSimFcLate>(people, &k._port_present).is_some_and(|mut port| {
                port.bind_mut()
                    .crowd_present(people.clone(), bodies.clone(), delta, eye)
            });
        if !thinned
            && let Some(draw) = self.crowd_draw(people)
            && let Ok(bodies) = bodies.try_to::<AnyArray>()
        {
            GSSimFcCrowd::present_all(draw, bodies, delta, yes(people, &k.present_remote_paused));
        }
    }

    fn held_side(&self, people: &Script) -> Option<Gd<GSSimFcHeld>> {
        alive(people, &self.k._held_side).or_else(|| ask(people, &self.k.held_side, &[]))
    }

    fn crowd_draw(&self, people: &Script) -> Option<Gd<GSSimFcCrowd>> {
        alive(people, &self.k._crowd_draw).or_else(|| ask(people, &self.k.crowd_draw, &[]))
    }

    /// The team glow of the bodies the judge calls in sight.
    fn glow(&self, people: &Script, bodies: &Variant) {
        let k = &*self.k;
        let glow = &self.parts.glow;
        let lod = people.get(&k._crowd_lod);
        use crate::fc_tick::glow::GSSimFcGlow;
        let mut judge = alive::<GSSimFcGlow>(glow, &k._native).unwrap_or_else(|| {
            let mut judge = GSSimFcGlow::new_gd();
            judge.bind_mut().hold(glow.clone());
            glow.clone().set(&k._native, &judge.to_variant());
            judge
        });
        if let (Ok(rules), Ok(state)) = (
            self.parts.glow_rules.try_to(),
            self.parts.glow_state.try_to(),
        ) {
            judge
                .bind_mut()
                .sweep(rules, state, bodies.clone(), lod, self.parts.glow_ready);
        }
    }

    #[cfg(feature = "present")]
    fn name_tags(&self, people: &Script, camera: Option<&Gd<Camera3D>>, delta: f64) {
        let k = &*self.k;
        let Some(tags) = alive::<crate::name_tags::GSSimNameTags>(people, &k._names) else {
            return;
        };
        let lap = self.probe.lap_start();
        let replay = camera
            .is_some_and(|c| c.has_meta(REPLAY_CAMERA) && c.get_meta(REPLAY_CAMERA).booleanize());
        let rules = &self.parts.tag_rules;
        let height = read::<f64>(&self.parts.tunables, &k.avatar_height_units)
            * read::<f64>(&self.parts.tunables, &k.avatar_unit_metres);
        crate::name_tags::GSSimNameTags::step(
            tags,
            delta,
            camera.cloned().map(|cam| cam.upcast()),
            !replay,
            read(rules, &k.viewer_id),
            read(rules, &k.viewer_team),
            height,
            Callable::invalid(),
        );
        self.probe.lap("r_tag", lap);
    }

    /// Steps the queued figures within `cl_figure_budget_us`, then fires the queued shots within theirs.
    fn step_figures(&self, people: &Script) {
        let k = &*self.k;
        if let Some(figures) = alive::<GSSimFcFigures>(people, &k._figures) {
            GSSimFcFigures::close(
                figures,
                read(people, &k.figure_budget_usec),
                read(people, &k.figure_max_wait),
            );
        }
        let Some(held) = self.held_side(people) else {
            return;
        };
        let started = super::usec();
        if held.bind().waiting() > 0 {
            GSSimFcHeld::flush_shots(
                held,
                read(people, &k.fire_budget_usec),
                read(people, &k.fire_max_wait),
            );
            self.probe.add("r_held_fired", started);
        }
    }

    /// Works the sides' bodies out again (`FcTeamBodies.follow`) when a side, a rule or a registered body changed.
    fn follow_sides(&self, game: &Script) {
        let now = self.sides_now(game);
        if self.sides.borrow().as_ref() == Some(&now) {
            return;
        }
        tell(
            &self.parts.team_bodies,
            &self.k.follow,
            &[game.to_variant()],
        );
        // Read again: the call registers bodies and counts its changes.
        let after = self.sides_now(game);
        self.sides.replace(Some(after));
    }

    fn sides_now(&self, game: &Script) -> Sides {
        let k = &*self.k;
        let bodies = &self.parts.team_bodies;
        let mut out = vec![
            game.instance_id().to_i64().to_variant(),
            bodies.get(&k._registered_for),
            bodies.get(&k.version),
        ];
        if let Some(config) = alive::<Object>(game, &k.config) {
            out.push(config.get(&k.team_bodies));
            out.push(config.get(&k.team_body_dirs));
            out.push(config.get(&k.ffa_bodies));
        }
        let rules = read_dict(game, &k.movement_rules);
        for rule in [
            &k.team_avatars,
            &k.team_tint,
            &k.team_body_a,
            &k.team_body_b,
        ] {
            out.push(
                rules
                    .get(rule)
                    .map_or(Variant::nil(), |v| number(&v).to_variant()),
            );
        }
        if let Some(mode) = shown_mode(self, game) {
            out.push(mode.instance_id().to_i64().to_variant());
            out.push(who::team_mode(&mode).to_variant());
        }
        let teams: Option<AnyArray> = ask(game, &k.teams, &[]);
        for team in teams.iter().flat_map(AnyArray::iter_shared) {
            if let Ok(team) = team.try_to::<Script>() {
                out.push(team.get(&k.id));
                out.push(team.get(&k.colour));
                out.push(team.get(&k.is_spectator));
            }
        }
        out
    }
}
