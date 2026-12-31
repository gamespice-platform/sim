//! One server tick of Zombie Zone's survivors, in one walk: each moves, breathes and uses their hands before the next
//! one moves. The game's scripts are called for what happened (a key that did something, a use that finished), for the
//! rules they keep, and for a function a mod declares again.

mod hands;
mod held_use;
mod tick;
mod upkeep;
pub(crate) use tick::step_game;

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{Node, Node3D};
use godot::prelude::*;

use crate::names::{alive, names, read, write};
use crate::roster_lanes::{Between, GSSimRosterLanes, Walk, run_between};
use crate::server_tick::GSSimServerTick;
use crate::zz_own::says_again;
use crate::zz_survivor::is_alive;
use crate::zz_tick::{as_obj, global, int};

names!(Keys {
    // The survivor.
    actions,
    aim_rig = "view_rig",
    air,
    box_out,
    box_slot,
    carried,
    carried_count,
    carried_index,
    class_def,
    controller,
    cooking,
    defibs,
    entity_id,
    flashlight_ready,
    helped_fraction,
    is_bot,
    medkits,
    pills,
    player_id,
    previous_actions,
    previous_fire,
    previous_shove,
    sampler,
    session_seconds,
    shove_held,
    submerged,
    use_fraction,
    use_needs,
    use_origin,
    use_started,
    use_target,
    using,
    wanted_slot,
    watching,
    weapons,
    // Their controller.
    buttons,
    current_command,
    max_speed_scale,
    motor,
    tunables,
    ads_move = "_ads_move",
    // The game.
    authoritative,
    boxes,
    combat,
    config,
    consumables,
    drops,
    hands,
    players,
    progress,
    tick_rate,
    water_rules,
    weapon_layer,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

/// Who the weapon layer was last told what about, so a hand that does nothing asks it nothing.
#[derive(Default)]
struct Memory {
    /// Entities whose drop key was reset and who have not been free since.
    reset: HashSet<i64>,
    /// Entities who had Use down over a dropped weapon last tick.
    using: HashSet<i64>,
}

/// The game's functions a mod declares again: those are called instead of what stands for them here.
#[derive(Clone, Copy, Default)]
struct Theirs {
    water: bool,
    hands: bool,
    carry: bool,
    boxes: bool,
    light: bool,
    valid: bool,
}

/// The game as one tick sees it.
struct Scene {
    game: Gd<Object>,
    config: Option<Gd<Object>>,
    players: AnyDictionary,
    authoritative: bool,
    tick: i64,
    fire: i64,
    theirs: Theirs,
    memory: Rc<RefCell<Memory>>,
    /// The drops' revision this tick; none until asked, and after a script that may have changed them.
    revision: Option<i64>,
    /// The trace was looked at for the drops' observer.
    hooked: bool,
}

impl Scene {
    fn of(game: Gd<Object>, tick: i64, fire: i64, memory: Rc<RefCell<Memory>>) -> Self {
        let theirs = Theirs {
            water: says_again(&game, &["_advance_water"]),
            hands: says_again(&game, &["_advance_hands"]),
            carry: says_again(&game, &["_sync_carry"]),
            boxes: says_again(&game, &["_box_in_hands"]),
            light: says_again(&game, &["_flashlight_hands"]),
            valid: says_again(&game, &["_use_still_valid"]),
        };
        KEYS.with(|k| Self {
            config: alive(&game, &k.config),
            players: game
                .get(&k.players)
                .try_to()
                .unwrap_or_else(|_| crate::any_dict::no_dict()),
            authoritative: read(&game, &k.authoritative),
            tick,
            fire,
            theirs,
            memory,
            revision: None,
            hooked: false,
            game,
        })
    }

    fn cancel(&mut self, player: &Gd<Object>) {
        self.revision = None;
        #[cfg(all(feature = "volumes", feature = "figure", feature = "present"))]
        crate::zz::life::cancel(&mut self.game, &mut player.clone());
        #[cfg(not(all(feature = "volumes", feature = "figure", feature = "present")))]
        self.game.call("cancel_use", vslice![player]);
    }

    /// Calls the game's script for something that happened.
    fn tell(&mut self, name: &str, args: &[Variant]) -> Variant {
        self.revision = None;
        self.game.call(name, args)
    }

    fn setting(&self, name: &str) -> f64 {
        self.config
            .as_ref()
            .map_or(0.0, |config| crate::zz_survivor::read(config, name))
    }

    /// `ZzGame.now`.
    fn now(&self) -> f64 {
        let rate: i64 = KEYS.with(|k| read(&self.game, &k.tick_rate));
        self.tick as f64 / rate.max(1) as f64
    }
}

/// A survivor's row, with what a mod's own player script declares again.
struct Row {
    player: Gd<Object>,
    controller: Gd<Object>,
    id: Variant,
    /// `simulate` or `step_controller` is a mod's: it moves the body.
    moves: bool,
    breathes: bool,
}

impl Row {
    fn live(&self) -> bool {
        self.player.is_instance_valid() && self.controller.is_instance_valid()
    }
}

fn breathes(player: &Gd<Object>) -> bool {
    says_again(player, &["breathe"])
}

/// `ZzPlayer.step_controller`'s scale: the pace of the rig in hand while it is aimed.
fn pace(player: &Gd<Object>, controller: &Gd<Object>) -> f64 {
    KEYS.with(|k| {
        let rig: Option<Gd<Object>> =
            alive(player, &k.weapons).or_else(|| alive(player, &k.aim_rig));
        let Some(mut rig) = rig else {
            return 1.0;
        };
        let scale = if says_again(&rig, &["ads_move_scale"]) {
            rig.call("ads_move_scale", &[]).try_to().unwrap_or(1.0)
        } else {
            rig.get(&k.ads_move)
                .try_to::<f64>()
                .unwrap_or_else(|_| rig.call("ads_move_scale", &[]).try_to().unwrap_or(1.0))
        };
        if scale >= 1.0 || alive::<Object>(controller, &k.tunables).is_none() {
            1.0
        } else {
            scale.clamp(0.05, 1.0)
        }
    })
}

/// The work of one tick between the rows.
struct Work<'a> {
    scene: Scene,
    rows: &'a [Row],
    turns: PackedFloat64Array,
    delta: f64,
    bodies_only: bool,
    acting: bool,
    played: Option<upkeep::Played>,
}

impl Between for Work<'_> {
    fn before(&mut self, i: usize) -> Option<(f64, f64)> {
        self.acting = false;
        let row = self.rows.get(i).filter(|row| row.live())?;
        let watching: bool = KEYS.with(|k| read(&row.player, &k.watching));
        self.acting = is_alive(&row.player) && !watching;
        if !self.acting {
            return None;
        }
        let owed = if self.bodies_only {
            0.0
        } else {
            self.turns.get(i).unwrap_or(0.0)
        };
        if owed < 0.0 {
            return None;
        }
        let seconds = self.delta + owed;
        let mut player = row.player.clone();
        if row.moves {
            player.call(
                "simulate",
                &[self.scene.tick.to_variant(), seconds.to_variant()],
            );
            return None;
        }
        // A body the load gate froze does not tick.
        if let Ok(node) = player.clone().try_cast::<Node>()
            && node.is_inside_tree()
            && !node.can_process()
        {
            return None;
        }
        if says_again(&player, &["sample_input"]) {
            player.call("sample_input", &[seconds.to_variant()]);
        } else {
            sample_input(&player, seconds);
        }
        Some((pace(&row.player, &row.controller), seconds))
    }

    fn after(&mut self, i: usize) {
        if self.bodies_only {
            return;
        }
        let Some(row) = self.rows.get(i).filter(|row| row.live()) else {
            return;
        };
        if self.acting {
            if self.scene.theirs.water {
                self.scene.tell(
                    "_advance_water",
                    &[row.player.to_variant(), self.delta.to_variant()],
                );
            } else {
                upkeep::water(&mut self.scene, &row.player, row.breathes, self.delta);
            }
            if self.scene.authoritative {
                if self.scene.theirs.hands {
                    self.scene.tell(
                        "_advance_hands",
                        &[row.player.to_variant(), self.delta.to_variant()],
                    );
                } else {
                    hands::advance(&mut self.scene, &row.player, self.delta);
                }
            }
        }
        if self.scene.authoritative && row.player.is_instance_valid() {
            upkeep::play(self.played.as_mut(), row, self.delta);
        }
    }
}

