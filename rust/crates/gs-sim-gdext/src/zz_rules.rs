//! game-zombie-zone's per-tick game rules: the round's phase, the win and loss check, the objectives, the module's game
//! tick and the scoreboard pings. Each works on the script object it is given and calls its events by name, so a script
//! that overrides one is still asked.

use godot::builtin::VarDictionary;
use godot::prelude::*;

type Obj = Gd<Object>;

const SURVIVORS: i64 = 1;
const IDLE: i64 = 0;
const READY: i64 = 1;
const PLAY: i64 = 2;
const DOWN_SECONDS: f64 = 2.0;

fn obj(of: &Obj, name: &str) -> Option<Obj> {
    of.get(name)
        .try_to::<Option<Obj>>()
        .ok()
        .flatten()
        .filter(|o| o.is_instance_valid())
}
fn flag(of: &Obj, name: &str) -> bool {
    of.get(name).booleanize()
}
fn real(v: &Variant) -> f64 {
    v.try_to::<f64>()
        .unwrap_or_else(|_| v.try_to::<i64>().unwrap_or_default() as f64)
}
fn num(of: &Obj, name: &str) -> f64 {
    real(&of.get(name))
}
fn int(v: &Variant) -> i64 {
    v.try_to::<i64>()
        .unwrap_or_else(|_| v.try_to::<f64>().unwrap_or_default() as i64)
}
fn vector3(v: &Variant) -> Vector3 {
    if let Ok(at) = v.try_to::<Vector3>() {
        return at;
    }
    match v.try_to::<VarArray>() {
        Ok(a) if a.len() >= 3 => Vector3::new(
            real(&a.at(0)) as f32,
            real(&a.at(1)) as f32,
            real(&a.at(2)) as f32,
        ),
        _ => Vector3::ZERO,
    }
}

fn advance_objectives(world: &mut Obj) {
    let index = int(&world.call("current_objective", &[]));
    if index < 0 {
        return;
    }
    let Ok(doc) = world.get("map_doc").try_to::<VarDictionary>() else {
        return;
    };
    let Some(o) = doc
        .get("objectives")
        .and_then(|v| v.try_to::<VarArray>().ok())
        .and_then(|a| a.get(index as usize))
        .and_then(|v| v.try_to::<VarDictionary>().ok())
    else {
        return;
    };
    let at = index.to_variant();
    let state = world
        .get("objective_states")
        .call("get", std::slice::from_ref(&at))
        .to_string();
    match state.as_str() {
        "waiting" => {
            let kind = o.get("kind").map(|v| v.to_string()).unwrap_or_default();
            if kind != "reach" {
                return;
            }
            let Some(mut roster) = obj(world, "roster") else {
                return;
            };
            let near = roster.call(
                "anybody_near",
                &[
                    world.get("players"),
                    world.get("sides"),
                    SURVIVORS.to_variant(),
                    vector3(&o.get("at").unwrap_or_default()).to_variant(),
                    o.get("radius").unwrap_or_default(),
                ],
            );
            if near.booleanize() {
                world.call("_objective_used", &[at]);
            }
        }
        "holding" => {
            let until = world
                .get("objective_progress")
                .call("get", std::slice::from_ref(&at));
            if real(&world.call("now", &[])) >= real(&until) {
                world.call("_finish_objective", &[at]);
            }
        }
        _ => {}
    }
}

