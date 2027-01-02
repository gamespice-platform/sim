//! `GSSimFcClientLoop`: Fatal Contact's client frame and client tick (`game/fc_client.gd`), in the order they run:
//! the net draw, the view, the bodies, the cameras (`frame`), and the sampled command, the keys and the send (`step`).
//! Nothing is bound across a script call. A client script of a developer's own is asked by name for the rules it may
//! replace ([`Inner::plain`]).

mod bodies;
mod frame;
mod frame_log;
mod hooks;
pub(crate) mod input;
pub(crate) mod net_tick;
mod nodes;
mod spawn;
mod step;
mod sway;
pub(crate) mod tick_cost;
mod warm;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use godot::classes::Time;
use godot::prelude::*;

use crate::names::{alive, names, read};
use crate::net_clock_frame::{receive_slip, received, render_alpha, synced};
use crate::roster_tick::field;

pub(super) type Script = Gd<Object>;

names!(Names {
    // The client's own members.
    _offline, _tick_budget, _view_native, _touch, _sampler, _sway, _hurt_sway, _sprite_view,
    _client_frame, _fire_keys, _fire, _offline_bots, _bots, _changing, _spectator, _port_touch, _probe_extra,
    hud, game, presentation, player, bridge, net, extras, platform, ragdolls, killview, killcam, solo_killview, view_model,
    mouse_capture_override,
    // Its methods, called for events and by a client script of a developer's own.
    _watch_draw, _report_position, _touch_on, _present_flashlights, _face_a_respawn, _read_fire,
    own_body_mode, is_roaming, mouse_drives_view, props_on_e, right_mouse_aims, camera_position,
    // The tick budget.
    _native, shed_now, shed_slow_frames, max_steps, _say_behind, tiers, load_scale,
    // The frame's parts.
    overlay_open, swallows_input, controls, paused, autofire, automatic, is_continuous, fire_mode, arsenal, knives,
    bind_view, blood, voice, link,
    look, shake, roof, flashlights, controller, _own_view, show_body, present_own_body, camera, face_a_respawn,
    listener_position, fx, viewer_position, viewer_forward, slide_sounds, steps, surf_rules, keep_walkers, unsent, _replay,
    frame, replaying, cover_shell_hud, walkers_on_change, shared, sprites, visible, show_weapon,
    set_alive, texture, id, make,
    // Settings and rules.
    settings, get_string, get_bool, get_value, first_person_body, view_rules, own_body, movement_rules,
    player_props, bindings, key_for, launch_key_text, spectate, player_id,
    // The bodies.
    present_lod_enabled, lod_frustum, lod_scale, lod_crowd_players, lod_crowd_scale, _lod_players, figure_draw_range,
    occlusion_enabled, _crowd_lod, _make_lod, _crowd_ids, classify_nodes, gathered_ids, sweep, sync_team, _port_figures,
    open_figures, _held_side, held_side, open_shots, waiting, flush_shots, fire_budget_usec, fire_max_wait, _crowd_draw,
    crowd_draw, open, _port_present, crowd_present, crowd_close, present_all, present_remote_paused, _names, _tell, step,
    viewer_id, viewer_team, _figures, close,
    figure_budget_usec, figure_max_wait, follow_events, follow_dirty, _follow_seen, follow, version,
    follow_team_bodies, config, team_bodies, team_body_dirs, ffa_bodies, colour, is_spectator,
    _registered_for, team_avatars, team_tint, team_body_a, team_body_b, fp_body, mode, shown_mode,
    // The tick.
    new, tick, commands, shot, apply,
    clock, advance, client_tick, send_input,
    // The presentation's own frame.
    announcer, pending, next_line, sound_id, _shot_queue, _shot_slice, _bake_ids, _bake_slice, _chat_screen, _chat_frame,
    _fit_chat,
    // The sway.
    _aim, _took, make_state, sway_rules, rules, scale, sway_moves_aim, aim_held, fitting_ref, ids,
    yaw, pitch, _gun, _fitted, _kind, _steady, _bind_gun, audio, play, stun, tunables, sprint_toggle, dash_enabled,
    is_pressed, set_button, takes_key, _sprint_on, level, gun, _owed,
    // The net draw.
    _drawn_tick, _drawn_received, _drawn_newest, interpolator, _timeline,
    _feet_asked, _bind_feet, is_server, delay_ticks,
    // FcFrameProbe.
    report_frames, enabled, fine, interval, slow_tick_usec, timeline = "FcLoadTimeline", tracing,
    // The warm-up after the cover.
    _warm_rest_on, _killer_arms_pov, _building_arms, _stage_art, warm_arms, warm_killers, warm_held, board, warm,
    scoreboard_warm, _game, match_node, scoreboard, _records, _warmed, present, spectating,
    // The networked client's tick, and the held sprite.
    _tick, projectiles, _live, air, bullet_mirrors, count, _world, combat, _behaviours,
    tick_rate, _until_look, _hidden, _native_for, _make_native, _input_batch, push_own, encode_own, _local_inputs,
    predictor, _own_command, fill,
    _shot_targets, _roster, roster, _registry, _stale, _known, registry, weapon_places, _own_id,
    buttons, manager, native, _walk, _seen_dead,
    identity, predicted, latency, delaying, _send_held, max_unlag_ms, _shown_id, _shown_style, style,
    moves = "move", fires = "fire", input_copies = "INPUT_COPIES", resent_taps = "RESENT_TAPS_MAX",
});

