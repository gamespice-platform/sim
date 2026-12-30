//! `GSSimFcOfflineBots`: the loops around the solo client's own bots (`game/fc_client_bots.gd`): who is driven this
//! tick, the commands their brains make (`drive`), and everybody's commands for the game's tick. The brains are `FcBots`.

use crate::fc_server::chores;
use crate::names::{alive, names, read, read_array, read_dict};
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;

type Obj = Gd<Object>;

names!(Keys {
    // On the client and the game.
    _bots, _bot_minds, _driven, _driven_minds, _driven_made, _driven_moves, current_tick, tick_rate,
    // On the bots, their brains' script, and the scripts of the thinks and the spacing.
    bot_move, bot_fire, bot_scripted, mind = "Mind", new, seed, _native, _port_threads, bot_tick_native, think_all,
    _port_spacing, spacing_native, radius, spacing, weight, _turned, turn, native_passes,
    // Of arrays and dictionaries.
    append, clear, resize, get, set,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

fn object(array: &AnyArray, at: usize) -> Option<Obj> {
    array.get(at)?.try_to::<Obj>().ok()
}

/// What `bot` last had made for it, or null (an empty command is made for it then).
fn made(bot: &Obj, name: &StringName) -> Variant {
    if bot.has_meta(name) {
        bot.get_meta(name)
    } else {
        Variant::nil()
    }
}

/// The scripts a drive asks: `FcBots`, `FcBotThreads` and `FcBotSpacing`.
pub(crate) struct Scripts<'a> {
    pub(crate) bots: &'a Obj,
    pub(crate) threads: &'a Obj,
    pub(crate) spacing: &'a Obj,
}

/// The solo client's bots for one tick: who is driven, their brains' thinks, the turn away from each other, and the
/// commands left on each (`bot_move`, `bot_fire`) for the game's tick. The lists are the client's own typed ones.
pub(crate) fn drive(client: &Obj, game: &Obj, scripts: &Scripts) {
    KEYS.with(|k| {
        let driven = read_array(client, &k._driven);
        let minds = read_array(client, &k._driven_minds);
        let made = read_array(client, &k._driven_made);
        let moves = read_array(client, &k._driven_moves);
        for list in [&driven, &minds, &made, &moves] {
            list.to_variant().call(&k.clear, &[]);
        }
        gather(client, scripts.bots, &driven, &minds, k);
        if driven.is_empty() {
            return;
        }
        let tick: i64 = game
            .clone()
            .call(&k.current_tick, &[])
            .try_to()
            .unwrap_or(0);
        let tick_rate: i64 = read(game, &k.tick_rate);
        // Twice a second: a bot held still forgets that it pushed and did not move.
        if tick % (tick_rate >> 1).max(1) == 0 {
            chores::rest(&driven, &minds);
        }
        let Some(mut thinks) = thinks_of(scripts.threads, k) else {
            return;
        };
        made.to_variant()
            .call(&k.resize, &[(driven.len() as i64).to_variant()]);
        thinks.call(
            &k.think_all,
            &[
                game.to_variant(),
                driven.to_variant(),
                minds.to_variant(),
                tick.to_variant(),
                (tick_rate as f64).to_variant(),
                made.to_variant(),
            ],
        );
        place(&driven, &made, &moves, k);
        if spread(game, scripts.spacing, &driven, &moves, k) {
            for at in 0..driven.len().min(moves.len()) {
                if let (Some(mut bot), Some(step)) = (object(&driven, at), moves.get(at)) {
                    bot.set_meta(&k.bot_move, &step);
                }
            }
        }
    });
}

/// Appends each bot its brain drives to `driven` and its mind to `minds`, a new one seeded with its id for a bot without.
/// A bot staged by a tool or a suite (`bot_scripted`) writes its own commands and is left out.
fn gather(client: &Obj, bots_script: &Obj, driven: &AnyArray, minds: &AnyArray, k: &Keys) {
    let (driven, minds) = (driven.to_variant(), minds.to_variant());
    let known = read_dict(client, &k._bot_minds).to_variant();
    for (id, bot) in read_dict(client, &k._bots).iter_shared() {
        let Ok(body) = bot.try_to::<Obj>() else {
            continue;
        };
        if body.has_meta(&k.bot_scripted) && body.get_meta(&k.bot_scripted).booleanize() {
            continue;
        }
        let mut mind = known.call(&k.get, std::slice::from_ref(&id));
        if mind.is_nil() {
            let Some(mut script) = alive::<Object>(bots_script, &k.mind) else {
                return;
            };
            mind = script.call(&k.new, &[]);
            if let Ok(mut made) = mind.try_to::<Obj>() {
                made.set(&k.seed, &id);
            }
            known.call(&k.set, &[id, mind.clone()]);
        }
        driven.call(&k.append, &[bot]);
        minds.call(&k.append, &[mind]);
    }
}

/// The brains' tick (GSSimFcBotTick), made on the first ask.
fn thinks_of(threads: &Obj, k: &Keys) -> Option<Obj> {
    alive::<Object>(threads, &k._native).or_else(|| {
        alive::<Object>(threads, &k._port_threads)?
            .call(&k.bot_tick_native, &[threads.to_variant()])
            .try_to::<Obj>()
            .ok()
    })
}

/// Leaves each of `driven` its `[move, fire]` of `made`, and appends the movement commands to `moves`.
fn place(driven: &AnyArray, made: &AnyArray, moves: &AnyArray, k: &Keys) {
    let moves = moves.to_variant();
    for at in 0..driven.len().min(made.len()) {
        let Some(mut bot) = object(driven, at) else {
            continue;
        };
        let Some(pair) = made.get(at).and_then(|m| m.try_to::<AnyArray>().ok()) else {
            continue;
        };
        let step = pair.get(0).unwrap_or_default();
        bot.set_meta(&k.bot_move, &step);
        bot.set_meta(&k.bot_fire, &pair.get(1).unwrap_or_default());
        moves.call(&k.append, &[step]);
    }
}

/// Turns bots that crowd a team mate away from it, in `moves`. False when nothing was worked.
fn spread(game: &Obj, script: &Obj, driven: &AnyArray, moves: &AnyArray, k: &Keys) -> bool {
    let radius: f64 = read(script, &k.radius);
    if radius <= 0.0 {
        return false;
    }
    let native = alive::<Object>(script, &k._port_spacing).and_then(|mut port| {
        port.call(&k.spacing_native, &[script.to_variant()])
            .try_to::<Obj>()
            .ok()
    });
    let (Some(mut native), Some(rule)) = (native, alive::<Object>(script, &k.spacing)) else {
        return false;
    };
    let worked = native.call(
        &k.turn,
        &[
            game.to_variant(),
            driven.to_variant(),
            driven.to_variant(),
            moves.to_variant(),
            script.get(&k._turned),
            radius.to_variant(),
            rule.get(&k.weight),
        ],
    );
    if worked.try_to::<i64>().unwrap_or(-1) < 0 {
        return false;
    }
    let passes: i64 = read(script, &k.native_passes);
    script
        .clone()
        .set(&k.native_passes, &(passes + 1).to_variant());
    true
}

/// The commands of the solo client's tick.
#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub(crate) struct GSSimFcOfflineBots {}

#[godot_api]
impl GSSimFcOfflineBots {
    /// The commands of a solo tick by player id, `[move, fire]` each: this client's own (`me`, negative for none) and
    /// every bot's. `move_script` and `fire_script` make an empty command for a bot that has none yet.
    #[func]
    fn commands(
        &self,
        me: i64,
        step: Variant,
        fire: Variant,
        bots: AnyDictionary,
        move_script: Gd<godot::classes::GDScript>,
        fire_script: Gd<godot::classes::GDScript>,
    ) -> VarDictionary {
        crate::calls::hit("GSSimFcOfflineBots.commands");
        let mut out = VarDictionary::new();
        if me >= 0 {
            out.set(&me.to_variant(), &varray![&step, &fire].to_variant());
        }
        KEYS.with(|k| {
            for (id, bot) in bots.iter_shared() {
                let (Ok(id), Ok(bot)) = (id.try_to::<i64>(), bot.try_to::<Obj>()) else {
                    continue;
                };
                let mut own = [made(&bot, &k.bot_move), made(&bot, &k.bot_fire)];
                for (slot, script) in own.iter_mut().zip([&move_script, &fire_script]) {
                    if slot.is_nil() {
                        *slot = script.clone().call("new", &[]);
                    }
                }
                let [step, fire] = own;
                out.set(&id.to_variant(), &varray![&step, &fire].to_variant());
            }
        });
        out
    }
}
