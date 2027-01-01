//! `GSSimZzBodies`: a tick of what Zombie Zone's survivors carry on their bodies (`ZzGame._advance_bodies` and the net of
//! `zz_footing.gd`): bleeding out, temporary health, the limp, statuses and slows, the way back from the dead, and the
//! ground they fall off. One call for the team; the script hears of deaths, rescues and moves only.

use crate::names::{held, names, read, write};
use crate::zz_modifiers::ZzModifiers;
use godot::builtin::{AnyArray, AnyDictionary, VarArray};
use godot::prelude::*;
use gs_sim_survivors::{Footing, Net, PutBack, Stance, Vec3, Why};
use std::collections::HashSet;

/// `ZzPlayer.Life`.
const UP: i64 = 0;
const DOWN: i64 = 1;
const DEAD: i64 = 2;
/// `ZzGame.SURVIVORS`.
const SURVIVORS: i64 = 1;
/// Below this the stick counts as let go.
const PUSHED: f32 = 0.5;

names!(Keys {
    // The game.
    players, sides, config, map, boxes, effects,
    // Its settings.
    downed_bleed_per_second, temp_decay_per_second, limp_health, timed_respawn, rescue_seconds, fall_rescue,
    stuck_rescue_seconds, footing_sample_every, footing_sample_move, footing_keep, footing_progress,
    // A survivor.
    player_id, entity_id, watching, life, health, temp_health, pinned_by, controller, warps,
    biled, biled_until, burning, burning_until, zapped, zapped_until, plagued, plague_until,
    goo_stacks, goo_until, box_blind, flashed, flash_until, protected_until, respawn_at, died_at,
    // Its health and its controller.
    alive, invulnerable, state, current_command, ground_ticks, move_ = "move",
});

/// The four statuses that are only a time to end at: the flag, and the time.
fn statuses(k: &Keys) -> [(&StringName, &StringName); 4] {
    [
        (&k.biled, &k.biled_until),
        (&k.burning, &k.burning_until),
        (&k.zapped, &k.zapped_until),
        (&k.plagued, &k.plague_until),
    ]
}

/// What the script is told: `Told` of `zz_game.gd`, in its order.
#[derive(Clone, Copy)]
enum Event {
    Bled = 0,
    Below = 1,
    Rescue = 2,
    Fell = 3,
    NotANumber = 4,
    Stuck = 5,
}

/// The settings of the tick.
struct Rules {
    now: f64,
    delta: f64,
    bleed: f64,
    decay: f64,
    limp: f64,
    timed_respawn: bool,
    rescue: f64,
    has_map: bool,
    net: Net,
    /// Who a box has blinded, and who one keeps from harm.
    blind: Vec<GString>,
    covered: Vec<GString>,
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzBodies {
    k: Keys,
    modifiers: ZzModifiers,
    footing: Footing,
    /// The map the samples were taken on.
    map: Option<InstanceId>,
}

/// One survivor and the objects under it.
struct Body {
    player: Gd<Object>,
    health: Option<Gd<Object>>,
    controller: Option<Gd<Object>>,
}

impl Body {
    fn has_health(&self, k: &Keys) -> bool {
        self.health
            .as_ref()
            .is_none_or(|health| read(health, &k.alive))
    }
}

fn who(effects: &AnyArray, what: &str, needs_handler: bool) -> Vec<GString> {
    effects
        .iter_shared()
        .filter_map(|effect| effect.try_to::<AnyDictionary>().ok())
        .filter(|effect| {
            effect
                .get("what")
                .is_some_and(|name| name.to_string() == what)
                && (!needs_handler || effect.contains_key("handler"))
        })
        .filter_map(|effect| effect.get("who"))
        .map(|name| name.stringify())
        .collect()
}

#[godot_api]
impl GSSimZzBodies {
    #[constant]
    const API: i64 = 1;

