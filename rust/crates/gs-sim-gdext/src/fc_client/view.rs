//! `GSSimFcView`: what Fatal Contact's client (`game/fc_client.gd`) does with its own view each frame: the mouse, the
//! prediction correction and the clock's fraction folded into the player, the camera shake, everybody's flashlights,
//! the roof overhead, and where a drawn shot meets a body. The client keeps the state other scripts read; the lit
//! beams' list stays here. Nothing is bound across a script call.

use super::view_tags;
use crate::audio_ear;
use crate::fatal_contact::player_turn::fit_present;
use crate::fc_tick::who;
use crate::flash_crowd::GSSimFlashCrowd;
use crate::gs_combat::body_ray::body_ray;
use crate::killview_roster::names;
use crate::net_clock_frame::render_alpha;
use crate::roster_tick::{field, put};
use godot::builtin::AnyArray;
use godot::classes::{Camera3D, Node, Node3D, PhysicsDirectSpaceState3D, Time};
use godot::prelude::*;
use std::f64::consts::{PI, TAU};
use std::rc::Rc;

names! {
    // The client.
    player, game, net, bridge, presentation, _offline, _sampler, _view_turn_left, _aim_break, _hit_wobble_applied,
    disaster_shake, flash, flash_crowd, _flash_ticks, _flash_msec, _flash_lit_was, _new_eye_light, _new_flash_crowd,
    _roof_layout, _roof_mask, _tag_mask, _take_roof_layout, shot_body_trace,
    // The sampler and the aim break.
    yaw, pitch, _amp, _time, _start, _hz, _phase, _wobble_deg, _shake_deg,
    // The player.
    player_id, view_now, drawn_offset, drawn_alpha, camera, camera_offset, camera_roll, aim_held, flashlight, health,
    alive, view, controller, state, position, eye_height, _command, flash_revision, flash_hears_lives, weapons, arsenal,
    invulnerable_view, unsent, hitboxes,
    // The net side.
    predictor, clock, visual_offset, behaviour_for, identity, predicted, net_id,
    // The presentation.
    fx, shake, offset, roll, _n, shot_enclosure, shot_roof, ambient, mask,
    // The flashlights.
    apply_state, set_viewer, set_lit, place, retain, beam_ids, _native,
    // The game, its stack and its trace.
    _players, player_stack, physics, layout, combat, trace, _world_ray, ok, distance, def, tuning,
    max_range,
    // The gun's effects.
    shot_fx, roof, body_trace, collision_mask,
}

thread_local! {
    static NAMES: Rc<Names> = Rc::new(Names::new());
}

type Script = Gd<Object>;

/// `VIEW_TURN_HALF_LIFE` of the client: a wall turn settles over about a tenth of a second.
const TURN_HALF_LIFE: f64 = 0.0315;

/// Milliseconds our own switch shows before the server's word for it counts.
const SWITCH_MSEC: i64 = 400;

/// How far from its feet, in metres, a body's hit zones can reach in any stance.
const BODY_REACH: f32 = 4.0;

fn ask<T: FromGodot>(of: &Script, name: &StringName, args: &[Variant]) -> Option<T> {
    of.clone().call(name, args).try_to_relaxed().ok()
}

/// The room and the roof round the listener: the gun's tail, the shots' roof and the ambience's indoor mood.
fn under_roof(
    presentation: &Script,
    delta: f64,
    eye: Vector3,
    space: &Option<Gd<PhysicsDirectSpaceState3D>>,
    mask: i64,
    k: &Names,
) {
    if let Some(mut room) = field::<Script>(presentation, &k.shot_enclosure) {
        put(&mut room, &k.mask, mask);
        audio_ear::enclosure(&mut room, delta, eye, space);
    }
    if let Some(mut roof) = field::<Script>(presentation, &k.shot_roof) {
        put(&mut roof, &k.mask, mask);
        audio_ear::roof_step(&mut roof, delta, eye, space);
    }
    if let Some(ambient) = field::<Script>(presentation, &k.ambient) {
        audio_ear::follow_roof(&ambient, delta, eye, space, mask);
    }
}

