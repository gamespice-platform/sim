//! `GSSimZzSmallTicks`: Zombie Zone's small server ticks and its killcam's recorder, whole in one call each. The state
//! stays the scripts' fields; a script method runs only for what fell due (a landing, an effect that ended, a body lost).

mod sky;

pub(crate) fn end_round(boxes: &mut Obj) {
    crate::zz_rules_box::expiry::round(boxes);
}

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{Node3D, RandomNumberGenerator};
use godot::prelude::*;

use crate::deadlines::over;
use crate::game_frame::{float, obj};
use crate::zz_survivor::{is_alive, motor_state};
use crate::zz_tick::{Obj, as_obj, flag, int, rows};

/// `GSKillcam.State.PLAYING`.
const PLAYING: i64 = 2;
/// `ZzPlayer.Life.DOWN`.
const DOWN: i64 = 1;
/// The recorder's key for the zombies' rows.
const ZOMBIES: &str = "~zombies";

fn seconds_of(game: &Obj) -> f64 {
    crate::zz_asks::now(game)
}

fn callable(of: &Obj, name: &str) -> Option<Callable> {
    let held = of.get(name).try_to::<Callable>().ok();
    held.filter(Callable::is_valid)
}

/// The places in `list` whose time under `key` (plus what is under `plus`) has come, last first.
fn due(list: &AnyArray, key: &str, plus: &str, now: f64) -> Vec<usize> {
    let (key, plus) = (GString::from(key), GString::from(plus));
    let mut out: Vec<usize> = list
        .iter_shared()
        .enumerate()
        .filter(|(_, row)| over(row, &key, &plus, now))
        .map(|(at, _)| at)
        .collect();
    out.reverse();
    out
}

/// `ZzSkyField.span`: a param as (min, max).
fn span(params: &VarDictionary, key: &str, low: f32, high: f32) -> Vector2 {
    let raw = params.get(key).unwrap_or_default();
    if let Ok(both) = raw.try_to::<Vector2>() {
        return both;
    }
    let one = |v: &Variant| {
        v.try_to::<f64>()
            .or_else(|_| v.try_to::<i64>().map(|n| n as f64))
            .ok()
    };
    let list = rows(&raw);
    if let (Some(first), Some(last)) = (list.first(), list.last()) {
        let (low, high) = (one(first).unwrap_or(0.0), one(last).unwrap_or(0.0));
        return Vector2::new(low as f32, high as f32);
    }
    one(&raw).map_or(Vector2::new(low, high), |v| {
        Vector2::new(v as f32, v as f32)
    })
}

/// `ZzSkyField.draw`: one draw of the field's own generator.
fn draw(rng: &mut Gd<RandomNumberGenerator>, of: Vector2) -> f64 {
    if of.x >= of.y {
        f64::from(of.x)
    } else {
        f64::from(rng.randf_range(of.x, of.y))
    }
}

/// What differs between the two kinds of shower.
struct Shower {
    interval: (f32, f32),
    planes: bool,
}

/// One run of a strike or a shower. True once it is over and everything has landed.
fn run_on(
    of: &mut Obj,
    rng: &mut Gd<RandomNumberGenerator>,
    run: &mut VarDictionary,
    now: f64,
    kind: &Shower,
) -> bool {
    let time = |run: &VarDictionary, key: &str| float(&run.get(key).unwrap_or_default());
    let live = now < time(run, "until");

    if live && kind.planes {
        let planes = run.get("planes").and_then(|p| p.try_to::<AnyArray>().ok());
        if let Some(planes) = planes {
            for at in due(&planes, "start", "seconds", now).into_iter().rev() {
                sky::fly(of, rng, run, planes.at(at), now);
            }
        }
    }
    if live && now >= time(run, "next") {
        let params = run
            .get("params")
            .and_then(|p| p.try_to::<VarDictionary>().ok())
            .unwrap_or_default();
        let gap = span(&params, "interval", kind.interval.0, kind.interval.1);
        run.set("next", &(now + draw(rng, gap).max(0.05)).to_variant());
        if kind.planes {
            sky::release(of, rng, run, now);
        } else {
            let count = draw(rng, span(&params, "count", 1.0, 3.0)).round() as i64;
            for _ in 0..count.max(1) {
                sky::drop_rock(of, rng, run, now);
            }
        }
    }
    let falling = run.get("falling").and_then(|f| f.try_to::<AnyArray>().ok());
    let Some(mut falling) = falling else {
        return !live;
    };
    for at in due(&falling, "at_time", "", now) {
        if at < falling.len() {
            sky::impact(of, rng, run, falling.at(at), kind.planes);
        }
        if at < falling.len() {
            falling.remove(at);
        }
    }
    !live && falling.is_empty()
}