thread_local! {
    static NAMES: Rc<Names> = Rc::new(Names::default());
}

/// Calls `name`, `None` when it returned no `T`.
pub(super) fn ask<T: FromGodot>(of: &Script, name: &StringName, args: &[Variant]) -> Option<T> {
    of.clone().call(name, args).try_to_relaxed().ok()
}

/// Calls `name` for what it does.
pub(super) fn tell(of: &Script, name: &StringName, args: &[Variant]) {
    of.clone().call(name, args);
}

pub(super) fn yes(of: &Script, name: &StringName) -> bool {
    field(of, name).unwrap_or(false)
}

pub(super) fn usec() -> i64 {
    Time::singleton().get_ticks_usec() as i64
}

/// What reads the clocks this frame or tick, and what they gathered: kept in FcFrameProbe's tables at its end.
#[derive(Default)]
pub(super) struct Probe {
    /// The sub-spans are recorded.
    fine: Cell<bool>,
    /// Something reads the sections.
    on: Cell<bool>,
    /// FcFrameProbe.interval is set: a recording runs.
    recording: Cell<bool>,
    /// The seconds between its reports.
    interval: Cell<f64>,
    log: RefCell<frame_log::FrameLog>,
    spent: RefCell<Vec<(&'static str, i64)>>,
}

impl Probe {
    fn open(&self, probe: &Script, cost: &Script, k: &Names) {
        self.fine.set(read(probe, &k.fine));
        self.interval.set(read(probe, &k.interval));
        self.recording.set(self.interval.get() > 0.0);
        self.on.set(
            self.recording.get()
                || read::<bool>(cost, &k.enabled)
                || read::<i64>(probe, &k.slow_tick_usec) > 0
                || alive::<Object>(probe, &k.timeline).is_some_and(|line| read(&line, &k.tracing)),
        );
    }

    /// The clock a run of laps starts from; 0 while the sub-spans are off.
    pub(super) fn lap_start(&self) -> i64 {
        if self.fine.get() { usec() } else { 0 }
    }

    /// Charges the time since `since` to the sub-span `section`; the clock for the next lap, 0 while they are off.
    pub(super) fn lap(&self, section: &'static str, since: i64) -> i64 {
        if since == 0 || !self.fine.get() {
            return 0;
        }
        let now = usec();
        self.spent.borrow_mut().push((section, now - since));
        now
    }

    /// Charges the time since `since` to `section`, while something reads it.
    pub(super) fn add(&self, section: &'static str, since: i64) {
        if self.on.get() {
            self.spent.borrow_mut().push((section, usec() - since));
        }
    }