fn yes(of: &Script, name: &StringName) -> bool {
    field(of, name).unwrap_or(false)
}

fn real(of: &Script, name: &StringName) -> f64 {
    field(of, name).unwrap_or(0.0)
}

fn whole(of: &Script, name: &StringName) -> i64 {
    field(of, name).unwrap_or(0)
}

fn alive(player: &Script, k: &Names) -> bool {
    field::<Script>(player, &k.health).is_some_and(|h| yes(&h, &k.alive))
}

fn now_msec() -> i64 {
    Time::singleton().get_ticks_msec() as i64
}

/// Turns the sampler's view by degrees, through its own clamp.
fn turn(sampler: &Script, yaw: f64, pitch: f64, k: &Names) {
    crate::script_answers::look_at(
        &mut sampler.clone(),
        real(sampler, &k.yaw) + yaw,
        real(sampler, &k.pitch) + pitch,
    );
}

/// The part of a wall turn still owed that this frame takes.
fn turn_step(left: f64, delta: f64) -> f64 {
    if left.abs() < 0.1 {
        return left;
    }
    left * (1.0 - 0.5_f64.powf(delta.max(0.0) / TURN_HALF_LIFE))
}

/// Settles the view along the wall instead of snapping it.
fn ease_turn(client: &mut Script, delta: f64, k: &Names) {
    let left = real(client, &k._view_turn_left);
    if left.abs() < 1e-5 {
        return;
    }
    let Some(sampler) = field::<Script>(client, &k._sampler) else {
        return;
    };
    let step = turn_step(left, delta);
    put(client, &k._view_turn_left, left - step);
    turn(&sampler, step, 0.0, k);
}

/// What is left of the player's prediction corrections.
fn correction(client: &Script, player: &Script, net: &Script, k: &Names) -> Option<Vector3> {
    let predictor = field::<Script>(net, &k.predictor)?;
    let bridge = field::<Script>(client, &k.bridge)?;
    let id = player.get(&k.player_id);
    let mine = ask::<Script>(&bridge, &k.behaviour_for, &[id])?;
    let identity = field::<Script>(&mine, &k.identity)?;
    if !yes(&identity, &k.predicted) {
        return None;
    }
    ask(&predictor, &k.visual_offset, &[identity.get(&k.net_id)])
}

/// A hit's wobble (degrees across and up) and camera shake (roll in degrees, then metres) at `now`.
struct Knock {
    wobble: Vector2,
    shake: Vector3,
}

fn knock(aim: &Script, now: f64, k: &Names) -> Knock {
    let (amp, time) = (real(aim, &k._amp), real(aim, &k._time));
    let since = now - real(aim, &k._start);
    let fade = if time <= 0.0 { 0.0 } else { 1.0 - since / time };
    let envelope = if amp <= 0.0 || fade <= 0.0 {
        0.0
    } else {
        amp * fade * fade
    };
    let mut out = Knock {
        wobble: Vector2::ZERO,
        shake: Vector3::ZERO,
    };
    if envelope <= 0.0 {
        return out;
    }
    let (hz, phase) = (TAU * real(aim, &k._hz), real(aim, &k._phase));
    let sway = envelope * real(aim, &k._wobble_deg);
    if sway > 0.0 {
        let across = (hz * since + phase).sin() as f32;
        let up = (hz * 1.31 * since + phase).cos() as f32;
        out.wobble = Vector2::new(across, up) * sway as f32;
    }
    let size = envelope * real(aim, &k._shake_deg);
    if size > 0.0 {
        let wave = (hz * 1.7 * since + phase).sin();
        let lift = (hz * 1.3 * since).cos();
        out.shake = Vector3::new(
            (wave * size) as f32,
            (lift * size * 0.004) as f32,
            (wave * size * 0.004) as f32,
        );
    }
    out
}

