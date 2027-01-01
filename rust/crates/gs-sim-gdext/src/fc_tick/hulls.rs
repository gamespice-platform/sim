//! The standing hulls a mover stops at, once per sweep: picks who answers (the tick's gather, the
//! lag-compensation ring, gs-net's drawn rows, the hull grid or the whole roster) and walks the rest.
//! A game's `_add_hull`, `_add_hull_at` and body rules are still asked.

use godot::builtin::AnyArray;
use godot::prelude::*;

use super::feet::{GSSimFcFeet, ring_view};
use super::{int, object, vec3};
use crate::hull_rows::{GSSimHullRows, Mover};
use crate::hulls::GSSimHullWorld;
use crate::stock::Stock;

/// `_add_hull`, `_add_hull_at`, then what the ring answers in place of.
static GAME: Stock = Stock::new(
    "fc_game.gd",
    &[
        "_add_hull",
        "_add_hull_at",
        "unlag_position_at",
        "unlag_position_between",
        "unlag_crouch_at",
        "unlag_crouch_between",
        "solid_hulls_for",
    ],
);
const ADD: u32 = 1;
const ADD_AT: u32 = 2;
static RULES: Stock = Stock::new("gs_player_body_rules.gd", &["blocks"]);

/// A custom gather, unlag reader or pair rule must remain in charge of its own answers.
pub(crate) fn native_hulls(game: &Gd<Object>) -> bool {
    GAME.extends(game)
        && GAME.own(game) == 0
        && object(game, "body_rules").is_some_and(|rules| RULES.own(&rules) == 0)
}

/// GSFpsHullBody's stock FC source when a movement query is made outside the
/// server's gather loop. None leaves an injected source or override to its owner.
pub(crate) fn gather_player(source: &Callable) -> Option<VarArray> {
    static PLAYER: Stock = Stock::new("fc_player.gd", &["_solid_hulls"]);
    if source.method_name()? != "_solid_hulls" || source.get_bound_arguments_count() != 0 {
        return None;
    }
    let player = source.object()?;
    if !PLAYER.extends(&player) || PLAYER.own(&player) != 0 {
        return None;
    }
    let query = player.get("solid_hulls_fn").try_to::<Callable>().ok()?;
    if !query.is_valid() {
        return Some(VarArray::new());
    }
    let game = query.object()?;
    if query.method_name()? != "solid_hulls_for"
        || query.get_bound_arguments_count() != 0
        || !GAME.extends(&game)
        || GAME.own(&game) & 64 != 0
    {
        return None;
    }
    let id = int(&player.get("player_id"));
    let tick = int(&player.get("_hull_tick"));
    let port = object(&game, "_port_hulls")?
        .try_cast::<super::late::GSSimFcLate>()
        .ok()?;
    let result = port.bind().solid_hulls(game, id, tick);
    result.try_to().ok()
}

/// Values per `near_between` row: roster index, known, x, y, z.
const ROW: usize = 5;

/// Fatal Contact's `fc_game.gd` `solid_hulls_for`.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct GSSimFcHulls {
    #[init(val = GSSimHullRows::new_gd())]
    rows: Gd<GSSimHullRows>,
}

fn roster(game: &Gd<Object>) -> Option<(PackedInt64Array, AnyArray)> {
    Some((
        game.get("_roster_ids").try_to().ok()?,
        game.get("_roster").try_to().ok()?,
    ))
}

