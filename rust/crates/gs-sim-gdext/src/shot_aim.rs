//! `GSSimShotAim`: an aimed shot goes where the reticle points. The command's `fire.reticle`, (pitch, yaw) degrees off the
//! view, is measured from the view model as drawn, carried on the wire ([`crate::input_batch`], [`crate::input_wire`]) and
//! added to the view for that shot only, on the client that predicts it and on the server: the game's one call per place.

use godot::prelude::*;
use gs_sim_snapshot::fps_command::RETICLE_MAX;

/// The offset a command's [param fire] carries, zero for none.
pub(crate) fn reticle_of(fire: &Variant) -> [f64; 2] {
    let read = fire
        .try_to::<Gd<Object>>()
        .ok()
        .and_then(|f| f.get("reticle").try_to::<Vector2>().ok());
    match read {
        Some(r) if r.is_finite() => {
            [r.x, r.y].map(|a| f64::from(a).clamp(-RETICLE_MAX, RETICLE_MAX))
        }
        _ => [0.0, 0.0],
    }
}

fn object(of: &Gd<Object>, name: &str) -> Option<Gd<Object>> {
    of.get(name).try_to::<Gd<Object>>().ok()
}

fn number(of: &Gd<Object>, name: &str) -> f64 {
    of.get(name).try_to_relaxed().unwrap_or(0.0)
}

/// (yaw, pitch) of [param mv]'s view with [param fire]'s offset on it.
/// The shot's yaw and pitch: [param mv]'s view moved by [param fire]'s reticle.
pub(crate) fn aimed_along(mv: &Gd<Object>, fire: &Variant) -> (f64, f64) {
    let [pitch, yaw] = reticle_of(fire);
    (
        number(mv, "yaw") + yaw,
        (number(mv, "pitch") + pitch).clamp(-90.0, 90.0),
    )
}

/// A build without the held-weapon math draws no reticle.
#[cfg(not(feature = "world_hold"))]
fn drawn(_player: &Gd<Object>) -> Option<[f64; 2]> {
    None
}

/// The offset of the reticle [param player]'s view model drew last frame; none with no hands on screen or none aimed.
#[cfg(feature = "world_hold")]
fn drawn(player: &Gd<Object>) -> Option<[f64; 2]> {
    use gs_sim_hold::weapon_pose::reticle_offset;
    let mut weapons = object(player, "weapons")?;
    let hands = weapons
        .call("view_model", &[])
        .try_to::<Gd<Object>>()
        .ok()?;
    if !hands.get("visible").try_to::<bool>().ok()? {
        return None;
    }
    let ray: Vector3 = hands.get("reticle_ray").try_to().ok()?;
    if ray == Vector3::ZERO {
        return None;
    }
    // What turns the camera and not the shot: the landing nod and the breath behind a scope.
    let nod = object(player, "camera_motion").map_or(0.0, |mut m| {
        m.call("pitch", &[]).try_to_relaxed::<f64>().unwrap_or(0.0)
    });
    let breath: Vector2 = player
        .get("_scope_breath")
        .try_to()
        .unwrap_or(Vector2::ZERO);
    let turn: Vector3 = object(player, "camera")?
        .get("global_rotation")
        .try_to()
        .ok()?;
    Some(reticle_offset(
        [ray.x, ray.y, ray.z].map(f64::from),
        [nod + f64::from(breath.y), f64::from(breath.x)],
        f64::from(turn.x).to_degrees(),
    ))
}

/// Aims this tick's shot of [param player] along [param fire]'s offset; the view, and so movement, is untouched.
pub(crate) fn apply_to(player: &Variant, mv: &Gd<Object>, fire: &Variant) {
    if reticle_of(fire) == [0.0, 0.0] {
        return;
    }
    let Ok(mut player) = player.try_to::<Gd<Object>>() else {
        return;
    };
    let alive = object(&player, "health").is_some_and(|h| h.get("alive").booleanize());
    if alive {
        let (yaw, pitch) = aimed_along(mv, fire);
        player.set(
            "late_fire_aim",
            &Vector2::new(yaw as f32, pitch as f32).to_variant(),
        );
    }
}

/// [method GSSimShotAim.measure]'s body, for the native trigger read too.
pub(crate) fn measure_into(
    fire: &mut Gd<Object>,
    player: Option<Gd<Object>>,
    mv: &Gd<Object>,
    aimed: bool,
) {
    fire.set("yaw", &mv.get("yaw"));
    fire.set("pitch", &mv.get("pitch"));
    let offset = player.filter(|_| aimed).and_then(|p| drawn(&p));
    let [pitch, yaw] = offset.unwrap_or([0.0, 0.0]);
    fire.set(
        "reticle",
        &Vector2::new(pitch as f32, yaw as f32).to_variant(),
    );
}

/// The shot's aim, wherever a game sets or reads it.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimShotAim {}

#[godot_api]
impl GSSimShotAim {
    /// The client's command: [param fire] looks along [param mv]'s view, and while [param aimed] carries the offset of the
    /// reticle [param player]'s view model drew.
    #[func]
    fn measure(&self, mut fire: Gd<Object>, player: Variant, mv: Gd<Object>, aimed: bool) {
        crate::calls::hit("GSSimShotAim.measure");
        measure_into(&mut fire, player.try_to::<Gd<Object>>().ok(), &mv, aimed);
    }

    /// (yaw, pitch) the shot of [param fire] goes along from [param mv]'s view.
    #[func]
    fn aim(&self, mv: Gd<Object>, fire: Variant) -> Vector2 {
        crate::calls::hit("GSSimShotAim.aim");
        let (yaw, pitch) = aimed_along(&mv, &fire);
        Vector2::new(yaw as f32, pitch as f32)
    }

    /// The server's sanitise: [param fire]'s yaw and pitch become the shot's, from a view already clamped.
    #[func]
    fn sanitise(&self, mv: Gd<Object>, mut fire: Gd<Object>) {
        crate::calls::hit("GSSimShotAim.sanitise");
        let (yaw, pitch) = aimed_along(&mv, &fire.to_variant());
        fire.set("yaw", &yaw.to_variant());
        fire.set("pitch", &pitch.to_variant());
    }

    /// A tick run where no command is decoded (offline): aims [param player]'s shot.
    #[func]
    fn apply(&self, player: Variant, mv: Gd<Object>, fire: Variant) {
        crate::calls::hit("GSSimShotAim.apply");
        apply_to(&player, &mv, &fire);
    }

    /// A netted command applied, on the server and in the client's prediction: the server takes its weapon
    /// ([param identity] authoritative), and the shot is aimed.
    #[func]
    fn apply_net(&self, player: Variant, identity: Variant, command: Gd<Object>) {
        crate::calls::hit("GSSimShotAim.apply_net");
        let authoritative = identity
            .try_to::<Gd<Object>>()
            .is_ok_and(|i| i.get("is_authoritative").booleanize());
        if authoritative && let Ok(mut player) = player.try_to::<Gd<Object>>() {
            player.set("fire_weapon", &command.get("weapon"));
        }
        if let Some(mv) = object(&command, "move") {
            apply_to(&player, &mv, &command.get("fire"));
        }
    }
}