    /// One tick of every survivor of `game`. `slows`: player id -> the slow of the puddles under it. `plane` and `kill`:
    /// the map's floor plane and kill height. Answers three values per event: the survivor, what (`Event`), and
    /// where to put it back (null: at a spawn).
    #[func]
    pub(crate) fn advance(
        &mut self,
        game: Gd<Object>,
        slows: AnyDictionary,
        now: f64,
        delta: f64,
        plane: f64,
        kill: f64,
    ) -> VarArray {
        crate::calls::hit("GSSimZzBodies.advance");
        let mut events = VarArray::new();
        let k = &self.k;
        let players: AnyDictionary = game
            .get(&k.players)
            .try_to()
            .unwrap_or_else(|_| VarDictionary::new().upcast_any_dictionary());
        let sides: AnyDictionary = game
            .get(&k.sides)
            .try_to()
            .unwrap_or_else(|_| VarDictionary::new().upcast_any_dictionary());
        let Some(rules) = self.rules(&game, [now, delta, plane, kill]) else {
            return events;
        };
        let map = held::<Object>(&game, &k.map).map(|map| map.instance_id());
        if map != self.map {
            self.map = map;
            self.footing = Footing::default();
        }
        if self.footing.len() > players.len() {
            let here: HashSet<i64> = players
                .values_array()
                .iter_shared()
                .filter_map(|player| player.try_to::<Gd<Object>>().ok())
                .map(|player| read(&player, &self.k.entity_id))
                .collect();
            self.footing.keep_only(&here);
        }
        for (id, player) in players.iter_shared() {
            let side = sides.get(&id).and_then(|side| side.try_to::<i64>().ok());
            let Ok(player) = player.try_to::<Gd<Object>>() else {
                continue;
            };
            if side != Some(SURVIVORS) || read(&player, &self.k.watching) {
                continue;
            }
            let mut body = Body {
                health: held(&player, &self.k.health),
                controller: held(&player, &self.k.controller),
                player,
            };
            let slow = slows.get(&id).and_then(|slow| slow.try_to::<f64>().ok());
            if let Some((what, at)) = self.step(&mut body, &rules, slow.unwrap_or(1.0)) {
                events.push(&body.player.to_variant());
                events.push(&(what as i64).to_variant());
                events.push(&at.map_or(Variant::nil(), |at| at.to_variant()));
            }
        }
        events
    }
}

impl GSSimZzBodies {
    fn rules(&self, game: &Gd<Object>, [now, delta, plane, kill]: [f64; 4]) -> Option<Rules> {
        let k = &self.k;
        let config: Gd<Object> = held(game, &k.config)?;
        let effects: AnyArray = held::<Object>(game, &k.boxes)
            .and_then(|boxes| boxes.get(&k.effects).try_to().ok())
            .unwrap_or_else(|| VarArray::new().upcast_any_array());
        Some(Rules {
            now,
            delta,
            bleed: read(&config, &k.downed_bleed_per_second),
            decay: read(&config, &k.temp_decay_per_second),
            limp: read(&config, &k.limp_health),
            timed_respawn: read(&config, &k.timed_respawn),
            rescue: read(&config, &k.rescue_seconds),
            has_map: held::<Object>(game, &k.map).is_some(),
            net: Net {
                rescue_falls: read(&config, &k.fall_rescue),
                stuck_seconds: read(&config, &k.stuck_rescue_seconds),
                sample_every: read(&config, &k.footing_sample_every),
                sample_move: read(&config, &k.footing_sample_move),
                keep: usize::try_from(read::<i64>(&config, &k.footing_keep)).unwrap_or(0),
                progress: read(&config, &k.footing_progress),
                plane,
                kill,
            },
            blind: who(&effects, "blind", false),
            covered: who(&effects, "invulnerable", true),
        })
    }

    /// One survivor's tick, and what the script has to do about it.
    fn step(
        &mut self,
        body: &mut Body,
        rules: &Rules,
        slow: f64,
    ) -> Option<(Event, Option<Vector3>)> {
        let life: i64 = read(&body.player, &self.k.life);
        if life == DOWN && self.bleed(body, rules) {
            return Some((Event::Bled, None));
        }
        let lives = body.has_health(&self.k);
        let up = life == UP && lives;
        if up {
            self.wear(body, rules, slow);
        }
        self.flag(&mut body.player, rules);
        self.unprotect(body, rules);
        if life == DEAD {
            return self
                .is_back(&body.player, rules)
                .then_some((Event::Rescue, None));
        }
        if !lives || !rules.has_map {
            return None;
        }
        self.stand(body, rules, up)
    }