fn shower(mut of: Obj, rng: &mut Gd<RandomNumberGenerator>, now: f64, kind: &Shower) {
    let Ok(mut runs) = of.get("_runs").try_to::<VarDictionary>() else {
        return;
    };
    let ids: Vec<Variant> = runs.iter_shared().map(|(id, _)| id).collect();
    for id in ids {
        let run = runs.get(&id).and_then(|r| r.try_to::<VarDictionary>().ok());
        if let Some(mut run) = run
            && run_on(&mut of, rng, &mut run, now, kind)
        {
            runs.remove(&id);
        }
    }
}

fn running(of: &Option<Obj>) -> bool {
    of.as_ref().is_some_and(|o| {
        o.get("_runs")
            .try_to::<VarDictionary>()
            .is_ok_and(|r| !r.is_empty())
    })
}

/// `ZzClientBoard.drawn_position`: a predicted body between its ticks, a mirrored one where it stands.
fn feet(player: &Obj, controller: &Obj, remote: bool) -> Vector3 {
    if remote {
        let node = player.clone().try_cast::<Node3D>();
        return node.map_or(Vector3::ZERO, |n| n.get_global_position());
    }
    #[cfg(all(feature = "killview", feature = "present"))]
    {
        static DRAW: crate::stock::Stock =
            crate::stock::Stock::new("gs_fps_controller_render.gd", &["render_position"]);
        if DRAW.extends(controller) && DRAW.own(controller) == 0 {
            return crate::player_controller::controller_draw::render_position(controller.clone());
        }
    }
    let mut controller = controller.clone();
    let at = controller.call("render_position", &[]);
    at.try_to().unwrap_or(Vector3::ZERO)
}

/// `[feet, yaw, pitch, alive, ground speed, downed]` of one survivor.
fn recorded(player: &Obj, remote: bool) -> Option<VarArray> {
    let controller = obj(player, "controller")?;
    let state = motor_state(&controller)?;
    let velocity: Vector3 = crate::fps_state::get(&state, "velocity")
        .try_to()
        .unwrap_or(Vector3::ZERO);
    Some(varray![
        feet(player, &controller, remote),
        &crate::fps_state::get(&state, "yaw"),
        &state.get("pitch"),
        is_alive(player),
        f64::from(Vector2::new(velocity.x, velocity.z).length()),
        int(player, "life") == DOWN
    ])
}

/// Zombie Zone's small server ticks and its killcam's recorder.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzSmallTicks {}

#[godot_api]
impl GSSimZzSmallTicks {
    #[func]
    fn killcam_players(&self, client: Obj) -> AnyArray {
        crate::calls::hit("GSSimZzSmallTicks.killcam_players");
        obj(&client, "game")
            .map(|game| crate::zz_asks::dict(&game, "players").values_array())
            .unwrap_or_else(crate::any_dict::no_array)
    }

    #[func]
    fn killcam_player(&self, id: StringName, client: Obj) -> Variant {
        crate::calls::hit("GSSimZzSmallTicks.killcam_player");
        obj(&client, "game")
            .and_then(|game| crate::zz_asks::dict(&game, "players").get(&id.to_variant()))
            .unwrap_or_default()
    }

    #[func]
    fn killcam_zombies(&self, client: Obj) -> VarArray {
        crate::calls::hit("GSSimZzSmallTicks.killcam_zombies");
        let (Some(world), Some(player)) = (obj(&client, "world_view"), obj(&client, "player"))
        else {
            return VarArray::new();
        };
        let centre = player.get("global_position").to::<Vector3>();
        #[cfg(all(feature = "figure", feature = "present"))]
        if let Ok(views) = world
            .get("_views")
            .try_to::<Gd<crate::zz::views::GSSimZombieViews>>()
        {
            return views.bind().around(centre, 40.);
        }
        #[cfg(not(all(feature = "figure", feature = "present")))]
        let _ = (world, centre);
        VarArray::new()
    }

    #[func]
    fn killcam_mode(&self, client: Obj) -> i64 {
        crate::calls::hit("GSSimZzSmallTicks.killcam_mode");
        int(&client, "_killcam_camera")
    }

    #[func]
    fn killcam_time(&self) -> f64 {
        crate::calls::hit("GSSimZzSmallTicks.killcam_time");
        crate::zz_tick::usec() as f64 / 1_000_000.
    }

    fn recorder(call: &Callable, method: &str) -> Option<Gd<Self>> {
        if call.method_name()? != StringName::from(method) {
            return None;
        }
        call.object()?.try_cast::<Self>().ok()
    }

