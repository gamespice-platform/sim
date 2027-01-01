//! `GSSimPlaylotFrame`: the drawn frame of a Playlot client (`playlot_client_fx.gd`). Reads the client's parts once and
//! runs the frame's steps in order. The steps a game or a module may replace stay methods of the client.

use godot::classes::{Camera3D, Input};
use godot::global::Key;
use godot::prelude::*;

use super::object;
use super::view::GSSimPlaylotView;
use crate::names::{alive, held, names, read, read_dict, write};
use crate::stock::Stock;

/// The field of view a player who never changed the setting has.
const FIELD_OF_VIEW: i64 = 100;

names!(Keys {
    _aiming,
    _drawn_view,
    _fit_selection_box,
    _multi_present,
    _multi_tick,
    _present_tool_beam,
    _present_view_arms,
    _sampler,
    _touch,
    _was_driving,
    aim_input,
    camera,
    controller,
    downed,
    field_of_view,
    fx,
    hud,
    layout,
    look_scale,
    mask_of,
    net,
    notice,
    physics,
    platform,
    player,
    player_stack,
    players,
    playlot,
    presentation,
    roof,
    sampler,
    settings,
    shot_fx,
    shot_roof,
    slide_sounds,
    speed,
    state,
    steps,
    surf_rules,
    toy_view,
    visible,
    world,
    zee_rig,
    zee_view,
});

/// The view's steps a game or a module may replace. A stock client's run in [`GSSimPlaylotView`] without the script.
static CLIENT: Stock = Stock::new(
    "playlot_client.gd",
    &[
        "_multi_tick",
        "_multi_present",
        "_fit_selection_box",
        "_present_tool_beam",
        "_present_view_arms",
    ],
);
const MULTI_TICK: u32 = 1;
const MULTI_PRESENT: u32 = 1 << 1;
const SELECTION_BOX: u32 = 1 << 2;
const TOOL_BEAM: u32 = 1 << 3;
const VIEW_ARMS: u32 = 1 << 4;

/// The client's view when its own class leaves `step` alone.
fn stock(k: &Keys, client: &Gd<Object>, step: u32) -> Option<Gd<GSSimPlaylotView>> {
    if CLIENT.own(client) & step == 0 {
        held(client, &k._drawn_view)
    } else {
        None
    }
}

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// The client's own drawn frame.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPlaylotFrame {}

#[godot_api]
impl GSSimPlaylotFrame {
    /// One drawn frame of [param client], a `PlaylotClient`.
    #[func]
    pub(crate) fn run(&self, client: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimPlaylotFrame.run");
        KEYS.with(|k| frame(k, client, delta));
    }

    /// Sound and effects of a [param presentation] drawn without a client, a tool's or a suite's.
    #[func]
    fn present(
        &self,
        mut presentation: Gd<Object>,
        delta: f64,
        eye: Vector3,
        forward: Vector3,
    ) {
        crate::calls::hit("GSSimPlaylotFrame.present");
        heard_and_seen(&mut presentation, delta, eye, forward);
    }

    /// Whether the chat box or the console of [param presentation] owns the keyboard.
    #[func]
    fn typing(&self, presentation: Gd<Object>) -> bool {
        crate::calls::hit("GSSimPlaylotFrame.typing");
        crate::input_gates::busy(&presentation)
    }
}

/// The camera while it is in the scene. One whose parent was freed is live but out of it, and writing its transform
/// errors every frame.
fn lens(k: &Keys, client: &Gd<Object>) -> Option<Gd<Camera3D>> {
    alive::<Camera3D>(client, &k.camera).filter(|camera| camera.is_inside_tree())
}

fn frame(k: &Keys, mut client: Gd<Object>, delta: f64) {
    let driving = super::client::driving(&client);
    if read::<bool>(&client, &k._was_driving) && !driving {
        pointer_let_go(k, &mut client);
    }
    write(&mut client, &k._was_driving, driving);
    if let Some(view) = stock(k, &client, MULTI_TICK) {
        view.bind().multi_tick(client.clone(), delta);
    } else {
        client.call(&k._multi_tick, &[delta.to_variant()]);
    }
    if let Some(view) = stock(k, &client, MULTI_PRESENT) {
        view.bind().multi_present(client.clone(), delta);
    } else {
        client.call(&k._multi_present, &[]);
    }
    if let Some(touch) = held::<Object>(&client, &k._touch) {
        let busy = super::client::menu(&client) || super::input::busy(&client);
        if let Some(mut controls) = super::child(&touch, "controls") {
            controls.set("paused", &busy.to_variant());
        }
    }
    if let Some(mut presentation) = held::<Object>(&client, &k.presentation) {
        effects(k, &mut client, &mut presentation, delta);
    }
    pose(&client);
    super::picture::splashes(&mut client);
    if let Some(view) = stock(k, &client, SELECTION_BOX) {
        view.bind().selection_box(client.clone());
    } else {
        client.call(&k._fit_selection_box, &[]);
    }
    // After the interpolation, so a remote player's marker is placed where this frame draws them.
    beacons(&client, delta);
    super::picture::lights(&mut client);
    let Some(player) = alive::<Node>(&client, &k.player) else {
        return;
    };
    if let Some(camera) = lens(k, &client)
        && player.is_inside_tree()
    {
        let mut player = player.upcast::<Object>();
        eyes(k, &mut client, &mut player, &camera, driving, delta);
    }
}

