//! `GSSimFcOfflineBots`: the loops around the solo client's own bots (`game/fc_client_bots.gd`): who is driven this
//! tick, the commands their brains made, and everybody's commands for the game's tick. The brains are `FcBots`.

use crate::names::names;
use godot::builtin::{AnyArray, AnyDictionary};
use godot::prelude::*;

type Obj = Gd<Object>;

names!(Keys {
    bot_move,
    bot_fire,
    bot_scripted,
    append,
    get,
    set,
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

/// The solo client's bots, gathered and written back once a tick.
#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub(crate) struct GSSimFcOfflineBots {}

#[godot_api]
impl GSSimFcOfflineBots {
    /// Appends each of `bots` (id to player) that its brain drives to `driven`, and its mind to `minds`. A bot staged
    /// by a tool (`bot_scripted`) writes its own commands and is left out. `known` holds the minds by id; one it does
    /// not have is made with `make(id)`, once a bot.
    #[func]
    fn gather(
        &self,
        bots: AnyDictionary,
        known: AnyDictionary,
        make: Callable,
        driven: AnyArray,
        minds: AnyArray,
    ) {
        crate::calls::hit("GSSimFcOfflineBots.gather");
        KEYS.with(|k| {
            let (driven, minds, known) =
                (driven.to_variant(), minds.to_variant(), known.to_variant());
            for (id, bot) in bots.iter_shared() {
                let Ok(body) = bot.try_to::<Obj>() else {
                    continue;
                };
                if body.has_meta(&k.bot_scripted) && body.get_meta(&k.bot_scripted).booleanize() {
                    continue;
                }
                let mut mind = known.call(&k.get, std::slice::from_ref(&id));
                if mind.is_nil() {
                    mind = make.call(std::slice::from_ref(&id));
                    known.call(&k.set, &[id, mind.clone()]);
                }
                driven.call(&k.append, &[bot]);
                minds.call(&k.append, &[mind]);
            }
        });
    }

    /// [method gather], a bot without a mind given one of `mind_script` seeded with its id.
    #[func]
    fn gather_new(
        &self,
        bots: AnyDictionary,
        known: AnyDictionary,
        mut mind_script: Gd<Object>,
        driven: AnyArray,
        minds: AnyArray,
    ) {
        crate::calls::hit("GSSimFcOfflineBots.gather_new");
        KEYS.with(|k| {
            let (driven, minds, known) =
                (driven.to_variant(), minds.to_variant(), known.to_variant());
            for (id, bot) in bots.iter_shared() {
                let Ok(body) = bot.try_to::<Obj>() else {
                    continue;
                };
                if body.has_meta(&k.bot_scripted) && body.get_meta(&k.bot_scripted).booleanize() {
                    continue;
                }
                let mut mind = known.call(&k.get, std::slice::from_ref(&id));
                if mind.is_nil() {
                    mind = mind_script.call("new", &[]);
                    if let Ok(mut made) = mind.try_to::<Obj>() {
                        made.set("seed", &id);
                    }
                    known.call(&k.set, &[id, mind.clone()]);
                }
                driven.call(&k.append, &[bot]);
                minds.call(&k.append, &[mind]);
            }
        });
    }

    /// Hands each of `driven` its `[move, fire]` of `made`, and appends the movement commands to `moves`.
    #[func]
    fn place(&self, driven: AnyArray, made: AnyArray, moves: AnyArray) {
        crate::calls::hit("GSSimFcOfflineBots.place");
        KEYS.with(|k| {
            let moves = moves.to_variant();
            for at in 0..driven.len().min(made.len()) {
                let Some(mut bot) = object(&driven, at) else {
                    continue;
                };
                let Some(pair) = made.get(at).and_then(|m| m.try_to::<AnyArray>().ok()) else {
                    continue;
                };
                let (step, fire) = (
                    pair.get(0).unwrap_or_default(),
                    pair.get(1).unwrap_or_default(),
                );
                bot.set_meta(&k.bot_move, &step);
                bot.set_meta(&k.bot_fire, &fire);
                moves.call(&k.append, &[step]);
            }
        });
    }

    /// The movement commands again, after the bots were turned away from each other.
    #[func]
    fn settle(&self, driven: AnyArray, moves: AnyArray) {
        crate::calls::hit("GSSimFcOfflineBots.settle");
        KEYS.with(|k| {
            for at in 0..driven.len().min(moves.len()) {
                if let (Some(mut bot), Some(step)) = (object(&driven, at), moves.get(at)) {
                    bot.set_meta(&k.bot_move, &step);
                }
            }
        });
    }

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