#[godot_api]
impl GSSimFcHulls {
    /// The hulls player `id` stops at. `near_sq`, `reach_sq` and `cut` are the game's `HULL_NEAR_SQ`,
    /// `HULL_REACH_SQ` and `TELEPORT_CUT`.
    #[allow(clippy::too_many_arguments)]
    #[func]
    pub(crate) fn solid(
        &self,
        game: Gd<Object>,
        id: i64,
        tick: i64,
        near_sq: f64,
        reach_sq: f64,
        cut: f64,
        near_on: bool,
    ) -> VarArray {
        crate::calls::hit("GSSimFcHulls.solid");
        let mut game = game;
        let mut out = VarArray::new();
        let Some(rules) = object(&game, "body_rules") else {
            return out;
        };
        if !rules.get("solid").booleanize() {
            return out;
        }
        let me = super::player(&game.get("_players"), id);
        let at = me
            .and_then(|me| object(&me, "controller"))
            .and_then(|ctl| object(&ctl, "state"))
            .map(|state| vec3(&crate::fps_state::get(&state, "position")));
        if game.get("_roster_dirty").booleanize() {
            let grid = game.get("_hull_grid");
            if let Some(mut walks) = object(&game, "_tick_walks") {
                walks.call("ensure_roster", &[game.to_variant(), grid]);
            }
        }
        let feet_fn: Callable = game
            .get("remote_feet_fn")
            .try_to()
            .unwrap_or_else(|_| Callable::invalid());
        let lags_fn: Callable = game
            .get("remote_lags_fn")
            .try_to()
            .unwrap_or_else(|_| Callable::invalid());
        let remote = feet_fn.is_valid()
            && tick >= 0
            && (!lags_fn.is_valid()
                || super::feet::reader(&lags_fn).map_or_else(
                    || lags_fn.call(&[id.to_variant()]).booleanize(),
                    |reader| reader.bind().lags(id),
                ));
        let near = at.is_some();
        let me_at = at.unwrap_or(Vector3::INF);
        // Position first: most of a crowd is out of reach, and the pair and alive tests cost more than the read.
        let coarse = if remote { near_sq } else { reach_sq };
        let grid = object(&game, "_hull_grid").filter(|grid| near && grid.get("live").booleanize());
        if grid.is_some() && !remote {
            let row = game
                .get("_roster_at")
                .try_to::<godot::builtin::AnyDictionary>()
                .ok()
                .and_then(|rows| rows.get(id))
                .map_or(-1, |row| int(&row));
            let Some(mut world) = object(&game, "_hull_world")
                .and_then(|world| world.try_cast::<GSSimHullWorld>().ok())
            else {
                return out;
            };
            return world
                .bind_mut()
                .gather(row, me_at.x as f64, me_at.y as f64, me_at.z as f64);
        }
        let own = GAME.own(&game);
        let walks = own & ADD != 0;
        let hook = |game: &mut Gd<Object>, out: &VarArray, i: i64, near: bool| {
            game.call(
                "_add_hull",
                &[
                    out.to_variant(),
                    i.to_variant(),
                    id.to_variant(),
                    me_at.to_variant(),
                    near.to_variant(),
                    coarse.to_variant(),
                    remote.to_variant(),
                    tick.to_variant(),
                ],
            );
        };
        let mover = Mover {
            id,
            me: me_at,
            coarse_sq: coarse,
            reach_sq,
            pair: pair_of(&rules),
        };
        let to_feet = remote.then_some((&feet_fn, tick));
        if let Some(grid) = grid {
            let Some(mut cells) =
                object(&grid, "_native").and_then(|world| world.try_cast::<GSSimHullWorld>().ok())
            else {
                return out;
            };
            let filed = cells
                .bind_mut()
                .near(me_at.x as f64, me_at.z as f64, coarse);
            let filed: VarArray = filed.as_slice().iter().map(|i| i.to_variant()).collect();
            let cand = filed.upcast_any_array();
            let seen = if own == 0 && remote {
                self.lagged(&game, &cand, &mover, ring_view(&feet_fn, id, tick))
            } else {
                None
            };
            if let Some(seen) = seen {
                return seen;
            }
            if walks {
                for i in cand.iter_shared() {
                    hook(&mut game, &out, int(&i), near);
                }
            } else if let Some((ids, players)) = roster(&game) {
                let of = cand.iter_shared().map(|i| int(&i) as usize);
                self.rows
                    .bind()
                    .walk(&mut out, of, &ids, &players, &mover, near, to_feet);
            }
            return out;
        }
        let Some((ids, players)) = roster(&game) else {
            return out;
        };
        // The same ring answers a server outside the active grid, including a single
        // prediction or a replay of a stored command.
        if remote
            && own == 0
            && let Some(view) = ring_view(&feet_fn, id, tick)
        {
            let cand = (0..players.len() as i64)
                .map(|i| i.to_variant())
                .collect::<VarArray>();
            if let Some(seen) = self.lagged(&game, &cand.upcast_any_array(), &mover, Some(view)) {
                return seen;
            }
        }
        let feet = object(&game, "hull_near")
            .filter(|_| near && (near_on || remote) && own & ADD == 0)
            .and_then(|feet| feet.try_cast::<GSSimFcFeet>().ok());
        if let Some(mut feet) = feet {
            let of = (&ids, int(&game.get("_roster_gen")));
            let read = if remote {
                let reach = [coarse, reach_sq, cut];
                feet.bind_mut().between(of, (id, tick), me_at, reach)
            } else {
                None
            };
            if let Some((read, view, from)) = read {
                if own & ADD_AT != 0 {
                    add_rows(&mut game, &out, &read, &mover);
                    return out;
                }
                let net_ids = feet.bind().net_ids.clone();
                return self.viewed(&read, (&ids, &players), &mover, (from, net_ids, view), cut);
            }
            let named = if near_on {
                feet.bind_mut().near(of.0, of.1, me_at, coarse)
            } else {
                None
            };
            if let Some(named) = named {
                if walks {
                    for &i in named.as_slice() {
                        hook(&mut game, &out, i64::from(i), true);
                    }
                } else {
                    let of = named.as_slice().iter().map(|&i| i as usize);
                    self.rows
                        .bind()
                        .walk(&mut out, of, &ids, &players, &mover, true, to_feet);
                }
                return out;
            }
        }
        if walks {
            for i in 0..players.len() {
                hook(&mut game, &out, i as i64, near);
            }
        } else {
            self.rows.bind().walk(
                &mut out,
                0..players.len(),
                &ids,
                &players,
                &mover,
                near,
                to_feet,
            );
        }
        out
    }

