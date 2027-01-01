//! The shots a Fatal Contact killcam replays: where each body's gun stood and pointed the frame its fire count moved,
//! kept for the recording window only and capped.

use std::collections::{HashSet, VecDeque};
#[cfg(all(feature = "remote_render", feature = "world_hold", feature = "pose"))]
pub(crate) mod capture;
#[cfg(feature = "remote_render")]
mod events;
#[cfg(feature = "remote_render")]
mod players;

use godot::builtin::{AnyArray, EulerOrder};
use godot::classes::{ClassDb, Node3D};
use godot::prelude::*;

/// Most shots kept at once, oldest dropped first.
const MAX: usize = 96;
/// How far from a replayed row's time a recorded shot may sit and still be that row's shot, in seconds.
const MATCH: f64 = 0.3;

struct Shot {
    t: f64,
    id: i64,
    origin: Vector3,
    dir: Vector3,
    serial: i64,
}

impl Shot {
    fn row(&self) -> VarDictionary {
        vdict! {
            "t" => self.t, "id" => self.id, "origin" => self.origin, "dir" => self.dir, "serial" => self.serial,
        }
    }
}

/// Recorded shots, and which of them the replay has played.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcKillcamLog {
    /// A body's `[feet, yaw, pitch, alive, eye height]` row, for a shooter whose gun is not drawn.
    #[var]
    #[init(val = Callable::invalid())]
    state_fn: Callable,
    /// Seconds of shots kept.
    #[var]
    #[init(val = 9.0)]
    keep_seconds: f64,
    fires: Option<Gd<Object>>,
    fires_checked: bool,
    shots: VecDeque<Shot>,
    serial: i64,
    played: HashSet<i64>,
    #[init(val = f64::NEG_INFINITY)]
    last_t: f64,
}

fn object(of: &Gd<Object>, name: &str) -> Option<Gd<Object>> {
    of.get(name).try_to::<Option<Gd<Object>>>().ok().flatten()
}

/// The drawn gun's muzzle and aim, when the body and its gun are drawn.
fn muzzle(player: &Gd<Object>) -> Option<(Vector3, Vector3)> {
    let mut held = object(player, "held")?.try_cast::<Node3D>().ok()?;
    let body = object(player, "body_mesh")?.try_cast::<Node3D>().ok()?;
    if !held.is_inside_tree() || !body.is_visible() || !held.has_method("muzzle_transform") {
        return None;
    }
    static CARRY: crate::stock::Stock =
        crate::stock::Stock::new("aw_world_model_carry.gd", &["muzzle_transform"]);
    static FIT: crate::stock::Stock =
        crate::stock::Stock::new("aw_world_model_fit.gd", &["muzzle_direction"]);
    let model = held.clone().upcast::<Object>();
    if CARRY.extends(&model)
        && CARRY.own(&model) == 0
        && FIT.extends(&model)
        && FIT.own(&model) == 0
    {
        let at = crate::gs_weapon::world_shot::mouth(&held);
        let dir = if let Some(weapon) =
            object(&model, "_weapon").and_then(|w| w.try_cast::<Node3D>().ok())
            && let Some(art) = object(&model, "_art")
        {
            (weapon.get_global_basis() * art.get("model_forward").to::<Vector3>()).normalized()
        } else {
            -held.get_global_basis().col_c().normalized()
        };
        return Some((at.origin, dir));
    }
    let at = held
        .call("muzzle_transform", &[])
        .try_to::<Transform3D>()
        .ok()?;
    let dir = held
        .call("muzzle_direction", &[])
        .try_to::<Vector3>()
        .ok()?;
    Some((at.origin, dir))
}

impl GSSimFcKillcamLog {
    /// The muzzle and aim of a shooter whose gun is not drawn, from its state row.
    fn eye(&self, player: &Gd<Object>) -> Option<(Vector3, Vector3)> {
        if !self.state_fn.is_valid() {
            return None;
        }
        #[cfg(all(feature = "remote_render", feature = "world_hold", feature = "pose"))]
        let row = if self.state_fn.method_name().is_some_and(|m| m == "state_of") {
            Self::body_state(player.clone())
        } else {
            self.state_fn
                .call(&[player.to_variant()])
                .try_to::<VarArray>()
                .ok()?
        };
        #[cfg(not(all(feature = "remote_render", feature = "world_hold", feature = "pose")))]
        let row = self
            .state_fn
            .call(&[player.to_variant()])
            .try_to::<VarArray>()
            .ok()?;
        if row.len() < 5 {
            return None;
        }
        let num = |i: usize| row.at(i).try_to_relaxed::<f64>().unwrap_or(0.0);
        let feet = row.at(0).try_to::<Vector3>().ok()?;
        let turn = Vector3::new(num(2).to_radians() as f32, num(1).to_radians() as f32, 0.0);
        let look = Basis::from_euler(EulerOrder::YXZ, turn);
        Some((feet + Vector3::new(0.0, num(4) as f32, 0.0), -look.col_c()))
    }