/// The button's release goes to whatever took the pointer, so the aim is let go. Freed with nothing open and Escape
/// held is the platform's first Escape.
fn pointer_let_go(k: &Keys, client: &mut Gd<Object>) {
    write(client, &k._aiming, false);
    if let Some(mut hud) = alive::<Object>(client, &k.hud)
        && !super::client::menu(client)
        && Input::singleton().is_physical_key_pressed(Key::ESCAPE)
    {
        let text = "Click to play. Escape again for the menu.";
        hud.call(&k.notice, &[text.to_variant()]);
    }
}

/// Sound and effects, once a frame from where the camera is: they do not tick themselves.
fn effects(k: &Keys, client: &mut Gd<Object>, presentation: &mut Gd<Object>, delta: f64) {
    let (eye, forward) = lens(k, client).map_or((Vector3::ZERO, Vector3::FORWARD), |camera| {
        let at = camera.get_global_transform();
        (at.origin, -at.basis.col_c())
    });
    if let Some(slides) = held::<Object>(client, &k.platform)
        .and_then(|platform| held::<Object>(&platform, &k.slide_sounds))
        && let Some(mut steps) = held::<Object>(presentation, &k.steps)
    {
        steps.set(&k.surf_rules, &slides.get(&k.surf_rules));
    }
    heard_and_seen(presentation, delta, eye, forward);
    if let Some(game) = alive::<Object>(client, &k.playlot) {
        let bodies = read_dict(&game, &k.players).values_array();
        crate::audio_ear::walkers(presentation, &bodies, crate::any_dict::no_dict);
        roof(k, client, &game, presentation, eye, delta);
    }
    if let Some(view) = stock(k, client, TOOL_BEAM) {
        view.bind().tool_beam(client.clone(), eye, forward);
    } else {
        let with = [eye.to_variant(), forward.to_variant()];
        client.call(&k._present_tool_beam, &with);
    }
}

/// The listener and the effects' viewer at `eye`, then a step of the effects and the blood.
fn heard_and_seen(presentation: &mut Gd<Object>, delta: f64, eye: Vector3, forward: Vector3) {
    if let Some(mut audio) = super::child(presentation, "audio") {
        audio.set("listener_position", &eye.to_variant());
    }
    if let Some(mut fx) = super::child(presentation, "fx") {
        fx.set("viewer_position", &eye.to_variant());
        fx.set("viewer_forward", &forward.to_variant());
        crate::gs_fx::manager_frame(&fx, delta);
    }
    if let Some(blood) = super::child(presentation, "blood") {
        crate::gs_fx::blood_frame(&blood, delta);
    }
}

/// What is overhead, for the ambience's indoor mood and the shots' echo. The gun in hand hears the same roof.
fn roof(
    k: &Keys,
    client: &Gd<Object>,
    game: &Gd<Object>,
    presentation: &mut Gd<Object>,
    eye: Vector3,
    delta: f64,
) {
    let layout = held::<Object>(game, &k.player_stack)
        .and_then(|stack| held::<Object>(&stack, &k.physics))
        .and_then(|physics| held::<Object>(&physics, &k.layout));
    let (Some(mut layout), Some(camera)) = (layout, lens(k, client)) else {
        return;
    };
    let Some(space) = camera
        .get_world_3d()
        .and_then(|mut world| world.get_direct_space_state())
    else {
        return;
    };
    let layers: Array<StringName> = array![&k.world];
    let mask = layout
        .call(&k.mask_of, &[layers.to_variant()])
        .try_to_relaxed::<i64>()
        .unwrap_or(0);
    let space = Some(space);
    if let Some(mut over) = held::<Object>(presentation, &k.shot_roof) {
        over.set("mask", &mask.to_variant());
        crate::audio_ear::roof_step(&mut over, delta, eye, &space);
    }
    if let Some(ambient) = super::child(presentation, "ambient") {
        crate::audio_ear::follow_roof(&ambient, delta, eye, &space, mask);
    }
    let rig = alive::<Object>(client, &k.player).and_then(|player| alive(&player, &k.zee_rig));
    let Some(mut rig) = rig.filter(|rig: &Gd<Object>| rig.has_method(&k.shot_fx)) else {
        return;
    };
    if let Some(mut fx) = object(&rig.call(&k.shot_fx, &[])) {
        fx.set(&k.roof, &presentation.get(&k.shot_roof));
    }
}

