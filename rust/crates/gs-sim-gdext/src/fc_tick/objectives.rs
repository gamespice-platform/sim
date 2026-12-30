//! `GSSimFcObjectives`: the tick of Fatal Contact's objectives (fc_objectives.gd), and what gs-objective asks of the
//! game in it: who takes part, where they stand and who is alive. `GSSimWorld` reads the living off its own rows and
//! runs a tick in which no flag changes hands in one call; the rules a game may replace (its teams, who may capture)
//! are still asked by name.

use std::cell::{Cell, RefCell};

use godot::builtin::AnyArray;
use godot::prelude::*;

use super::{alive, as_object, driver, flags, int, object, path, player, table};
use crate::fatal_contact::move_speed::GSSimFcMoveSpeed;

/// What `step_flags` adds to the place it got to: a flag is carried, a flag lies dropped.
const CARRIED: i64 = 1 << 17;
const DROPPED: i64 = 1 << 18;
/// Where somebody without a body stands: in no area.
const NOWHERE: Vector3 = Vector3::new(1e9, 1e9, 1e9);

/// The roster gs-objective was last told of.
#[derive(Default)]
struct People {
    ids: Vec<i64>,
    keys: PackedStringArray,
    generation: i64,
    /// Whether every player is the game's own FcPlayer, whose life the player table holds.
    plain: bool,
    /// Counts the rosters, so a world knows it was told of this one.
    told: i64,
}

