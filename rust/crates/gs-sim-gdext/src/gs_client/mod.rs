//! `GSSimClientFrame`: a match client's per-frame loops, shared by the games on gs-net: the input sample and the ticks
//! sent, the spectator and free cameras, and third person. The host is the game's client node, read by name; HUD,
//! keys and menus stay in its script.

mod camera;
pub(crate) mod input;

use godot::prelude::*;

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimClientFrame {
    /// `GSFpsCommand`, `GSSpectatorFreeCam`, `GSCameraProbe`.
    command: Option<Gd<Object>>,
    free_cam: Option<Gd<Object>>,
    probe: Option<Gd<Object>>,
    /// The `game.spectate` told the free camera's key since this view opened.
    key_told: std::cell::Cell<Option<godot::obj::InstanceId>>,
    _base: Base<RefCounted>,
}

fn new_of(script: &Option<Gd<Object>>, args: &[Variant]) -> Option<Gd<Object>> {
    let mut script = script.clone()?;
    crate::gs_net::match_link::object(&script.call("new", args))
}

#[godot_api]
impl GSSimClientFrame {
    /// Once: `kit` is `[GSFpsCommand, GSSpectatorFreeCam, GSCameraProbe]`.
    #[func]
    fn setup(&mut self, kit: VarArray) {
        let script = |i: usize| kit.get(i).and_then(|v| v.try_to::<Gd<Object>>().ok());
        self.command = script(0);
        self.free_cam = script(1);
        self.probe = script(2);
    }

    /// Hide and Seek's physics frame.
    #[func]
    pub(crate) fn input_hide_seek(
        &self,
        host: Gd<Object>,
        delta: f64,
        use_action: StringName,
        use_button: i64,
    ) {
        crate::calls::hit("GSSimClientFrame.input_hide_seek");
        input::hide_seek(self, host, delta, use_action, use_button);
    }

    #[cfg(all(
        feature = "deathrun",
        feature = "course",
        feature = "motor",
        feature = "rank",
        feature = "present",
        feature = "players",
        feature = "survivors",
        feature = "net_bits",
        feature = "figure"
    ))]
    /// Deathrun's physics frame.
    #[func]
    pub(crate) fn input_deathrun(&self, host: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimClientFrame.input_deathrun");
        input::deathrun(self, host, delta);
    }

    /// Deathrun's `[fire, alt, reload]` onto a command; the offline world's own sample takes it too.
    #[func]
    fn stamp_deathrun(
        &self,
        host: Gd<Object>,
        command: Option<Gd<Object>>,
        buttons: PackedInt64Array,
    ) {
        crate::calls::hit("GSSimClientFrame.stamp_deathrun");
        input::stamp(host, command, &buttons);
    }

    /// Buses From Hell's physics frame.
    #[func]
    pub(crate) fn input_buses(&self, host: Gd<Object>, delta: f64, swing_button: i64) {
        crate::calls::hit("GSSimClientFrame.input_buses");
        input::buses(self, host, delta, swing_button);
    }

    /// Look At Me's physics frame.
    #[func]
    pub(crate) fn input_look_at_me(&self, host: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimClientFrame.input_look_at_me");
        input::look_at_me(self, host, delta);
    }

    /// The spectator's camera while the host's player is out (Hide and Seek, Deathrun). Whether it took the camera.
    #[func]
    pub(crate) fn spectator_camera(&self, host: Gd<Node>, roam_action: StringName) -> bool {
        crate::calls::hit("GSSimClientFrame.spectator_camera");
        camera::spectator(self, host, roam_action)
    }

    /// One frame of that spectator's free camera.
    #[func]
    fn fly_free_camera(&self, host: Gd<Object>) -> Transform3D {
        crate::calls::hit("GSSimClientFrame.fly_free_camera");
        camera::fly(self, host)
    }

    /// Buses From Hell: `eye` where `own`, out, is looking. Whether they are out.
    #[func]
    pub(crate) fn buses_spectator_camera(
        &self,
        game: Option<Gd<Object>>,
        own: Option<Gd<Object>>,
        eye: Option<Gd<Object>>,
    ) -> bool {
        crate::calls::hit("GSSimClientFrame.buses_spectator_camera");
        camera::buses_spectator(game, own, eye)
    }

    #[func]
    pub(crate) fn buses_free_camera(&self, host: Gd<Object>) {
        crate::calls::hit("GSSimClientFrame.buses_free_camera");
        camera::buses_free(self, host);
    }

    /// Behind the eye in third person, swept so a wall stops it short.
    #[func]
    pub(crate) fn buses_third_person(
        &self,
        host: Gd<Object>,
        delta: f64,
        offset: Vector3,
        bus_offset: Vector3,
        bus_rise: f64,
    ) {
        crate::calls::hit("GSSimClientFrame.buses_third_person");
        camera::buses_third(self, host, delta, offset, bus_offset, bus_rise as real);
    }

    /// Look At Me's camera for the frame, either view.
    #[func]
    pub(crate) fn look_at_me_camera(&self, host: Gd<Node>, world_mask: i64) {
        crate::calls::hit("GSSimClientFrame.look_at_me_camera");
        camera::look_at_me(self, host, world_mask);
    }
}