    /// True once a survivor who is down has bled out.
    fn bleed(&self, body: &mut Body, rules: &Rules) -> bool {
        let Some(health) = &mut body.health else {
            return false;
        };
        let left = read::<f64>(health, &self.k.health) - rules.bleed * rules.delta;
        write(health, &self.k.health, left);
        left <= 0.0
    }

    /// Temporary health runs out, and the hurt limp; so do those in a puddle.
    fn wear(&self, body: &mut Body, rules: &Rules, slow: f64) {
        let k = &self.k;
        let mut temp: f64 = read(&body.player, &k.temp_health);
        let mut left = 0.0;
        if let Some(health) = &mut body.health {
            left = read(health, &k.health);
            if temp > 0.0 {
                let drained = (rules.decay * rules.delta).min(temp);
                temp -= drained;
                left = (left - drained).max(1.0);
                write(&mut body.player, &k.temp_health, temp);
                write(health, &k.health, left);
            }
        }
        if let Some(controller) = &body.controller {
            self.modifiers
                .limp(controller, (left - temp).max(0.0) + temp < rules.limp);
            self.modifiers.goo_slow(controller, slow);
        }
    }

    fn flag(&self, player: &mut Gd<Object>, rules: &Rules) {
        let k = &self.k;
        for (flag, until) in statuses(k) {
            let on = read::<f64>(player, until) > rules.now;
            write(player, flag, on);
        }
        if read::<i64>(player, &k.goo_stacks) > 0 && read::<f64>(player, &k.goo_until) <= rules.now
        {
            write(player, &k.goo_stacks, 0);
        }
        let blind =
            !rules.blind.is_empty() && rules.blind.contains(&player.get(&k.player_id).stringify());
        write(player, &k.box_blind, blind);
        let flashed = rules.now < read::<f64>(player, &k.flash_until);
        write(player, &k.flashed, flashed);
    }

    /// The cover of a fresh respawn ends, unless a box still gives one.
    fn unprotect(&self, body: &mut Body, rules: &Rules) {
        let k = &self.k;
        let until: f64 = read(&body.player, &k.protected_until);
        if until < 0.0 || rules.now < until {
            return;
        }
        write(&mut body.player, &k.protected_until, -1.0);
        let id = body.player.get(&k.player_id).stringify();
        if let Some(health) = &mut body.health
            && !rules.covered.contains(&id)
        {
            write(health, &k.invulnerable, false);
        }
    }

    fn is_back(&self, player: &Gd<Object>, rules: &Rules) -> bool {
        if rules.timed_respawn {
            let at: f64 = read(player, &self.k.respawn_at);
            return at >= 0.0 && rules.now >= at;
        }
        let died: f64 = read(player, &self.k.died_at);
        rules.rescue > 0.0 && died >= 0.0 && rules.now - died >= rules.rescue
    }

    /// The net under a survivor's feet, and the death below it.
    fn stand(&mut self, body: &Body, rules: &Rules, up: bool) -> Option<(Event, Option<Vector3>)> {
        let k = &self.k;
        let controller = body.controller.as_ref()?;
        let state: Gd<Object> = held(controller, &k.state)?;
        let feet: Vector3 = crate::fps_state::read(&state, "position");
        let pushing = held::<Object>(controller, &k.current_command)
            .is_some_and(|command| read::<Vector2>(&command, &k.move_).length() > PUSHED);
        let stance = Stance {
            feet: Vec3::new(feet.x, feet.y, feet.z),
            warps: read(&body.player, &k.warps),
            grounded: read::<i64>(&state, &k.ground_ticks) > 0,
            free: up && read::<i64>(&body.player, &k.pinned_by) == 0,
            pushing,
        };
        let id = read(&body.player, &k.entity_id);
        if let Some(PutBack { why, at }) = self.footing.step(&rules.net, id, &stance, rules.delta) {
            let what = match why {
                Why::Fell => Event::Fell,
                Why::NotANumber => Event::NotANumber,
                Why::Stuck => Event::Stuck,
            };
            return Some((what, at.map(|at| Vector3::new(at.x, at.y, at.z))));
        }
        (f64::from(feet.y) < rules.net.kill).then_some((Event::Below, None))
    }
}
