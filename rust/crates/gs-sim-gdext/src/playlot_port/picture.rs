//! Camera, local and remote flashlights and liquid crossings. The client caches the map's
//! expanded water boxes until the map replaces its liquid array or edits its length.
use super::players::GSSimPlaylotPlayer;
use super::{child, flag, object, vector};
use crate::stock::Stock;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{Camera3D, Node3D};
use godot::prelude::*;

type Obj = Gd<Object>;
static PLAYER: Stock = Stock::new(
    "playlot_player_base.gd",
    &["present_camera", "render_eye_position"],
);
static CLIENT: Stock = Stock::new(
    "playlot_client_fx.gd",
    &["_splash_check", "_rebuild_wet_boxes", "_present_splashes"],
);
static PRESENT: Stock = Stock::new("playlot_presentation.gd", &["on_splash", "on_beacon"]);

#[godot_api(secondary)]
impl GSSimPlaylotPlayer {
    /// Writes `camera` for this frame: the interpolated eye, the view's angles, and the motion cues on top, plus `shake`
    /// (metres) and `punch` (degrees, x pitch y yaw: the recoil's camera half). `base_fov` is the lens before the
    /// widening and `zoom` a gun's aim (1 at the hip). The one place the first-person camera is written.
    #[func(gd_self)]
    fn present_camera(
        this: Gd<Self>,
        camera: Gd<Camera3D>,
        delta: f64,
        base_fov: f64,
        #[opt(default = Vector3::ZERO)] shake: Vector3,
        #[opt(default = Vector2::ZERO)] punch: Vector2,
        #[opt(default = 1.0)] zoom: f64,
    ) {
        let mut player = this.upcast();
        draw(&mut player, &camera, delta, base_fov, shake, punch, zoom);
    }

    /// Where the eye is for aim, reach and every trace: the controller's last tick.
    #[func(gd_self)]
    fn eye_position(this: Gd<Self>) -> Vector3 {
        super::hands::stock_eye(&this.upcast()).unwrap_or_default()
    }

    #[func(gd_self)]
    fn aim_direction(this: Gd<Self>) -> Vector3 {
        super::hands::stock_aim(&this.upcast()).unwrap_or_default()
    }

    /// Where the eye is DRAWN this frame: the last two ticks blended by how far this frame sits between them. This is the
    /// camera's alone. Not blended while riding: the controller is not simulated in a vehicle, so its previous tick is
    /// stale and the blend would drag the view backwards.
    #[func(gd_self)]
    fn render_eye_position(this: Gd<Self>) -> Vector3 {
        let player = this.upcast();
        drawn_eye(&player).unwrap_or_default()
    }
}

fn drawn_eye(player: &Obj) -> Option<Vector3> {
    let controller = child(player, "controller")?;
    let state = child(&controller, "state")?;
    let drawn = drawn_state(player, &controller, &state);
    super::hands::eye_at(player, &controller, &drawn)
}

fn drawn_state(player: &Obj, controller: &Obj, state: &Obj) -> Obj {
    use crate::player_controller::controller_draw::render_state;
    if flag(player, "riding") {
        return state.clone();
    }
    object(&render_state(controller.clone())).unwrap_or_else(|| state.clone())
}

pub(super) fn camera(
    player: &mut Obj,
    camera: &Gd<Camera3D>,
    delta: f64,
    fov: f64,
    shake: Vector3,
    punch: Vector2,
    zoom: f64,
) {
    if PLAYER.own(player) & 1 != 0 {
        player.call(
            "present_camera",
            &vslice![camera, delta, fov, shake, punch, zoom],
        );
        return;
    }
    draw(player, camera, delta, fov, shake, punch, zoom);
}

fn draw(
    player: &mut Obj,
    camera: &Gd<Camera3D>,
    delta: f64,
    fov: f64,
    shake: Vector3,
    punch: Vector2,
    zoom: f64,
) {
    use crate::player_controller::view_motion;
    let overrides = PLAYER.own(player);
    let Some(controller) = child(player, "controller") else {
        return;
    };
    let Some(state) = child(&controller, "state") else {
        return;
    };
    let riding = flag(player, "riding");
    let drawn = drawn_state(player, &controller, &state);
    let mut extra = Vector3::ZERO;
    let mut widen = 0.0;
    if let Some(mut motion) = child(player, "camera_motion") {
        if !riding {
            // A landing is held until the drawn eye reaches the floor: the signal comes from the tick that lands, and the
            // frames after it still draw part of the fall.
            let impact = player.get("_landing_impact").to::<f64>();
            if impact > 0.0
                && (vector(&drawn, "position").y <= vector(&state, "position").y + 0.005
                    || state.get("tick").to::<i64>() > player.get("_landing_tick").to::<i64>() + 1)
            {
                if let Ok(mut native) = motion
                    .get("native")
                    .try_to::<Gd<view_motion::GSSimFpsViewMotion>>()
                {
                    native.bind_mut().note_landing(motion.clone(), impact);
                } else {
                    motion.call("note_landing", &[impact.to_variant()]);
                }
                player.set("_landing_impact", &0.0.to_variant());
            }
        }
        (extra, widen) = view_motion::camera(motion, drawn.clone(), delta, riding);
    }
    let eye = if overrides & 2 != 0 {
        player.call("render_eye_position", &[]).to()
    } else {
        super::hands::eye_at(player, &controller, &drawn).unwrap_or_default()
    };
    let pitch = state.get("pitch").to::<f64>() as f32;
    let yaw = state.get("yaw").to::<f64>() as f32;
    let mut camera = camera.clone();
    camera.set_global_position(eye + Vector3::UP * extra.z + shake);
    camera.set_global_rotation(Vector3::new(
        (pitch + punch.x).to_radians() + extra.y,
        (yaw + punch.y).to_radians(),
        extra.x,
    ));
    let zoom = if zoom.is_finite() {
        zoom.clamp(0.01, 1.0)
    } else {
        1.0
    };
    camera.set_fov(((fov + widen) * zoom) as f32);
}