/// What `open` was told about the tick that follows.
struct Turn {
    game: Gd<Object>,
    turns: PackedFloat64Array,
    delta: f64,
    tick: i64,
    bodies_only: bool,
}

/// The server's tick of every survivor. It stands where a roster's `GSSimRosterLanes` does.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimZzRoster {
    #[init(val = GSSimRosterLanes::new_gd())]
    lanes: Gd<GSSimRosterLanes>,
    rows: Rc<Vec<Row>>,
    turn: Option<Turn>,
    memory: Rc<RefCell<Memory>>,
    fire: i64,
}

#[godot_api]
impl GSSimZzRoster {
    #[func]
    fn step_team(mut host: Gd<Object>, game: Gd<Object>, tick: i64, delta: f64, bodies_only: bool) {
        tick::step(&mut host, &game, tick, delta, bodies_only);
    }

    /// `fire` is the movement command's fire bit.
    #[func]
    fn setup(&mut self, fire: i64) {
        crate::calls::hit("GSSimZzRoster.setup");
        self.fire = fire;
    }

    /// Whether `players` (id to survivor) are no longer the rows held, in their order.
    #[func]
    fn stale(&self, players: AnyDictionary) -> bool {
        crate::calls::hit("GSSimZzRoster.stale");
        if players.len() != self.rows.len() {
            return true;
        }
        KEYS.with(|k| {
            players
                .iter_shared()
                .zip(self.rows.iter())
                .any(|((_, player), row)| {
                    let Ok(player) = player.try_to::<Gd<Object>>() else {
                        return true;
                    };
                    player.instance_id_unchecked() != row.player.instance_id_unchecked()
                        || alive::<Object>(&player, &k.controller).is_none_or(|c| {
                            c.instance_id_unchecked() != row.controller.instance_id_unchecked()
                        })
                })
        })
    }

