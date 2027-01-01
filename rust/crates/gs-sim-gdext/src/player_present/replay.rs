//! The last moment of a round, recorded and replayed: Deathrun's `DrKillcam`, Buses From Hell's `BfhKillcam` and
//! Wipeout's `WoKillcam`.
//!
//! `record` is every drawn body as one frame of `GSKillcamBuffer`, `pose` puts every body (and bus) where two recorded
//! frames say, over what presentation just drew. The scripts keep the camera, the banner and what comes after.

use super::{Moving, Posed, controller, crowd, moving, state};
use crate::names::{held, names, read};
use crate::stock::Stock;
use godot::builtin::{AnyDictionary, EulerOrder};
use godot::classes::{Node, Node3D};
use godot::prelude::*;
use std::collections::HashMap;
use std::f64::consts::TAU;

names!(Keys {
    player_id,
    display_name,
    figure,
    riding,
    ridden,
    person,
    drawn_position,
    held_id,
    watching,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// Whose rows these are.
const DEATHRUN: i64 = 0;
const WIPEOUT: i64 = 2;

/// `DrPlayer.EYE_HEIGHT` and `BfhPlayer.EYE_HEIGHT`.
const EYE_HEIGHT: f32 = 1.6;
/// `WoPlayer.EYE_HEIGHT`.
const WIPEOUT_EYE_HEIGHT: f32 = 1.63;
/// `BfhKillcam.CAB_RISE`: how far above a runner's eyes a driver's are.
const CAB_RISE: f32 = 0.9;
/// Where on the one it happened to the camera looks.
const CHEST: f32 = 1.2;

const PLACE: u32 = 1;
static RIDERS: Stock = Stock::new("bfh_player.gd", &["drawn_position"]);

/// The round's replay. One a client.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimRoundReplay {
    /// Each hand by player: what it held last, and that as the number a frame carries.
    hands: HashMap<InstanceId, (Vector4i, f64)>,
    _base: Base<RefCounted>,
}

fn lerp(from: f64, to: f64, way: f64) -> f64 {
    from + (to - from) * way
}

/// `lerp_angle`.
fn turn(from: f64, to: f64, way: f64) -> f64 {
    let far = (to - from) % TAU;
    from + ((2.0 * far) % TAU - far) * way
}

fn num(row: &VarArray, at: usize) -> f64 {
    row.get(at)
        .and_then(|v| v.try_to_relaxed::<f64>().ok())
        .unwrap_or(0.0)
}

/// `GSKillPov.hash_of`.
fn hash_of(id: &str) -> f64 {
    if id.is_empty() {
        return 0.0;
    }
    #[allow(clippy::cast_precision_loss)] // 24 bits
    let hash = (GString::from(id)
        .to_variant()
        .call("hash", &[])
        .try_to_relaxed::<i64>()
        .unwrap_or(0)
        & 0xFF_FFFF) as f64;
    hash
}

/// The bus `player` is in, when it is in one.
fn ridden(k: &Keys, player: &Gd<Object>) -> Option<Gd<Node3D>> {
    if read::<bool>(player, &k.riding) {
        held::<Node3D>(player, &k.ridden)
    } else {
        None
    }
}

#[godot_api]
impl GSSimRoundReplay {
    /// This frame by player id: where each body (or bus) was drawn, not where the tick put it. `kind` 0 is Deathrun's row
    /// `[feet, yaw, pitch, alive, ground speed, weapon]`, 1 Buses From Hell's `[at, yaw, pitch, alive, ground speed, bus
    /// transform or null]`, 2 Wipeout's `[feet, yaw, pitch, alive and running, ground speed]`, by the key `players` has.
    /// `own` is the player this client predicts, null when nobody is drawn from the network.
    #[func]
    pub(crate) fn record(
        &mut self,
        players: AnyDictionary,
        own: Option<Gd<Object>>,
        networked: bool,
        kind: i64,
    ) -> VarDictionary {
        crate::calls::hit("GSSimRoundReplay.record");
        let mut shot = VarDictionary::new();
        KEYS.with(|k| {
            for (key, mut player) in crowd::everybody(&players) {
                let Some(controller) = controller(&player) else {
                    continue;
                };
                let Some(st) = state(&controller) else {
                    continue;
                };
                let now = moving(&st);
                if kind == WIPEOUT {
                    let alive = crowd::alive(&player) && !read::<bool>(&player, &k.watching);
                    let row = varray![now.position, now.yaw, now.pitch, alive, now.speed()];
                    shot.set(key.to_string(), &row);
                    continue;
                }
                let row = if kind == DEATHRUN {
                    let remote = networked && own.as_ref() != Some(&player);
                    let feet = crowd::drawn(&player, Some(&controller), remote);
                    let (alive, weapon) = self.armed(k, &mut player);
                    varray![feet, now.yaw, now.pitch, alive, now.speed(), weapon]
                } else {
                    let bus = ridden(k, &player);
                    let at = if RIDERS.own(&player) & PLACE != 0 {
                        player
                            .call(&k.drawn_position, &[])
                            .try_to()
                            .unwrap_or_default()
                    } else if let Some(bus) = &bus {
                        bus.get_global_position()
                    } else {
                        player
                            .clone()
                            .try_cast::<Node3D>()
                            .map_or(Vector3::ZERO, |n| n.get_global_position())
                    };
                    let bus = bus.map_or(Variant::nil(), |b| b.get_global_transform().to_variant());
                    varray![
                        at,
                        now.yaw,
                        now.pitch,
                        crowd::alive(&player),
                        now.speed(),
                        &bus
                    ]
                };
                shot.set(player.get(&k.player_id).to_string(), &row);
            }
        });
        shot
    }

    /// Everybody as frame `a` moving to frame `b` had them, `alpha` of the way. `touched` and `buses` keep how each figure
    /// and bus stood before, for the script to put back; `build.call(player, at)` makes a figure that is missing. Returns
    /// `eye` (when the subject is in the frame), `aux`, `target` (or null) and the figures to animate.
    #[func]
    #[allow(clippy::too_many_arguments)] // two frames, whose eyes, and what to put back
    pub(crate) fn pose(
        &self,
        players: AnyDictionary,
        frame: VarDictionary,
        subject: GString,
        victim: GString,
        behind: bool,
        mut touched: VarDictionary,
        mut buses: VarDictionary,
        build: Callable,
        kind: i64,
    ) -> VarDictionary {
        crate::calls::hit("GSSimRoundReplay.pose");
        let a = crate::any_dict::element(&frame.get("a").unwrap_or_default());
        let b = crate::any_dict::element(&frame.get("b").unwrap_or_default());
        let alpha = frame
            .get("alpha")
            .and_then(|v| v.try_to_relaxed::<f64>().ok())
            .unwrap_or(0.0);
        #[allow(clippy::cast_possible_truncation)] // engine vectors are f32
        let way = alpha as f32;
        let near_b = alpha >= 0.5;
        let mut posed = Posed::default();
        let mut eye = Variant::nil();
        let mut target = Variant::nil();
        let mut aux = PackedFloat32Array::new();
        KEYS.with(|k| {
            for (key, player) in crowd::everybody(&players) {
                let id = if kind == WIPEOUT {
                    GString::from(&key.to_string())
                } else {
                    GString::from(&player.get(&k.player_id).to_string())
                };
                let Some(to) = b.get(&id).and_then(|v| v.try_to::<VarArray>().ok()) else {
                    continue;
                };
                let from = a
                    .get(&id)
                    .and_then(|v| v.try_to::<VarArray>().ok())
                    .unwrap_or_else(|| to.clone());
                let spot = |row: &VarArray| {
                    row.get(0)
                        .and_then(|v| v.try_to::<Vector3>().ok())
                        .unwrap_or_default()
                };
                let at = spot(&from).lerp(spot(&to), way);
                let yaw = turn(num(&from, 1).to_radians(), num(&to, 1).to_radians(), alpha);
                let pitch = lerp(num(&from, 2), num(&to, 2), alpha);
                let speed = lerp(num(&from, 4), num(&to, 4), alpha);
                let near = if near_b { &to } else { &from };
                let alive = near.get(3).is_some_and(|v| v.booleanize());
                let riding = kind != DEATHRUN && near.get(5).is_some_and(|v| !v.is_nil());
                if riding {
                    ride(k, &player, &from, &to, way, &mut buses);
                }
                let mine = id == subject;
                if mine {
                    let rise = match (kind, riding) {
                        (WIPEOUT, _) => WIPEOUT_EYE_HEIGHT,
                        (_, true) => EYE_HEIGHT + CAB_RISE,
                        (_, false) => EYE_HEIGHT,
                    };
                    #[allow(clippy::cast_possible_truncation)] // engine vectors are f32
                    let look = Vector3::new(pitch.to_radians() as f32, yaw as f32, 0.0);
                    let basis = Basis::from_euler(EulerOrder::YXZ, look);
                    eye = Transform3D::new(basis, at + Vector3::new(0.0, rise, 0.0)).to_variant();
                    if kind == DEATHRUN {
                        #[allow(clippy::cast_possible_truncation)] // a 24 bit number
                        aux.extend((5..to.len()).map(|i| num(&to, i) as f32));
                    }
                } else if !victim.is_empty()
                    && if kind == WIPEOUT {
                        id == victim
                    } else {
                        player.get(&k.display_name).to_string() == victim.to_string()
                    }
                {
                    target = (at + Vector3::new(0.0, CHEST, 0.0)).to_variant();
                }
                // Behind the killer its own body is in shot, so it is drawn. Deathrun's is, dead or not.
                let shown = match (mine, kind) {
                    (true, DEATHRUN) => behind,
                    (true, _) => behind && alive && !riding,
                    (false, _) => alive && !riding,
                };
                let Some(mut figure) = figure(k, &player, at, shown, &build, &mut touched) else {
                    continue;
                };
                if kind == DEATHRUN || kind == WIPEOUT {
                    #[allow(clippy::cast_possible_truncation)] // engine vectors are f32
                    let body = Moving {
                        velocity: Vector3::new(speed as f32, 0.0, 0.0),
                        grounded: true,
                        yaw: yaw.to_degrees(),
                        pitch,
                        ..Moving::default()
                    };
                    crowd::pose(&mut figure, at, &body, &mut posed);
                } else {
                    figure.set_global_position(at);
                    #[allow(clippy::cast_possible_truncation)] // engine vectors are f32
                    figure.set_rotation(Vector3::new(0.0, yaw as f32, 0.0));
                    #[cfg(all(feature = "buses", feature = "vehicle"))]
                    if let Some(mut person) = held::<Node>(&figure.upcast::<Object>(), &k.person) {
                        super::set_aim(&mut person, pitch.to_radians());
                    }
                }
            }
        });
        let mut out = VarDictionary::new();
        out.set("eye", &eye);
        out.set("target", &target);
        out.set("aux", &aux);
        out.set("posed", &crowd::answer(0, posed));
        out
    }

    /// `DrPlayer.is_alive`, and the held weapon as a frame's number. A stock hand is asked for its id only when what it
    /// holds changed.
    #[cfg(feature = "deathrun")]
    fn armed(&mut self, k: &Keys, player: &mut Gd<Object>) -> (bool, f64) {
        use crate::deathrun_port::draw::{held_token, lives};
        let alive = lives(player);
        let token = held_token(player);
        let who = player.instance_id();
        if let (Some(now), Some((was, hash))) = (token, self.hands.get(&who))
            && now == *was
        {
            return (alive, *hash);
        }
        let hash = hash_of(&player.call(&k.held_id, &[]).to_string());
        if let Some(now) = token {
            self.hands.insert(who, (now, hash));
        }
        (alive, hash)
    }

    #[cfg(not(feature = "deathrun"))]
    fn armed(&mut self, _k: &Keys, player: &mut Gd<Object>) -> (bool, f64) {
        (crowd::alive(player), 0.0)
    }
}

/// `player`'s bus between two frames; a frame it was not in one takes the other's.
fn ride(
    k: &Keys,
    player: &Gd<Object>,
    from: &VarArray,
    to: &VarArray,
    way: f32,
    buses: &mut VarDictionary,
) {
    let Some(mut bus) = held::<Node3D>(player, &k.ridden) else {
        return;
    };
    let was = |row: &VarArray| row.get(5).and_then(|v| v.try_to::<Transform3D>().ok());
    let (Some(from), Some(to)) = (was(from).or_else(|| was(to)), was(to).or_else(|| was(from)))
    else {
        return;
    };
    if !buses.contains_key(&bus) {
        let stood = bus.get_global_transform();
        buses.set(&bus, stood);
    }
    bus.set_global_transform(from.interpolate_with(&to, way));
}

/// `player`'s figure when it is `shown`, made if it has to be, with how it stood kept in `touched` the first time.
fn figure(
    k: &Keys,
    player: &Gd<Object>,
    at: Vector3,
    shown: bool,
    build: &Callable,
    touched: &mut VarDictionary,
) -> Option<Gd<Node3D>> {
    let mut figure = held::<Node3D>(player, &k.figure);
    if figure.is_none() && shown && build.is_valid() {
        build.call(&[player.to_variant(), at.to_variant()]);
        figure = held::<Node3D>(player, &k.figure);
    }
    let mut figure = figure?;
    if !touched.contains_key(player) {
        let stood = varray![figure.get_transform(), figure.is_visible()];
        touched.set(player, &stood);
    }
    figure.set_visible(shown);
    shown.then_some(figure)
}