fn check_round(world: &mut Obj) {
    if flag(world, "_decided") {
        return;
    }
    let Some(mut roster) = obj(world, "roster") else {
        return;
    };
    let players = world.get("players");
    let sides = world.get("sides");
    let count = roster
        .call(
            "standing",
            &[players.clone(), sides.clone(), SURVIVORS.to_variant()],
        )
        .try_to::<Vector2i>()
        .unwrap_or_default();
    if players.call("is_empty", &[]).booleanize() {
        return;
    }
    if count.y == 0 {
        let now = real(&world.call("now", &[]));
        let since = num(world, "_lost_since");
        if since < 0.0 {
            world.set("_lost_since", &now.to_variant());
        } else if now - since >= DOWN_SECONDS {
            let why = if count.x > 0 {
                "everybody is down"
            } else {
                "everybody is dead"
            };
            world.call(
                "_decide",
                &[false.to_variant(), GString::from(why).to_variant()],
            );
        }
        return;
    }
    world.set("_lost_since", &(-1.0f64).to_variant());
    if int(&world.get("phase")) != PLAY || world.call("is_survival", &[]).booleanize() {
        return;
    }
    let inside = roster.call(
        "all_in",
        &[players, sides, SURVIVORS.to_variant(), world.get("map_doc")],
    );
    if !inside.booleanize() {
        world.set("end_hold", &0.0f64.to_variant());
        return;
    }
    let held = num(world, "end_hold") + real(&world.call("delta_for_tick", &[]));
    world.set("end_hold", &held.to_variant());
    let needed = obj(world, "config").map_or(0.0, |c| num(&c, "end_hold_seconds"));
    if held >= needed {
        world.call(
            "_decide",
            &[
                true.to_variant(),
                GString::from("made it to the shelter").to_variant(),
            ],
        );
    }
}