    /// `GSSimRosterLanes.set_rows`, whose nodes are the survivors.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn set_rows(
        &mut self,
        motor_script: Gd<Object>,
        controllers: AnyArray,
        lanes: AnyArray,
        ticks: AnyArray,
        hooked: PackedByteArray,
        nodes: AnyArray,
        movers: AnyArray,
    ) {
        crate::calls::hit("GSSimZzRoster.set_rows");
        let rows = nodes
            .iter_shared()
            .zip(controllers.iter_shared())
            .filter_map(|(player, controller)| {
                let player: Gd<Object> = player.try_to().ok()?;
                Some(Row {
                    controller: controller.try_to().ok()?,
                    id: KEYS.with(|k| player.get(&k.player_id)),
                    moves: says_again(&player, &["simulate", "step_controller"]),
                    breathes: breathes(&player),
                    player,
                })
            })
            .collect();
        self.rows = Rc::new(rows);
        *self.memory.borrow_mut() = Memory::default();
        self.lanes.bind_mut().set_rows(
            motor_script,
            controllers,
            lanes,
            ticks,
            hooked,
            nodes,
            movers,
        );
    }

    /// The tick the next `run` or `plain` is: `turns` are the seconds each motor owes (-1 leaves it alone), and
    /// `bodies_only` moves the survivors and nothing else.
    #[func]
    fn open(
        &mut self,
        game: Gd<Object>,
        turns: PackedFloat64Array,
        tick: i64,
        delta: f64,
        bodies_only: bool,
    ) {
        crate::calls::hit("GSSimZzRoster.open");
        self.turn = Some(Turn {
            game,
            turns,
            delta,
            tick,
            bodies_only,
        });
    }

    /// Survivors have no rewound hull to follow.
    #[func]
    fn clear_view(&mut self) {
        crate::calls::hit("GSSimZzRoster.clear_view");
        self.lanes.bind_mut().clear_view();
    }

    /// `GSSimRosterLanes.run` with a survivor's water and hands after each move. Only the count of rows the script
    /// ticked is told.
    #[func(gd_self)]
    #[allow(clippy::too_many_arguments)]
    fn run(
        this: Gd<Self>,
        walk: Gd<Object>,
        batch: Gd<Object>,
        events: Gd<Object>,
        server: Gd<GSSimServerTick>,
        tick: i64,
        _delta: f64,
        flags: i64,
        _on: PackedByteArray,
        _scales: PackedFloat64Array,
        _views: PackedInt64Array,
        _after: PackedByteArray,
        _grounds: PackedInt64Array,
    ) -> PackedInt64Array {
        crate::calls::hit("GSSimZzRoster.run");
        let mut told = [0i64; 12];
        let lanes = this.bind().lanes.clone();
        Self::with_work(this, |work| {
            told[11] = run_between(
                lanes,
                Walk {
                    walk,
                    batch,
                    events,
                    server,
                    tick,
                    flags,
                },
                work,
            );
        });
        PackedInt64Array::from(told)
    }

    /// The same tick with each controller's own `simulate_tick`, for when no batch can take them.
    #[func(gd_self)]
    fn plain(this: Gd<Self>) {
        crate::calls::hit("GSSimZzRoster.plain");
        Self::with_work(this, |work| {
            for i in 0..work.rows.len() {
                if let Some((scale, delta)) = work.before(i) {
                    step(&work.rows[i], work.scene.tick, delta, scale);
                }
                work.after(i);
            }
        });
    }

    /// `ZzGame._advance_hands` for one survivor.
    #[func(gd_self)]
    fn hands_of(this: Gd<Self>, game: Gd<Object>, player: Gd<Object>, tick: i64, delta: f64) {
        crate::calls::hit("GSSimZzRoster.hands_of");
        hands::advance(&mut Self::scene(&this, game, tick), &player, delta);
    }

    /// `ZzGame._advance_water` for one survivor.
    #[func(gd_self)]
    fn water_of(this: Gd<Self>, game: Gd<Object>, player: Gd<Object>, tick: i64, delta: f64) {
        crate::calls::hit("GSSimZzRoster.water_of");
        let own = breathes(&player);
        upkeep::water(&mut Self::scene(&this, game, tick), &player, own, delta);
    }

    /// `ZzGame._sync_carry` for one survivor.
    #[func(gd_self)]
    pub(crate) fn carry_of(this: Gd<Self>, game: Gd<Object>, player: Gd<Object>, tick: i64) {
        crate::calls::hit("GSSimZzRoster.carry_of");
        hands::sync_carry(&Self::scene(&this, game, tick), &mut player.clone());
    }

    /// `ZzGame._use_still_valid` for what is held on a person or a box: revive, heal, pills and deploy.
    #[func(gd_self)]
    fn use_valid(this: Gd<Self>, game: Gd<Object>, player: Gd<Object>, tick: i64) -> bool {
        crate::calls::hit("GSSimZzRoster.use_valid");
        held_use::valid_here(&mut Self::scene(&this, game, tick), &player).unwrap_or(false)
    }
}