    /// The reconciliations `net`'s predictor has run so far; None while nothing is recorded.
    pub(super) fn replays(&self, net: &Script, k: &Names) -> Option<i64> {
        if !self.recording.get() {
            return None;
        }
        Some(predictor(net, k)?.bind().replays())
    }

    /// Counts the ticks the reconciliation since `before` replayed, for `cl_perf`.
    pub(super) fn count_replay(
        &self,
        probe: &Script,
        net: &Script,
        before: Option<i64>,
        k: &Names,
    ) {
        let Some((before, predictor)) = before.zip(predictor(net, k)) else {
            return;
        };
        let (runs, ticks) = {
            let native = predictor.bind();
            (native.replays(), native.last_replay_ticks())
        };
        if runs != before {
            crate::fc_tick::probe::Probe::new(probe.clone()).count("replay_n", ticks.to_variant());
        }
    }

    fn close(&self, probe: &Script) {
        let spent = self.spent.take();
        if spent.is_empty() {
            return;
        }
        let mut probe = crate::fc_tick::probe::Probe::new(probe.clone());
        for (section, time) in spent {
            probe.add_spent(&StringName::from(section), time);
        }
    }
}

/// The native half of `net`'s predictor.
fn predictor(net: &Script, k: &Names) -> Option<Gd<crate::predict::GSSimPredictor>> {
    alive::<Object>(net, &k.predictor)?
        .get(&k._native)
        .try_to()
        .ok()
}

/// The scripts and constants the loop reads, handed over once by `fc_client.gd`.
pub(super) struct Parts {
    pub(super) probe: Script,
    pub(super) cost: Script,
    pub(super) budget: Script,
    pub(super) bots: Script,
    pub(super) bot_threads: Script,
    pub(super) bot_spacing: Script,
    pub(super) player: Script,
    pub(super) figure: Script,
    pub(super) shot_class: Script,
    pub(super) team_bodies: Script,
    pub(super) icons: Script,
    pub(super) sprite: Script,
    pub(super) vehicles: Script,
    pub(super) glow: Script,
    pub(super) glow_rules: Variant,
    pub(super) glow_state: Variant,
    pub(super) presentation: Script,
    pub(super) move_command: Script,
    pub(super) fire_command: Script,
    pub(super) tag_rules: Script,
    pub(super) weapon_ids: Script,
    pub(super) own_body_key: Variant,
    pub(super) own_body_default: Variant,
    pub(super) attach: StringName,
    pub(super) slots: Array<StringName>,
    pub(super) dash: StringName,
    pub(super) launch: StringName,
    pub(super) launch_props: StringName,
    pub(super) match_end: i64,
    pub(super) face_reach: f64,
    pub(super) glow_ready: bool,
}

impl Parts {
    fn from(given: &VarDictionary) -> Result<Self, String> {
        fn part<T: FromGodot>(given: &VarDictionary, key: &str) -> Result<T, String> {
            given
                .get(key)
                .and_then(|v| v.try_to_relaxed::<T>().ok())
                .ok_or_else(|| format!("GSSimFcClientLoop.setup: \"{key}\" is missing"))
        }
        let glow: Script = part(given, "glow")?;
        Ok(Self {
            probe: part(given, "probe")?,
            cost: part(given, "cost")?,
            budget: part(given, "budget")?,
            bots: part(given, "bots")?,
            bot_threads: part(given, "bot_threads")?,
            bot_spacing: part(given, "bot_spacing")?,
            player: part(given, "player")?,
            figure: part(given, "figure")?,
            shot_class: part(given, "shot_class")?,
            team_bodies: part(given, "team_bodies")?,
            icons: part(given, "icons")?,
            sprite: part(given, "sprite")?,
            vehicles: part(given, "vehicles")?,
            glow_rules: glow.get("TagRules"),
            glow_state: glow.get("PlayerState"),
            glow,
            presentation: part(given, "presentation")?,
            move_command: part(given, "move_command")?,
            fire_command: part(given, "fire_command")?,
            tag_rules: part(given, "tag_rules")?,
            weapon_ids: part(given, "weapon_ids")?,
            own_body_key: part(given, "own_body_key")?,
            own_body_default: part(given, "own_body_default")?,
            attach: part(given, "attach")?,
            slots: part(given, "slots")?,
            dash: part(given, "dash")?,
            launch: part(given, "launch")?,
            launch_props: part(given, "launch_props")?,
            match_end: part(given, "match_end")?,
            face_reach: part(given, "face_reach")?,
            glow_ready: part(given, "glow_ready")?,
        })
    }
}

/// One client's loop: its parts and what it keeps between frames.
pub(super) struct Inner {
    pub(super) k: Rc<Names>,
    pub(super) parts: Parts,
    pub(super) probe: Probe,
    /// Whether the client runs the game's own script; asked once.
    plain: Cell<Option<bool>>,
    /// When the last frame began.
    frame_at: Cell<i64>,
    /// Seconds since the last position report.
    reported: Cell<f64>,
    /// The game, footsteps node and roster generation the walkers were last kept for.
    walkers: Cell<(i64, i64, i64)>,
    /// Ticks left until the launch key's name is read again, and the action it was read for.
    launch_wait: Cell<i32>,
    launch_action: RefCell<StringName>,
    /// What the sides' bodies were last worked out from.
    sides: RefCell<Option<bodies::Sides>>,
    warm: warm::Warm,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcClientLoop {
    inner: Option<Rc<Inner>>,
}

#[godot_api]
impl GSSimFcClientLoop {
    /// `GSGameClient.busy_fn` for [param client], asked every frame: whether something other than the cover has the
    /// keyboard or the screen (the workbench, the attachments, the chat box, the console, a menu).
    #[func]
    fn input_busy(client: Gd<Object>) -> Callable {
        crate::calls::hit("GSSimFcClientLoop.input_busy");
        let id = client.instance_id();
        Callable::from_fn("fc_input_busy", move |_| {
            Gd::<Object>::try_from_instance_id(id).is_ok_and(|client| input::busy(&client))
        })
    }

