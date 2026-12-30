//! The standing hulls a mover stops at, once per sweep: picks who answers (the tick's gather, the
//! lag-compensation ring, gs-net's drawn rows, the hull grid or the whole roster) and walks the rest.
//! A game's `_add_hull`, `_add_hull_at` and body rules are still asked.

use godot::builtin::AnyArray;
use godot::prelude::*;

use super::feet::{GSSimFcFeet, ring_view};
use super::{int, object, vec3};
use crate::hull_rows::{GSSimHullRows, Mover};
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
    ],
);
const ADD: u32 = 1;
const ADD_AT: u32 = 2;
static RULES: Stock = Stock::new("gs_player_body_rules.gd", &["blocks"]);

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
    fn solid(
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
            .map(|state| vec3(&state.get("position")));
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
            && (!lags_fn.is_valid() || lags_fn.call(&[id.to_variant()]).booleanize());
        let near = at.is_some();
        let me_at = at.unwrap_or(Vector3::INF);
        // Position first: most of a crowd is out of reach, and the pair and alive tests cost more than the read.
        let coarse = if remote { near_sq } else { reach_sq };
        let grid = object(&game, "_hull_grid").filter(|grid| near && grid.get("live").booleanize());
        if grid.is_some() && !remote {
            let row = game
                .get("_roster_at")
                .call("get", &[id.to_variant(), (-1).to_variant()]);
            let Some(mut world) = object(&game, "_hull_world") else {
                return out;
            };
            let args = [
                row,
                me_at.x.to_variant(),
                me_at.y.to_variant(),
                me_at.z.to_variant(),
            ];
            return world.call("gather", &args).try_to().unwrap_or_default();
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
            let Some(mut cells) = object(&grid, "_native") else {
                return out;
            };
            let at = [
                me_at.x.to_variant(),
                me_at.z.to_variant(),
                coarse.to_variant(),
            ];
            let Ok(filed) = cells.call("near", &at).try_to::<PackedInt64Array>() else {
                return out;
            };
            let filed: VarArray = filed.as_slice().iter().map(|i| i.to_variant()).collect();
            let cand = filed.upcast_any_array();
            let seen = if own & !ADD_AT == 0 {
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
        let feet = object(&game, "hull_near")
            .filter(|_| near && near_on)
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
            let named = feet.bind_mut().near(of.0, of.1, me_at, coarse);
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
    fn row(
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
        let (view, wire) = seen?;
        let ring = super::unlag_ring(game)?;
        let args = [
            cand.to_variant(),
            game.get("_roster_ids"),
            game.get("_roster"),
            mover.id.to_variant(),
            mover.me.to_variant(),
            mover.coarse_sq.to_variant(),
            mover.reach_sq.to_variant(),
            mover.pair.to_variant(),
            ring.to_variant(),
            PackedFloat64Array::from(view.as_slice()).to_variant(),
            PackedFloat64Array::from(wire.as_slice()).to_variant(),
        ];
        let mut rows = self.rows.clone().upcast::<Object>();
        rows.call("lagged", &args).try_to().ok()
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
        let args = [
            read.to_variant(),
            ids.to_variant(),
            players.to_variant(),
            mover.id.to_variant(),
            mover.me.to_variant(),
            mover.coarse_sq.to_variant(),
            mover.reach_sq.to_variant(),
            mover.pair.to_variant(),
            from.to_variant(),
            net_ids.to_variant(),
            StringName::from("net_crouch").to_variant(),
            PackedFloat64Array::from(view.as_slice()).to_variant(),
            cut.to_variant(),
        ];
        let mut rows = self.rows.clone().upcast::<Object>();
        rows.call("viewed", &args).try_to().unwrap_or_default()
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
