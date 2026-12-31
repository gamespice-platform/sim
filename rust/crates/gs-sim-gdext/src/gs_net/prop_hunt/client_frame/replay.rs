//! Capture the drawn bodies until the round's last event starts playing.
use super::{GSSimPhClient, Obj, num, obj, whole};
use crate::{
    killcam_stage::{GSSimKillcamRing, GSSimKillcamStage},
    rounds::GSSimRoundFrame,
    stock::Stock,
};
use godot::{
    builtin::{AnyArray, AnyDictionary},
    classes::{Camera3D, Node, Time},
    prelude::*,
};

static CAM: Stock = Stock::new(
    "ph_killcam.gd",
    &["frame", "_apply", "note_moment", "is_playing"],
);
static BUFFER: Stock = Stock::new("gs_killcam_buffer.gd", &["push_frame", "note_event"]);
static FRAMING: Stock = Stock::new("gs_killcam_framing.gd", &["place"]);

fn native(host: &Obj) -> Option<Gd<GSSimRoundFrame>> {
    obj(host, "PhRoundFrame")?.get("native").try_to().ok()
}
fn players(game: &Obj) -> AnyArray {
    game.get("players")
        .to::<AnyDictionary>()
        .values_array()
        .upcast_any_array()
}
fn shot(client: &Obj) -> VarDictionary {
    let (Some(game), Some(native)) = (obj(client, "game"), native(client)) else {
        return VarDictionary::new();
    };
    let networked = obj(client, "net").is_some_and(|n| crate::net_frame::running(&n));
    native
        .bind()
        .shot(players(&game), networked, obj(client, "player"))
}
fn now(cam: &Obj) -> f64 {
    if obj(cam, "_client").is_some() {
        return Time::singleton().get_ticks_usec() as f64 / 1_000_000.;
    }
    let clock = cam.get("now_fn").to::<Callable>();
    if clock.is_valid() {
        clock.call(&[]).to()
    } else {
        0.
    }
}
fn capture(cam: &mut Obj) {
    if obj(cam, "killcam").is_some_and(|k| whole(&k, "state") > 1) {
        return;
    }
    let Some(mut buffer) = obj(cam, "buffer") else {
        return;
    };
    let time = now(cam);
    let read = cam.get("shot_fn").to::<Callable>();
    let data = if let Some(client) = obj(cam, "_client").filter(|_| {
        read.method_name()
            .is_some_and(|name| name == "_killcam_shot")
    }) {
        shot(&client)
    } else if read.is_valid() {
        read.call(&[]).to()
    } else {
        return;
    };
    if BUFFER.own(&buffer) & 1 != 0 {
        buffer.call("push_frame", &vslice![time, data]);
    } else if let Ok(mut ring) = buffer.get("_ring").try_to::<Gd<GSSimKillcamRing>>() {
        ring.bind_mut().push(time, data);
    }
}
pub(super) fn frame(client: &Obj) {
    let Some(mut cam) = obj(client, "killcam").filter(|_| obj(client, "game").is_some()) else {
        return;
    };
    if !CAM.extends(&cam) || CAM.own(&cam) & 1 != 0 {
        cam.call("frame", &[]);
    } else {
        capture(&mut cam);
    }
}
fn note(cam: &mut Obj, subject: StringName, what: GString, victim: GString, weapon: StringName) {
    let Some(mut buffer) = obj(cam, "buffer") else {
        return;
    };
    let data = vdict! {"subject"=>&GString::from(&subject),"what"=>&what,"victim"=>&victim,"weapon_id"=>&GString::from(&weapon)};
    let time = now(cam);
    let kind = StringName::from("moment");
    if BUFFER.own(&buffer) & 2 != 0 {
        buffer.call("note_event", &vslice![time, kind, data]);
    } else if let Ok(mut ring) = buffer.get("_ring").try_to::<Gd<GSSimKillcamRing>>() {
        ring.bind_mut().note(time, kind, data);
    }
}
pub(super) fn death(client: &Obj, victim: &Obj, by: Option<&Obj>, weapon: &StringName) {
    let Some(mut cam) = obj(client, "killcam") else {
        return;
    };
    let (subject, what, name, id) = if let Some(hunter) = by.filter(|other| *other != victim) {
        (
            hunter.get("player_id").to(),
            GString::from("found"),
            victim.get("display_name").to(),
            weapon.clone(),
        )
    } else {
        (
            victim.get("player_id").to(),
            GString::from("out"),
            GString::new(),
            StringName::new(),
        )
    };
    if !CAM.extends(&cam) || CAM.own(&cam) & 4 != 0 {
        cam.call("note_moment", &vslice![subject, what, name, id]);
    } else {
        note(&mut cam, subject, what, name, id);
    }
}
fn framing(cam: &mut Obj, camera: &Gd<Camera3D>) -> Option<Obj> {
    if let Some(framing) = obj(cam, "_framing") {
        return Some(framing);
    }
    let mut class = crate::zz_tick::global("GSKillcamFraming")?;
    let world = if camera.is_inside_tree() {
        camera.get_world_3d()
    } else {
        None
    };
    let framing = class
        .call("new", &vslice![world, whole(cam, "world_mask")])
        .try_to::<Obj>()
        .ok()?;
    cam.set("_framing", &framing.to_variant());
    Some(framing)
}
fn apply(cam: &mut Obj, sample: VarDictionary) {
    let (Some(mut frame), Some(kill), Some(mut camera)) = (
        native(cam),
        obj(cam, "killcam"),
        obj(cam, "camera").and_then(|c| c.try_cast::<Camera3D>().ok()),
    ) else {
        return;
    };
    let read = cam.get("players_fn").to::<Callable>();
    if !read.is_valid() {
        return;
    }
    let client = obj(cam, "_client");
    let players = if let Some(game) = client.as_ref().and_then(|c| obj(c, "game")) {
        players(&game)
    } else {
        read.call(&[]).to::<AnyArray>()
    };
    let mode = client.as_ref().map_or_else(
        || {
            cam.get("camera_mode_fn")
                .to::<Callable>()
                .call(&[])
                .to::<i64>()
        },
        |c| whole(c, "_killcam_camera"),
    );
    let data = kill
        .get("_kill")
        .to::<VarDictionary>()
        .get("data")
        .map_or_else(VarDictionary::new, |v| v.to());
    let key = |name: &str| data.get(name).map_or_else(GString::new, |v| v.stringify());
    let delta = cam.clone().cast::<Node>().get_process_delta_time();
    if !camera.is_current() {
        camera.make_current();
    }
    let put = frame.bind_mut().replay(
        players,
        sample.at("a").to(),
        sample.at("b").to(),
        sample.at("alpha").to(),
        key("subject"),
        key("victim"),
        mode == 1,
        cam.get("_touched").to(),
        cam.get("colour_fn").to(),
        delta,
        obj(cam, "_figures"),
    );
    if !put.at(0).booleanize() {
        return;
    }
    let Some(mut framing) = framing(cam, &camera) else {
        return;
    };
    if let Some(mut probe) = obj(&framing, "probe") {
        probe.set("collision_mask", &cam.get("world_mask"));
    }
    let eye = put.at(1).to::<Transform3D>();
    let fov = num(cam, "_base_fov");
    let pose = if FRAMING.own(&framing) != 0 {
        framing
            .call("place", &vslice![mode, eye, fov, put.at(2), delta])
            .to::<VarDictionary>()
    } else if mode == 1 {
        GSSimKillcamStage::new_gd()
            .bind()
            .behind(framing, eye, fov, put.at(2), delta)
    } else {
        vdict! {"transform"=>eye,"fov"=>fov}
    };
    camera.set_global_transform(pose.at("transform").to());
    camera.set_fov(pose.at("fov").to());
    let present = cam.get("present_fn").to::<Callable>();
    if present.is_valid() {
        present.call(&[
            vdict! {"camera"=>&camera,"aux"=>&put.at(3),"fov"=>camera.get_fov(),"behind"=>mode==1}
                .to_variant(),
        ]);
    }
}
#[derive(GodotClass)]
#[class(base=Node,init)]
pub struct GSSimPhKillcam {}
#[godot_api]
impl GSSimPhKillcam {
    #[func(gd_self)]
    fn is_playing(this: Gd<Self>) -> bool {
        obj(&this.upcast(), "killcam")
            .is_some_and(|mut killcam| killcam.call("is_active", &[]).booleanize())
    }
    #[func(gd_self)]
    fn frame(this: Gd<Self>) {
        capture(&mut this.upcast());
    }
    #[func(gd_self)]
    fn _apply(this: Gd<Self>, sample: VarDictionary) {
        apply(&mut this.upcast(), sample);
    }
    #[func(gd_self)]
    fn note_event(
        this: Gd<Self>,
        subject: StringName,
        what: GString,
        victim: GString,
        weapon: StringName,
    ) {
        note(&mut this.upcast(), subject, what, victim, weapon);
    }
}
#[godot_api(secondary)]
impl GSSimPhClient {
    #[func(gd_self)]
    fn _killcam_shot(this: Gd<Self>) -> VarDictionary {
        shot(&this.upcast())
    }
    #[func(gd_self)]
    fn _killcam_frame(this: Gd<Self>) {
        frame(&this.upcast());
    }
    #[func(gd_self)]
    fn _killcam_colour(this: Gd<Self>, player: Obj) -> Color {
        let game = obj(&this.upcast(), "game");
        let side = game
            .and_then(|game| {
                game.get("sides")
                    .to::<AnyDictionary>()
                    .get(&player.get("player_id"))
            })
            .map_or(0, |v| v.to::<i64>());
        match side {
            1 => Color::from_rgb(0.30, 0.58, 0.96),
            2 => Color::from_rgb(0.97, 0.56, 0.16),
            _ => Color::from_rgb(0.7, 0.7, 0.7),
        }
    }
}