    /// Takes the scripts and constants of [param parts] (`fc_client.gd` `_make_loop`). One that is missing is an error
    /// and the loop then does nothing.
    #[func]
    fn setup(&mut self, parts: VarDictionary) {
        crate::calls::hit("GSSimFcClientLoop.setup");
        match Parts::from(&parts) {
            Ok(parts) => {
                self.inner = Some(Rc::new(Inner {
                    k: NAMES.with(Rc::clone),
                    parts,
                    probe: Probe::default(),
                    plain: Cell::new(None),
                    frame_at: Cell::new(0),
                    reported: Cell::new(0.0),
                    walkers: Cell::new((0, 0, -1)),
                    launch_wait: Cell::new(0),
                    launch_action: RefCell::default(),
                    sides: RefCell::new(None),
                    warm: warm::Warm::default(),
                }));
            }
            Err(why) => {
                godot_error!("{why}");
            }
        }
    }

    /// The client's rendered frame.
    #[func(gd_self)]
    fn frame(this: Gd<Self>, client: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimFcClientLoop.frame");
        let inner = this.bind().inner.clone();
        if let Some(inner) = inner {
            inner.frame(&client, delta);
        }
    }

    /// The client's physics tick.
    #[func(gd_self)]
    fn step(this: Gd<Self>, client: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimFcClientLoop.step");
        let inner = this.bind().inner.clone();
        if let Some(inner) = inner {
            inner.tick(&client, delta);
        }
    }

    /// Draws the remote entities of [param bridge] (`FcNetBridge.draw_frame`); [param alpha] under 0 asks the clock.
    #[func(gd_self)]
    fn draw_frame(_this: Gd<Self>, bridge: Gd<Object>, alpha: f64) {
        crate::calls::hit("GSSimFcClientLoop.draw_frame");
        draw_net(&bridge, alpha, None, &NAMES.with(Rc::clone));
    }

    /// The presentation's own frame: the announcer's next line, one slice of a queued shot or bake, and the chat box
    /// fitted to a window that changed. [param announcer_script] names the lines' sounds.
    #[func(gd_self)]
    fn idle(_this: Gd<Self>, presentation: Gd<Object>, announcer_script: Gd<Object>) {
        crate::calls::hit("GSSimFcClientLoop.idle");
        frame::idle(&presentation, &announcer_script, &NAMES.with(Rc::clone));
    }