impl GSSimZzRoster {
    fn scene(this: &Gd<Self>, game: Gd<Object>, tick: i64) -> Scene {
        let (fire, memory) = {
            let own = this.bind();
            (own.fire, own.memory.clone())
        };
        Scene::of(game, tick, fire, memory)
    }

    /// Runs `by` over the tick `open` told of, with nothing of this object held while scripts are called.
    fn with_work(mut this: Gd<Self>, by: impl FnOnce(&mut Work)) {
        let Some(turn) = this.bind_mut().turn.take() else {
            return;
        };
        let rows = this.bind().rows.clone();
        let scene = Self::scene(&this, turn.game, turn.tick);
        let played = (!turn.bodies_only && scene.authoritative)
            .then(|| upkeep::Played::of(&scene.game))
            .flatten();
        by(&mut Work {
            scene,
            rows: &rows,
            turns: turn.turns,
            delta: turn.delta,
            bodies_only: turn.bodies_only,
            acting: false,
            played,
        });
    }
}

thread_local! {
    /// `GSLoadGate` and `GSFpsCommand`, looked up once.
    static CLASSES: [Option<Gd<Object>>; 2] = [global("GSLoadGate"), global("GSFpsCommand")];
}

/// `GSLoadGate.State.OPEN`.
const GATE_OPEN: i64 = 2;