    /// `ZzKillcam.frame`: records the frame that was just drawn, unless the replay itself is on screen.
    #[func]
    pub(crate) fn killcam(killcam: Obj) {
        crate::calls::hit("GSSimZzSmallTicks.killcam");
        if let Some(replay) = obj(&killcam, "killcam")
            && int(&replay, "state") == PLAYING
        {
            return;
        }
        let (Some(players), Some(now)) = (
            callable(&killcam, "players_fn"),
            callable(&killcam, "now_fn"),
        ) else {
            return;
        };
        let client = obj(&killcam, "client");
        let own = client.as_ref().and_then(|c| obj(c, "player"));
        let online = client
            .as_ref()
            .and_then(|c| obj(c, "net"))
            .is_some_and(|net| {
                #[cfg(feature = "net_core")]
                return crate::net_frame::running(&net);
                #[cfg(not(feature = "net_core"))]
                net.clone().call("is_running", &[]).booleanize()
            });
        let mut shot = VarDictionary::new();
        let roster = match (Self::recorder(&players, "killcam_players"), client.as_ref()) {
            (Some(ticks), Some(client)) => {
                ticks.bind().killcam_players(client.clone()).to_variant()
            }
            _ => players.call(&[]),
        };
        for player in rows(&roster).iter().filter_map(as_obj) {
            let remote = online && own.as_ref() != Some(&player);
            if let Some(row) = recorded(&player, remote) {
                shot.set(&player.get("player_id").stringify(), &row.to_variant());
            }
        }
        if let Some(zombies) = callable(&killcam, "zombies_fn") {
            let nearby = match (Self::recorder(&zombies, "killcam_zombies"), client.as_ref()) {
                (Some(ticks), Some(client)) => {
                    ticks.bind().killcam_zombies(client.clone()).to_variant()
                }
                _ => zombies.call(&[]),
            };
            shot.set(ZOMBIES, &nearby);
        }
        if let Some(mut buffer) = obj(&killcam, "buffer") {
            let time = match Self::recorder(&now, "killcam_time") {
                Some(ticks) => ticks.bind().killcam_time().to_variant(),
                None => now.call(&[]),
            };
            #[cfg(feature = "killview")]
            {
                static BUFFER: crate::stock::Stock =
                    crate::stock::Stock::new("gs_killcam_buffer.gd", &["push_frame"]);
                if BUFFER.extends(&buffer)
                    && BUFFER.own(&buffer) == 0
                    && let Ok(mut native) = buffer
                        .get("_ring")
                        .try_to::<Gd<crate::killcam_stage::GSSimKillcamRing>>()
                {
                    native
                        .bind_mut()
                        .push(crate::game_frame::float(&time), shot);
                    return;
                }
            }
            buffer.call("push_frame", &[time, shot.to_variant()]);
        }
    }

    /// `ZzGrenades.tick`: the seen spots that ran out, the fire zones, the grenades in the air.
    #[func]
    pub(crate) fn grenades(grenades: Obj) {
        crate::calls::hit("GSSimZzSmallTicks.grenades");
        let Some(game) = obj(&grenades, "game") else {
            return;
        };
        if let Ok(mut spots) = grenades.get("_spots").try_to::<AnyArray>()
            && !spots.is_empty()
        {
            let now = seconds_of(&game);
            for at in (0..spots.len()).rev() {
                let until = spots.at(at).try_to::<AnyDictionary>().ok();
                let until = until.and_then(|spot| spot.get("until"));
                if until.is_none_or(|until| float(&until) <= now) {
                    spots.remove(at);
                }
            }
        }
        let rate = int(&game, "tick_rate").max(1);
        if let Some(mut zones) = obj(&grenades, "zones") {
            crate::gs_weapon::grenade_effects::tick(&mut zones, 1.0 / rate as f64);
        }
        #[cfg(all(feature = "figure", feature = "present"))]
        if !grenades.get("_native").is_nil() {
            crate::zz::hazards::GSSimZombieHazards::fly_grenades(grenades, rate);
        }
    }

    /// `ZzBoxes.tick`: ends the effects whose time is up and ticks the handlers of the others.
    #[func]
    pub(crate) fn boxes(mut boxes: Obj, delta: f64) {
        crate::calls::hit("GSSimZzSmallTicks.boxes");
        let Some(game) = obj(&boxes, "game") else {
            return;
        };
        let effects = |of: &Obj| {
            of.get("effects")
                .try_to::<AnyArray>()
                .unwrap_or_else(|_| VarArray::new().upcast_any_array())
        };
        let held = effects(&boxes);
        if held.is_empty() {
            return;
        }
        let ended = due(&held, "until", "", seconds_of(&game));
        if !ended.is_empty() {
            let gone: VarArray = ended.into_iter().rev().map(|at| held.at(at)).collect();
            crate::zz_rules_box::expiry::end(&mut boxes, gone);
        }
        // Read again: ending one replaces the list, and a handler may add to it.
        let live = effects(&boxes);
        let mut at = 0;
        while let Some(effect) = live.get(at) {
            at += 1;
            let handler = effect
                .try_to::<AnyDictionary>()
                .ok()
                .and_then(|e| e.get("handler"));
            if let Some(handler) = handler.as_ref().and_then(as_obj) {
                crate::zz_rules_box::run(&handler, &boxes, &effect, delta);
            }
        }
    }

