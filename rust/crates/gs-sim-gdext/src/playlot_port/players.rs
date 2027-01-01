//! `GSSimPlaylotPlayers`: what the tick asks of every player around the shared walk, one call a tick for each: the commands
//! before it, the views and places the lagged hulls keep, and the locomotion state after it.

use godot::builtin::{AnyArray, AnyDictionary};
use godot::classes::{CharacterBody3D, ICharacterBody3D, Node, Object};
use godot::prelude::*;

use super::{child, faces, flag, object, rows, walk_anim};
use crate::names::{held, names, read};
use crate::player_present as present;
use crate::stock::Stock;

names!(Keys {
    ads_move = "_ads_move",
    ads_move_scale,
    anim,
    around,
    character,
    crouched,
    drive_character,
    last_view_back,
    last_view_q,
    last_view_span,
    last_view_tick,
    rides = "riding",
    rig,
    sample,
    sampler,
    set_stance,
    simulate,
    turn_body = "_face",
    zee_rig,
});

thread_local! {
    static KEYS: Keys = Keys::default();
}

const DRIVE: u32 = 1;
const TURN: u32 = 2;
static STEPS: Stock = Stock::new("playlot_player.gd", &["simulate", "step_controller"]);
static PLAYERS: Stock = Stock::new("playlot_player_base.gd", &["drive_character", "_face"]);
static CHARACTERS: Stock = Stock::new("playlot_character.gd", &["set_stance"]);
static RIGS: Stock = Stock::new("zee_weapon_rig.gd", &["ads_move_scale"]);

/// The slowest an aimed gun may make its holder walk.
const SLOWEST: f64 = 0.05;

#[cfg(all(feature = "motor", feature = "players", feature = "events", feature = "hull_view"))]
use crate::roster_lanes::stock_rows::ready as rows_ready;
#[cfg(not(all(feature = "motor", feature = "players", feature = "events", feature = "hull_view")))]
fn rows_ready(rows: &Gd<Object>) -> bool {
    rows.clone().call("ready", &[]).booleanize()
}

fn rows_tick(rows: &mut Gd<Object>, tick: i64, delta: f64) {
    #[cfg(all(feature = "motor", feature = "players", feature = "events", feature = "hull_view"))]
    crate::roster_lanes::stock_rows::tick(rows, tick, delta);
    #[cfg(not(all(feature = "motor", feature = "players", feature = "events", feature = "hull_view")))]
    rows.call("tick", &[tick.to_variant(), delta.to_variant()]);
}

#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimPlaylotPlayers {
    _base: Base<RefCounted>,
}

#[godot_api]
impl GSSimPlaylotPlayers {
    /// Readies `players` for this tick's walk: the local player's command is sampled, and one whose class has its own step
    /// (`own`), or everybody while the rows cannot run (`rowed` false), is stepped by it. `hulls` is the game's
    /// PlaylotHullView while hulls are lagged, else null. Returns `[on, scales]`, a row a player: who the walk moves, and
    /// how much slower the gun in hand makes them.
    #[func]
    #[allow(clippy::too_many_arguments)] // the tick's own arguments
    fn gather(
        &self,
        players: AnyArray,
        ids: AnyArray,
        own: PackedByteArray,
        rowed: bool,
        tick: i64,
        delta: f64,
        hulls: Variant,
    ) -> VarArray {
        crate::calls::hit("GSSimPlaylotPlayers.gather");
        let mut hulls = object(&hulls);
        let players: Vec<Variant> = players.iter_shared().collect();
        let ids: Vec<Variant> = ids.iter_shared().collect();
        let own = own.as_slice();
        let mut on = vec![0_u8; players.len()];
        let mut scales = vec![1.0_f64; players.len()];
        KEYS.with(|k| {
            for (row, player) in players.iter().enumerate() {
                let Some(mut player) = node(player) else {
                    continue;
                };
                if !rowed || own.get(row).is_some_and(|&own| own != 0) {
                    let id = ids.get(row).cloned().unwrap_or_default();
                    step(k, &mut player, &id, tick, delta, hulls.as_mut());
                    continue;
                }
                sample(k, &player, delta);
                on[row] = u8::from(!read::<bool>(&player, &k.rides));
                scales[row] = aimed_scale(k, &player);
            }
        });
        let on = PackedByteArray::from(on.as_slice());
        let scales = PackedFloat64Array::from(scales.as_slice());
        varray![&on, &scales]
    }

