//! game-zombie-zone's client frame (`ZzClient._process`): the survivors' figures, the camera rig and its motion, the
//! view arms and hands, water, daylight, spectating and the ending camera. Node builders stay in script
//! (`_make_*`), each called only when its node is missing.

use std::cell::Cell;
mod arms;
pub(crate) mod camera;
mod carry;
mod chest;
mod flight;
mod floor;
mod gear;
mod grips;
mod hands;
mod hazard;
pub(crate) mod hud;
mod hurt;
mod kit;
pub(crate) mod notices;
mod npc;
mod pins;
pub(crate) mod prompt;
mod sentry;
pub(crate) mod slide;

use godot::builtin::{AnyArray, AnyDictionary, EulerOrder};
use godot::classes::{Camera3D, Engine, Input, Node, Node3D, Time, input::MouseMode};
use godot::prelude::*;

use crate::any_dict::no_dict;
use crate::audio_ear;
use crate::gs_weapon::zee::aim as sight;

type Obj = Gd<Object>;

static HUD_AIM: crate::stock::Stock = crate::stock::Stock::new("zz_hud_aim.gd", &["set_spread"]);

/// `ZzHudAim.set_spread` with the cone and the crosshair scale of `arsenal`.
fn show_spread(hud: &mut Obj, arsenal: &Obj, fov: f64) {
    let spread = crate::script_answers::spread_now(arsenal);
    let scale = crate::script_answers::crosshair_scale(arsenal);
    if HUD_AIM.own(hud) != 0 || !HUD_AIM.extends(hud) {
        let args = [spread.to_variant(), fov.to_variant(), scale.to_variant()];
        hud.call("set_spread", &args);
        return;
    }
    let crosshair = obj(hud, "_crosshair").filter(|c| c.has_method("set_spread"));
    if let Some(mut crosshair) = crosshair {
        crosshair.set("gap_scale", &scale.clamp(0.1, 4.0).to_variant());
        crosshair.set("fov_degrees", &fov.clamp(10.0, 170.0).to_variant());
        crate::script_answers::open_crosshair(&mut crosshair, spread);
    }
}