/// Where a body's light leaves it: its eye, or the eye of its state while it is in no tree.
fn muzzle(player: &Script, k: &Names) -> Option<Vector3> {
    if let Some(view) = field::<Gd<Node3D>>(player, &k.view)
        && view.is_inside_tree()
    {
        return Some(view.get_global_position());
    }
    let controller = field::<Script>(player, &k.controller)?;
    let state = field::<Script>(&controller, &k.state)?;
    let up: f64 = ask(player, &k.eye_height, &[]).unwrap_or(0.0);
    Some(
        crate::fps_state::field::<Vector3>(&state, "position")? + Vector3::new(0.0, up as f32, 0.0),
    )
}

/// The unit vector of a yaw and pitch in degrees (`GSWeaponCommand.aim_direction`).
fn aim_vector(yaw: f64, pitch: f64) -> Vector3 {
    let (yaw, pitch) = (yaw * (PI / 180.0), pitch * (PI / 180.0));
    let flat = pitch.cos();
    let out = Vector3::new(
        (-yaw.sin() * flat) as f32,
        pitch.sin() as f32,
        (-yaw.cos() * flat) as f32,
    );
    out.try_normalized().unwrap_or(Vector3::ZERO)
}

fn aim(player: &Script, k: &Names) -> Vector3 {
    field::<Script>(player, &k._command).map_or(Vector3::ZERO, |c| {
        aim_vector(real(&c, &k.yaw), real(&c, &k.pitch))
    })
}

/// One lit beam: whose, and its light in the crowd's table (none: the crowd is asked by key).
struct Lit {
    player: Script,
    key: i64,
    light: Option<i64>,
}

/// Places one beam by the crowd's own method, which remembers where.
fn place_by_key(crowd: &Script, key: i64, player: &Script, k: &Names) {
    if let Some(from) = muzzle(player, k) {
        crate::flashlight::crowd::place(
            &mut crowd.clone(),
            &key.to_variant(),
            from,
            aim(player, k),
        );
    }
}