pub(super) fn lights(client: &mut Obj) {
    let (Some(camera), Some(player), Some(game)) = (
        child(client, "camera").and_then(|c| c.try_cast::<Node3D>().ok()),
        child(client, "player"),
        child(client, "playlot"),
    ) else {
        return;
    };
    if !camera.is_inside_tree() {
        return;
    }
    if child(client, "flash").is_none() || child(client, "flash_crowd").is_none() {
        client.call("_make_flashlights", &[]);
    }
    let (Some(flash), Some(crowd)) = (child(client, "flash"), child(client, "flash_crowd")) else {
        return;
    };
    let (Ok(mut light), Ok(beams)) = (
        client
            .get("_eye_light")
            .try_to::<Gd<crate::eye_light::GSSimEyeLight>>(),
        client
            .get("_eye_beams")
            .try_to::<Gd<crate::eye_beams::GSSimEyeBeams>>(),
    ) else {
        return;
    };
    let own = super::client::first(client);
    let id = child(&game, "maps")
        .and_then(|maps| child(&maps, "current"))
        .map(|map| map.get("id").stringify())
        .unwrap_or_default();
    let players: AnyDictionary = game.get("players").to();
    let allowed = light.bind_mut().step(
        flash,
        crowd.clone(),
        player.clone(),
        players.clone(),
        camera,
        own,
        id,
        client.get("_flash_msec").to(),
    );
    beams
        .bind()
        .place_moved(players, own.then_some(player), allowed, crowd);
}

fn live_props(mut spawner: Obj) -> AnyArray {
    crate::gs_props::live(&mut spawner).to()
}

pub(super) fn splashes(client: &mut Obj) {
    let (Some(mut presentation), Some(game)) =
        (child(client, "presentation"), child(client, "playlot"))
    else {
        client.set("_wet_source", &Variant::nil());
        return;
    };
    let source = game.get("liquids");
    let liquids: AnyArray = source.to();
    if liquids.is_empty() {
        client.set("_wet_source", &Variant::nil());
        return;
    }
    let overrides = CLIENT.own(client);
    if overrides & 4 != 0 {
        client.call("_present_splashes", &[]);
        return;
    }
    if overrides & 3 != 0 {
        client.call("_custom_splashes", &[]);
        return;
    }
    let Ok(mut native) = client
        .get("_splash_native")
        .try_to::<Gd<crate::playlot::GSSimPlaylot>>()
    else {
        return;
    };
    let changed = !godot::global::is_same(&client.get("_wet_source"), &source)
        || client.get("_wet_size").to::<i64>() != liquids.len() as i64;
    if changed {
        let mut boxes = AnyArray::new();
        let mut tops = PackedFloat32Array::new();
        for liquid in liquids.iter_shared() {
            let row: AnyDictionary = liquid.to();
            let Some(area) = row.get("box").and_then(|v| v.try_to::<Aabb>().ok()) else {
                continue;
            };
            tops.push(area.position.y + area.size.y);
            boxes.push(&Aabb::new(area.position, area.size + Vector3::UP * 0.5).to_variant());
        }
        native.bind_mut().set_liquids(boxes, tops);
        client.set("_wet_source", &source);
        client.set("_wet_size", &(liquids.len() as i64).to_variant());
    }
    let props = child(&game, "props").map(live_props).unwrap_or_default();
    let nets = child(client, "bridge")
        .map(|bridge| bridge.get("_prop_nets").to())
        .unwrap_or_default();
    let points = native
        .bind_mut()
        .splashes(game.get("players").to(), props, nets);
    for &at in points.as_slice() {
        if PRESENT.own(&presentation) & 1 != 0 {
            presentation.call("on_splash", &[at.to_variant()]);
            continue;
        }
        let count = presentation.get("splashes").to::<i64>();
        presentation.set("splashes", &(count + 1).to_variant());
        sound(&presentation, "splash", at);
        if let Some(fx) = child(&presentation, "fx") {
            crate::gs_fx::spawn_at(&fx, "prop_spawn", at);
        }
    }
}

pub(super) fn beacon(presentation: &mut Obj, at: Vector3) {
    if PRESENT.own(presentation) & 2 != 0 {
        presentation.call("on_beacon", &[at.to_variant()]);
    } else {
        sound(presentation, "beacon", at);
    }
}

fn sound(presentation: &Obj, id: &str, at: Vector3) {
    let Some(mut audio) = child(presentation, "audio") else {
        return;
    };
    #[cfg(feature = "audio")]
    if let Ok(desk) = audio
        .get("play_at_desk")
        .try_to::<Gd<crate::audio_desk::GSSimAudioDesk>>()
    {
        desk.bind().play_at(&StringName::from(id), at, 1.0, 1.0);
        return;
    }
    audio.call("play_at", &vslice![StringName::from(id), at]);
}