    /// The stock `_add_hull`, for an override that calls it: roster player `i`'s hull, appended to `out`.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn one(
        &self,
        game: Gd<Object>,
        out: VarArray,
        i: i64,
        id: i64,
        me_at: Vector3,
        near: bool,
        coarse_sq: f64,
        reach_sq: f64,
        remote: bool,
        tick: i64,
    ) {
        crate::calls::hit("GSSimFcHulls.one");
        let Some((ids, players)) = roster(&game) else {
            return;
        };
        let feet_fn: Callable = game
            .get("remote_feet_fn")
            .try_to()
            .unwrap_or_else(|_| Callable::invalid());
        let mover = Mover {
            id,
            me: me_at,
            coarse_sq,
            reach_sq,
            pair: stock_pair(&game),
        };
        let mut out = out;
        let of = std::iter::once(i as usize);
        let to_feet = remote.then_some((&feet_fn, tick));
        self.rows
            .bind()
            .walk(&mut out, of, &ids, &players, &mover, near, to_feet);
    }

    /// The stock `_add_hull_at`, for an override that calls it: `row` is `[index, known, x, y, z]`.
    #[func]
    pub(crate) fn row(
        &self,
        game: Gd<Object>,
        row: PackedFloat64Array,
        id: i64,
        me_at: Vector3,
        coarse_sq: f64,
        reach_sq: f64,
    ) -> VarArray {
        crate::calls::hit("GSSimFcHulls.row");
        let Some((ids, players)) = roster(&game) else {
            return VarArray::new();
        };
        let mover = Mover {
            id,
            me: me_at,
            coarse_sq,
            reach_sq,
            pair: stock_pair(&game),
        };
        self.rows
            .bind()
            .gather_rows(row.as_slice(), &ids, &players, &mover, |_| None)
    }
}

impl GSSimFcHulls {
    /// The hulls off the lag-compensation ring at `seen`; `None` without a ring or a view to read it at.
    fn lagged(
        &self,
        game: &Gd<Object>,
        cand: &AnyArray,
        mover: &Mover,
        seen: Option<([f64; 3], [f64; 3])>,
    ) -> Option<VarArray> {
        #[cfg(feature = "unlag")]
        {
            let (view, wire) = seen?;
            let ring = super::unlag_ring(game)?
                .try_cast::<crate::unlag::GSSimUnlagRing>()
                .ok()?;
            let (ids, players) = roster(game)?;
            Some(self.rows.bind().lagged(
                cand.clone(),
                ids,
                players,
                mover.id,
                mover.me,
                mover.coarse_sq,
                mover.reach_sq,
                mover.pair.clone(),
                ring,
                PackedFloat64Array::from(view),
                PackedFloat64Array::from(wire),
            ))
        }
        #[cfg(not(feature = "unlag"))]
        {
            let _ = (game, cand, mover, seen);
            None
        }
    }

    /// The hulls of `read`'s rows, each at the height the client drew that player at.
    fn viewed(
        &self,
        read: &PackedFloat64Array,
        (ids, players): (&PackedInt64Array, &AnyArray),
        mover: &Mover,
        (from, net_ids, view): (Gd<Object>, PackedInt64Array, [f64; 3]),
        cut: f64,
    ) -> VarArray {
        #[cfg(feature = "interp")]
        {
            let Ok(from) = from.try_cast::<crate::interp::GSSimInterpolator>() else {
                return VarArray::new();
            };
            self.rows.bind().viewed(
                read.clone(),
                ids.clone(),
                players.clone(),
                mover.id,
                mover.me,
                mover.coarse_sq,
                mover.reach_sq,
                mover.pair.clone(),
                from,
                net_ids,
                StringName::from("net_crouch"),
                PackedFloat64Array::from(view),
                cut,
            )
        }
        #[cfg(not(feature = "interp"))]
        {
            let _ = (read, ids, players, mover, from, net_ids, view, cut);
            VarArray::new()
        }
    }
}

/// Asks a game's own `_add_hull_at` for every row of `read`.
fn add_rows(game: &mut Gd<Object>, out: &VarArray, read: &PackedFloat64Array, mover: &Mover) {
    for row in read.as_slice().as_chunks::<ROW>().0 {
        let at = Vector3::new(row[2] as f32, row[3] as f32, row[4] as f32);
        game.call(
            "_add_hull_at",
            &[
                out.to_variant(),
                (row[0] as i64).to_variant(),
                mover.id.to_variant(),
                mover.me.to_variant(),
                mover.coarse_sq.to_variant(),
                (row[1] > 0.0).to_variant(),
                at.to_variant(),
            ],
        );
    }
}

/// What answers whether two players block each other: the rules' pair rule, or their own `blocks` where a game defines it
/// again.
fn pair_of(rules: &Gd<Object>) -> Callable {
    if RULES.own(rules) != 0 {
        return Callable::from_object_method(rules, "blocks");
    }
    rules
        .get("pair_fn")
        .try_to()
        .unwrap_or_else(|_| Callable::invalid())
}

fn stock_pair(game: &Gd<Object>) -> Callable {
    object(game, "body_rules").map_or_else(Callable::invalid, |rules| pair_of(&rules))
}