/// How near, squared, the ray passes to a body standing at `feet`.
fn gap_squared(eye: Vector3, along: Vector3, reach: f32, feet: Vector3) -> f32 {
    let to = feet - eye;
    let nearest = along * to.dot(along).clamp(0.0, reach.max(0.0));
    (to - nearest).length_squared()
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcView {
    lit: Vec<Lit>,
    /// The switch revision, the player count and whose eyes the last look at everybody saw.
    looked: Option<(i64, i64, i64)>,
    told: view_tags::Told,
}

impl GSSimFcView {
    /// The lit beams follow their players.
    fn place_lit(&self, crowd: &Script, k: &Names) {
        let mut native = field::<Gd<GSSimFlashCrowd>>(crowd, &k._native);
        for lit in self.lit.iter().filter(|l| l.player.is_instance_valid()) {
            if let (Some(native), Some(light)) = (native.as_mut(), lit.light) {
                if let Some(from) = muzzle(&lit.player, k) {
                    native.bind_mut().put(light, from, aim(&lit.player, k));
                }
            } else {
                place_by_key(crowd, lit.key, &lit.player, k);
            }
        }
    }

    /// Looks at every player: who is lit, who switched since, and who has left.
    fn look_at_all(
        &mut self,
        client: &Script,
        game: &Script,
        player: &Script,
        crowd: &Script,
        k: &Names,
    ) {
        self.lit.clear();
        let Some(mut was) = field::<VarDictionary>(client, &k._flash_lit_was) else {
            return;
        };
        let Ok(players) = who::players(&mut game.clone()).try_to::<AnyArray>() else {
            return;
        };
        let mut keys = VarArray::new();
        for other in players.iter_shared() {
            let Ok(other) = other.try_to::<Script>() else {
                continue;
            };
            let key = whole(&other, &k.player_id);
            keys.push(&key.to_variant());
            let lit = other != *player && yes(&other, &k.flashlight) && alive(&other, k);
            let before: Option<bool> = was.get(key).and_then(|v| v.try_to().ok());
            // A first sighting is told once, so the first switch after it clicks.
            if before.is_some() && !lit && before != Some(true) {
                continue;
            }
            if lit || before == Some(true) {
                // Placed before set_lit, so a switch clicks where the beam is now.
                place_by_key(crowd, key, &other, k);
            }
            if before != Some(lit) {
                crate::flashlight::crowd::lit(&mut crowd.clone(), &key.to_variant(), lit);
                was.set(key, lit);
                if lit {
                    place_by_key(crowd, key, &other, k);
                }
            }
            if lit {
                self.lit.push(Lit {
                    player: other,
                    key,
                    light: None,
                });
            }
        }
        if was.len() > keys.len() {
            crate::flashlight::crowd::retain(&mut crowd.clone(), &keys);
            let gone: Vec<Variant> = was
                .keys_array()
                .iter_shared()
                .filter(|key| !keys.contains(key))
                .collect();
            for key in gone {
                was.remove(&key);
            }
        }
        let lit: VarArray = self.lit.iter().map(|l| l.key.to_variant()).collect();
        let lights = crate::flashlight::crowd::beam_ids(&mut crowd.clone(), &lit);
        if lights.len() == self.lit.len() {
            for (lit, light) in self.lit.iter_mut().zip(lights.as_slice()) {
                lit.light = Some(*light);
            }
        }
    }
}

#[godot_api]
impl GSSimFcView {
    /// Hands the client's player this frame's view: the wall turn still owed, the mouse since the last tick, what is
    /// left of the prediction corrections, and how far through the clock's tick the frame is.
    #[func]
    pub(crate) fn look(&self, mut client: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimFcView.look");
        let k = NAMES.with(Rc::clone);
        ease_turn(&mut client, delta, &k);
        let Some(mut player) = field::<Script>(&client, &k.player) else {
            return;
        };
        let view = field::<Script>(&client, &k._sampler)
            .map_or(Variant::nil(), crate::player_controller::sampler::look_now);
        player.set(&k.view_now, &view);
        let net = if yes(&client, &k._offline) {
            None
        } else {
            field::<Script>(&client, &k.net)
        };
        let offset = net
            .as_ref()
            .and_then(|net| correction(&client, &player, net, &k));
        put(
            &mut player,
            &k.drawn_offset,
            offset.unwrap_or(Vector3::ZERO),
        );
        let alpha = net
            .and_then(|net| field::<Script>(&net, &k.clock))
            .map(|clock| render_alpha(&clock, -1.0, -1.0));
        put(&mut player, &k.drawn_alpha, alpha.unwrap_or(f64::NAN));
    }

    /// Hands the player the frame's camera shake, and moves the aim with a hit's wobble so shots go where the sights
    /// do; none at the hip. The camera itself is written only by the player's present.
    #[func]
    pub(crate) fn shake(&self, mut client: Gd<Object>) {
        crate::calls::hit("GSSimFcView.shake");
        let k = NAMES.with(Rc::clone);
        let (Some(mut player), Some(presentation)) = (
            field::<Script>(&client, &k.player),
            field::<Script>(&client, &k.presentation),
        ) else {
            return;
        };
        let (Some(camera), Some(aim)) = (
            field::<Gd<Camera3D>>(&player, &k.camera),
            field::<Script>(&client, &k._aim_break),
        ) else {
            return;
        };
        let hit = knock(&aim, now_msec() as f64 * 0.001, &k);
        // gs-fx's own shake: its native half, or an older gs-fx's script.
        let quake = field::<Script>(&presentation, &k.fx)
            .and_then(|fx| field::<Script>(&fx, &k.shake))
            .map(|shake| field::<Script>(&shake, &k._n).unwrap_or(shake));
        let shaken = quake
            .as_ref()
            .and_then(|quake| ask::<Vector3>(quake, &k.offset, &[]))
            .unwrap_or(Vector3::ZERO);
        let ground: Vector3 = field(&client, &k.disaster_shake).unwrap_or(Vector3::ZERO);
        let moved = ground + Vector3::new(0.0, hit.shake.y, hit.shake.z);
        let offset = shaken + camera.get_global_transform().basis * moved;
        put(&mut player, &k.camera_offset, offset);
        let rolled = quake
            .and_then(|quake| ask::<f64>(&quake, &k.roll, &[]))
            .unwrap_or(0.0);
        let roll = rolled + f64::from(hit.shake.x) * (PI / 180.0);
        put(&mut player, &k.camera_roll, roll);

        let Some(sampler) = field::<Script>(&client, &k._sampler) else {
            return;
        };
        let target = if yes(&player, &k.aim_held) {
            hit.wobble
        } else {
            Vector2::ZERO
        };
        let applied: Vector2 = field(&client, &k._hit_wobble_applied).unwrap_or(Vector2::ZERO);
        let step = target - applied;
        if step != Vector2::ZERO {
            put(&mut client, &k._hit_wobble_applied, target);
            turn(&sampler, f64::from(step.x), f64::from(step.y), &k);
        }
    }

    /// The eye's light follows the server, but not for 0.4 s after our own switch, which shows at once; everyone
    /// else's beams follow theirs. The client's script makes the two nodes when they are missing.
    #[func]
    pub(crate) fn flashlights(&mut self, mut client: Gd<Object>) {
        crate::calls::hit("GSSimFcView.flashlights");
        let k = NAMES.with(Rc::clone);
        let (Some(player), Some(game)) = (
            field::<Script>(&client, &k.player),
            field::<Script>(&client, &k.game),
        ) else {
            return;
        };
        let Some(camera) = field::<Gd<Node>>(&player, &k.camera) else {
            return;
        };
        if field::<Script>(&client, &k.flash).is_none() {
            client.call(&k._new_eye_light, &[]);
        }
        let Some(mut flash) = field::<Gd<Node>>(&client, &k.flash) else {
            return;
        };
        if flash.get_parent().as_ref() != Some(&camera) {
            flash
                .reparent_ex(&camera)
                .keep_global_transform(false)
                .done();
        }
        let told = if view_tags::watching_other(&game, &player) {
            put(&mut client, &k._flash_ticks, 0_i64);
            Some(false)
        } else if now_msec() - whole(&client, &k._flash_msec) > SWITCH_MSEC {
            Some(yes(&player, &k.flashlight) && alive(&player, &k))
        } else {
            None
        };
        if let Some(on) = told {
            static LAMP: crate::stock::Stock =
                crate::stock::Stock::new("gs_flashlight.gd", &["apply_state"]);
            if LAMP.extends(&flash) && LAMP.own(&flash) == 0 {
                crate::flashlight::nodes::apply(&mut flash.clone().upcast(), on, false);
            } else {
                flash.call(&k.apply_state, vslice![vdict! {"on"=>on}]);
            }
        }

        if field::<Script>(&client, &k.flash_crowd).is_none() {
            client.call(&k._new_flash_crowd, &[]);
            self.looked = None;
        }
        let Some(mut crowd) = field::<Script>(&client, &k.flash_crowd) else {
            return;
        };
        if let Ok(eye) = camera.try_cast::<Node3D>() {
            static CROWD: crate::stock::Stock =
                crate::stock::Stock::new("gs_flashlight_crowd.gd", &["set_viewer"]);
            if CROWD.extends(&crowd) && CROWD.own(&crowd) == 0 {
                crowd.set("_viewer", &eye.get_global_position().to_variant());
            } else {
                crowd.call(&k.set_viewer, &[eye.get_global_position().to_variant()]);
            }
        }
        let count = field::<godot::builtin::AnyDictionary>(&game, &k._players)
            .map_or(0, |p| p.len() as i64);
        let look = Some((
            whole(&player, &k.flash_revision),
            count,
            whole(&player, &k.player_id),
        ));
        if look != self.looked || !yes(&player, &k.flash_hears_lives) {
            self.looked = look;
            self.look_at_all(&client, &game, &player, &crowd, &k);
        } else {
            self.place_lit(&crowd, &k);
        }
    }

    /// The roof the world's physics layout names, for the name tags, the roof sounds and the shot effects; and the
    /// body judge the player's own shot effects ask, so their sparks land on the server's hit zones and not a capsule.
    #[func]
    pub(crate) fn roof(&self, client: Gd<Object>, delta: f64, eye: Vector3) {
        crate::calls::hit("GSSimFcView.roof");
        let k = NAMES.with(Rc::clone);
        let mut client = client;
        let (Some(game), Some(presentation)) = (
            field::<Script>(&client, &k.game),
            field::<Script>(&client, &k.presentation),
        ) else {
            return;
        };
        let layout = field::<Script>(&game, &k.player_stack)
            .and_then(|s| field::<Script>(&s, &k.physics))
            .and_then(|p| field::<Script>(&p, &k.layout));
        if let Some(layout) = &layout {
            if field::<Script>(&client, &k._roof_layout).as_ref() != Some(layout) {
                client.call(&k._take_roof_layout, &[layout.to_variant()]);
            }
            let tags = whole(&client, &k._tag_mask);
            self.told.tags(&client, &game, tags);
            let space = client
                .clone()
                .try_cast::<Node>()
                .ok()
                .and_then(|c| c.get_viewport())
                .and_then(|v| v.get_world_3d())
                .and_then(|w| w.get_direct_space_state());
            let mask = whole(&client, &k._roof_mask);
            under_roof(&presentation, delta, eye, &space, mask, &k);
        }
        let Some(mut rig) =
            field::<Script>(&client, &k.player).and_then(|p| field::<Script>(&p, &k.weapons))
        else {
            return;
        };
        if !rig.has_method(&k.shot_fx) {
            return;
        }
        static RIG: crate::stock::Stock =
            crate::stock::Stock::new("aw_weapon_rig.gd", &["shot_fx"]);
        let value = if RIG.extends(&rig) && RIG.own(&rig) == 0 {
            rig.get("_fx")
        } else {
            rig.call(&k.shot_fx, &[])
        };
        let Ok(mut fx) = value.try_to::<Script>() else {
            return;
        };
        if layout.is_some() {
            fx.set(&k.roof, &presentation.get(&k.shot_roof));
        }
        // Older fc-weapons have no body judge: their ray keeps its full mask, the capsule being the only body it meets.
        let Ok(judge) = fx.get(&k.body_trace).try_to::<Callable>() else {
            return;
        };
        let ours = Callable::from_object_method(&client, &k.shot_body_trace);
        if judge != ours {
            fx.set(&k.body_trace, &ours.to_variant());
        }
        // The server's shot trace is the level only: a drawn shot stopped by a gib or a pickup drew a miss on a body
        // the server hit.
        let mask = whole(&client, &k._roof_mask);
        if mask != 0 {
            put(&mut fx, &k.collision_mask, mask);
        }
        self.told.sky(&client, &game, &mut fx);
    }

    /// [method shot_body_trace] for the script's typed hook.
    #[func]
    fn shot_body_hit(
        &self,
        client: Gd<Object>,
        eye: Vector3,
        dir: Vector3,
        reach: f64,
    ) -> Dictionary<GString, Variant> {
        crate::calls::hit("GSSimFcView.shot_body_hit");
        let mut hit = Dictionary::<GString, Variant>::new();
        for (key, value) in self.shot_body_trace(client, eye, dir, reach).iter_shared() {
            hit.set(&key.stringify(), &value);
        }
        hit
    }

    /// Where a drawn shot meets a player: the nearest other live player's hit zones, as {position, normal, collider},
    /// or empty. The level stops it by the server's own trace out to the weapon's range, not by the spark ray's reach:
    /// the two disagree at a box's edge. Only a body the shot passes near has its zones fitted and read: the server's
    /// hit zones, never the movement capsule, so a spark on the body means the server's shot can hit it.
    #[func]
    fn shot_body_trace(
        &self,
        client: Gd<Object>,
        eye: Vector3,
        dir: Vector3,
        reach: f64,
    ) -> VarDictionary {
        crate::calls::hit("GSSimFcView.shot_body_trace");
        let k = NAMES.with(Rc::clone);
        let mut best = VarDictionary::new();
        let Some(mut game) = field::<Script>(&client, &k.game) else {
            return best;
        };
        let own = field::<Script>(&client, &k.player);
        let mut best_d = world_reach(&game, own.as_ref(), eye, dir, reach, &k);
        let along = dir.try_normalized().unwrap_or(Vector3::ZERO);
        let Ok(players) = who::players(&mut game).try_to::<AnyArray>() else {
            return best;
        };
        for body in players.iter_shared() {
            let Ok(mut body) = body.try_to::<Script>() else {
                continue;
            };
            // A spawn-protected body takes no hit: no flesh is drawn on it.
            if own.as_ref() == Some(&body)
                || !alive(&body, &k)
                || yes(&body, &k.invulnerable_view)
                || yes(&body, &k.unsent)
            {
                continue;
            }
            if let Ok(node) = body.clone().try_cast::<Node3D>()
                && node.is_inside_tree()
                && gap_squared(eye, along, best_d as f32, node.get_global_position())
                    > BODY_REACH * BODY_REACH
            {
                continue;
            }
            let Some(zones) = field::<Gd<Node3D>>(&body, &k.hitboxes) else {
                continue;
            };
            // A drawn body is never ticked here: unfitted, its zones would stand while it crouches.
            fit_present(&mut body);
            let Some((at, normal)) = body_ray(zones, eye, along, best_d) else {
                continue;
            };
            let far = f64::from(eye.distance_to(at));
            if far <= best_d {
                best_d = far;
                best.set("position", at);
                best.set("normal", normal);
                best.set("collider", &body);
            }
        }
        best
    }
}

/// How far a drawn shot travels before the level stops it, by the server's own trace out to the weapon's range.
fn world_reach(
    game: &Script,
    own: Option<&Script>,
    eye: Vector3,
    dir: Vector3,
    reach: f64,
    k: &Names,
) -> f64 {
    let trace = field::<Script>(game, &k.combat).and_then(|c| field::<Script>(&c, &k.trace));
    let Some(trace) = trace.filter(|t| t.has_method(&k._world_ray)) else {
        return reach;
    };
    let range = own
        .and_then(|p| field::<Script>(p, &k.arsenal))
        .and_then(|a| crate::held_slot::current(&a).try_to::<Script>().ok())
        .and_then(|slot| field::<Script>(&slot, &k.def))
        .and_then(|def| field::<Script>(&def, &k.tuning))
        .and_then(|tuning| field::<f64>(&tuning, &k.max_range));
    let full = range.map_or(reach, |r| r.max(reach));
    // The world half of the trace, as its line of sight asks it: no hit zones, no observer.
    let args = [eye.to_variant(), dir.to_variant(), full.to_variant()];
    match ask::<Script>(&trace, &k._world_ray, &args) {
        Some(wall) if ask(&wall, &k.ok, &[]).unwrap_or(false) => real(&wall, &k.distance),
        _ => full,
    }
}