/// Whether the load gate over `node` is still closed: the nearest one held by an ancestor, else the registered one.
fn gated(node: &Gd<Node>) -> bool {
    let meta = StringName::from("gs_load_gate");
    let mut at = Some(node.clone());
    while let Some(here) = at {
        if here.has_meta(&meta)
            && let Some(gate) = as_obj(&here.get_meta(&meta))
        {
            return int(&gate, "_state") != GATE_OPEN;
        }
        at = here.get_parent();
    }
    CLASSES.with(|[gate, _]| {
        let registered = gate
            .clone()
            .and_then(|mut gate| as_obj(&gate.call("of", &[node.to_variant()])));
        registered.is_some_and(|gate| int(&gate, "_state") != GATE_OPEN)
    })
}

/// `ZzPlayer.sample_input`: the command this machine's own input makes for `delta` seconds, given to the motor. Under
/// the load gate's cover the body runs with its input off.
pub(crate) fn sample_input(player: &Gd<Object>, delta: f64) {
    let Some(sampler) = KEYS.with(|k| alive::<Object>(player, &k.sampler)) else {
        return;
    };
    let node = player.clone().try_cast::<Node>().ok();
    let command = if node.is_some_and(|node| node.is_inside_tree() && gated(&node)) {
        CLASSES.with(|[_, command]| {
            let made = command.clone().map(|mut class| class.call("new", &[]));
            made.unwrap_or_default()
        })
    } else {
        crate::player_controller::sampler::sample_command(sampler, delta).to_variant()
    };
    let stamp = player.get("command_stamp").try_to::<Callable>();
    if let Some(stamp) = stamp.ok().filter(Callable::is_valid) {
        static CLIENT: crate::stock::Stock = crate::stock::Stock::new("zz_client.gd", &["_stamp"]);
        if stamp.method_name().is_some_and(|method| method == "_stamp")
            && stamp.get_bound_arguments_count() == 0
            && let Some(mut client) = stamp.object()
            && CLIENT.extends(&client)
            && CLIENT.own(&client) == 0
            && let Some(mut command) = as_obj(&command)
        {
            crate::zz_client_tick::stamp(&mut client, &mut command);
        } else {
            stamp.call(std::slice::from_ref(&command));
        }
    }
    if let Some(controller) = as_obj(&player.get("controller")) {
        crate::controller_turn::give(&controller, &command);
    }
}

/// `ZzPlayer.step_controller`: the motor's tick at the pace of the rig in hand.
pub(crate) fn step_controller(player: &Gd<Object>, controller: &Gd<Object>, tick: i64, delta: f64) {
    drive(controller, tick, delta, pace(player, controller));
}

/// The controller's tick with its top speed at `scale` for that one tick.
fn drive(controller: &Gd<Object>, tick: i64, delta: f64, scale: f64) {
    KEYS.with(|k| {
        let mut motor = if scale < 1.0 {
            alive::<Object>(controller, &k.motor)
        } else {
            None
        };
        if let Some(motor) = &mut motor {
            write(motor, &k.max_speed_scale, scale);
        }
        crate::controller_turn::tick(controller, tick, delta);
        if let Some(motor) = &mut motor {
            write(motor, &k.max_speed_scale, 1.0);
        }
    });
}

/// `ZzPlayer.simulate` without a batch.
fn step(row: &Row, tick: i64, delta: f64, scale: f64) {
    drive(&row.controller, tick, delta, scale);
    if let Some(feet) = crate::zz_survivor::motor_state(&row.controller)
        .and_then(|state| state.get("position").try_to::<Vector3>().ok())
        && let Ok(mut node) = row.player.clone().try_cast::<Node3D>()
    {
        node.set_global_position(feet);
    }
}