/// What a world was last given: the world, the roster and what else goes with them.
type Given = (i64, i64, Vec<i64>);

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcObjectives {
    objectives: RefCell<Option<Gd<Object>>>,
    people: RefCell<People>,
    fed: RefCell<Given>,
    stepped: RefCell<(Given, bool)>,
    /// What the tick's `step_flags` answered, or -1 when gs-objective walked the flags itself.
    #[init(val = Cell::new(-1))]
    bits: Cell<i64>,
    speeds: RefCell<Option<Gd<GSSimFcMoveSpeed>>>,
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimFcObjectives {
    /// The fc_objectives.gd this answers for.
    #[func]
    fn serve(&self, objectives: Gd<Object>) {
        crate::calls::hit("GSSimFcObjectives.serve");
        self.objectives.replace(Some(objectives));
    }

    /// One tick of the mode's objectives, live exactly while the match is being played: a capture made in the warm-up
    /// is one nobody was allowed to make.
    #[func]
    fn tick(&self, mut objectives: Gd<Object>, delta: f64) {
        crate::calls::hit("GSSimFcObjectives.tick");
        let (Some(mut manager), Some(game)) =
            (object(&objectives, "manager"), object(&objectives, "game"))
        else {
            return;
        };
        let tick = int(&game.get("_tick"));
        let matched = object(&game, "match_node");
        let live = matched
            .clone()
            .is_some_and(|mut m| m.call("is_live", &[]).booleanize())
            && tick >= int(&game.get("setup_until"));
        if let Some(mut ctf) = object(&objectives, "ctf") {
            self.bits.set(-1);
            ctf.call("advance", &[tick.to_variant(), live.to_variant()]);
            if self
                .after_flags(&mut objectives, &game, ctf, delta)
                .is_none()
            {
                godot_error!("GSSimFcObjectives: capture the flag lacks a part");
            }
            return;
        }
        if matched.is_some() {
            manager.call("set_live", &[live.to_variant()]);
        }
        manager.call("advance", &[tick.to_variant()]);
    }

    /// `str(id)` of every player, in the roster's order.
    #[func]
    fn keys(&self) -> PackedStringArray {
        crate::calls::hit("GSSimFcObjectives.keys");
        self.game().map_or_else(PackedStringArray::new, |game| {
            self.refresh(&game);
            self.people.borrow().keys.clone()
        })
    }

    #[func]
    fn position(&self, key: GString) -> Vector3 {
        crate::calls::hit("GSSimFcObjectives.position");
        self.position_of(key.to_string().parse().unwrap_or(0))
    }

    /// Where a player whose motor row is not current stands.
    #[func]
    fn position_of(&self, id: i64) -> Vector3 {
        crate::calls::hit("GSSimFcObjectives.position_of");
        self.one(id).and_then(|one| place(&one)).unwrap_or(NOWHERE)
    }

    #[func]
    fn team(&self, key: GString) -> i64 {
        crate::calls::hit("GSSimFcObjectives.team");
        let id = key.to_string().parse::<i64>().unwrap_or(0);
        self.game()
            .map_or(0, |mut game| int(&game.call("team_of", &[id.to_variant()])))
    }

    #[func]
    fn alive(&self, key: GString) -> bool {
        crate::calls::hit("GSSimFcObjectives.alive");
        self.one(key.to_string().parse().unwrap_or(0))
            .is_some_and(|one| alive(&one))
    }

    /// An invulnerable player may not capture and may still block.
    #[func]
    fn may_capture(&self, key: GString) -> bool {
        crate::calls::hit("GSSimFcObjectives.may_capture");
        let id = key.to_string().parse::<i64>().unwrap_or(0);
        self.game()
            .and_then(|game| object(&game, "effects"))
            .is_none_or(|mut effects| effects.call("may_capture", &[id.to_variant()]).booleanize())
    }

    /// gs-objective's `living_fn`: `[keys, positions]` of every living player with a body.
    #[func]
    fn living(&self) -> VarArray {
        crate::calls::hit("GSSimFcObjectives.living");
        let mut keys = PackedStringArray::new();
        let mut at = PackedVector3Array::new();
        if let Some(game) = self.game() {
            self.refresh(&game);
            let players = game.get("_players");
            let people = self.people.borrow();
            for (id, key) in people.ids.iter().zip(people.keys.as_slice()) {
                if let Some(one) = player(&players, *id).filter(alive)
                    && let Some(place) = place(&one)
                {
                    keys.push(key);
                    at.push(place);
                }
            }
        }
        varray![&keys, &at]
    }

    /// gs-objective's `feed_fn`: the living from the world's rows, or null for [method living].
    #[func]
    fn feed(&self, sim: Gd<Object>, objectives: AnyArray) -> Variant {
        crate::calls::hit("GSSimFcObjectives.feed");
        let Some(mut world) = self.world() else {
            return Variant::nil();
        };
        let (ids, keys, told, plain) = self.told();
        let now = (
            world.instance_id().to_i64(),
            told,
            vec![sim.instance_id().to_i64()],
        );
        if !plain {
            return Variant::nil();
        }
        if *self.fed.borrow() != now {
            world.call("set_objectives", &[sim.to_variant()]);
            let rows = PackedInt64Array::from(vec![0; ids.len() * 3]);
            let took = world.call(
                "set_participants",
                &[ids.to_variant(), keys.to_variant(), rows.to_variant()],
            );
            if !took.booleanize() {
                return Variant::nil();
            }
            self.fed.replace(now);
        }
        world.call("begin_objectives", &[objectives.to_variant(), self.ask()])
    }

    /// gs-objective's `flag_step_fn`: `flags` from the one at `from` on, or -1 for a tick it must walk itself.
    #[func]
    fn step_flags(&self, flags: AnyArray, from: i64, tick: i64) -> i64 {
        crate::calls::hit("GSSimFcObjectives.step_flags");
        self.bits.set(-1);
        let Some(mut world) = self.world() else {
            return -1;
        };
        let (ids, keys, told, plain) = self.told();
        let which = flags
            .iter_shared()
            .map(|flag| as_object(&flag).map_or(0, |flag| flag.instance_id().to_i64()))
            .collect();
        let now = (world.instance_id().to_i64(), told, which);
        if self.stepped.borrow().0 != now {
            let ready = plain
                && world
                    .call(
                        "set_flags",
                        &[flags.to_variant(), ids.to_variant(), keys.to_variant()],
                    )
                    .booleanize();
            self.stepped.replace((now, ready));
        }
        if !self.stepped.borrow().1 {
            return -1;
        }
        let bits = int(&world.call(
            "step_flags",
            &[
                flags.to_variant(),
                from.to_variant(),
                tick.to_variant(),
                self.ask(),
            ],
        ));
        self.bits.set(bits);
        bits
    }
}

fn place(one: &Gd<Object>) -> Option<Vector3> {
    path(one, &["controller", "state"])?
        .get("position")
        .try_to()
        .ok()
}

impl GSSimFcObjectives {
    fn game(&self) -> Option<Gd<Object>> {
        let objectives = self.objectives.borrow().clone()?;
        if !objectives.is_instance_valid() {
            return None;
        }
        object(&objectives, "game")
    }

    fn one(&self, id: i64) -> Option<Gd<Object>> {
        player(&self.game()?.get("_players"), id)
    }

    fn ask(&self) -> Variant {
        self.to_gd().callable("position_of").to_variant()
    }

    /// The server's `GSSimWorld` while its rows are this tick's.
    fn world(&self) -> Option<Gd<Object>> {
        let game = self.game()?;
        if table(&game).is_nil() {
            return None;
        }
        self.refresh(&game);
        let tick = object(&game, "_rust_tick").filter(|tick| tick.get("_on").booleanize())?;
        object(&tick, "_world")
    }

    fn told(&self) -> (PackedInt64Array, PackedStringArray, i64, bool) {
        let people = self.people.borrow();
        (
            PackedInt64Array::from(people.ids.as_slice()),
            people.keys.clone(),
            people.told,
            people.plain,
        )
    }

    /// The roster's ids and keys, made again only when it changed.
    fn refresh(&self, game: &Gd<Object>) {
        let mut game = game.clone();
        let ids: Vec<i64> = driver::roster_ids(&mut game)
            .try_to::<AnyArray>()
            .map(|ids| ids.iter_shared().map(|id| int(&id)).collect())
            .unwrap_or_default();
        let generation = int(&game.get("_roster_gen"));
        {
            let people = self.people.borrow();
            if people.told > 0 && people.ids == ids && people.generation == generation {
                return;
            }
        }
        let plain = self.all_plain(&game, &ids);
        let mut people = self.people.borrow_mut();
        people.keys = ids
            .iter()
            .map(|id| GString::from(&id.to_string()))
            .collect();
        people.ids = ids;
        people.generation = generation;
        people.plain = plain;
        people.told += 1;
    }

    /// Whether every player is a plain FcPlayer. One whose script overrides it may answer for its own life and place.
    fn all_plain(&self, game: &Gd<Object>, ids: &[i64]) -> bool {
        let stock = object(game, "FcPlayer");
        let players = game.get("_players");
        ids.iter().all(|id| {
            let script = player(&players, *id).map(|one| one.get_script());
            script.is_none_or(|script| script.map(Gd::upcast::<Object>) == stock)
        })
    }

    /// What a mode with flags does once they advanced: the dropped ones fly, a client's carriers slow down, and the
    /// carriers hold one-handed items only. Nothing of it is looked at in a tick that says no flag is in that state.
    fn after_flags(
        &self,
        objectives: &mut Gd<Object>,
        game: &Gd<Object>,
        mut ctf: Gd<Object>,
        delta: f64,
    ) -> Option<()> {
        let may_have = |state: i64| self.bits.get() < 0 || self.bits.get() & state != 0;
        let some = |list: &Variant| !list.call("is_empty", &[]).booleanize();
        let mut carry = object(objectives, "FcFlagCarry")?;
        if game.get("is_authority").booleanize() {
            let motion = objectives.get("flag_motion");
            if may_have(DROPPED) || some(&motion) {
                flags::fly(&mut carry, game, &mut ctf, &motion, delta)?;
            }
        } else {
            self.slow_carriers(objectives, game)?;
        }
        if may_have(CARRIED) || some(&objectives.get("one_hand_ids")) {
            flags::mark_carriers(&carry, objectives, game);
        }
        Some(())
    }

    /// A client has no effects layer, so the slowdown a flag's carrier predicts with is applied here, by the pass the
    /// effects layer uses, with no scales of its own.
    fn slow_carriers(&self, objectives: &Gd<Object>, game: &Gd<Object>) -> Option<()> {
        let speeds = self
            .speeds
            .borrow_mut()
            .get_or_insert_with(|| {
                let speeds = GSSimFcMoveSpeed::new_gd();
                speeds.bind().set_told(true);
                speeds
            })
            .clone();
        let writes = int(&object(objectives, "FcSideLoops")?.get("speed_writes"));
        let ids = driver::roster_ids(&mut game.clone()).try_to().ok()?;
        speeds.bind().apply(game.clone(), None, ids, writes);
        Some(())
    }
}
