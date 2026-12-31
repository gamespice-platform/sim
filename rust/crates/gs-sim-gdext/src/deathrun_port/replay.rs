//! The round's killcam (`DrKillcam`): every drawn frame recorded, and a replayed frame posed over what the
//! presentation drew. The buffer and the clock keep their own time: waiting for the frames after the moment still
//! records, playing them does not.
use super::draw::GSSimDeathrunDraw;
use super::Obj;
use crate::game_frame::{num, obj};
use crate::killcam_stage::{GSSimKillcamRing, GSSimKillcamStage};
use crate::net_glue::whole;
use crate::player_present::replay::GSSimRoundReplay;
use crate::stock::Stock;
use godot::builtin::AnyDictionary;
use godot::classes::{Camera3D, Time};
use godot::prelude::*;

static KILLCAM: Stock = Stock::new("dr_killcam.gd", &["frame", "_apply"]);
static BUFFER: Stock = Stock::new("gs_killcam_buffer.gd", &["push_frame"]);
static FRAMING: Stock = Stock::new("gs_killcam_framing.gd", &["place"]);

/// `GSSimRoundReplay`'s row for this game.
const KIND: i64 = 0;
/// `GSKillcam.State.PLAYING`.
const PLAYING: i64 = 2;
/// `GSKillViewRules.Camera.BEHIND`.
const BEHIND: i64 = 1;

/// The client, everybody of its game, and the native recorder.
fn cast(host: &Obj) -> Option<(Obj, AnyDictionary, Gd<GSSimRoundReplay>)> {
    let client = obj(host, "client")?;
    let players = obj(&client, "game")?.get("players").try_to().ok()?;
    let replay = host.get("_replay").try_to().ok()?;
    Some((client, players, replay))
}

/// Records this frame, once every body is presented.
pub(super) fn capture(host: &mut Obj) {
    if KILLCAM.own(host) & 1 != 0 {
        host.call("frame", &[]);
        return;
    }
    if obj(host, "killcam").is_some_and(|cam| whole(&cam, "state") == PLAYING) {
        return;
    }
    let (Some((client, players, mut replay)), Some(mut buffer)) = (cast(host), obj(host, "buffer"))
    else {
        return;
    };
    // The player this client predicts while it is connected; offline everybody is simulated here.
    let own = obj(&client, "net")
        .filter(crate::net_frame::running)
        .and_then(|_| obj(&client, "player"));
    let networked = own.is_some();
    #[allow(clippy::cast_precision_loss)] // the script's own division
    let now = Time::singleton().get_ticks_usec() as f64 / 1_000_000.0;
    let row = replay.bind_mut().record(players, own, networked, KIND);
    if BUFFER.own(&buffer) != 0 {
        buffer.call("push_frame", vslice![now, row]);
    } else if let Ok(mut ring) = buffer.get("_ring").try_to::<Gd<GSSimKillcamRing>>() {
        ring.bind_mut().push(now, row);
    }
}

fn apply(host: &mut Obj, sample: VarDictionary) {
    if KILLCAM.own(host) & 2 != 0 {
        host.call("_apply", vslice![sample]);
        return;
    }
    let (Some((client, players, replay)), Some(cam), Ok(mut camera)) = (
        cast(host),
        obj(host, "killcam"),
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
    let mode = whole(&client, "_killcam_camera");
    let behind = mode == BEHIND;
    if !camera.is_current() {
        camera.make_current();
    }
    let seen = replay.bind().pose(
        players,
        sample,
        id("subject"),
        id("victim"),
        behind,
        host.get("_touched").to(),
        VarDictionary::new(),
        Callable::from_object_method(host, "_build_body"),
        KIND,
    );
    let posed = seen.get("posed").unwrap_or_default().to::<VarArray>();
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
    // The killer's screen is a HUD.
    let present = host.get("present_fn").to::<Callable>();
    if present.is_valid() {
        let mut screen = VarDictionary::new();
        screen.set("camera", &camera);
        screen.set("aux", &seen.get("aux").unwrap_or_default());
        screen.set("fov", camera.get_fov());
        screen.set("behind", behind);
        present.call(vslice![screen]);
    }
}

#[godot_api(secondary)]
impl GSSimDeathrunDraw {
    /// One replayed frame: `GSKillcam.frame_drawn`, with the `DrKillcam` bound.
    #[func]
    fn apply_replay(&self, sample: VarDictionary, mut host: Gd<Object>) {
        crate::calls::hit("GSSimDeathrunDraw.apply_replay");
        apply(&mut host, sample);
    }
}
