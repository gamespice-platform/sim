//! The standing hulls a mover stops at, once per sweep: picks who answers (the tick's gather, the
//! lag-compensation ring, gs-net's drawn rows, the hull grid or the whole roster) and walks the rest.
//! A game's `_add_hull`, `_add_hull_at` and body rules are still asked.

use godot::builtin::AnyArray;
use godot::prelude::*;

use super::{int, object, vec3};
use crate::hull_rows::{GSSimHullRows, Mover};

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
        game.call("_ensure_roster", &[]);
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
        let Some(mut hull_rows) = object(&game, "hull_rows") else {
            return out;
        };
        let walks = hull_rows.get("add_hooked").booleanize();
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
        let pair = |hull_rows: &mut Gd<Object>| -> Callable {
            hull_rows
                .call("pair_of", &[rules.to_variant()])
                .try_to()
                .unwrap_or_else(|_| Callable::invalid())
        };
        let mover = |pair: Callable| Mover {
            id,
            me: me_at,
            coarse_sq: coarse,
            reach_sq,
            pair,
        };
        let to_feet = remote.then_some((&feet_fn, tick));
        if let Some(mut grid) = grid {
            let cand = grid.call("near", &[me_at.to_variant(), coarse.to_variant()]);
            let Ok(cand) = cand.try_to::<AnyArray>() else {
                return out;
            };
            let ring = super::unlag_ring(&game);
            let args = [
                out.to_variant(),
                cand.to_variant(),
                id.to_variant(),
                tick.to_variant(),
                me_at.to_variant(),
                coarse.to_variant(),
                rules.to_variant(),
                ring.to_variant(),
            ];
            if !hull_rows.call("lagged", &args).booleanize() {
                if walks {
                    for i in cand.iter_shared() {
                        hook(&mut game, &out, int(&i), near);
                    }
                } else {
                    let mover = mover(pair(&mut hull_rows));
                    let Some((ids, players)) = roster(&game) else {
                        return out;
                    };
                    let of = cand.iter_shared().map(|i| int(&i) as usize);
                    self.rows
                        .bind()
                        .walk(&mut out, of, &ids, &players, &mover, near, to_feet);
                }
            }
            return out;
        }
        let hull_near = object(&game, "hull_near").filter(|_| near && near_on);
        if let Some(mut hull_near) = hull_near {
            let roster_ids = game.get("_roster_ids");
            let roster_gen = game.get("_roster_gen");
            if remote {
                let args = [
                    roster_ids.clone(),
                    roster_gen.clone(),
                    id.to_variant(),
                    tick.to_variant(),
                    me_at.to_variant(),
                    coarse.to_variant(),
                    reach_sq.to_variant(),
                    cut.to_variant(),
                ];
                let read = hull_near.call("between", &args);
                if let Ok(read) = read.try_to::<PackedFloat64Array>() {
                    if hull_rows.call("ready", &[rules.to_variant()]).booleanize() {
                        let args = [
                            read.to_variant(),
                            roster_ids,
                            game.get("_roster"),
                            id.to_variant(),
                            me_at.to_variant(),
                            coarse.to_variant(),
                            reach_sq.to_variant(),
                            pair(&mut hull_rows).to_variant(),
                            hull_near.to_variant(),
                            cut.to_variant(),
                        ];
                        return hull_rows.call("viewed", &args).try_to().unwrap_or_default();
                    }
                    if hull_rows.get("row_hooked").booleanize() {
                        for row in read.as_slice().as_chunks::<ROW>().0 {
                            game.call(
                                "_add_hull_at",
                                &[
                                    out.to_variant(),
                                    (row[0] as i64).to_variant(),
                                    id.to_variant(),
                                    me_at.to_variant(),
                                    coarse.to_variant(),
                                    (row[1] > 0.0).to_variant(),
                                    Vector3::new(row[2] as f32, row[3] as f32, row[4] as f32)
                                        .to_variant(),
                                ],
                            );
                        }
                        return out;
                    }
                    let mover = mover(pair(&mut hull_rows));
                    let Some((ids, players)) = roster(&game) else {
                        return out;
                    };
                    return self.rows.bind().gather_rows(
                        read.as_slice(),
                        &ids,
                        &players,
                        &mover,
                        |_| None,
                    );
                }
            }
            let args = [
                roster_ids,
                roster_gen,
                me_at.to_variant(),
                coarse.to_variant(),
            ];
            if let Ok(named) = hull_near.call("near", &args).try_to::<PackedInt32Array>() {
                if walks {
                    for &i in named.as_slice() {
                        hook(&mut game, &out, i64::from(i), true);
                    }
                } else {
                    let mover = mover(pair(&mut hull_rows));
                    let Some((ids, players)) = roster(&game) else {
                        return out;
                    };
                    let of = named.as_slice().iter().map(|&i| i as usize);
                    self.rows
                        .bind()
                        .walk(&mut out, of, &ids, &players, &mover, true, to_feet);
                }
                return out;
            }
        }
        let Some((ids, players)) = roster(&game) else {
            return out;
        };
        if walks {
            for i in 0..players.len() {
                hook(&mut game, &out, i as i64, near);
            }
        } else {
            let mover = mover(pair(&mut hull_rows));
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

fn stock_pair(game: &Gd<Object>) -> Callable {
    let (Some(mut hull_rows), Some(rules)) =
        (object(game, "hull_rows"), object(game, "body_rules"))
    else {
        return Callable::invalid();
    };
    hull_rows
        .call("pair_of", &[rules.to_variant()])
        .try_to()
        .unwrap_or_else(|_| Callable::invalid())
}