    /// The tick's whole walk: the commands, the steps of those with their own (see `gather`), then everybody else in
    /// one run of `rows` (gs-player-controller's `gs_fps_roster_rows.gd`, null without it), each against the hulls its
    /// own view drew while `game`'s body rules ask. `players` is the game's table; `seated`, `ids` and `own` are its rows.
    #[func]
    #[allow(clippy::too_many_arguments)] // the tick's own arguments
    pub(crate) fn walk(
        &self,
        rows: Variant,
        game: Gd<Object>,
        players: Variant,
        seated: AnyArray,
        ids: AnyArray,
        own: PackedByteArray,
        tick: i64,
        delta: f64,
    ) {
        crate::calls::hit("GSSimPlaylotPlayers.walk");
        let hulls = object(&game.get("hull_view"));
        let rules = game.get("body_rules");
        let lagged = hulls.is_some()
            && object(&rules).is_some_and(|r| flag(&r, "solid") && flag(&r, "unlag"));
        let mut rows = object(&rows).filter(|_| !seated.is_empty());
        if let Some(to) = &mut rows {
            let view = hulls.as_ref().map(|h| h.get("view")).unwrap_or_default();
            // A client's hulls come from its interpolator, which the rows cannot ask.
            let theirs = lagged && !object(&view).is_some_and(|v| flag(&v, "is_server"));
            if !theirs {
                to.set("rules", &rules);
                to.set("view", &view);
                to.set("bodies", &players);
            }
            if theirs || !rows_ready(to) {
                rows = None;
            }
        }
        let around = hulls.clone().filter(|_| lagged).to_variant();
        let gathered = self.gather(
            seated,
            ids.clone(),
            own,
            rows.is_some(),
            tick,
            delta,
            around,
        );
        let Some(mut rows) = rows else {
            return;
        };
        rows.set("on", &gathered.at(0));
        rows.set("scales", &gathered.at(1));
        if let Some(bridge) = hulls.filter(|_| lagged).and_then(|h| child(&h, "_bridge")) {
            let behaviours = bridge.get("_behaviours").try_to::<AnyDictionary>();
            if let Ok(behaviours) = behaviours {
                rows.set("views", &self.sent_rows(behaviours, ids).to_variant());
            }
        }
        rows_tick(&mut rows, tick, delta);
    }

    /// Where each of `ids` said it saw the others, four ints a row: lag, tick, back, span. -1 lag is nothing sent.
    /// `behaviours` is the bridge's own table, session to PlaylotPlayerNet.
    #[func]
    fn sent_rows(&self, behaviours: AnyDictionary, ids: AnyArray) -> PackedInt64Array {
        crate::calls::hit("GSSimPlaylotPlayers.sent_rows");
        let behaviours = crate::any_dict::read(behaviours);
        let mut out = Vec::with_capacity(ids.len() * 4);
        KEYS.with(|k| {
            for id in ids.iter_shared() {
                let sent = behaviours.get(session_of(&id)).and_then(|b| object(&b));
                out.extend(sent.map_or([-1, 0, 0, 0], |b| {
                    [
                        &k.last_view_q,
                        &k.last_view_tick,
                        &k.last_view_back,
                        &k.last_view_span,
                    ]
                    .map(|name| read::<i64>(&b, name))
                }));
            }
        });
        PackedInt64Array::from(out.as_slice())
    }