/// The camera at the simulated eye, with the shake, the recoil and the sights on top. None of them move the aim.
fn eyes(
    k: &Keys,
    client: &mut Gd<Object>,
    player: &mut Gd<Object>,
    camera: &Gd<Camera3D>,
    driving: bool,
    delta: f64,
) {
    let rig = alive::<Object>(player, &k.zee_rig);
    let view = alive::<Object>(client, &k.zee_view);
    let mut sights = view
        .clone()
        .filter(|view| rig.is_some() && view.has_method(&k.aim_input));
    let first = super::client::first(client);
    if let Some(mut toy) = alive::<Object>(client, &k.toy_view) {
        write(&mut toy, &k.visible, first);
    }
    let mut punch = Vector2::ZERO;
    if let (Some(mut rig), Some(mut view)) = (rig, view) {
        write(&mut view, &k.visible, first);
        if let Some(sights) = sights.as_mut() {
            let up = read::<bool>(client, &k._aiming)
                && first
                && driving
                && !read::<bool>(player, &k.downed)
                && !super::client::menu(client);
            crate::gs_weapon::zee::aim::aim_input(sights, up);
        }
        punch = carried(k, player, &mut rig);
    }
    let presentation = held::<Object>(client, &k.presentation);
    let shake = presentation
        .clone()
        .filter(|presentation| held::<Object>(presentation, &k.fx).is_some())
        .and_then(|presentation| held::<Object>(&presentation, &k.fx))
        .map(|fx| crate::gs_fx::shake_offset(&fx))
        .unwrap_or(Vector3::ZERO);
    let fov: i64 = presentation
        .and_then(|presentation| held::<Object>(&presentation, &k.settings))
        .and_then(|settings| {
            let usual = FIELD_OF_VIEW.to_variant();
            crate::settings::read(&settings, &k.field_of_view, usual, "get_int")
                .try_to()
                .ok()
        })
        .unwrap_or(FIELD_OF_VIEW);
    let zoom: f64 = sights
        .as_mut()
        .map(|sights| crate::gs_weapon::zee::aim::aim_fov_scale(sights))
        .unwrap_or(1.0);
    // The look slows with the lens, so a zoomed scope is steady to aim.
    let samplers = [
        held::<Object>(client, &k._sampler),
        held::<Object>(player, &k.sampler),
    ];
    for mut sampler in samplers.into_iter().flatten() {
        write(&mut sampler, &k.look_scale, zoom);
    }
    super::picture::camera(player, camera, delta, fov as f64, shake, punch, zoom);
    if let Some(view) = stock(k, client, VIEW_ARMS) {
        view.bind().view_arms(client.clone(), delta);
    } else {
        client.call(&k._present_view_arms, &[delta.to_variant()]);
    }
    if let Some(hud) = alive::<Object>(client, &k.hud) {
        super::hud::follow(&hud, sights);
    }
}

/// Sway and bob from how the player moves. Returns the camera's half of the recoil (degrees, x pitch y yaw).
fn carried(k: &Keys, player: &mut Gd<Object>, rig: &mut Gd<Object>) -> Vector2 {
    let state = held::<Object>(player, &k.controller)
        .and_then(|controller| held::<Object>(&controller, &k.state));
    let Some(state) = state else {
        return Vector2::ZERO;
    };
    let stance = crate::script_answers::stance(&state);
    static PLAYER: Stock = Stock::new("playlot_player.gd", &["speed"]);
    let speed = if PLAYER.own(player) != 0 {
        player.call(&k.speed, &[]).try_to().unwrap_or(stance.speed)
    } else {
        stance.speed
    };
    crate::gs_weapon::aw_view::drive_rig(
        rig.clone(),
        Vector2::ZERO,
        speed,
        stance.grounded,
        stance.crouched,
        f64::NAN,
    );
    crate::gs_weapon::aw_view::punch(rig)
}

fn pose(client: &Gd<Object>) {
    let clock = super::child(client, "net")
        .filter(crate::net_frame::running)
        .map(|mut net| {
            crate::net_frame::interpolate_frame(&mut net);
            net.get("clock")
        })
        .unwrap_or_default();
    if let Some(mut controller) =
        super::child(client, "player").and_then(|player| super::child(&player, "controller"))
    {
        controller.set("render_clock", &clock);
    }
    let Some(game) = super::child(client, "playlot") else {
        return;
    };
    let posed = super::faces::GSSimPlaylotFaces::new_gd()
        .bind()
        .present(game.get("players").to(), false);
    if let Ok(driver) = client
        .get("_figure_driver")
        .try_to::<Gd<crate::figure_batch::GSSimFigureBatch>>()
    {
        crate::figure_batch::GSSimFigureBatch::animate(
            driver,
            posed.at(1).to(),
            posed.at(2).to(),
            posed.at(3).to(),
            -1,
        );
    }
}

pub(super) fn beacons(client: &Gd<Object>, delta: f64) {
    let Some(game) = super::child(client, "playlot") else {
        return;
    };
    let eyes = super::child(client, "player")
        .filter(|player| super::client::mode(player) != StringName::from("tp"));
    let pings = super::faces::GSSimPlaylotFaces::new_gd().bind().beacons(
        game.get("players").to(),
        eyes.to_variant(),
        delta,
        false,
    );
    if let Some(mut presentation) = super::child(client, "presentation") {
        for at in pings.as_slice() {
            super::picture::beacon(&mut presentation, *at);
        }
    }
}
