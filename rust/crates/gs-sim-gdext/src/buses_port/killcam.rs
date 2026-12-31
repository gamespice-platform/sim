//! A replayed frame of the round's last moment (`BfhKillcam`), posed over what the presentation drew.
use super::draw::GSSimBusesDraw;
use super::world::{Obj, int};
use crate::game_frame::{num, obj};
use crate::killcam_stage::GSSimKillcamStage;
use crate::player_present::replay::GSSimRoundReplay;
use crate::stock::Stock;
use godot::classes::{Camera3D, Node};
use godot::prelude::*;

static KILLCAM: Stock = Stock::new("bfh_killcam.gd", &["_apply"]);
static FRAMING: Stock = Stock::new("gs_killcam_framing.gd", &["place"]);

/// `GSSimRoundReplay`'s row for this game.
const KIND: i64 = 1;
/// `GSKillViewRules.Camera.BEHIND`.
const BEHIND: i64 = 1;

fn apply(native: &Gd<GSSimBusesDraw>, host: &mut Obj, sample: VarDictionary) {
    if KILLCAM.own(host) != 0 {
        host.call("_apply", vslice![sample]);
        return;
    }
    let (Some(game), Some(cam), Ok(replay), Ok(mut camera)) = (
        obj(host, "_client").and_then(|client| obj(&client, "game")),
        obj(host, "killcam"),
        host.get("_replay").try_to::<Gd<GSSimRoundReplay>>(),
        host.get("camera").try_to::<Gd<Camera3D>>(),
    ) else {
        return;
    };
    let kill = crate::any_dict::element(&cam.get("_kill"));
    let data = crate::any_dict::element(&kill.get("data").unwrap_or_default());
    let id = |key: &str| {
        data.get(key)
            .map(|v| GString::from(&v.to_string()))
            .unwrap_or_default()
    };
    let mode = int(host, "camera_mode");
    let behind = mode == BEHIND;
    if !camera.is_current() {
        camera.make_current();
    }
    let seen = replay.bind().pose(
        game.get("players").to(),
        sample,
        id("subject"),
        id("victim"),
        behind,
        host.get("_touched").to(),
        host.get("_buses").to(),
        Callable::from_object_method(native, "replay_body").bind(&[game.to_variant()]),
        KIND,
    );
    let Some(eye) = seen
        .get("eye")
        .and_then(|v| v.try_to::<Transform3D>().ok())
    else {
        return;
    };
    let Some(mut framing) = obj(host, "_framing") else {
        return;
    };
    if let Some(mut probe) = obj(&framing, "probe") {
        probe.set("collision_mask", &host.get("world_mask"));
    }
    let fov = num(host, "_base_fov");
    let target = seen.get("target").unwrap_or_default();
    let delta = host.clone().cast::<Node>().get_process_delta_time();
    let view = if FRAMING.own(&framing) != 0 {
        framing
            .call("place", vslice![mode, eye, fov, target, delta])
            .to::<VarDictionary>()
    } else if behind {
        let stage = GSSimKillcamStage::new_gd();
        let placed = stage.bind().behind(framing, eye, fov, target, delta);
        placed
    } else {
        vdict! {"transform" => eye, "fov" => fov}
    };
    camera.set_global_transform(view.get("transform").unwrap_or_default().to());
    #[allow(clippy::cast_possible_truncation)] // the camera's fov is f32
    camera.set_fov(crate::game_frame::float(&view.get("fov").unwrap_or_default()) as f32);
}

#[godot_api(secondary)]
impl GSSimBusesDraw {
    /// One replayed frame: `GSKillcam.frame_drawn`, with the `BfhKillcam` bound.
    #[func(gd_self)]
    fn apply_replay(this: Gd<Self>, sample: VarDictionary, mut host: Obj) {
        crate::calls::hit("GSSimBusesDraw.apply_replay");
        apply(&this, &mut host, sample);
    }

    /// `GSSimRoundReplay.pose`'s builder, with the game bound.
    #[func(gd_self)]
    fn replay_body(_this: Gd<Self>, mut player: Obj, _at: Vector3, mut game: Obj) {
        super::draw::replay_body(&mut game, &mut player);
    }
}