fn obj(of: &Obj, name: &str) -> Option<Obj> {
    let v = of.get(name);
    v.try_to::<Option<Obj>>()
        .ok()
        .flatten()
        .filter(|o| o.is_instance_valid())
}
fn node3d(of: &Obj, name: &str) -> Option<Gd<Node3D>> {
    obj(of, name).and_then(|o| o.try_cast::<Node3D>().ok())
}
fn flag(of: &Obj, name: &str) -> bool {
    of.get(name).booleanize()
}
fn num(of: &Obj, name: &str) -> f64 {
    let v = of.get(name);
    v.try_to::<f64>()
        .unwrap_or_else(|_| v.try_to_relaxed::<i64>().unwrap_or_default() as f64)
}
fn int(of: &Obj, name: &str) -> i64 {
    of.get(name).try_to().unwrap_or_default()
}
fn vec3(of: &Obj, name: &str) -> Vector3 {
    of.get(name).try_to().unwrap_or_default()
}
fn asks(of: &mut Obj, method: &str) -> bool {
    of.call(method, &[]).booleanize()
}
fn real(v: Variant) -> f64 {
    v.try_to::<f64>()
        .unwrap_or_else(|_| v.try_to_relaxed::<i64>().unwrap_or_default() as f64)
}
fn move_toward(from: f64, to: f64, by: f64) -> f64 {
    if (to - from).abs() <= by {
        to
    } else {
        from + by.copysign(to - from)
    }
}
fn smooth01(x: f64) -> f64 {
    let t = x.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// What `ZzClient` passes once: its script constants and the statics it would otherwise ask each frame.
#[derive(Default)]
struct Setup {
    survivors_side: Variant,
    eye_down: f64,
    down_ease: f64,
    waist: i64,
    splat: Variant,
    defib_charge: Variant,
    possess_up: f64,
    possess_back: Variant,
    box_colour: Variant,
    air_mode: i64,
    first_person_mode: i64,
    freeze_cam_mode: i64,
    held_available: bool,
    shared_fit: bool,
    possession: Option<Obj>,
    scope_prefs: Option<Obj>,
    cost_now: Option<Callable>,
    cost_add: Option<Callable>,
    presenter: Option<Obj>,
    survivor_batch: Option<Obj>,
    tag_batch: Option<Obj>,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzFrame {
    s: Setup,
    /// The physics layout last asked for its "world" layer, and the answer.
    world: Cell<Option<(InstanceId, i64)>>,
}

#[godot_api]
impl GSSimZzFrame {
    #[func]
    fn setup(&mut self, d: AnyDictionary) {
        crate::calls::hit("GSSimZzFrame.setup");
        let v = |k: &str| d.get(k).unwrap_or_default();
        let o = |k: &str| v(k).try_to::<Option<Obj>>().ok().flatten();
        let i = |k: &str| v(k).try_to_relaxed::<i64>().unwrap_or_default();
        self.s = Setup {
            survivors_side: v("survivors_side"),
            eye_down: real(v("eye_down")),
            down_ease: real(v("down_ease")),
            waist: i("waist"),
            splat: v("splat"),
            defib_charge: v("defib_charge"),
            possess_up: real(v("possess_up")),
            possess_back: v("possess_back"),
            box_colour: v("box_colour"),
            air_mode: i("air_mode"),
            first_person_mode: i("first_person_mode"),
            freeze_cam_mode: i("freeze_cam_mode"),
            held_available: v("held_available").booleanize(),
            shared_fit: v("shared_fit").booleanize(),
            possession: o("possession"),
            scope_prefs: o("scope_prefs"),
            cost_now: v("cost_now").try_to().ok(),
            cost_add: v("cost_add").try_to().ok(),
            presenter: o("presenter"),
            survivor_batch: o("survivor_batch"),
            tag_batch: o("tag_batch"),
        };
    }

    /// One rendered frame of the client.
    #[func]
    pub(crate) fn process(&self, client: Gd<Node>, delta: f64) {
        crate::calls::hit("GSSimZzFrame.process");
        let mut c: Obj = client.clone().upcast();
        let game = obj(&c, "game");
        let player = obj(&c, "player");
        let spectating = crate::zz_asks::is_spectating(&c);

        if let Some(mut controls) = obj(&c, "_touch").and_then(|t| obj(&t, "controls")) {
            let busy = spectating
                || obj(&c, "_shop_menu").is_some_and(|m| flag(&m, "visible"))
                || obj(&c, "platform")
                    .is_some_and(|mut p| crate::game_frame::GSSimGameFrame::blocks(&mut p));
            controls.set("paused", &busy.to_variant());
            if let Some(mut fire) = obj(&controls, "autofire") {
                let automatic = obj(&c, "weapons")
                    .and_then(|w| obj(&w, "arsenal"))
                    .and_then(|a| crate::held_slot::current_def(&a).try_to::<Obj>().ok())
                    .is_none_or(|gun| matches!(int(&gun, "fire_mode"), 1 | 4));
                fire.set("automatic", &automatic.to_variant());
            }
        }

        let started = self.cost_start();
        self.survivors(&mut c, delta, spectating);
        self.cost_end("zz.client.survivors", started);
        // After the frame's poses, so the position the server just applied is the one judged.
        self.guard_placed(client.clone());
        if let Some(killcam) = obj(&c, "killcam").filter(|_| game.is_some()) {
            crate::zz_small_ticks::GSSimZzSmallTicks::killcam(killcam);
        }

        let (Some(camera), Some(player)) = (
            node3d(&c, "camera").and_then(|n| n.try_cast::<Camera3D>().ok()),
            player,
        ) else {
            return;
        };
        self.flashlights(&mut c, &camera, &player);
        let started = self.cost_start();
        if let Some(mut world) = obj(&c, "world_view") {
            #[cfg(all(feature = "zombie", feature = "figure"))]
            crate::zz::world_view::present(&mut world, delta, camera.get_global_position());
            #[cfg(not(all(feature = "zombie", feature = "figure")))]
            world.call("present", vslice![delta, camera.get_global_position()]);
        }
        self.cost_end("zz.client.world", started);
        self.daylight(&c, delta);
        self.water(&mut c, &camera, &player);
        self.aim(&mut c, camera.clone(), spectating);
        if self.spectator_camera(&mut c, camera.clone(), &player, delta, spectating) {
            self.effects(&mut c, &camera, delta);
            return;
        }
        self.own_view(&mut c, camera.clone(), player.clone(), delta);
        self.defib_hands(&mut c, &camera, &player, delta, spectating);
        self.box_hands(&mut c, &camera, &player, delta, spectating);
        let yaw = obj(&player, "controller")
            .and_then(|p| obj(&p, "state"))
            .map_or(0.0, |s| crate::fps_state::value::<f64>(&s, "yaw"));
        let punch: Vector2 = obj(&c, "weapons")
            .map(|w| crate::gs_weapon::aw_view::punch(&w))
            .unwrap_or_default();
        self.view_arms(
            &mut c,
            &camera,
            delta,
            (yaw.to_radians() + f64::from(punch.y).to_radians()) as f32,
        );
        self.present_prompt(&mut c);
        self.effects(&mut c, &camera, delta);
    }

    /// Whether the Aim key counts.
    #[func]
    pub(crate) fn aim_allowed(&self, client: Gd<Node>) -> bool {
        crate::calls::hit("GSSimZzFrame.aim_allowed");
        let mut c: Obj = client.upcast();
        let ours = flag(&c, "pointer_forced")
            || !c.get("_touch").is_nil()
            || Input::singleton().get_mouse_mode() == MouseMode::CAPTURED;
        if !ours || flag(&c, "third_person") || crate::zz_asks::is_spectating(&c) {
            return false;
        }
        if obj(&c, "_hit_flinch").is_some_and(|mut f| crate::hit_flinch::blocked(&mut f)) {
            return false;
        }
        let Some(mut player) = obj(&c, "player") else {
            return false;
        };
        if !crate::zz_survivor::is_alive(&player)
            || crate::zz_survivor::is_down(&player)
            || crate::zz_client_tick::held(&mut player)
        {
            return false;
        }
        !obj(&player, "controller").is_some_and(|k| {
            obj(&k, "state").is_some_and(|s| flag(&s, "sprinting"))
                && obj(&k, "tunables").is_some_and(|t| flag(&t, "sprint_blocks_aim"))
        })
    }

    /// Whether the own survivor stands inside the built map.
    #[func]
    fn is_placed(&self, client: Gd<Node>) -> bool {
        crate::calls::hit("GSSimZzFrame.is_placed");
        let c: Obj = client.upcast();
        if flag(&c, "_offline") {
            return true;
        }
        let (Some(player), Some(game)) = (node3d(&c, "player"), obj(&c, "game")) else {
            return false;
        };
        let Some(map) = obj(&game, "map") else {
            return false;
        };
        let at = player.get_global_position();
        if f64::from(at.y) <= crate::zz_asks::kill_height(&map) {
            return false;
        }
        let bounds: Aabb = map.get("_bounds").try_to().unwrap_or_default();
        bounds.size == Vector3::ZERO || bounds.grow(8.0).contains_point(at)
    }

    /// Whether the local survivor stands within reach of a trader, an open one with `only_open`.
    #[func]
    pub(crate) fn near_trader(&self, client: Gd<Node>, only_open: bool) -> bool {
        crate::calls::hit("GSSimZzFrame.near_trader");
        let c: Obj = client.upcast();
        let Some(player) = obj(&c, "player") else {
            return false;
        };
        let shop: VarDictionary = c.get("shop_state").try_to().unwrap_or_default();
        let is = |k: &str| shop.get(k).is_some_and(|v| v.booleanize());
        if !crate::zz_survivor::can_act(&player) || !is("menu") || (only_open && !is("open")) {
            return false;
        }
        let feet = crate::zz_survivor::feet(&player);
        let radius = shop.get("radius").map_or(3.5, real);
        let spots: VarArray = shop
            .get("at")
            .and_then(|v| v.try_to().ok())
            .unwrap_or_default();
        spots.iter_shared().any(|spot| {
            spot.try_to::<VarArray>().is_ok_and(|a| {
                a.len() == 3 && {
                    let n = |i: usize| a.get(i).map_or(0.0, real) as f32;
                    f64::from(feet.distance_to(Vector3::new(n(0), n(1), n(2)))) <= radius
                }
            })
        })
    }

    /// The main camera's field-of-view multiplier for `hands`, this machine's scope prefs given to them first.
    #[func]
    fn view_zoom(hands: Gd<Object>, prefs: Option<Gd<Object>>) -> f64 {
        crate::calls::hit("GSSimZzFrame.view_zoom");
        view_zoom_of(&mut hands.clone(), prefs)
    }

    /// Where the ending camera stands and looks: `point` seen from `focus`, circling it `orbit_deg` degrees.
    #[func]
    fn end_camera_pose(point: Vector3, focus: Vector3, orbit_deg: f64) -> Transform3D {
        crate::calls::hit("GSSimZzFrame.end_camera_pose");
        let mut offset = point - focus;
        if offset.length() < 1.5 {
            offset = Vector3::new(0.0, 1.0, 3.0);
        }
        let at = focus + offset.rotated(Vector3::UP, orbit_deg.to_radians() as f32);
        Transform3D::new(Basis::looking_at_ex(focus - at).done(), at)
    }

    #[func]
    fn effects_changed(mut client: Obj) {
        crate::calls::hit("GSSimZzFrame.effects_changed");
        let Some(mut boxes) = obj(&client, "game").and_then(|game| obj(&game, "boxes")) else {
            return;
        };
        let rows = crate::zz_rules_box::summary::summary(&mut boxes);
        if let Some(mut world) = obj(&client, "world_view") {
            if crate::zz_own::says_again(&world, &["set_effects"]) {
                world.call("set_effects", vslice![rows]);
            } else {
                let mut hard = 0;
                for row in rows
                    .iter_shared()
                    .filter_map(|v| v.try_to::<VarDictionary>().ok())
                {
                    if matches!(
                        row.at("id").stringify().to_string().as_str(),
                        "hard" | "angry"
                    ) {
                        hard += row.at("stacks").to::<i64>();
                    }
                }
                world.set("hard_stacks", &hard.to_variant());
            }
        }
        if let Some(mut hud) = obj(&client, "hud") {
            if crate::zz_own::says_again(&hud, &["set_effects"]) {
                hud.call("set_effects", vslice![rows]);
            } else {
                hud.set("_effect_rows", &rows.to_variant());
                hud.set(
                    "_effects_at",
                    &(Time::singleton().get_ticks_msec() as f64 / 1000.).to_variant(),
                );
                hud.set("_effects_sig", &0i64.to_variant());
            }
        }
    }

    #[func]
    fn flash_switch(_want: bool, mut client: Obj) {
        crate::calls::hit("GSSimZzFrame.flash_switch");
        client.set("_flash_ticks", &3i64.to_variant());
        client.set(
            "_flash_msec",
            &(Time::singleton().get_ticks_msec() as i64).to_variant(),
        );
    }

    /// Covers the view again when the server has the survivor outside the map this end has built.
    #[func]
    fn guard_placed(&self, client: Gd<Node>) {
        crate::calls::hit("GSSimZzFrame.guard_placed");
        let mut c: Obj = client.clone().upcast();
        if !client.is_inside_tree() || flag(&c, "_offline") {
            return;
        }
        if !obj(&c, "gate").is_some_and(|mut g| crate::zz_client_tick::gate_open(&mut g)) {
            return;
        }
        let Some(player) = obj(&c, "player") else {
            return;
        };
        if !obj(&c, "game").is_some_and(|g| obj(&g, "map").is_some()) {
            return;
        }
        if crate::zz_survivor::is_alive(&player) && !self.is_placed(client) {
            if c.has_method("_hold_for_placement") {
                c.call("_hold_for_placement", &[]);
            } else if let Some(mut gate) = obj(&c, "gate") {
                let placed = if crate::zz_own::says_again(&c, &["_is_placed"]) {
                    c.callable("_is_placed")
                } else {
                    let Some(frame) = obj(&c, "_frame") else {
                        return;
                    };
                    frame.callable("is_placed").bindv(&varray![&c])
                };
                gate.call(
                    "require",
                    vslice![StringName::from("placed"), placed, "Placing you"],
                );
            }
        }
    }

    /// The held arms' grip, size and whether the view model draws its own hands.
    #[func]
    fn held_hands(&self, client: Gd<Node>) {
        crate::calls::hit("GSSimZzFrame.held_hands");
        let mut c: Obj = client.upcast();
        let spectating = crate::zz_asks::is_spectating(&c);
        self.hands(&mut c, spectating);
    }
}

/// A scope drawn as a lens zooms in its own camera, so the main one stays at the hip's. Duck-typed: an older view
/// model has neither `resolve_scope_mode` nor `view_fov_scale`.
fn view_zoom_of(hands: &mut Obj, prefs: Option<Obj>) -> f64 {
    if let Some(prefs) = prefs {
        sight::apply_prefs(hands, &prefs);
    }
    sight::view_fov_scale(hands)
}

impl GSSimZzFrame {
    fn cost_start(&self) -> Variant {
        self.s
            .cost_now
            .as_ref()
            .filter(|f| f.is_valid())
            .map_or_else(Variant::nil, |f| f.call(&[]))
    }

    fn cost_end(&self, name: &str, started: Variant) {
        if let Some(add) = self.s.cost_add.as_ref().filter(|f| f.is_valid()) {
            add.call(&[StringName::from(name).to_variant(), started]);
        }
    }

    fn survivors(&self, c: &mut Obj, delta: f64, spectating: bool) {
        let game = obj(c, "game");
        let player = obj(c, "player");
        let watched = self.watched(c, spectating);
        let own_legs = own_legs(c);
        let mut net = obj(c, "net");
        let networked = net.as_ref().is_some_and(crate::net_frame::running);
        if let Some(net) = net.as_mut().filter(|_| networked) {
            crate::net_frame::interpolate_frame(net);
        }
        // Your own player is drawn at the clock's render alpha, not the engine's fraction.
        if let Some(mut controller) = player.as_ref().and_then(|p| obj(p, "controller")) {
            let clock = match &net {
                Some(n) if networked => n.get("clock"),
                _ => Variant::nil(),
            };
            controller.set("render_clock", &clock);
        }
        let (Some(mut game), Some(native)) = (game, self.s.presenter.clone()) else {
            return;
        };
        static GAME: crate::stock::Stock = crate::stock::Stock::new("zz_game.gd", &["side_colour"]);
        let colour = if GAME.extends(&game) && GAME.own(&game) == 0 {
            game.get("TEAM_COLOURS")
                .try_to::<Array<Color>>()
                .ok()
                .and_then(|colours| colours.get(0))
                .unwrap_or_default()
        } else {
            game.call("side_colour", std::slice::from_ref(&self.s.survivors_side))
                .try_to()
                .unwrap_or_default()
        };
        let camera = player
            .as_ref()
            .and_then(|p| p.clone().try_cast::<Node>().ok())
            .filter(|p| p.is_inside_tree())
            .and_then(|p| p.get_viewport())
            .and_then(|v| v.get_camera_3d());
        let batch = self.s.survivor_batch.clone();
        let tags = self.s.tag_batch.clone();
        let first_person = !flag(c, "third_person");
        if let (Ok(native), Ok(players)) = (
            native.try_cast::<crate::zz_present::GSSimZzPresent>(),
            game.get("players").try_to(),
        ) {
            native.bind().frame(
                players,
                player,
                first_person,
                delta,
                watched.try_to().unwrap_or_default(),
                own_legs,
                networked,
                colour,
                camera.is_some(),
                batch.to_variant(),
                tags.to_variant(),
            );
        }
        if let Some(mut tags) = tags {
            if let Ok(queue) = tags
                .clone()
                .try_cast::<crate::health_tag::GSSimHealthTagBatch>()
            {
                crate::health_tag::GSSimHealthTagBatch::flush(queue, camera, delta);
            } else {
                tags.call("flush", &[camera.to_variant(), delta.to_variant()]);
            }
        }
        if let Some(mut batch) = batch {
            #[cfg(feature = "figure")]
            if let Ok(queue) = batch
                .clone()
                .try_cast::<crate::figure_batch::GSSimFigureQueue>()
            {
                crate::figure_batch::GSSimFigureQueue::flush(queue);
                return;
            }
            batch.call("flush", &[]);
        }
    }

    /// The player watched through their own eyes, or nil.
    fn watched(&self, c: &Obj, spectating: bool) -> Variant {
        if !spectating {
            return Variant::nil();
        }
        let (Some(game), Some(player)) = (obj(c, "game"), obj(c, "player")) else {
            return Variant::nil();
        };
        let Some(spectate) = obj(&game, "spectate") else {
            return Variant::nil();
        };
        let (mode, watching) =
            crate::spectate_camera::host::watching(&spectate, &player.get("player_id").stringify());
        if mode != self.s.first_person_mode && mode != self.s.freeze_cam_mode {
            return Variant::nil();
        }
        game.get("players")
            .try_to::<AnyDictionary>()
            .ok()
            .and_then(|p| p.get(&StringName::from(&watching)))
            .unwrap_or_default()
    }

    fn flashlights(&self, c: &mut Obj, camera: &Gd<Camera3D>, player: &Obj) {
        if obj(c, "flash").is_none() {
            camera::flash(c, false);
        }
        let Some(mut flash) = obj(c, "flash").and_then(|n| n.try_cast::<Node>().ok()) else {
            return;
        };
        let under: Gd<Node> = camera.clone().upcast();
        if flash.get_parent().as_ref() != Some(&under) {
            flash
                .reparent_ex(&under)
                .keep_global_transform(false)
                .done();
        }
        if Time::singleton().get_ticks_msec() as i64 - int(c, "_flash_msec") > 400 {
            let on = flag(player, "flashlight") && crate::zz_survivor::is_alive(player);
            crate::flashlight::nodes::apply(&mut flash.upcast(), on, false);
        }
        if obj(c, "flash_crowd").is_none() {
            camera::flash(c, true);
        }
        let Some(mut crowd) = obj(c, "flash_crowd") else {
            return;
        };
        crowd.set("_viewer", &camera.get_global_position().to_variant());
        if let (Ok(onlookers), Some(game)) = (
            c.get("_onlookers")
                .try_to::<Gd<crate::zz_onlookers::GSSimZzOnlookers>>(),
            obj(c, "game"),
        ) {
            onlookers
                .bind()
                .beams(game.get("players").to(), Some(player.clone()), crowd);
        }
    }

    fn daylight(&self, c: &Obj, delta: f64) {
        let Some(mut game) = obj(c, "game") else {
            return;
        };
        let Some(mut map) = obj(&game, "map") else {
            return;
        };
        static GAME: crate::stock::Stock =
            crate::stock::Stock::new("zz_game.gd", &["survival_state"]);
        static SURVIVAL: crate::stock::Stock =
            crate::stock::Stock::new("zz_survival.gd", &["state"]);
        static WAVES: crate::stock::Stock =
            crate::stock::Stock::new("gs_npc_director_waves.gd", &["daylight"]);
        let state = |value: Variant| {
            value
                .try_to::<AnyDictionary>()
                .ok()
                .and_then(|h| h.get("daylight"))
                .map_or(0., real)
        };
        let wanted = if !GAME.extends(&game) || GAME.own(&game) != 0 {
            state(game.call("survival_state", &[]))
        } else if !flag(&game, "authoritative") {
            state(game.get("remote_survival"))
        } else if let Some(mut survival) = obj(&game, "survival") {
            if !SURVIVAL.extends(&survival) || SURVIVAL.own(&survival) != 0 {
                state(survival.call("state", &[]))
            } else if let Some(mut waves) = obj(&survival, "waves") {
                if !WAVES.extends(&waves) || WAVES.own(&waves) != 0 {
                    real(waves.call("daylight", &[]))
                } else {
                    crate::director_waves::GSSimDirectorWaves::daylight(waves)
                }
            } else {
                0.
            }
        } else {
            0.
        }
        .max(0.);
        let now = crate::zz_client_fx::map::daylight(&mut map);
        if (now - wanted).abs() < 1e-5 * now.abs().max(1.0) {
            return;
        }
        crate::zz_client_fx::map::set_daylight(&mut map, move_toward(now, wanted, delta * 0.35));
    }

    fn water(&self, c: &mut Obj, camera: &Gd<Camera3D>, player: &Obj) {
        let Some(game) = obj(c, "game") else { return };
        let Some(mut map) = obj(&game, "map") else {
            return;
        };
        static WATER: crate::stock::Stock =
            crate::stock::Stock::new("zz_water_rules.gd", &["is_on"]);
        let under = obj(&game, "water_rules").is_some_and(|mut rules| {
            if WATER.extends(&rules) && WATER.own(&rules) == 0 {
                num(&rules, "enabled") >= 0.5
            } else {
                asks(&mut rules, "is_on")
            }
        }) && obj(c, "_onlookers").is_some_and(|mut onlookers| {
            if onlookers
                .clone()
                .try_cast::<crate::zz_onlookers::GSSimZzOnlookers>()
                .is_ok()
            {
                crate::zz_onlookers::GSSimZzOnlookers::in_a_box(
                    map.get("water_boxes").to(),
                    camera.get_global_position(),
                )
            } else {
                onlookers
                    .call(
                        "in_a_box",
                        vslice![map.get("water_boxes"), camera.get_global_position()],
                    )
                    .booleanize()
            }
        });
        crate::zz_client_fx::map::underwater(&mut map, under);
        // The filter is added or taken off only as this changes.
        if under != (int(c, "_muffler_slot") >= 0) {
            hud::muffle(c, under);
        }
        let level = int(player, "water_level");
        let swimming = level >= self.s.waist;
        if swimming != (int(c, "_last_water_level") >= self.s.waist)
            && let (Some(mut audio), Ok(body)) =
                (obj(c, "audio"), player.clone().try_cast::<Node3D>())
        {
            crate::zz_music::cues::at(
                &mut audio,
                &self.s.splat.to(),
                body.get_global_position(),
                0.7,
            );
        }
        c.set("_last_water_level", &level.to_variant());
    }

    fn aim(&self, c: &mut Obj, mut camera: Gd<Camera3D>, spectating: bool) {
        let mut hands = obj(c, "view_model");
        if let Some(hands) = hands.as_mut() {
            let on = flag(c, "_aiming") && self.aim_allowed(c.clone().cast::<Node>());
            sight::aim_input(hands, on);
        }
        let mut zoom = 1.0;
        let mut view_zoom = 1.0;
        if let Some(hands) = hands.as_mut().filter(|_| !spectating) {
            zoom = sight::aim_fov_scale(hands);
            view_zoom = view_zoom_of(hands, self.s.scope_prefs.clone());
        }
        camera.set_fov((num(c, "base_fov") * view_zoom + num(c, "_motion_fov")) as f32);
        if let Some(mut sampler) = obj(c, "_sampler") {
            sampler.set("look_scale", &zoom.to_variant());
        }
        if let Some(mut sampler) = obj(c, "player").and_then(|p| obj(&p, "sampler")) {
            sampler.set("look_scale", &zoom.to_variant());
        }
        if let Some(mut hud) = obj(c, "hud") {
            hud::follow(&mut hud, hands, &camera);
            if let Some(arsenal) = obj(c, "weapons").and_then(|w| obj(&w, "arsenal")) {
                show_spread(&mut hud, &arsenal, f64::from(camera.get_fov()));
            }
        }
    }

    /// The camera taken off the survivor: under the client, and its arm dropped.
    fn free_camera(c: &mut Obj, camera: &Gd<Camera3D>) {
        let mut root: Gd<Node> = c.clone().cast();
        if camera.get_parent().as_ref() == Some(&root) {
            return;
        }
        let mut camera = camera.clone();
        if let Some(mut parent) = camera.get_parent() {
            parent.remove_child(&camera);
        }
        root.add_child(&camera);
        camera.set_current(true);
        if let Some(mut arm) = node3d(c, "_arm") {
            arm.queue_free();
            c.set("_arm", &Variant::nil());
        }
    }

    fn spectator_camera(
        &self,
        c: &mut Obj,
        mut camera: Gd<Camera3D>,
        player: &Obj,
        delta: f64,
        spectating: bool,
    ) -> bool {
        if self.possessed_camera(c, camera.clone(), player) {
            return true;
        }
        let root: Gd<Node> = c.clone().cast();
        if !spectating {
            if camera.get_parent().as_ref() == Some(&root) {
                camera::place(c);
            }
            if let Some(mut hud) = obj(c, "hud") {
                crate::health_tag::watching(&mut hud, GString::from(""));
            }
            return false;
        }
        Self::free_camera(c, &camera);
        if let Some(mut model) = obj(c, "view_model") {
            model.set("visible", &false.to_variant());
        }
        let Some(game) = obj(c, "game") else {
            return true;
        };
        let Some(spectate) = obj(&game, "spectate") else {
            return true;
        };
        if let Some(mut manager) = obj(&spectate, "manager")
            && manager.get("camera_world").is_nil()
        {
            let world = camera.get_world_3d();
            manager.set("camera_world", &world.to_variant());
            let mask = crate::zz_asks::world_mask(&game);
            manager.set("camera_mask", &mask.to_variant());
        }
        let id = player.get("player_id").stringify();
        let at = crate::spectate_camera::host::camera(&spectate, id.clone());
        let (_, target) = crate::spectate_camera::host::watching(&spectate, &id);
        if at != Transform3D::IDENTITY {
            camera.set_global_transform(at);
            let mut focus = at.origin - at.basis.col_c() * 3.0;
            if !target.is_empty() {
                let who = game
                    .get("players")
                    .try_to::<AnyDictionary>()
                    .ok()
                    .and_then(|p| p.get(&StringName::from(&target)))
                    .and_then(|w| w.try_to::<Obj>().ok())
                    .filter(|w| w.is_instance_valid() && w.has_method("eye_position"));
                if let Some((_, eye)) = who.and_then(|who| crate::zz_survivor::stand(&who)) {
                    focus = eye;
                }
            }
            self.end_camera(c, camera.clone(), delta, focus);
        }
        if let Some(mut hud) = obj(c, "hud") {
            static HOST: crate::stock::Stock =
                crate::stock::Stock::new("zz_spectate.gd", &["line_for"]);
            let line = if HOST.own(&spectate) != 0 {
                spectate.clone().call("line_for", vslice![id]).stringify()
            } else {
                crate::spectate_camera::host::line(&spectate, &id)
            };
            crate::health_tag::watching(&mut hud, line);
        }
        true
    }

    fn possessed_camera(&self, c: &mut Obj, mut camera: Gd<Camera3D>, player: &Obj) -> bool {
        let net_id = int(c, "_possessed_net_id");
        if net_id == 0 {
            return false;
        }
        let Some(mut bridge) = obj(c, "bridge") else {
            return false;
        };
        let body = crate::zz_asks::dict(&bridge, "_zombie_mirrors")
            .get(&net_id.to_variant())
            .and_then(|mirror| crate::zz_tick::as_obj(&mirror))
            .and_then(|mirror| node3d(&mirror, "body"));
        let Some(body) = body else { return false };
        Self::free_camera(c, &camera);
        if let Some(mut model) = obj(c, "view_model") {
            model.set("visible", &false.to_variant());
        }
        let (Some(state), Some(game)) = (
            obj(player, "controller").and_then(|p| obj(&p, "state")),
            obj(c, "game"),
        ) else {
            return true;
        };
        let look = Basis::from_euler(
            EulerOrder::YXZ,
            Vector3::new(
                num(&state, "pitch").to_radians() as f32,
                crate::fps_state::value::<f64>(&state, "yaw").to_radians() as f32,
                0.0,
            ),
        );
        let focus = body.get_global_position() + Vector3::new(0.0, self.s.possess_up as f32, 0.0);
        let mut exclude = Array::<Rid>::new();
        exclude.push(
            player
                .clone()
                .call("get_rid", &[])
                .try_to()
                .unwrap_or(Rid::Invalid),
        );
        let mask = crate::zz_asks::world_mask(&game);
        if self.s.possession.is_some() {
            let back = crate::game_frame::float(&self.s.possess_back);
            let at = crate::zz_holds::camera_at(&camera, mask, focus, look, back, &exclude);
            camera.set_global_transform(at);
        }
        if let Some(mut hud) = obj(c, "hud") {
            crate::health_tag::watching(&mut hud, GString::from("You are a zombie"));
        }
        true
    }

    /// The survivor's own eyes: punch, the drop to the floor, the motion cues and the ending camera.
    fn own_view(&self, c: &mut Obj, camera: Gd<Camera3D>, mut player: Obj, delta: f64) {
        let Some(controller) = obj(&player, "controller") else {
            return;
        };
        let Some(state) = obj(&controller, "state") else {
            return;
        };
        let mut pitch = num(&state, "pitch").to_radians();
        let mut yaw = crate::fps_state::value::<f64>(&state, "yaw").to_radians();
        let mut rig = node3d(c, "_arm").unwrap_or_else(|| camera.clone().upcast());
        let mut weapons = obj(c, "weapons");
        if let Some(w) = weapons.as_mut() {
            let punch = crate::gs_weapon::aw_view::punch(&w);
            pitch += f64::from(punch.x).to_radians();
            yaw += f64::from(punch.y).to_radians();
        }
        // Down, the view tips over a little and drops to the floor; standing, the motion cues roll, tip and dip it.
        let drawn = crate::player_controller::controller_draw::render_state(controller)
            .try_to::<Obj>()
            .unwrap_or_else(|_| state.clone());
        let is_down = crate::zz_survivor::is_down(&player);
        let eased = move_toward(
            num(c, "_down_eased"),
            f64::from(u8::from(is_down)),
            delta / self.s.down_ease,
        );
        c.set("_down_eased", &eased.to_variant());
        let down = smooth01(eased);

        let third = flag(c, "third_person");
        let mut cue = Vector3::ZERO;
        let mut fov = 0.0;
        if let Some(motion) = obj(c, "_motion") {
            let snap = third || is_down || crate::zz_client_tick::held(&mut player);
            (cue, fov) =
                crate::player_controller::view_motion::camera(motion, drawn.clone(), delta, snap);
        }
        c.set("_motion_fov", &fov.to_variant());
        rig.set_rotation(Vector3::new(
            (pitch + f64::from(cue.y)) as f32,
            yaw as f32,
            (12.0_f64.to_radians() * down + f64::from(cue.x)) as f32,
        ));
        // Follows the crouch: the height taken when the camera was placed is the standing one.
        let eye = crate::zz_survivor::stand(&player).map_or(Vector3::ZERO, |s| s.1);
        let at = crate::fps_state::value::<Vector3>(&state, "position");
        let height = f64::from(eye.y - at.y);
        c.set("_rig_height", &height.to_variant());
        let drawn_at = vec3(&drawn, "position");
        let lift = height + (self.s.eye_down - height) * down + f64::from(cue.z);
        rig.set_global_position(drawn_at + Vector3::new(0.0, lift as f32, 0.0));
        self.end_camera(
            c,
            camera,
            delta,
            drawn_at + Vector3::new(0.0, height as f32, 0.0),
        );

        if let Some(w) = weapons {
            let v = crate::fps_state::value::<Vector3>(&state, "velocity");
            let speed = f64::from(Vector2::new(v.x, v.z).length());
            let look = Vector2::new(
                crate::fps_state::value::<f64>(&state, "yaw") as f32,
                num(&state, "pitch") as f32,
            );
            crate::gs_weapon::aw_view::drive_rig(
                w,
                look,
                speed,
                crate::fps_state::value::<i64>(&state, "mode") != self.s.air_mode,
                crate::fps_state::value::<f64>(&state, "crouch_fraction") > 0.5,
                f64::NAN,
            );
        }
        if let Some(mut model) = obj(c, "view_model") {
            let shown =
                !third && !crate::zz_client_tick::held(&mut player) && num(c, "_end_weight") < 0.3;
            model.set("visible", &shown.to_variant());
        }
    }

    /// Glides the view to the ending camera and back; a map without a point never gets here.
    fn end_camera(&self, c: &mut Obj, mut camera: Gd<Camera3D>, delta: f64, focus: Vector3) {
        let active = flag(c, "_end_active");
        let mut weight = num(c, "_end_weight");
        if !active && weight <= 0.0 {
            return;
        }
        let Some(game) = obj(c, "game") else { return };
        let Some(mut rules) = obj(&game, "end_camera_rules") else {
            return;
        };
        let real_delta = delta / Engine::singleton().get_time_scale().max(0.01);
        let glide = num(&rules, "blend").max(0.05);
        let elapsed = num(c, "_end_elapsed") + real_delta;
        let left = num(c, "_end_left") - real_delta;
        static END: crate::stock::Stock =
            crate::stock::Stock::new("zz_end_camera_rules.gd", &["is_on"]);
        let going = active
            && left > 0.0
            && if END.extends(&rules) && END.own(&rules) == 0 {
                num(&rules, "enabled") >= 0.5
            } else {
                asks(&mut rules, "is_on")
            };
        weight = move_toward(weight, f64::from(u8::from(going)), real_delta / glide);
        c.set("_end_elapsed", &elapsed.to_variant());
        c.set("_end_left", &left.to_variant());
        c.set("_end_weight", &weight.to_variant());
        if !going {
            c.set("_end_active", &false.to_variant());
        }
        if weight <= 0.0 {
            return;
        }
        let orbit = num(&rules, "orbit") * elapsed;
        let pose = Self::end_camera_pose(vec3(c, "_end_point"), focus, orbit);
        let now = camera.get_global_transform();
        camera.set_global_transform(now.interpolate_with(&pose, smooth01(weight) as f32));
    }

    fn defib_hands(
        &self,
        c: &mut Obj,
        camera: &Gd<Camera3D>,
        player: &Obj,
        delta: f64,
        spectating: bool,
    ) {
        let under: Gd<Node> = camera.clone().upcast();
        if !node3d(c, "defib_hands").is_some_and(|h| h.get_parent().as_ref() == Some(&under)) {
            camera::hands(c, true);
        }
        let Some(mut hands) = node3d(c, "defib_hands") else {
            return;
        };
        let out = player.get("using").stringify() == "defib"
            && crate::zz_survivor::is_alive(player)
            && !flag(c, "third_person")
            && !spectating;
        hands::defib(&mut hands, out, num(player, "use_fraction"), delta);
        let audio = obj(c, "audio");
        if audio.is_some() && out && !flag(c, "_defib_sound") {
            notices::play(c, "defib_charge");
        }
        c.set("_defib_sound", &out.to_variant());
        let (Some(mut onlookers), Some(game)) = (obj(c, "_onlookers"), obj(c, "game")) else {
            return;
        };
        let range = obj(&game, "config").map_or_else(Variant::nil, |k| k.get("defib_hear_range"));
        let feet = if let Ok(mut native) = onlookers
            .clone()
            .try_cast::<crate::zz_onlookers::GSSimZzOnlookers>()
        {
            native
                .bind_mut()
                .charges(game.get("players").to(), player.clone(), real(range))
                .to_variant()
        } else {
            onlookers.call("charges", vslice![game.get("players"), *player, range])
        };
        let Some(mut audio) = audio else { return };
        for at in feet
            .try_to::<PackedVector3Array>()
            .unwrap_or_default()
            .as_slice()
        {
            crate::zz_music::defib(&mut audio, &self.s.defib_charge.to(), *at + Vector3::UP);
        }
    }

    fn box_hands(
        &self,
        c: &mut Obj,
        camera: &Gd<Camera3D>,
        player: &Obj,
        delta: f64,
        spectating: bool,
    ) {
        let under: Gd<Node> = camera.clone().upcast();
        if !node3d(c, "box_hands").is_some_and(|h| h.get_parent().as_ref() == Some(&under)) {
            camera::hands(c, false);
        }
        let Some(mut hands) = node3d(c, "box_hands") else {
            return;
        };
        let out = flag(player, "box_out")
            && int(player, "carried_count") > 0
            && crate::zz_survivor::is_alive(player)
            && !flag(c, "third_person")
            && !crate::zz_survivor::is_down(player)
            && !spectating;
        let use_part = if out && player.get("using").stringify() == "deploy" {
            num(player, "use_fraction")
        } else {
            0.0
        };
        let index = int(player, "carried_index");
        let colour = c
            .get("_box_order")
            .try_to::<AnyArray>()
            .ok()
            .filter(|order| index > 0 && index as usize <= order.len())
            .and_then(|order| order.get(index as usize - 1))
            .and_then(|id| {
                c.get("_box_colours")
                    .try_to::<AnyDictionary>()
                    .ok()
                    .and_then(|d| d.get(&id))
            })
            .unwrap_or_else(|| self.s.box_colour.clone());
        hands::crate_pose(&mut hands, out, use_part, colour, delta);
    }

    fn view_arms(&self, c: &mut Obj, camera: &Gd<Camera3D>, delta: f64, yaw: f32) {
        if node3d(c, "view_arms").is_none() {
            arms::make(c, self.s.shared_fit);
        }
        let (Some(mut arms), Some(mut pivot), Some(mut player)) = (
            node3d(c, "view_arms"),
            node3d(c, "_arms_yaw"),
            obj(c, "player"),
        ) else {
            return;
        };
        // Holding a weapon the arms follow the look's pitch too: the gun they grip is under the camera.
        let pitch = if flag(c, "_held_on") {
            camera.get_global_rotation().x
        } else {
            0.0
        };
        pivot.set_global_rotation(Vector3::new(pitch, yaw, 0.0));
        let spectating = crate::zz_asks::is_spectating(&c);
        // The empty crawling hands only while crawling with the gun put away.
        let on = crate::zz_turn::holstered(&mut player)
            && crate::zz_survivor::is_alive(&player)
            && !flag(c, "third_person")
            && !spectating
            && num(c, "_end_weight") < 0.3;
        if on != flag(c, "_arms_downed") {
            c.set("_arms_downed", &on.to_variant());
            #[cfg(feature = "arms")]
            if !crate::zz_own::says_again(&arms.clone().upcast(), &["set_downed"]) {
                arms.set("_downed", &on.to_variant());
                crate::arms_tick::mode(&mut arms);
            } else {
                arms.call("set_downed", vslice![on]);
            }
            #[cfg(not(feature = "arms"))]
            arms.call("set_downed", &[on.to_variant()]);
        }
        pivot.set_visible(on || flag(c, "_held_on"));
        self.hands(c, spectating);
        let velocity = obj(&player, "controller")
            .and_then(|k| obj(&k, "state"))
            .map_or(Vector3::ZERO, |s| {
                crate::fps_state::value::<Vector3>(&s, "velocity")
            });
        let speed = f64::from(Vector2::new(velocity.x, velocity.z).length());
        #[cfg(feature = "arms")]
        crate::arms_tick::pose(&mut arms, speed, delta);
        #[cfg(not(feature = "arms"))]
        arms.call("tick", &[speed.to_variant(), delta.to_variant()]);
    }

    fn hands(&self, c: &mut Obj, spectating: bool) {
        let opted = flag(c, "cl_viewarms_held") && self.s.held_available;
        let mut model = obj(c, "view_model");
        if let Some(model) = model.as_mut() {
            model.set("show_arms", &(!opted).to_variant());
        }
        let grip = c.get("_held_grip");
        let want = opted
            && !grip.is_nil()
            && obj(c, "player").is_some_and(|p| crate::zz_survivor::is_alive(&p))
            && !flag(c, "third_person")
            && !spectating
            && num(c, "_end_weight") < 0.3
            && model.as_mut().is_none_or(|m| {
                // A scope puts the view model's gun and hands away; the held arms go with them.
                flag(m, "visible")
                    && !(sight::is_scoped(m)
                        || sight::scope_picture_up(m)
                        || sight::arms_hidden_by_scope(m))
            });
        if want != flag(c, "_held_on") {
            c.set("_held_on", &want.to_variant());
            if !want {
                c.set("_held_grip", &Variant::nil());
            }
        }
        let Some(mut arms) = node3d(c, "view_arms") else {
            return;
        };
        let grip = if want { grip } else { Variant::nil() };
        #[cfg(feature = "arms")]
        crate::arms_tick::set_held(&mut arms, grip);
        #[cfg(not(feature = "arms"))]
        arms.call("set_held", &[grip]);
        // The gun sits and shrinks to the arms as Fatal Contact's does.
        if want && self.s.shared_fit {
            let (Some(mut script), Some(model)) = (obj(c, "_held_arms_script"), model.as_mut())
            else {
                return;
            };
            size_model(
                &mut script,
                &arms.clone().upcast(),
                model,
                c.get("_held_pose"),
            );
        }
    }

    fn effects(&self, c: &mut Obj, camera: &Gd<Camera3D>, delta: f64) {
        let game = obj(c, "game");
        let at = camera.get_global_position();
        if let (Some(mut audio), Some(game)) = (obj(c, "audio"), game.as_ref()) {
            audio_ear::listen(&audio, at);
            crate::zz_music::advance(&mut audio, delta);
            if let Ok(players) = game.get("players").try_to::<AnyDictionary>() {
                audio_ear::walkers(&audio, &players.values_array(), no_dict);
            }
            if let Some(physics) = obj(game, "physics") {
                let space = camera
                    .clone()
                    .get_world_3d()
                    .and_then(|w| w.get_direct_space_state());
                let mask = self.world_mask(physics);
                if let Some(director) = obj(&audio, "ambient") {
                    audio_ear::follow_roof(&director, delta, at, &space, mask);
                }
                if let Some(shots) = obj(&audio, "shots") {
                    audio_ear::enclosure_of(&shots, delta, at, &space);
                }
            }
        }
        if let Some(mut effects) = game.as_ref().and_then(|g| obj(g, "effects")) {
            effects.set("viewer_position", &at.to_variant());
            crate::gs_fx::manager_frame(&effects, delta);
        }
        if let Some(blood) = obj(c, "blood") {
            crate::gs_fx::blood_frame(&blood, delta);
        }
    }

    /// The layout's "world" layer, asked once per layout.
    fn world_mask(&self, mut physics: Obj) -> i64 {
        let id = physics.instance_id();
        if let Some((of, mask)) = self.world.get()
            && of == id
        {
            return mask;
        }
        let mask = if crate::zz_own::says_again(&physics, &["layer_mask"]) {
            physics
                .call("layer_mask", vslice![StringName::from("world")])
                .to()
        } else {
            crate::zz_asks::layer_mask(&physics, "world")
        };
        self.world.set(Some((id, mask)));
        mask
    }
}

fn own_legs(client: &mut Obj) -> bool {
    static CLIENT: crate::stock::Stock = crate::stock::Stock::new("zz_client.gd", &["_own_legs"]);
    if !CLIENT.extends(client) || CLIENT.own(client) != 0 {
        return client.call("_own_legs", &[]).booleanize();
    }
    let Some(settings) = obj(client, "settings").and_then(|v| obj(&v, "settings")) else {
        return false;
    };
    let Some(body) = crate::zz_tick::global("GSOwnBodySetting") else {
        return false;
    };
    crate::settings::read(
        &settings,
        &body.get("KEY").to(),
        body.get("DEFAULT"),
        "get_bool",
    )
    .booleanize()
}

fn size_model(script: &mut Obj, rig: &Obj, model: &mut Obj, pose: Variant) {
    static MODEL: crate::stock::Stock =
        crate::stock::Stock::new("zee_view_model_hands.gd", &["aim_fraction"]);
    let aim = if MODEL.extends(model) && MODEL.own(model) == 0 {
        num(model, "_aim_fraction")
    } else {
        real(model.call("aim_fraction", &[]))
    };
    let own = script
        .clone()
        .try_cast::<godot::classes::Script>()
        .ok()
        .is_some_and(|script| {
            script
                .get_path()
                .to_string()
                .ends_with("/gs_held_view_arms.gd")
        });
    if !own || !MODEL.extends(model) {
        script.call(
            "size_model",
            &[rig.to_variant(), model.to_variant(), aim.to_variant(), pose],
        );
        return;
    }
    let t = aim.clamp(0.0, 1.0);
    let setback = if flag(rig, "real_hands") { 0.06 } else { 0.0 };
    let aimed = if pose.to_string() == "pistol" {
        0.28
    } else {
        0.0
    };
    model.set("hands_scale", &rig.get("held_scale"));
    model.set(
        "hands_min_distance",
        &(0.36 + (aimed - 0.36) * t + setback).to_variant(),
    );
    model.set("hands_min_depth", &(0.28 - 0.18 * t + setback).to_variant());
    model.set("hands_depth_comp", &0.0f64.to_variant());
}
