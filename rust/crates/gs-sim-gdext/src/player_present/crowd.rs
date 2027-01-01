//! What drawing a game's people has in common when each player holds a `GSPlayerFigure` in `figure` and a `GSFxBeacon` in
//! `beacon_marker` (Hide and Seek, Deathrun, Buses from Hell): who is in the list, where a frame draws them, the figure
//! dressed, shown, told how it moves and posed, and the beacon placed and advanced.
//!
//! Building stays the game's script, asked only when something changed: `_build_figure(wanted)` makes or rebuilds the figure
//! for a side (whatever `wanted` is to that game) and an avatar, and `_make_marker()` makes a beacon.

use godot::builtin::AnyDictionary;
use godot::classes::{Engine, Node, Node3D};
use godot::prelude::*;

use super::{Motion, Moving, Posed};
use crate::names::{held, names, read, write};
use crate::stock::Stock;

names!(Keys {
    accumulator = "_accumulator",
    alive,
    avatar,
    beacon_marker,
    columns = "_f",
    dress = "_build_figure",
    dressed_as = "_dressed_as",
    dressed_for = "_dressed_for",
    drive,
    figure,
    health,
    local_view,
    new_marker = "_make_marker",
    person,
    pose,
    posed = "_posed",
    previous = "_previous_state",
    render_clock,
    render_state,
    set_motion,
    tick_rate,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// `GSFpsController.Drive.LOCAL` and `REMOTE`.
const LOCAL: i64 = 0;
const REMOTE: i64 = 2;

static CONTROLLERS: Stock =
    Stock::new("gs_fps_controller.gd", &["render_state", "render_position"]);

const POSE: u32 = 1;
const SET_MOTION: u32 = 2;
static FIGURES: Stock = Stock::new("gs_player_figure.gd", &["pose", "set_motion"]);

/// Every player of `players` that still exists, with its id.
pub(crate) fn everybody(players: &AnyDictionary) -> Vec<(Variant, Gd<Object>)> {
    players
        .iter_shared()
        .filter_map(|(id, p)| Some((id, p.try_to::<Option<Gd<Object>>>().ok()??)))
        .collect()
}

pub(crate) fn alive(player: &Gd<Object>) -> bool {
    KEYS.with(|k| held::<Object>(player, &k.health).is_none_or(|h| read(&h, &k.alive)))
}

/// Where a frame draws `player`: the interpolated node of a mirror (`remote`), else its controller blended between its
/// last two ticks (`GSFpsController.render_state().position`).
pub(crate) fn drawn(player: &Gd<Object>, controller: Option<&Gd<Object>>, remote: bool) -> Vector3 {
    let Some(controller) = controller.filter(|_| !remote) else {
        return player
            .clone()
            .try_cast::<Node3D>()
            .map_or(Vector3::ZERO, |n| n.get_global_position());
    };
    KEYS.with(|k| {
        let now = super::state(controller).map_or(Vector3::ZERO, |s| super::moving(&s).position);
        // A clock's own fraction.
        if CONTROLLERS.own(controller) == 0 && !controller.get(&k.render_clock).is_nil() {
            return crate::player_controller::controller_draw::render_position(controller.clone());
        }
        // A controller that draws itself elsewhere: one call, for that player alone.
        if CONTROLLERS.own(controller) != 0 {
            return controller
                .clone()
                .call(&k.render_state, &[])
                .try_to::<Option<Gd<Object>>>()
                .ok()
                .flatten()
                .map_or(now, |s| crate::fps_state::read(&s, "position"));
        }
        let tick_rate: i64 = read(controller, &k.tick_rate);
        let drive: i64 = read(controller, &k.drive);
        if drive == REMOTE || tick_rate <= 0 {
            return now;
        }
        #[allow(clippy::cast_precision_loss)] // a tick rate
        let alpha = if drive == LOCAL {
            read::<f64>(controller, &k.accumulator) / (1.0 / tick_rate as f64)
        } else {
            Engine::singleton().get_physics_interpolation_fraction()
        }
        .clamp(0.0, 1.0);
        let before = held::<Object>(controller, &k.previous)
            .map(|s| read::<PackedFloat64Array>(&s, &k.columns))
            .unwrap_or_default();
        let [x, y, z, ..] = *before.as_slice() else {
            return now;
        };
        #[allow(clippy::cast_possible_truncation)] // the engine's own vectors
        Vector3::new(x as f32, y as f32, z as f32).lerp(now, alpha as f32)
    })
}

/// The player's figure for this frame, shown or hidden: made on the first frame it is shown, and dressed again when what
/// it is `wanted` for or the avatar changed (`redress`: every time, for a class with its own idea of either).
pub(crate) fn figure(
    player: &mut Gd<Object>,
    shown: bool,
    wanted: &Variant,
    redress: bool,
) -> Option<Gd<Node3D>> {
    KEYS.with(|k| {
        let have = held::<Node3D>(player, &k.figure);
        if have.is_none() && !shown {
            return None;
        }
        if have.is_none()
            || redress
            || player.get(&k.dressed_for) != *wanted
            || player.get(&k.dressed_as) != player.get(&k.avatar)
        {
            player.call(&k.dress, std::slice::from_ref(wanted));
        }
        let mut figure = have.or_else(|| held::<Node3D>(player, &k.figure))?;
        if figure.is_visible() != shown {
            figure.set_visible(shown);
        }
        Some(figure)
    })
}

/// `GSPlayerFigure.set_motion` and `pose`, on the ground or in the air as its controller is.
pub(crate) fn pose(figure: &mut Gd<Node3D>, at: Vector3, now: &Moving, posed: &mut Posed) {
    KEYS.with(|k| {
        let own = FIGURES.own(figure);
        let motion = Motion {
            speed: now.speed(),
            vertical: f64::from(now.velocity.y),
            on_floor: now.grounded,
            crouched: now.crouch > 0.5,
            downed: false,
            seated: false,
            aim: now.pitch.to_radians(),
        };
        let person = held::<Node>(figure, &k.person);
        if own & SET_MOTION != 0 {
            let told = vdict! {
                "on_floor" => motion.on_floor,
                "vertical" => motion.vertical,
                "crouched" => motion.crouched,
                "aim" => motion.aim,
            };
            figure.call(&k.set_motion, &[told.to_variant()]);
        } else if let Some(mut person) = person.clone() {
            super::set_motion(&mut person, &motion);
        }
        let yaw = now.yaw.to_radians();
        if own & POSE != 0 {
            let (at, yaw, speed) = (at.to_variant(), yaw.to_variant(), motion.speed.to_variant());
            figure.call(&k.pose, &[at, yaw, speed]);
            return;
        }
        figure.set_global_position(at);
        #[allow(clippy::cast_possible_truncation)] // the engine's own vectors
        figure.set_rotation(Vector3::new(0.0, yaw as f32, 0.0));
        let Some(mut person) = person else {
            return;
        };
        if !read::<bool>(figure, &k.posed) {
            write(figure, &k.posed, true);
        }
        let delta = super::frame_delta(&mut person);
        posed.add(&person, motion.speed, delta);
    });
}

/// The marker of a player that has a beacon now, made by the script (`_make_marker`) the first time; without one, any marker goes.
pub(crate) fn marker(player: &mut Gd<Object>, on: bool, with: &[Variant]) -> Option<Gd<Node3D>> {
    KEYS.with(|k| {
        let have = held::<Node3D>(player, &k.beacon_marker);
        if !on {
            if let Some(mut old) = have {
                old.queue_free();
                write(player, &k.beacon_marker, Variant::nil());
            }
            return None;
        }
        have.or_else(|| {
            player.call(&k.new_marker, with);
            held(player, &k.beacon_marker)
        })
    })
}

/// Puts a marker where its player is drawn and advances it. Returns whether it pinged.
pub(crate) fn beacon(marker: &mut Gd<Node3D>, at: Vector3, local_view: bool, delta: f64) -> bool {
    KEYS.with(|k| {
        if read::<bool>(marker, &k.local_view) != local_view {
            write(marker, &k.local_view, local_view);
        }
    });
    marker.set_global_position(at);
    super::advance(marker, delta)
}

/// What a frame hands back: how many are shown, then `GSHumanoidFigureBatch.animate_all`'s three lists.
pub(crate) fn answer(shown: i64, posed: Posed) -> VarArray {
    varray![shown, &posed.figures, &posed.speeds, &posed.deltas]
}