    /// `ZzSkySystems.tick`: a slice of a new map's sky while it is still being read, then the strikes and the showers.
    #[func]
    pub(crate) fn sky(sky: Obj) {
        crate::calls::hit("GSSimZzSmallTicks.sky");
        let Some(mut field) = obj(&sky, "field") else {
            return;
        };
        let Some(game) = obj(&field, "game") else {
            return;
        };
        if let Some(map) = obj(&game, "map")
            && (map.instance_id().to_i64()
                != field.get("_map_id").try_to_relaxed::<i64>().unwrap_or(0)
                || flag(&field, "_reading")
                || flag(&field, "_picking"))
        {
            sky::warm(&mut field, &game, &map);
        }
        let (strikes, meteors) = (obj(&sky, "airstrike"), obj(&sky, "meteors"));
        if !running(&strikes) && !running(&meteors) {
            return;
        }
        let Ok(mut rng) = field.get("rng").try_to::<Gd<RandomNumberGenerator>>() else {
            return;
        };
        let now = seconds_of(&game);
        if let Some(strikes) = strikes {
            let kind = Shower {
                interval: (0.3, 1.2),
                planes: true,
            };
            shower(strikes, &mut rng, now, &kind);
        }
        if let Some(meteors) = meteors {
            let kind = Shower {
                interval: (0.6, 2.0),
                planes: false,
            };
            shower(meteors, &mut rng, now, &kind);
        }
    }

    /// `ZzPossession.tick`: feeds the held bodies, and tells the script's rules of each that is gone.
    #[func]
    pub(crate) fn possession(mut possession: Obj, fire: i64, shove: i64) {
        crate::calls::hit("GSSimZzSmallTicks.possession");
        let holds = possession.get("holds");
        if !holds
            .try_to::<AnyDictionary>()
            .is_ok_and(|held| !held.is_empty())
        {
            return;
        }
        let (Some(mut native), Some(game)) =
            (obj(&possession, "_native"), obj(&possession, "game"))
        else {
            return;
        };
        let npcs = obj(&game, "horde")
            .and_then(|horde| obj(&horde, "spawner"))
            .map_or_else(|| VarDictionary::new().to_variant(), |s| s.get("_npcs"));
        let lost =
            if let Ok(holds_native) = native.clone().try_cast::<crate::zz_holds::GSSimZzHolds>() {
                holds_native.bind().possessed(
                    holds.to(),
                    game.get("players").to(),
                    npcs.to(),
                    fire,
                    shove,
                )
            } else {
                native
                    .call(
                        "possessed",
                        vslice![holds, game.get("players"), npcs, fire, shove],
                    )
                    .to()
            };
        for id in lost.iter_shared() {
            crate::zz_holds::body_lost(&mut possession, &id);
        }
    }

    /// `ZzPlayer.sample_input`: this tick's input of a body played on this machine, into its motor.
    #[func]
    fn sample(player: Obj, delta: f64) {
        crate::calls::hit("GSSimZzSmallTicks.sample");
        crate::zz_roster::sample_input(&player, delta);
    }

    /// `ZzKillcam._apply`: poses the bodies and the camera for the replay's frame that is due.
    #[func]
    fn replay(killcam: Obj, sample: VarDictionary) {
        crate::calls::hit("GSSimZzSmallTicks.replay");
        crate::zz_killcam_play::apply(killcam, &sample);
    }

    /// The same as the replay's `frame_drawn`, with the killcam bound.
    #[func]
    fn replayed(sample: VarDictionary, killcam: Obj) {
        crate::calls::hit("GSSimZzSmallTicks.replayed");
        Self::replay(killcam, sample);
    }

    /// `ZzPlayer.step_controller`: one motor tick at the pace of the rig in hand.
    #[func]
    fn step(player: Obj, tick: i64, delta: f64) {
        crate::calls::hit("GSSimZzSmallTicks.step");
        if let Some(controller) = obj(&player, "controller") {
            crate::zz_roster::step_controller(&player, &controller, tick, delta);
        }
    }
}