    /// One code per body (`FcPlayer.classify_crowd`) under [param player_script]'s LOD settings, empty without a judge.
    #[func(gd_self)]
    fn classify_crowd(
        _this: Gd<Self>,
        player_script: Gd<Object>,
        bodies: AnyArray,
        eye: Vector3,
        forward: Vector3,
        frustum: AnyArray,
    ) -> PackedInt32Array {
        crate::calls::hit("GSSimFcClientLoop.classify_crowd");
        let k = NAMES.with(Rc::clone);
        let planes: Array<Plane> = frustum
            .iter_shared()
            .filter_map(|p| p.try_to().ok())
            .collect();
        let mut script = player_script;
        let enabled = read(&script, &k.present_lod_enabled);
        bodies::judge(
            &mut script,
            &bodies.to_variant(),
            bodies::Eye { at: eye, forward },
            planes,
            enabled,
            &k,
        )
    }

    /// The tier distances' factor for [param players] in the game (`FcPlayer.lod_distance_scale`).
    #[func]
    fn lod_distance_scale(&self, player_script: Gd<Object>, players: i64) -> f64 {
        crate::calls::hit("GSSimFcClientLoop.lod_distance_scale");
        bodies::distance_scale(&player_script, players, &NAMES.with(Rc::clone))
    }
}

/// Draws the remote entities between snapshots and keeps the render tick they were drawn at, which the next command's
/// view lag is measured from.
pub(crate) fn draw_bridge(bridge: &Script, alpha: f64) {
    draw_net(bridge, alpha, None, &NAMES.with(Rc::clone));
}

pub(super) fn draw_net(bridge: &Script, alpha: f64, probe: Option<&Probe>, k: &Names) {
    let Some(mut net) = alive::<Object>(bridge, &k.net) else {
        return;
    };
    let Some(clock) = alive::<Object>(&net, &k.clock) else {
        return;
    };
    let mut bridge = bridge.clone();
    let alpha = if alpha < 0.0 {
        render_alpha(&clock, -1.0, -1.0)
    } else {
        alpha
    };
    let lap = probe.map_or(0, Probe::lap_start);
    crate::net_frame::flush_reconcile(&mut net);
    let lap = probe.map_or(0, |p| p.lap("i_recon", lap));
    crate::net_frame::interpolate_at(&mut net, alpha);
    let lap = probe.map_or(0, |p| p.lap("i_apply", lap));
    let interpolator = alive::<Object>(&net, &k.interpolator);
    let Some(interpolator) = interpolator.filter(|_| synced(&clock)) else {
        bridge.set(&k._drawn_tick, &(-1.0f64).to_variant());
        return;
    };
    let received = received(&clock);
    let drawn = if yes(&net, &k.is_server) {
        -1.0
    } else {
        received as f64 + alpha.clamp(-1.0, 2.0) + receive_slip(&clock, -1.0, -1.0)
            - number(&interpolator.clone().call(&k.delay_ticks, &[]))
    };
    let newest = match interpolator.get(&k._timeline).try_to::<PackedInt32Array>() {
        Ok(timeline) => timeline.as_slice().last().map_or(-1, |t| i64::from(*t)),
        Err(_) => -1,
    };
    bridge.set(&k._drawn_received, &received.to_variant());
    bridge.set(&k._drawn_tick, &drawn.to_variant());
    bridge.set(&k._drawn_newest, &newest.to_variant());
    let asked = alive::<Object>(&bridge, &k._feet_asked);
    if asked.is_none_or(|a| a.instance_id() != interpolator.instance_id()) {
        tell(&bridge, &k._bind_feet, &[]);
    }
    if let Some(probe) = probe {
        probe.lap("i_feet", lap);
    }
}

/// A number a script returned, whole or not.
pub(super) fn number(value: &Variant) -> f64 {
    value
        .try_to::<f64>()
        .or_else(|_| value.try_to::<i64>().map(|n| n as f64))
        .unwrap_or(0.0)
}