    /// Where the simulation has everybody in `players`, id to feet, for the lagged hulls' ring.
    #[func]
    pub(crate) fn positions(&self, players: AnyDictionary) -> VarDictionary {
        crate::calls::hit("GSSimPlaylotPlayers.positions");
        let mut out = VarDictionary::new();
        for (id, player) in rows(&players) {
            let state = object(&player)
                .and_then(|p| present::controller(&p))
                .and_then(|c| present::state(&c));
            if let Some(state) = state {
                out.set(&id, present::moving(&state).position);
            }
        }
        out
    }

    /// Moves everybody's locomotion state on from the movement just done, and turns the body. A player whose class
    /// overrides `drive_character` is driven by it, unless `stock` (the stock method itself is asking).
    #[func]
    pub(crate) fn drive_characters(&self, players: AnyDictionary, delta: f64, stock: bool) {
        crate::calls::hit("GSSimPlaylotPlayers.drive_characters");
        KEYS.with(|k| {
            for (_, player) in rows(&players) {
                let Some(mut player) = node(&player) else {
                    continue;
                };
                let own = PLAYERS.own(&player);
                if !stock && own & DRIVE != 0 {
                    player.call(&k.drive_character, &[delta.to_variant()]);
                } else {
                    drive(k, &mut player, own, delta);
                }
            }
        });
    }
}

fn node(value: &Variant) -> Option<Gd<Node>> {
    object(value)?.try_cast::<Node>().ok()
}

/// `PlaylotHullView.session_of`: the number in "u12".
fn session_of(id: &Variant) -> i64 {
    let id = id.stringify().to_string();
    id.strip_prefix('u').unwrap_or(&id).parse().unwrap_or(0)
}

/// A player stepped by its own class. One the client's load gate froze (`process_mode` DISABLED) is left out: simulating
/// it is how it fell through an unbuilt map.
fn step(
    k: &Keys,
    player: &mut Gd<Node>,
    id: &Variant,
    tick: i64,
    delta: f64,
    hulls: Option<&mut Gd<Object>>,
) {
    if player.is_inside_tree() && !player.can_process() {
        return;
    }
    let args = [tick.to_variant(), delta.to_variant()];
    if STEPS.extends(player) && STEPS.own(player) & 1 == 0 {
        let work = || simulate(player.clone(), tick, delta);
        if let Some(game) = hulls.and_then(|hull| child(hull, "_game")) {
            crate::hull_step::against(&game, id, tick, work);
        } else {
            work();
        }
        return;
    }
    if let Some(hulls) = hulls {
        let work = Callable::from_object_method(&*player, &k.simulate).bind(&args);
        hulls.call(
            &k.around,
            &[id.clone(), tick.to_variant(), work.to_variant()],
        );
    } else {
        player.call(&k.simulate, &args);
    }
}

/// The command from the keys, for the one player that reads them here.
fn sample(k: &Keys, player: &Gd<Node>, delta: f64) {
    let Some(mut sampler) = held::<Object>(player, &k.sampler) else {
        return;
    };
    if !player.can_process() {
        return;
    }
    if let Some(controller) = present::controller(&player.clone().upcast()) {
        let command = sampler.call(&k.sample, &[delta.to_variant()]);
        crate::controller_turn::give(&controller, &command);
    }
}

fn aimed_scale(k: &Keys, player: &Gd<Node>) -> f64 {
    let Some(mut rig) = held::<Object>(player, &k.zee_rig) else {
        return 1.0;
    };
    let scale = if RIGS.own(&rig) == 0 {
        super::number(&rig.get(&k.ads_move))
    } else {
        super::number(&rig.call(&k.ads_move_scale, &[]))
    };
    scale.map_or(1.0, |scale| scale.clamp(SLOWEST, 1.0))
}