fn advance_play(world: &mut Obj, delta: &Variant, grace: &mut Option<Obj>) {
    let mut graced = || {
        grace
            .as_mut()
            .is_some_and(|g| g.call("is_active", &[]).booleanize())
    };
    if world.call("is_survival", &[]).booleanize() && flag(world, "authoritative") && !graced() {
        let states = world.get("objective_states");
        let ready = states.call("is_empty", &[]).booleanize()
            || states.call("get", &[0.to_variant()]).to_string() == "done";
        if ready {
            if obj(world, "survival").is_none() {
                world.call("_start_survival", &[]);
            }
            if let Some(mut survival) = obj(world, "survival") {
                survival.call("tick", std::slice::from_ref(delta));
                let elapsed = match obj(&survival, "waves") {
                    Some(waves) => num(&waves, "elapsed"),
                    None => num(world, "survival_elapsed") + real(delta),
                };
                world.set("survival_elapsed", &elapsed.to_variant());
            }
        }
    }
    if let Some(mut infection) = obj(world, "infection") {
        if flag(world, "authoritative") && !graced() {
            infection.call("tick", std::slice::from_ref(delta));
        }
    }
    if let Some(mut possession) = obj(world, "possession") {
        if flag(world, "authoritative") {
            possession.call("tick", std::slice::from_ref(delta));
        }
    }
    world.call("_advance_objectives", std::slice::from_ref(delta));
    world.call("_check_round", &[]);
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzRules {}

#[godot_api]
impl GSSimZzRules {
    /// `ZzGame._advance_phase`.
    #[func]
    fn advance_phase(mut world: Obj, delta: f64) {
        crate::calls::hit("GSSimZzRules.advance_phase");
        let phase = int(&world.get("phase"));
        if phase == IDLE {
            return;
        }
        let elapsed = num(&world, "phase_elapsed") + delta;
        world.set("phase_elapsed", &elapsed.to_variant());
        if phase == READY {
            if let Some(mut horde) = obj(&world, "horde") {
                if horde.call("nav_blocks_play", &[]).booleanize() {
                    world.set("phase_elapsed", &0.0f64.to_variant());
                    return;
                }
            }
        }
        let delta = delta.to_variant();
        let mut grace = obj(&world, "grace");
        if phase == PLAY {
            if let Some(g) = grace.as_mut() {
                if g.call("is_active", &[]).booleanize() {
                    g.call("tick", std::slice::from_ref(&delta));
                }
            }
        }
        match int(&world.get("phase")) {
            READY => {
                let start =
                    obj(&world, "config").map_or(0.0, |c| num(&c, "start_grace_seconds"));
                if world.call("_anybody_left_start", &[]).booleanize()
                    || num(&world, "phase_elapsed") >= start
                {
                    world.call("_begin_play", &[]);
                } else {
                    world.call("_check_round", &[]);
                }
            }
            PLAY => advance_play(&mut world, &delta, &mut grace),
            _ => {}
        }
    }

    /// `ZzGame._check_round`.
    #[func]
    fn check_round(mut world: Obj) {
        crate::calls::hit("GSSimZzRules.check_round");
        check_round(&mut world);
    }

    /// `ZzGame._advance_objectives`.
    #[func]
    fn advance_objectives(mut world: Obj) {
        crate::calls::hit("GSSimZzRules.advance_objectives");
        advance_objectives(&mut world);
    }

    /// `ZzModule._game_tick`.
    #[func]
    fn game_tick(mut module: Obj, delta: f64, roster_interval: f64) {
        crate::calls::hit("GSSimZzRules.game_tick");
        module.call("_follow_npc_threads", &[]);
        for name in ["vote", "voteban"] {
            if let Some(mut vote) = obj(&module, name) {
                vote.call("advance", &[delta.to_variant()]);
            }
        }
        let since = num(&module, "_since_roster_check") + delta;
        let due = since >= roster_interval;
        module.set(
            "_since_roster_check",
            &(if due { 0.0 } else { since }).to_variant(),
        );
        if due {
            module.call("_keep_the_round_full", &[]);
            module.call("_note_pings", &[]);
        }
    }

    /// `ZzModule._note_pings`.
    #[func]
    fn note_pings(module: Obj) {
        crate::calls::hit("GSSimZzRules.note_pings");
        let (Some(world), Some(mut server)) = (obj(&module, "game"), obj(&module, "server")) else {
            return;
        };
        let Ok(players) = world.get("players").try_to::<VarDictionary>() else {
            return;
        };
        let sessions = server.call("playing_sessions", &[]);
        let count = int(&sessions.call("size", &[]));
        for i in 0..count {
            let Ok(session) = sessions.call("get", &[i.to_variant()]).try_to::<Obj>() else {
                continue;
            };
            let id = format!("u{}", int(&session.get("userid")));
            let who = players
                .get(StringName::from(id.as_str()))
                .and_then(|v| v.try_to::<Option<Obj>>().ok().flatten());
            if let Some(mut who) = who {
                who.set("ping_ms", &session.get("ping_ms"));
            }
        }
    }
    /// `ZzVote.advance`: the map vote's clock, and when the map's one vote opens.
    #[func]
    fn vote_advance(mut vote: Obj, delta: f64) {
        crate::calls::hit("GSSimZzRules.vote_advance");
        let Some(mut director) = obj(&vote, "director") else {
            return;
        };
        director.call("advance", &[delta.to_variant()]);
        if let Some(mut feed) = obj(&vote, "feed") {
            feed.call("poll", &[]);
        }
        if flag(&director, "hibernating") {
            return;
        }
        let asked = |name: &str| {
            let gate = vote.get(name).try_to::<Callable>().ok()?;
            gate.is_valid().then(|| gate.call(&[]).booleanize())
        };
        if asked("round_in_progress_fn") == Some(false) {
            return;
        }
        let on_map = num(&vote, "_on_map_sec") + delta;
        let early = on_map < num(&vote, "open_after_sec");
        let opened = flag(&vote, "_opened_this_map");
        let not_due = !opened && !early && asked("due_fn") == Some(false);
        vote.set("_on_map_sec", &on_map.to_variant());
        if opened || early || not_due {
            return;
        }
        let few = |list: Variant| int(&list.call("size", &[])) < 2;
        if few(vote.call("_voters", &[])) {
            return;
        }
        vote.set("_opened_this_map", &true.to_variant());
        let Some(mut source) = obj(&vote, "source") else {
            return;
        };
        if !few(source.call("choices", &[])) {
            vote.call("_open_vote", &[]);
        }
    }
}