    fn note(&mut self, now: f64, player: &Gd<Object>) {
        let Some((origin, dir)) = muzzle(player).or_else(|| self.eye(player)) else {
            return;
        };
        if !origin.is_finite() || !dir.is_finite() || dir.is_zero_approx() {
            return;
        }
        self.serial += 1;
        self.shots.push_back(Shot {
            t: now,
            id: player.get("player_id").try_to_relaxed::<i64>().unwrap_or(0),
            origin,
            dir: dir.normalized(),
            serial: self.serial,
        });
    }
}

#[godot_api]
impl GSSimFcKillcamLog {
    #[constant]
    const MAX_SHOTS: i64 = MAX as i64;

    /// Notes a shot for every body of `players` whose fire count moved since the last call.
    #[func]
    pub(crate) fn record(&mut self, now: f64, players: AnyArray) {
        crate::calls::hit("GSSimFcKillcamLog.record");
        if !self.fires_checked {
            self.fires_checked = true;
            let class = StringName::from("GSSimKillcamFires");
            if ClassDb::singleton().class_exists(&class) {
                self.fires = ClassDb::singleton()
                    .instantiate(&class)
                    .try_to::<Gd<Object>>()
                    .ok();
            }
        }
        let fired = self.fires.as_mut().and_then(|f| {
            #[cfg(all(
                feature = "killview",
                feature = "world_hold",
                feature = "motor",
                feature = "players",
                feature = "events",
                feature = "weapon"
            ))]
            if let Ok(mut native) = f
                .clone()
                .try_cast::<crate::killcam_fires::GSSimKillcamFires>()
            {
                return Some(native.bind_mut().fired(players.clone()));
            }
            f.call("fired", &[players.to_variant()])
                .try_to::<PackedInt32Array>()
                .ok()
        });
        for &at in fired.iter().flat_map(|f| f.as_slice()) {
            if let Ok(player) = players.at(at as usize).try_to::<Gd<Object>>() {
                self.note(now, &player);
            }
        }
        while self.shots.len() > MAX
            || self
                .shots
                .front()
                .is_some_and(|s| now - s.t > self.keep_seconds)
        {
            self.shots.pop_front();
        }
    }

    /// The recorded shot of `id` nearest `at` that has not been replayed yet; empty when none was recorded.
    #[func]
    pub(crate) fn take(&mut self, id: i64, at: f64) -> VarDictionary {
        crate::calls::hit("GSSimFcKillcamLog.take");
        if at < self.last_t - 0.001 {
            self.played.clear();
        }
        self.last_t = at;
        let mut best: Option<&Shot> = None;
        let mut best_gap = MATCH;
        for shot in &self.shots {
            if shot.id != id || self.played.contains(&shot.serial) {
                continue;
            }
            let gap = (shot.t - at).abs();
            if gap <= best_gap {
                best_gap = gap;
                best = Some(shot);
            }
        }
        match best {
            Some(shot) => {
                self.played.insert(shot.serial);
                shot.row()
            }
            None => VarDictionary::new(),
        }
    }

    /// Every shot kept, oldest first; for suites and tools.
    #[func]
    fn rows(&self) -> Array<VarDictionary> {
        crate::calls::hit("GSSimFcKillcamLog.rows");
        let mut out = Array::new();
        for shot in &self.shots {
            out.push(&shot.row());
        }
        out
    }

    /// Forgets everything, for a new match.
    #[func]
    fn clear(&mut self) {
        crate::calls::hit("GSSimFcKillcamLog.clear");
        self.shots.clear();
        if let Some(fires) = &mut self.fires {
            fires.call("clear", &[]);
        }
        self.played.clear();
        self.last_t = f64::NEG_INFINITY;
    }
}