fn drive(k: &Keys, player: &mut Gd<Node>, own: u32, delta: f64) {
    let Some(mut anim) = held::<Node>(player, &k.anim) else {
        return;
    };
    let state = present::controller(&player.clone().upcast()).and_then(|c| present::state(&c));
    let Some(state) = state else {
        return;
    };
    let moving = present::moving(&state);
    walk_anim::drive(&mut anim, &moving, delta);

    let Some(mut character) = held::<Node>(player, &k.character) else {
        return;
    };
    let crouched = moving.crouch > 0.5;
    if CHARACTERS.own(&character) != 0 {
        character.call(&k.set_stance, &[crouched.to_variant()]);
    } else if let Some(mut rig) = held::<Node>(&character, &k.rig) {
        rig.set_meta(&k.crouched, &crouched.to_variant());
    }
    if own & TURN != 0 {
        player.call(&k.turn_body, &[moving.yaw.to_variant()]);
    } else {
        faces::turn_body(player, &mut character, moving.yaw);
    }
}

#[derive(GodotClass)]
#[class(base=CharacterBody3D)]
pub struct GSSimPlaylotPlayer {
    base: Base<CharacterBody3D>,
}

#[godot_api]
impl ICharacterBody3D for GSSimPlaylotPlayer {
    fn init(base: Base<CharacterBody3D>) -> Self {
        Self { base }
    }
}

#[godot_api]
impl GSSimPlaylotPlayer {
    #[func(gd_self)]
    fn simulate(this: Gd<Self>, tick: i64, delta: f64) {
        simulate(this.upcast(), tick, delta);
    }

    #[func(gd_self)]
    fn step_controller(this: Gd<Self>, tick: i64, delta: f64) {
        let _entered = crate::stock::entered(&this, "step_controller");
        move_player(&this.upcast(), tick, delta);
    }

    /// `GSWeaponPlayerBridge` finds a shot's origin and aim through this. Without it every shot leaves the body's origin
    /// pointing north: the yaw lives in the controller's state, not in the node. Both controller names, because the
    /// bridge asks for the base class.
    #[func(gd_self)]
    fn component(this: Gd<Self>, type_name: StringName) -> Option<Gd<Object>> {
        let player = this.upcast::<Object>();
        let name = type_name.to_string();
        if matches!(name.as_str(), "GSPlayerController" | "GSFpsController") {
            return child(&player, "controller");
        }
        // The rig's class name only exists while the zee_weapons addon is installed.
        child(&player, "zee_rig").filter(|rig| {
            !name.is_empty()
                && rig
                    .get_script()
                    .is_some_and(|script| script.get_global_name() == type_name)
        })
    }
}

fn simulate(player: Gd<Node>, tick: i64, delta: f64) {
    KEYS.with(|k| sample(k, &player, delta));
    if !player.get("riding").booleanize() {
        move_player(&player.upcast(), tick, delta);
    }
}

pub(crate) fn move_player(player: &Gd<Object>, tick: i64, delta: f64) {
    if !STEPS.extends(player) || STEPS.own(player) & 2 != 0 {
        player
            .clone()
            .call("step_controller", &[tick.to_variant(), delta.to_variant()]);
        return;
    }
    let Some(controller) = child(player, "controller") else {
        return;
    };
    let scale = player
        .clone()
        .try_cast::<Node>()
        .ok()
        .map_or(1.0, |player| KEYS.with(|k| aimed_scale(k, &player)));
    let tunables = child(&controller, "tunables");
    if scale >= 1.0 || tunables.is_none() {
        crate::controller_turn::tick(&controller, tick, delta);
        return;
    }
    let Some(mut tunables) = tunables else { return };
    let kept = tunables.get("max_speed");
    let speed = super::number(&kept).unwrap_or_default() * scale;
    tunables.set("max_speed", &speed.to_variant());
    crate::controller_turn::tick(&controller, tick, delta);
    tunables.set("max_speed", &kept);
}
